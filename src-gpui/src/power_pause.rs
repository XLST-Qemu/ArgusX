//! Pauses sampling while the system is suspended or, on Modern Standby
//! machines, while the display is off. Conventional desktops keep sampling
//! with the monitor off so history and power readings continue.
use std::{
    cell::Cell,
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering::Relaxed},
    },
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, WPARAM},
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Power::{
                GetPwrCapabilities, HPOWERNOTIFY, RegisterPowerSettingNotification,
                SYSTEM_POWER_CAPABILITIES, UnregisterPowerSettingNotification,
            },
            SystemServices::GUID_CONSOLE_DISPLAY_STATE,
            Threading::GetCurrentProcess,
        },
        UI::WindowsAndMessaging::*,
    },
    core::GUID,
};

/// 0 unknown, 1 off, 2 on, 3 dim.
static DISPLAY: AtomicU8 = AtomicU8::new(0);
/// 0 awake, 1 suspend.
static POWER: AtomicU8 = AtomicU8::new(0);

fn modern_standby() -> bool {
    static MODERN: OnceLock<bool> = OnceLock::new();
    *MODERN.get_or_init(|| {
        let mut caps = SYSTEM_POWER_CAPABILITIES::default();
        unsafe { GetPwrCapabilities(&mut caps) && caps.AoAc }
    })
}

fn pause_sampling(suspended: bool, display: u8, modern_standby: bool) -> bool {
    suspended || (modern_standby && display == 1)
}

fn sync_sampling() -> Option<bool> {
    let paused = pause_sampling(
        POWER.load(Relaxed) != 0,
        DISPLAY.load(Relaxed),
        modern_standby(),
    );
    argus_core::standby::set_paused(paused).then_some(paused)
}

thread_local! {
    static DISPLAY_NOTIFY: Cell<Option<HPOWERNOTIFY>> = const { Cell::new(None) };
}

pub(crate) fn follow(hwnd: HWND) {
    if DISPLAY_NOTIFY.with(|cell| cell.get().is_some()) {
        return;
    }
    let notify = unsafe {
        RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    }
    .ok();
    if let Some(notify) = notify {
        DISPLAY_NOTIFY.with(|cell| cell.set(Some(notify)));
    }
    let _ = sync_sampling();
}

#[repr(C)]
#[derive(Default)]
struct DisplayChange {
    setting: GUID,
    length: u32,
    state: u32,
}

fn screen(l: LPARAM) -> Option<u8> {
    // Copy the fixed header and DWORD together. Even an invalid message
    // pointer should just leave the previous display state alone.
    let mut data = DisplayChange::default();
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            l.0 as *const _,
            (&raw mut data).cast(),
            size_of::<DisplayChange>(),
            None,
        )
    }
    .ok()?;
    (data.setting == GUID_CONSOLE_DISPLAY_STATE && data.length == 4 && data.state <= 2)
        .then(|| data.state as u8 + 1)
}

/// Returns the new sampling pause state when a power broadcast changed it.
pub(crate) fn message(msg: u32, w: WPARAM, l: LPARAM) -> Option<bool> {
    match (msg, w.0 as u32) {
        (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) => {
            let value = screen(l)?;
            DISPLAY.store(value, Relaxed);
            sync_sampling()
        }
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
            POWER.store(1, Relaxed);
            sync_sampling()
        }
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
            POWER.store(0, Relaxed);
            sync_sampling()
        }
        (WM_NCDESTROY, _) => {
            let notify = DISPLAY_NOTIFY.with(|cell| cell.take());
            if let Some(notify) = notify {
                unsafe {
                    let _ = UnregisterPowerSettingNotification(notify);
                }
            }
            DISPLAY.store(0, Relaxed);
            POWER.store(0, Relaxed);
            argus_core::standby::set_paused(false).then_some(false)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::pause_sampling;

    #[test]
    fn sampling_waits_for_resume_and_on_modern_standby_for_display_return() {
        for display in 0..=3 {
            assert!(pause_sampling(true, display, false));
            assert!(pause_sampling(true, display, true));
            assert!(!pause_sampling(false, display, false));
            assert_eq!(pause_sampling(false, display, true), display == 1);
        }
    }
}
