use std::sync::atomic::Ordering;
use std::time::Instant;

use windows::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

use super::RUNTIME;
use super::main_wndproc::procedure;
use crate::{
    native_runtime::{Host, HostEvent, NativeWindow, RestoredInfo},
    sampler::{Control, WindowState},
};

/// Whether `message` comes from the system's pointer while this instance
/// leaves it out: a test instance answers its test controls alone, so the
/// pointer of whoever uses the desktop neither hovers nor clicks its windows
/// (`gpui::set_windows_system_pointer_ignored`; GPUI's own windows do the
/// same in the platform). For the windows Argus handles the pointer of itself.
pub(crate) fn ignores_pointer(message: u32) -> bool {
    gpui_kit::gpui::windows_system_pointer_ignored()
        && matches!(
            message,
            WM_MOUSEACTIVATE
                | WM_MOUSEMOVE
                | windows::Win32::UI::Controls::WM_MOUSELEAVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_LBUTTONDBLCLK
                | WM_RBUTTONDOWN
                | WM_RBUTTONUP
                | WM_RBUTTONDBLCLK
                | WM_MBUTTONDOWN
                | WM_MBUTTONUP
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_CONTEXTMENU
        )
}

/// Opens a web address in the default browser, from a command thread. The
/// shell hands it to the browser directly: a new `explorer.exe` process
/// would start first and pass it on to the running shell, a noticeable wait
/// before the page appears.
pub fn open_url(url: &str) -> Result<(), String> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::core::HSTRING;
    // Shell extensions that handle the address may need COM on this thread.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    // The click that asked for it lets a browser already running come forward
    // with the page.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let file = HSTRING::from(url);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let opened = unsafe { ShellExecuteExW(&mut info) }.map_err(|e| e.to_string());
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    opened
}

pub fn show_main(app: &Host) {
    if let Some(window) = app.get_window("main") {
        if let Ok(hwnd) = window.hwnd() {
            crate::window_state::prepare_show(hwnd);
            crate::window_motion::show(hwnd);
        }
        let _ = window.set_focus();
    }
    crate::hotkey::retry_failed(app);
}

pub fn hide_main(window: &NativeWindow) {
    if let Ok(hwnd) = window.hwnd() {
        crate::window_motion::hide(hwnd);
    }
    crate::hotkey::resume_if_suspended(window.app_handle());
}

/// The hotkey: hides the window when it is the one in use, or else shows
/// it in front.
pub fn toggle_main(app: &Host) {
    toggle(app, false);
}

/// A click on the tray icon or the taskbar monitor: hides the window when
/// it can be seen (no other window covers it) or is the one in use, and
/// shows it in front when covered, minimized, hidden or on another virtual
/// desktop. Which window is the foreground one says little here: a click
/// on the taskbar makes the taskbar the foreground window, and one on the
/// monitor, a child window that does not take activation, may leave none.
pub fn toggle_main_by_click(app: &Host) {
    toggle(app, true);
}

fn toggle(app: &Host, click: bool) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    let shown = window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(false)
        && window
            .hwnd()
            .is_ok_and(|hwnd| !crate::activation::cloaked(hwnd));
    let seen = || {
        click
            && window
                .hwnd()
                .is_ok_and(|hwnd| !crate::activation::covered(hwnd))
    };
    if shown && !crate::window_motion::is_leaving() && (was_active(&window) || seen()) {
        hide_main(&window);
    } else {
        show_main(app);
    }
}

/// Whether the main window is the active one, or was until the click that
/// asks for it: a click on the tray icon or the taskbar monitor makes the
/// taskbar the foreground window first.
fn was_active(window: &NativeWindow) -> bool {
    let Ok(main) = window.hwnd() else {
        return false;
    };
    let foreground = unsafe { GetForegroundWindow() };
    active_before(
        main.0 as isize,
        foreground.0 as isize,
        // None while activation moves: the last window before stands.
        foreground.is_invalid() || is_taskbar(foreground),
        RUNTIME.active_app.load(Ordering::Relaxed),
    )
}

/// Whether `main` was active: it is the foreground window, or the taskbar
/// is and `main` was the last other window before it.
fn active_before(main: isize, foreground: isize, taskbar: bool, last_app: isize) -> bool {
    foreground == main || (taskbar && last_app == main)
}

/// Whether `window` belongs to a taskbar: one of the shell's taskbars or
/// its hidden icons flyout (its class differs between Windows versions).
fn is_taskbar(window: HWND) -> bool {
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    let root = if root.is_invalid() { window } else { root };
    let mut class = [0u16; 64];
    let length = unsafe { GetClassNameW(root, &mut class) } as usize;
    matches!(
        String::from_utf16_lossy(&class[..length]).as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "TopLevelWindowForOverflowXamlIsland"
            | "NotifyIconOverflowWindow"
    )
}

/// Follows the foreground window for `was_active`, from now on.
fn watch_active_app() {
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    if RUNTIME.watching_active_app.swap(true, Ordering::Relaxed) {
        return;
    }
    let foreground = unsafe { GetForegroundWindow() };
    if !is_taskbar(foreground) {
        RUNTIME
            .active_app
            .store(foreground.0 as isize, Ordering::Relaxed);
    }
    unsafe {
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(active_app_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if !hook.is_invalid() {
            RUNTIME
                .active_app_hook
                .store(hook.0 as isize, Ordering::Relaxed);
        }
    }
}

pub(super) fn unhook_foreground() {
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, UnhookWinEvent};
    let hook = RUNTIME.active_app_hook.swap(0, Ordering::Relaxed);
    if hook != 0 {
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(hook as _));
        }
    }
    RUNTIME.watching_active_app.store(false, Ordering::Relaxed);
}

unsafe extern "system" fn active_app_changed(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if !window.is_invalid() && !is_taskbar(window) {
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        let root = if root.is_invalid() { window } else { root };
        RUNTIME.active_app.store(root.0 as isize, Ordering::Relaxed);
    }
}

pub fn window_state(hwnd: HWND) -> WindowState {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            WindowState::Hidden
        } else if IsIconic(hwnd).as_bool() {
            WindowState::Minimized
        } else {
            WindowState::Shown
        }
    }
}

pub fn started_hidden(shown_when_ready: bool) {
    *RUNTIME.away.lock().unwrap() = Some((true, (!shown_when_ready).then(Instant::now)));
}

pub fn resync_visibility(hwnd: HWND) {
    let next = window_state(hwnd);
    let before = RUNTIME.view.swap(next as u8, Ordering::Relaxed);
    if before == next as u8 {
        return;
    }
    if next == WindowState::Shown {
        let first_show = !RUNTIME.has_shown.swap(true, Ordering::Relaxed);
        if let Some(app) = RUNTIME.host.get() {
            let away = RUNTIME.away.lock().unwrap().take();
            app.app().sampler.send(Control::Refresh);
            app.emit(HostEvent::WindowActive(true));
            app.emit(HostEvent::Restored(RestoredInfo {
                from: if away.is_some_and(|a| a.0) {
                    "tray".into()
                } else {
                    "minimized".into()
                },
                away_ms: away
                    .and_then(|a| a.1)
                    .map_or(0, |i| i.elapsed().as_millis() as u64),
                first_show: Some(first_show),
            }));
        }
    } else {
        *RUNTIME.away.lock().unwrap() = Some((next == WindowState::Hidden, Some(Instant::now())));
        if (before == WindowState::Shown as u8)
            && let Some(app) = RUNTIME.host.get()
        {
            app.emit(HostEvent::WindowActive(false));
        }
        // Coalesce and decommit freed heap segments immediately on hide/minimize;
        // the flyout window is warmed only once the pointer approaches the tray
        // icon or taskbar monitor (`warm_flyouts(true)`), avoiding a second
        // SwapChain/DirectXRenderer/Atlas sitting in background tray sessions.
        crate::memory_pressure::decommit_unused_heaps();
    }
}

pub fn follow_visibility(window: &NativeWindow) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let _ = RUNTIME.host.set(window.app_handle().clone());
    watch_active_app();
    crate::power_pause::follow(hwnd);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(procedure), 0x415247, 0);
    }
    let state = window_state(hwnd);
    RUNTIME.view.store(state as u8, Ordering::Relaxed);
    RUNTIME
        .has_shown
        .store(state == WindowState::Shown, Ordering::Relaxed);
}

#[cfg(test)]
mod toggle_tests {
    use super::active_before;

    #[test]
    fn a_click_on_the_taskbar_hides_the_window_that_was_active_before_it() {
        let (main, other, taskbar) = (1, 2, 3);
        // Active: hidden by a hotkey, or a click that left it active.
        assert!(active_before(main, main, false, main));
        // The click made the taskbar the foreground window; Argus was the
        // application in use before it.
        assert!(active_before(main, taskbar, true, main));
        // Another application was: Argus comes forward instead.
        assert!(!active_before(main, taskbar, true, other));
        assert!(!active_before(main, other, false, main));
    }
}
