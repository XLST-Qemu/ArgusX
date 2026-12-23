//! Privilege state of the Argus process itself.

use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
    SE_DEBUG_NAME, SE_INC_BASE_PRIORITY_NAME, SE_PRIVILEGE_ENABLED, SE_SYSTEM_PROFILE_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION, TOKEN_PRIVILEGES, TOKEN_QUERY, TokenElevation,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, HIGH_PRIORITY_CLASS, OpenProcessToken, SetPriorityClass,
    SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::core::PCWSTR;

use crate::util::OwnedHandle;

/// Whether this process runs with an elevated (administrator) token.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let token = OwnedHandle(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok()
            && elevation.TokenIsElevated != 0
    }
}

/// Enables SeDebugPrivilege when the token holds it (i.e. when elevated), which
/// lets us open nearly every process. Returns whether it is now enabled.
pub fn enable_debug_privilege() -> bool {
    enable_privilege(SE_DEBUG_NAME)
}

/// Enables SeIncreaseBasePriorityPrivilege when the token holds it, allowing
/// realtime process priority and high I/O priority.
pub fn enable_inc_base_priority_privilege() -> bool {
    enable_privilege(SE_INC_BASE_PRIORITY_NAME)
}

/// Enables SeSystemProfilePrivilege when the token holds it, required for
/// kernel DPC/ISR ETW system logger sessions.
pub fn enable_system_profile_privilege() -> bool {
    enable_privilege(SE_SYSTEM_PROFILE_NAME)
}

/// Enables all privileges used by an elevated Argus instance or `argus-service`.
pub fn enable_elevated_privileges() {
    enable_debug_privilege();
    enable_inc_base_priority_privilege();
    enable_system_profile_privilege();
}

pub(crate) fn enable_privilege(name: PCWSTR) -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return false;
        }
        let token = OwnedHandle(token);
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), name, &mut luid).is_err() {
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        // AdjustTokenPrivileges "succeeds" with ERROR_NOT_ALL_ASSIGNED when the
        // privilege is absent, so check the thread's last error as well.
        AdjustTokenPrivileges(token.0, false, Some(&tp), 0, None, None).is_ok()
            && windows::Win32::Foundation::GetLastError().is_ok()
    }
}

/// Runs Argus at high priority so it stays responsive when the machine is
/// saturated — exactly when people reach for a task manager.
pub fn raise_self_priority() {
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
    }
}

/// Drops a background worker thread one notch below the UI thread inside a
/// `HIGH_PRIORITY_CLASS` process (base priority 12 vs 13): it still preempts
/// ordinary (`NORMAL` / `ABOVE_NORMAL`) processes under saturation, while
/// yielding immediately to Argus's own interactive UI thread.
pub fn lower_current_thread_priority() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
