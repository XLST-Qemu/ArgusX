//! Disallowed-program blocking via Windows `Image File Execution Options` (IFEO).
//!
//! Safety invariants:
//! - Rejects critical Windows binaries, shells, Task Manager, `ArgusX`, and `XLST-ACE`
//!   ecosystem binaries.
//! - Never overwrites an existing `Debugger` value unless that subkey carries our
//!   own `ArgusXBlocked = 1` (`REG_DWORD`) ownership marker.
//! - Cleans up `Debugger` + `ArgusXBlocked` (and removes the subkey when no other
//!   values or `PerfOptions` subkeys remain) whenever an executable leaves the block
//!   list, `dry_run` turns on (`active = false`), or the service uninstalls.

use std::collections::BTreeSet;
use std::path::Path;

#[cfg(windows)]
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
#[cfg(windows)]
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, RRF_RT_REG_DWORD, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyW, RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW,
    RegQueryValueExW, RegSetValueExW,
};
#[cfg(windows)]
use windows::core::{PCWSTR, PWSTR, w};

use crate::actions::{self, ActionError};
#[cfg(windows)]
use crate::util::{from_wide, wide};

/// CLI flag passed to the IFEO `Debugger` helper so blocked launches exit `0` immediately.
pub const BLOCKED_ARG: &str = "--argus-blocked";

#[cfg(windows)]
const IFEO_PATH: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
#[cfg(windows)]
const MARKER_VALUE: &str = "ArgusXBlocked";

/// Maximum number of blocked executables permitted in a profile/settings list.
pub const MAX_BLOCKED_PROGRAMS: usize = 256;

/// Validates and normalizes a plain `.exe` name for IFEO blocking, returning its
/// canonical lowercase filename or an error if invalid or protected.
pub fn validate_blocked_exe(raw: &str) -> Result<String, ActionError> {
    let trimmed = raw.trim();
    if trimmed.len() < 5
        || trimmed.len() > 255
        || trimmed.contains(['\\', '/', ':', '\0', '*', '?', '"', '<', '>', '|'])
        || trimmed.chars().any(char::is_control)
    {
        return Err(ActionError::Refused);
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.ends_with(".exe") || lower == ".exe" {
        return Err(ActionError::Refused);
    }
    if is_forbidden_block_target(&lower) {
        return Err(ActionError::Refused);
    }
    Ok(lower)
}

/// Whether `lower_exe` is a critical system binary, shell, `ArgusX`, or `XLST-ACE` binary
/// that must never be blocked via IFEO.
pub fn is_forbidden_block_target(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if actions::essential_image(&lower) || actions::is_xlst_ecosystem_image(&lower) {
        return true;
    }
    matches!(
        lower.as_str(),
        "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "services.exe"
            | "lsass.exe"
            | "winlogon.exe"
            | "dwm.exe"
            | "explorer.exe"
            | "taskmgr.exe"
            | "svchost.exe"
            | "cmd.exe"
            | "conhost.exe"
            | "sihost.exe"
            | "ctfmon.exe"
            | "dllhost.exe"
            | "rundll32.exe"
            | "regedit.exe"
            | "mmc.exe"
    ) || (lower.starts_with("argusx") && lower.ends_with(".exe"))
        || (lower.starts_with("xlst") && lower.ends_with(".exe"))
}

/// Validates, deduplicates, and normalizes a list of blocked `.exe` names.
pub fn normalize_blocked_list(blocked: &[String]) -> Result<Vec<String>, ActionError> {
    if blocked.len() > MAX_BLOCKED_PROGRAMS {
        return Err(ActionError::Refused);
    }
    let mut set = BTreeSet::new();
    for item in blocked {
        if item.trim().is_empty() {
            continue;
        }
        set.insert(validate_blocked_exe(item)?);
    }
    Ok(set.into_iter().collect())
}

#[cfg(windows)]
struct RegGuard(HKEY);

#[cfg(windows)]
impl Drop for RegGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn has_argus_marker(key: HKEY) -> bool {
    let wmarker = wide(MARKER_VALUE);
    let mut val = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            PCWSTR(wmarker.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status == ERROR_SUCCESS && val == 1
}

#[cfg(windows)]
fn has_debugger_value(key: HKEY) -> bool {
    let status = unsafe { RegQueryValueExW(key, w!("Debugger"), None, None, None, None) };
    status != ERROR_FILE_NOT_FOUND
}

/// Synchronizes `HKLM\...\Image File Execution Options` `ArgusXBlocked` entries.
/// When `active == false` (e.g. `dry_run == true` or service uninstall), removes
/// all `ArgusXBlocked == 1` entries without creating any new ones.
pub fn sync_blocked_programs(
    blocked: &[String],
    helper_exe: &Path,
    active: bool,
) -> Result<(), ActionError> {
    let desired: BTreeSet<String> = if active {
        normalize_blocked_list(blocked)?.into_iter().collect()
    } else {
        // Still validate if non-empty, unless cleaning up unconditionally with empty slice.
        if !blocked.is_empty() {
            let _ = normalize_blocked_list(blocked)?;
        }
        BTreeSet::new()
    };

    #[cfg(windows)]
    {
        if active && !desired.is_empty() && (!helper_exe.is_absolute() || !helper_exe.exists()) {
            return Err(ActionError::InvalidParameter);
        }

        let wifeo = wide(IFEO_PATH);
        let mut ifeo_raw = HKEY::default();
        let open_access =
            REG_SAM_FLAGS(KEY_ENUMERATE_SUB_KEYS.0 | KEY_QUERY_VALUE.0 | KEY_SET_VALUE.0);
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wifeo.as_ptr()),
                Some(0),
                open_access,
                &mut ifeo_raw,
            )
        };
        if status == ERROR_ACCESS_DENIED {
            return Err(ActionError::AccessDenied);
        }
        if status != ERROR_SUCCESS {
            return if desired.is_empty() {
                Ok(())
            } else {
                Err(ActionError::Os(format!(
                    "RegOpenKeyExW IFEO error {}",
                    status.0
                )))
            };
        }
        let ifeo = RegGuard(ifeo_raw);

        // 1. Enumerate existing IFEO subkeys and collect any carrying `ArgusXBlocked == 1`
        //    that are no longer in `desired`.
        let mut stale_keys = Vec::new();
        let mut idx = 0u32;
        let mut name_buf = [0u16; 260];
        loop {
            let mut len = name_buf.len() as u32;
            let enum_status = unsafe {
                RegEnumKeyExW(
                    ifeo.0,
                    idx,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if enum_status != ERROR_SUCCESS {
                break;
            }
            idx += 1;
            let sub_name = from_wide(&name_buf[..len as usize]);
            let lower = sub_name.to_ascii_lowercase();
            if desired.contains(&lower) {
                continue;
            }
            let wsub = wide(&sub_name);
            let mut sub_raw = HKEY::default();
            if unsafe {
                RegOpenKeyExW(
                    ifeo.0,
                    PCWSTR(wsub.as_ptr()),
                    Some(0),
                    KEY_QUERY_VALUE,
                    &mut sub_raw,
                )
            } == ERROR_SUCCESS
            {
                let sub = RegGuard(sub_raw);
                if has_argus_marker(sub.0) {
                    stale_keys.push(sub_name);
                }
            }
        }

        // Remove `Debugger` + `ArgusXBlocked` from stale keys, and delete empty subkeys.
        let wmarker = wide(MARKER_VALUE);
        for sub_name in stale_keys {
            let wsub = wide(&sub_name);
            let mut sub_raw = HKEY::default();
            let sub_access =
                REG_SAM_FLAGS(KEY_QUERY_VALUE.0 | KEY_SET_VALUE.0 | KEY_ENUMERATE_SUB_KEYS.0);
            if unsafe {
                RegOpenKeyExW(
                    ifeo.0,
                    PCWSTR(wsub.as_ptr()),
                    Some(0),
                    sub_access,
                    &mut sub_raw,
                )
            } != ERROR_SUCCESS
            {
                continue;
            }
            let mut delete_subkey = false;
            {
                let sub = RegGuard(sub_raw);
                unsafe {
                    let _ = RegDeleteValueW(sub.0, w!("Debugger"));
                    let _ = RegDeleteValueW(sub.0, PCWSTR(wmarker.as_ptr()));
                }
                let (mut subkeys, mut values) = (0u32, 0u32);
                if unsafe {
                    RegQueryInfoKeyW(
                        sub.0,
                        None,
                        None,
                        None,
                        Some(&mut subkeys),
                        None,
                        None,
                        Some(&mut values),
                        None,
                        None,
                        None,
                        None,
                    )
                } == ERROR_SUCCESS
                    && subkeys == 0
                    && values == 0
                {
                    delete_subkey = true;
                }
            }
            if delete_subkey {
                unsafe {
                    let _ = RegDeleteKeyW(ifeo.0, PCWSTR(wsub.as_ptr()));
                }
            }
        }

        // 2. Apply active blocks without touching foreign `Debugger` entries.
        if active && !desired.is_empty() {
            let debugger_cmd = format!("\"{}\" {BLOCKED_ARG}", helper_exe.display());
            let wdebugger_val = wide(&debugger_cmd);
            let debugger_bytes: &[u8] = unsafe {
                std::slice::from_raw_parts(
                    wdebugger_val.as_ptr().cast::<u8>(),
                    wdebugger_val.len() * 2,
                )
            };
            let marker_one: u32 = 1;
            let marker_bytes: &[u8] =
                unsafe { std::slice::from_raw_parts((&marker_one as *const u32).cast::<u8>(), 4) };

            for exe in &desired {
                let wexe = wide(exe);
                let mut sub_raw = HKEY::default();
                let status = unsafe {
                    RegCreateKeyExW(
                        ifeo.0,
                        PCWSTR(wexe.as_ptr()),
                        None,
                        PCWSTR::null(),
                        REG_OPTION_NON_VOLATILE,
                        REG_SAM_FLAGS(KEY_QUERY_VALUE.0 | KEY_SET_VALUE.0),
                        None,
                        &mut sub_raw,
                        None,
                    )
                };
                if status == ERROR_ACCESS_DENIED {
                    return Err(ActionError::AccessDenied);
                }
                if status != ERROR_SUCCESS {
                    return Err(ActionError::Os(format!(
                        "RegCreateKeyExW IFEO\\{exe} error {}",
                        status.0
                    )));
                }
                let sub = RegGuard(sub_raw);
                let ours = has_argus_marker(sub.0);
                if has_debugger_value(sub.0) && !ours {
                    // Another tool owns this IFEO Debugger: leave it untouched.
                    continue;
                }
                let s1 = unsafe {
                    RegSetValueExW(
                        sub.0,
                        PCWSTR(wmarker.as_ptr()),
                        None,
                        REG_DWORD,
                        Some(marker_bytes),
                    )
                };
                if s1 != ERROR_SUCCESS {
                    return Err(ActionError::Os(format!(
                        "RegSetValueExW {MARKER_VALUE} error {}",
                        s1.0
                    )));
                }
                let s2 = unsafe {
                    RegSetValueExW(sub.0, w!("Debugger"), None, REG_SZ, Some(debugger_bytes))
                };
                if s2 != ERROR_SUCCESS {
                    return Err(ActionError::Os(format!(
                        "RegSetValueExW Debugger error {}",
                        s2.0
                    )));
                }
            }
        }

        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = helper_exe;
        let _ = desired;
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_critical_system_argus_xlst_and_path_inputs() {
        for bad in [
            "",
            "notepad",
            r"C:\Temp\foo.exe",
            "../foo.exe",
            "foo*.exe",
            "smss.exe",
            "csrss.exe",
            "wininit.exe",
            "services.exe",
            "lsass.exe",
            "winlogon.exe",
            "dwm.exe",
            "explorer.exe",
            "TaskMgr.exe",
            "svchost.exe",
            "cmd.exe",
            "conhost.exe",
            "ArgusX.exe",
            "argusx-service.exe",
            "XLST.exe",
            "xlst-helper.exe",
            "framescopeosd.exe",
        ] {
            assert_eq!(
                validate_blocked_exe(bad),
                Err(ActionError::Refused),
                "{bad}"
            );
        }

        assert_eq!(
            normalize_blocked_list(&[" BloatApp.EXE ".into(), "bloatapp.exe".into()]).unwrap(),
            vec!["bloatapp.exe".to_owned()]
        );
    }
}
