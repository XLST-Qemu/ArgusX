//! Native window lifecycle, backdrop, tray, and visibility-driven sampling.
mod foreground;
mod gdi_icon;
mod main_wndproc;
mod tray;
mod tray_icon;
mod tray_identity;

use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering},
};
use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, w},
};

use crate::{
    native_runtime::{Host, HostEvent},
    sampler::WindowState,
    settings::{Settings, Theme},
};

pub(crate) use foreground::ignores_pointer;
pub use foreground::{
    follow_visibility, open_url, resync_visibility, show_main, started_hidden, toggle_main,
    window_state,
};

use foreground::unhook_foreground;
use gdi_icon::NativeTray;

pub(super) const TRAY_MESSAGE: u32 = WM_APP + 82;

/// Consolidated host shell runtime state shared across the main window, tray
/// worker, and WinEvent foreground hooks.
struct ShellRuntime {
    pub(super) host: OnceLock<Host>,
    pub(super) view: AtomicU8,
    pub(super) has_shown: AtomicBool,
    pub(super) away: Mutex<Option<(bool, Option<Instant>)>>,
    pub(super) update: Mutex<Option<String>>,
    tray: Mutex<Option<Arc<tray::Worker>>>,
    pub(super) tray_id: OnceLock<GUID>,
    pub(super) version_4: AtomicBool,
    pub(super) key_select: Mutex<Option<Instant>>,
    pub(super) tray_delay: OnceLock<Option<Duration>>,
    pub(super) active_app: AtomicIsize,
    pub(super) active_app_hook: AtomicIsize,
    pub(super) watching_active_app: AtomicBool,
    pub(super) system_dark: AtomicU8,
    pub(super) mica_supported: OnceLock<bool>,
    pub(super) os_build: OnceLock<Option<u32>>,
    pub(super) taskbar_created_msg: OnceLock<u32>,
}

impl ShellRuntime {
    const fn new() -> Self {
        Self {
            host: OnceLock::new(),
            view: AtomicU8::new(WindowState::Hidden as u8),
            has_shown: AtomicBool::new(false),
            away: Mutex::new(None),
            update: Mutex::new(None),
            tray: Mutex::new(None),
            tray_id: OnceLock::new(),
            version_4: AtomicBool::new(false),
            key_select: Mutex::new(None),
            tray_delay: OnceLock::new(),
            active_app: AtomicIsize::new(0),
            active_app_hook: AtomicIsize::new(0),
            watching_active_app: AtomicBool::new(false),
            system_dark: AtomicU8::new(0),
            mica_supported: OnceLock::new(),
            os_build: OnceLock::new(),
            taskbar_created_msg: OnceLock::new(),
        }
    }
}

static RUNTIME: ShellRuntime = ShellRuntime::new();

/// Fault injection stays inside an explicitly isolated test instance.
pub(crate) fn test_tray_delay() -> Option<Duration> {
    *RUNTIME.tray_delay.get_or_init(|| {
        let args: Vec<_> = std::env::args().collect();
        if !args.iter().any(|arg| arg == "--test")
            || !args.windows(2).any(|pair| {
                pair[0] == "--identifier" && pair[1].starts_with("dev.argusx.taskmanager.test.")
            })
        {
            return None;
        }
        let millis = std::env::var("ARGUS_TEST_TRAY_DELAY_MS")
            .ok()?
            .parse::<u64>()
            .ok()?;
        (1..=10_000)
            .contains(&millis)
            .then(|| Duration::from_millis(millis))
    })
}

pub(super) fn notify_icon(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    if let Some(delay) = test_tray_delay() {
        std::thread::sleep(delay);
        return true;
    }
    unsafe { Shell_NotifyIconW(message, data).as_bool() }
}

/// Whether the taskbar is light (`SystemUsesLightTheme`; dark when unset,
/// as on Windows 10 by default).
pub(crate) fn taskbar_light() -> bool {
    use windows::Win32::System::Registry::*;
    let mut light = 0u32;
    let mut bytes = 4;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut bytes),
        );
    }
    light != 0
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn app_title() -> String {
    argus_app::config::app_title()
}

pub fn animations_enabled() -> bool {
    let mut enabled = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled.as_bool()
}

pub fn supports_mica() -> bool {
    *RUNTIME.mica_supported.get_or_init(detect_mica)
}

fn detect_mica() -> bool {
    // An HWND swap chain ignores alpha. Paint the theme background in that
    // mode so translucent controls and charts have the intended backdrop.
    if gpui_kit::gpui::windows_opaque_window_requested() {
        return false;
    }
    let build = os_build();
    // Only isolated development tests may substitute the backdrop's OS build.
    // Keep the composition renderer unchanged to exercise the real solid fallback.
    let test_build = if cfg!(debug_assertions) {
        let args: Vec<_> = std::env::args().collect();
        (args.iter().any(|arg| arg == "--test")
            && args.windows(2).any(|pair| {
                pair[0] == "--identifier" && pair[1].starts_with("dev.argusx.taskmanager.test.")
            }))
        .then(|| {
            std::env::var("ARGUS_TEST_BACKDROP_BUILD")
                .ok()?
                .parse()
                .ok()
        })
        .flatten()
    } else {
        None
    };
    supports_system_backdrop(test_build.or(build))
}

/// The Windows build number, as the system reports it whatever the
/// compatibility settings.
fn os_build() -> Option<u32> {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> NTSTATUS;
    }
    *RUNTIME.os_build.get_or_init(|| {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        unsafe { RtlGetVersion(&mut info) }
            .is_ok()
            .then_some(info.dwBuildNumber)
    })
}

fn supports_system_backdrop(build: Option<u32>) -> bool {
    // The renderer uses DWMWA_SYSTEMBACKDROP_TYPE, introduced in Windows 11 22H2.
    // On build 22000, requesting Mica would leave the transparent surface unfilled.
    build.is_some_and(|build| build >= 22621)
}

pub fn dark(theme: Theme) -> bool {
    match theme {
        Theme::Dark | Theme::Black => true,
        Theme::Light => false,
        Theme::System => {
            use windows::Win32::System::Registry::*;
            let mut light = 1u32;
            let mut bytes = 4;
            unsafe {
                let _ = RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&raw mut light).cast()),
                    Some(&mut bytes),
                );
            }
            light == 0
        }
    }
}

pub fn apply_theme(app: &Host, theme: Theme) {
    let is_dark = dark(theme);
    let is_black = theme.is_black();
    RUNTIME
        .system_dark
        .store(if is_dark { 2 } else { 1 }, Ordering::Relaxed);
    let dark = i32::from(is_dark);
    if let Some(window) = app.get_window("main")
        && let Ok(hwnd) = window.hwnd()
    {
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark as *const i32).cast(),
                4,
            );
            if supports_mica() {
                let backdrop = if is_black {
                    DWMSBT_NONE.0
                } else {
                    DWMSBT_MAINWINDOW.0
                };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&backdrop as *const i32).cast(),
                    4,
                );
            }
        }
    }
    app.emit(HostEvent::ThemeChanged {
        dark: is_dark,
        black: is_black,
    });
}

/// Re-evaluates system theme on `WM_SETTINGCHANGE`, skipping GPUI wakeups when
/// the app uses an explicit theme or `AppsUseLightTheme` did not change.
pub(super) fn sync_system_theme(app: &Host) {
    let theme = app.settings().get().theme;
    if theme != Theme::System {
        return;
    }
    let is_dark = dark(Theme::System);
    let code = if is_dark { 2 } else { 1 };
    if RUNTIME.system_dark.load(Ordering::Relaxed) == code {
        return;
    }
    apply_theme(app, Theme::System);
}

pub fn apply_language(app: &Host) {
    if let Some(window) = app.get_window("main") {
        let _ = window.set_title(&app_title());
    }
    set_tray_tooltip(app, &app_title());
    app.emit(HostEvent::LanguageChanged);
}

pub fn tray_tooltip(usage: &str) -> String {
    format!("{}\n{usage}", app_title())
}

pub fn build_tray(app: &Host) -> anyhow::Result<()> {
    if app.exit_code().is_some() {
        return Ok(());
    }
    let Some(window) = app.get_window("main") else {
        return Ok(());
    };
    let hwnd = window.hwnd()?.0 as isize;
    let mut slot = RUNTIME.tray.lock().unwrap();
    if let Some(worker) = slot.as_ref() {
        worker.recreate();
        return Ok(());
    }
    let guid = tray_identity::guid(&app.config().identifier, &std::env::current_exe()?);
    let _ = RUNTIME.tray_id.set(guid);
    let mut native = NativeTray::new(hwnd, guid);
    let settings = app.settings().get();
    let initial = tray::Update {
        title: app_title(),
        look: settings.tray_icon,
        visible: settings.tray_visible,
        tip: true,
        light: taskbar_light(),
        ..Default::default()
    };
    let worker =
        tray::Worker::spawn(initial, move |update| native.write(update)).inspect_err(|error| {
            argus_core::diagnostics::warn(
                "tray worker creation",
                argus_core::diagnostics::io(error),
            )
        })?;
    worker.badge(RUNTIME.update.lock().unwrap().is_some());
    *slot = Some(Arc::new(worker));
    Ok(())
}

pub fn shutdown(_app: &Host) {
    unhook_foreground();
    if let Some(worker) = RUNTIME.tray.lock().unwrap().take() {
        worker.shutdown(Duration::from_millis(100));
    }
}

pub fn set_tray_tooltip(_app: &Host, text: &str) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.title(text);
    }
}

/// The window's state as the sampler paces itself by it.
pub fn sampling_state(hwnd: HWND) -> WindowState {
    window_state(hwnd)
}

/// A new sample for the tray: its tooltip and CPU load.
pub fn set_tray_reading(_app: &Host, text: &str, cpu: f64, _memory: u8) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.reading(text, cpu.round().clamp(0., 100.) as u8);
    }
}

/// Updates the tray icon's look and whether it shows.
pub fn apply_tray(settings: &Settings) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.style(settings.tray_icon, true);
        worker.visible(settings.tray_visible);
    }
}

/// Shows a Windows notification from the tray icon, once.
pub fn notify_tray(title: &str, text: &str) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.notify(title, text);
    }
}

/// `text` in a fixed-size, null-terminated UTF-16 field, cut between characters.
pub(super) fn fill_wide(field: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        let mut units = [0u16; 2];
        let units = c.encode_utf16(&mut units);
        if at + units.len() >= field.len() {
            break;
        }
        field[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
    if let Some(end) = field.get_mut(at) {
        *end = 0;
    }
}

/// A Windows notification from the tray icon that an update waits; a click
/// on it shows the window with the update dialog (`TrayAction::Notification`).
pub fn notify_update(title: &str, text: &str) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.notify(title, text);
    }
}

pub fn set_tray_update(_app: &Host, version: Option<&str>) {
    *RUNTIME.update.lock().unwrap() = version.map(str::to_owned);
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.badge(version.is_some());
    }
}

#[cfg(test)]
mod backdrop_tests {
    use super::supports_system_backdrop;

    #[test]
    fn system_backdrop_requires_the_api_available_since_windows_11_22h2() {
        for build in [None, Some(19045), Some(22000), Some(22620)] {
            assert!(!supports_system_backdrop(build), "build={build:?}");
        }
        for build in [22621, 22631, 26100] {
            assert!(supports_system_backdrop(Some(build)), "build={build}");
        }
    }
}
