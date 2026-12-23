use std::sync::atomic::Ordering;
use std::time::Instant;

use argus_core::tr;
use windows::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

use super::foreground::{hide_main, resync_visibility, show_main, toggle_main_by_click};
use super::{RUNTIME, TRAY_MESSAGE, sync_system_theme, taskbar_light, wide};
use crate::{
    native_runtime::{Host, HostEvent},
    sampler::Control,
};

pub(super) fn taskbar_created_message() -> u32 {
    *RUNTIME
        .taskbar_created_msg
        .get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn tray_menu(app: &Host, hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let show = wide(&tr!("tray.show"));
        let quit = wide(&tr!("tray.quit"));
        let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(show.as_ptr()));
        if let Some(version) = RUNTIME.update.lock().unwrap().as_deref() {
            let text = wide(&tr!("tray.update", version = version));
            let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(text.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(quit.as_ptr()));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0;
        let _ = DestroyMenu(menu);
        match selected {
            1 => show_main(app),
            2 => {
                show_main(app);
                app.emit(HostEvent::ShowUpdate);
            }
            3 => app.exit(0),
            _ => {}
        }
    }
}

/// `NIN_SELECT | NINF_KEY`, which the `windows` crate does not export.
const NIN_KEYSELECT: u32 = WM_USER | 1;

/// What a tray callback asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayAction {
    /// A click: show or hide the window.
    Toggle,
    /// Enter or Space on the icon.
    KeyToggle,
    /// A right click or the menu key: opens the native popup menu.
    Context,
    /// A click on the icon's notification (`notify_update`), on screen or
    /// in the notification center.
    Notification,
}

/// The action of a tray callback's event. With version 4 a right click
/// comes as `WM_CONTEXTMENU` after `WM_RBUTTONUP`; before it, only the latter.
fn tray_action(event: u32, version_4: bool) -> Option<TrayAction> {
    match event {
        WM_LBUTTONUP => Some(TrayAction::Toggle),
        NIN_KEYSELECT => Some(TrayAction::KeyToggle),
        WM_CONTEXTMENU => Some(TrayAction::Context),
        WM_RBUTTONUP if !version_4 => Some(TrayAction::Context),
        NIN_BALLOONUSERCLICK => Some(TrayAction::Notification),
        _ => None,
    }
}

fn tray_callback(app: &Host, hwnd: HWND, _w: WPARAM, l: LPARAM) {
    let version_4 = RUNTIME.version_4.load(Ordering::Relaxed);
    let Some(action) = tray_action((l.0 as u32) & 0xffff, version_4) else {
        return;
    };
    match action {
        TrayAction::Toggle => {
            toggle_main_by_click(app);
        }
        TrayAction::KeyToggle => {
            let mut last = RUNTIME.key_select.lock().unwrap();
            if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(300)) {
                return;
            }
            *last = Some(Instant::now());
            drop(last);
            toggle_main_by_click(app);
        }
        TrayAction::Context => {
            tray_menu(app, hwnd);
        }
        TrayAction::Notification => {
            // The dialog first: the window coming back then finds it open
            // and says nothing about the background refresh rate.
            app.emit(HostEvent::ShowUpdate);
            show_main(app);
        }
    }
}

pub(super) unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let transition = crate::power_pause::message(message, w, l);
    if let Some(app) = RUNTIME.host.get() {
        if let Some(paused) = transition {
            app.app().sampler.send(Control::Standby(paused));
        }
        if message != 0
            && message == taskbar_created_message()
            && let Some(worker) = RUNTIME.tray.lock().unwrap().clone()
        {
            worker.recreate();
        }
        if message == TRAY_MESSAGE {
            tray_callback(app, hwnd, w, l);
            return LRESULT(0);
        }
        if message == WM_CLOSE {
            if app.settings().get().close_to_tray {
                if let Some(window) = app.get_window("main") {
                    hide_main(&window);
                }
            } else {
                app.exit(0);
            }
            return LRESULT(0);
        }
        if message == WM_SETFOCUS {
            app.app().sampler.send(Control::Refresh);
            crate::hotkey::retry_failed(app);
        }
        if message == WM_KILLFOCUS {
            app.emit(HostEvent::Blur);
        }
        if message == WM_SETTINGCHANGE {
            sync_system_theme(app);
            // The taskbar's theme can change apart from the apps'.
            if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
                worker.taskbar(taskbar_light());
            }
        }
    }
    let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
    // A fade reports the completed change itself (window_motion).
    if message == WM_WINDOWPOSCHANGED && !crate::window_motion::changing_visibility() {
        resync_visibility(hwnd);
    }
    result
}

#[cfg(test)]
mod tray_action_tests {
    use super::{NIN_KEYSELECT, TrayAction, tray_action};
    use windows::Win32::UI::Shell::{
        NIN_BALLOONHIDE, NIN_BALLOONSHOW, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NIN_POPUPCLOSE,
        NIN_POPUPOPEN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
    };

    #[test]
    fn a_right_click_opens_once_with_either_callback_version() {
        assert_eq!(tray_action(WM_RBUTTONUP, true), None);
        assert_eq!(tray_action(WM_CONTEXTMENU, true), Some(TrayAction::Context));
        assert_eq!(tray_action(WM_RBUTTONUP, false), Some(TrayAction::Context));
        for version_4 in [true, false] {
            assert_eq!(
                tray_action(WM_LBUTTONUP, version_4),
                Some(TrayAction::Toggle)
            );
            assert_eq!(tray_action(WM_LBUTTONDOWN, version_4), None);
            assert_eq!(tray_action(WM_RBUTTONDOWN, version_4), None);
            assert_eq!(tray_action(WM_MOUSEMOVE, version_4), None);
        }
        assert_eq!(
            tray_action(NIN_KEYSELECT, true),
            Some(TrayAction::KeyToggle)
        );
        assert_eq!(tray_action(NIN_POPUPOPEN, true), None);
        assert_eq!(tray_action(NIN_POPUPCLOSE, true), None);
        assert_eq!(
            tray_action(NIN_BALLOONUSERCLICK, true),
            Some(TrayAction::Notification)
        );
        // Shown, closed or timed out by itself: nothing to do.
        for event in [NIN_BALLOONSHOW, NIN_BALLOONHIDE, NIN_BALLOONTIMEOUT] {
            assert_eq!(tray_action(event, true), None);
        }
    }
}
