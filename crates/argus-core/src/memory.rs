//! System-wide memory cleanup: fine-grained targets, reports and history types.

use std::time::Instant;

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PRIVILEGE_NOT_HELD};
#[cfg(windows)]
use windows::Win32::Security::{SE_INCREASE_QUOTA_NAME, SE_PROF_SINGLE_PROCESS_NAME};
#[cfg(windows)]
use windows::Win32::System::Memory::SetSystemFileCacheSize;
#[cfg(windows)]
use windows::Win32::System::ProcessStatus::{EmptyWorkingSet, EnumProcesses};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};

#[cfg(windows)]
const SYSTEM_MEMORY_LIST_INFORMATION: u32 = 80;
#[cfg(windows)]
const SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION: u32 = 130;
#[cfg(windows)]
const MEMORY_FLUSH_MODIFIED_LIST: u32 = 3;
#[cfg(windows)]
const MEMORY_PURGE_STANDBY_LIST: u32 = 4;
#[cfg(windows)]
const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: u32 = 5;
#[cfg(windows)]
const STATUS_ACCESS_DENIED: i32 = 0xc0000022_u32 as i32;
#[cfg(windows)]
const STATUS_PRIVILEGE_NOT_HELD: i32 = 0xc0000061_u32 as i32;

#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSetSystemInformation(
        information_class: u32,
        information: *mut std::ffi::c_void,
        information_length: u32,
    ) -> i32;
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct MemoryCombineInformationEx {
    handle: usize,
    pages_combined: usize,
    flags: u32,
}

/// One cleanup target. Serialized with camelCase names so settings stay readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryCleanTargets {
    /// Trim other processes' working sets, skipping protected and foreground apps.
    pub working_sets: bool,
    /// Discard only the lowest-priority standby cache pages.
    pub low_priority_standby: bool,
    /// Discard the entire standby list.
    pub standby_list: bool,
    /// Flush the Windows system file cache working set.
    pub system_file_cache: bool,
    /// Write dirty pages back and release the modified page list.
    pub modified_page_list: bool,
    /// Ask the kernel to combine identical physical pages.
    pub combine_pages: bool,
}

impl Default for MemoryCleanTargets {
    fn default() -> Self {
        Self::gentle()
    }
}

impl MemoryCleanTargets {
    pub const fn gentle() -> Self {
        Self {
            working_sets: true,
            low_priority_standby: true,
            standby_list: false,
            system_file_cache: false,
            modified_page_list: false,
            combine_pages: true,
        }
    }

    pub const fn deep() -> Self {
        Self {
            working_sets: true,
            low_priority_standby: false,
            standby_list: true,
            system_file_cache: true,
            modified_page_list: true,
            combine_pages: true,
        }
    }

    pub const fn working_sets_only() -> Self {
        Self {
            working_sets: true,
            low_priority_standby: false,
            standby_list: false,
            system_file_cache: false,
            modified_page_list: false,
            combine_pages: false,
        }
    }

    /// Returns whether any target is selected.
    pub const fn any(self) -> bool {
        self.working_sets
            || self.low_priority_standby
            || self.standby_list
            || self.system_file_cache
            || self.modified_page_list
            || self.combine_pages
    }

    /// Cleans redundant conflicting flags: a full standby purge already covers the
    /// low-priority purge.
    pub fn normalized(mut self) -> Self {
        if self.standby_list {
            self.low_priority_standby = false;
        }
        self
    }

    /// Number of selected targets, used by presets and history summaries.
    pub const fn count(self) -> u8 {
        self.working_sets as u8
            + self.low_priority_standby as u8
            + self.standby_list as u8
            + self.system_file_cache as u8
            + self.modified_page_list as u8
            + self.combine_pages as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MemoryCleanPreset {
    #[default]
    Gentle,
    Deep,
    WorkingSets,
    Custom,
}

impl MemoryCleanPreset {
    pub fn targets(self, custom: MemoryCleanTargets) -> MemoryCleanTargets {
        match self {
            Self::Gentle => MemoryCleanTargets::gentle(),
            Self::Deep => MemoryCleanTargets::deep(),
            Self::WorkingSets => MemoryCleanTargets::working_sets_only(),
            Self::Custom => custom.normalized(),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gentle => "gentle",
            Self::Deep => "deep",
            Self::WorkingSets => "workingSets",
            Self::Custom => "custom",
        }
    }
}

/// Result of one system memory cleanup, shown on the memory page and stored in history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCleanReport {
    pub preset: MemoryCleanPreset,
    pub before_used: u64,
    pub after_used: u64,
    pub freed_bytes: u64,
    pub before_percent: u8,
    pub after_percent: u8,
    pub trimmed_processes: u32,
    pub skipped_processes: u32,
    pub admin_required: bool,
    pub denied_targets: Vec<String>,
    pub duration_ms: u32,
}

impl MemoryCleanReport {
    pub fn empty(preset: MemoryCleanPreset) -> Self {
        Self {
            preset,
            before_used: 0,
            after_used: 0,
            freed_bytes: 0,
            before_percent: 0,
            after_percent: 0,
            trimmed_processes: 0,
            skipped_processes: 0,
            admin_required: false,
            denied_targets: Vec::new(),
            duration_ms: 0,
        }
    }
}

/// One line of persistent cleanup history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCleanLogEntry {
    /// Unix time in milliseconds.
    pub at: i64,
    /// `manual`, `threshold`, `interval` or `hotkey`.
    pub trigger: String,
    pub preset: MemoryCleanPreset,
    pub before_percent: u8,
    pub after_percent: u8,
    pub freed_bytes: u64,
    pub duration_ms: u32,
    pub admin_required: bool,
}

impl MemoryCleanLogEntry {
    pub fn from_report(at: i64, trigger: String, report: &MemoryCleanReport) -> Self {
        Self {
            at,
            trigger,
            preset: report.preset,
            before_percent: report.before_percent,
            after_percent: report.after_percent,
            freed_bytes: report.freed_bytes,
            duration_ms: report.duration_ms,
            admin_required: report.admin_required,
        }
    }
}

pub const MAX_CLEAN_LOG_ENTRIES: usize = 30;

pub fn memory_usage_percent(used_bytes: u64, total_bytes: u64) -> u8 {
    if total_bytes == 0 {
        return 0;
    }
    ((used_bytes as f64 / total_bytes as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8
}

pub fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

#[cfg(windows)]
fn query_memory_usage() -> (u64, u64) {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
        let total = mem.ullTotalPhys;
        (total.saturating_sub(mem.ullAvailPhys), total)
    } else {
        (0, 0)
    }
}

#[cfg(windows)]
fn permission_denied_hresult(code: windows::core::HRESULT) -> bool {
    code == ERROR_ACCESS_DENIED.to_hresult() || code == ERROR_PRIVILEGE_NOT_HELD.to_hresult()
}

#[cfg(windows)]
fn denied_ntstatus(status: i32) -> bool {
    status == STATUS_ACCESS_DENIED || status == STATUS_PRIVILEGE_NOT_HELD
}

#[cfg(windows)]
fn set_memory_list(command: u32) -> Result<(), i32> {
    let mut command = command;
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            (&mut command as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    if status >= 0 { Ok(()) } else { Err(status) }
}

#[cfg(windows)]
fn combine_physical_memory() -> Result<(), i32> {
    let mut info = MemoryCombineInformationEx::default();
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION,
            (&mut info as *mut MemoryCombineInformationEx).cast(),
            size_of::<MemoryCombineInformationEx>() as u32,
        )
    };
    if status >= 0 { Ok(()) } else { Err(status) }
}

#[cfg(windows)]
fn foreground_pid() -> u32 {
    let hwnd = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if hwnd.0.is_null() {
        return 0;
    }
    let mut pid = 0u32;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

/// Trims working sets of background/user processes while leaving our own process,
/// critical system processes, the foreground window's process, XLST-ACE ecosystem
/// and XLST-locked processes alone.
#[cfg(windows)]
fn empty_other_working_sets() -> (u32, u32, bool) {
    use crate::actions::{
        criticality, essential_image, image_name, is_xlst_ecosystem_image, is_xlst_locked_pid,
    };
    use crate::util::OwnedHandle;

    let mut pids = vec![0u32; 1024];
    let mut bytes_returned = 0u32;
    loop {
        let cb = (pids.len() * size_of::<u32>()) as u32;
        if let Err(error) = unsafe { EnumProcesses(pids.as_mut_ptr(), cb, &mut bytes_returned) } {
            let _ = error;
            break;
        }
        let count = bytes_returned as usize / size_of::<u32>();
        if count < pids.len() {
            pids.truncate(count);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }

    let self_pid = std::process::id();
    let fg_pid = foreground_pid();
    let mut trimmed = 0u32;
    let mut skipped = 0u32;
    let mut denied = false;

    for pid in pids {
        if pid <= 4 || pid == self_pid || is_xlst_locked_pid(pid) {
            continue;
        }
        if pid == fg_pid {
            skipped += 1;
            continue;
        }
        let handle = match unsafe {
            OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        } {
            Ok(handle) => handle,
            Err(error) => {
                skipped += 1;
                if permission_denied_hresult(error.code()) {
                    denied = true;
                }
                continue;
            }
        };
        let handle = OwnedHandle(handle);
        match criticality(&handle) {
            Ok(true) => {
                skipped += 1;
                continue;
            }
            Ok(false) => {}
            Err(_) => {
                skipped += 1;
                continue;
            }
        }
        if let Ok(image) = image_name(handle.0) {
            let lower = image.trim().to_ascii_lowercase();
            if essential_image(&lower)
                || is_xlst_ecosystem_image(&lower)
                || lower.starts_with("argus")
            {
                skipped += 1;
                continue;
            }
        }
        if unsafe { EmptyWorkingSet(handle.0) }.is_ok() {
            trimmed += 1;
        } else {
            skipped += 1;
            if permission_denied_hresult(windows::core::Error::from_thread().code()) {
                denied = true;
            }
        }
    }
    (trimmed, skipped, denied)
}

/// Runs the selected cleanup targets and reports what changed.
pub fn clean_system_memory(
    preset: MemoryCleanPreset,
    targets: MemoryCleanTargets,
) -> MemoryCleanReport {
    #[cfg(not(windows))]
    {
        let _ = targets;
        return MemoryCleanReport {
            admin_required: true,
            ..MemoryCleanReport::empty(preset)
        };
    }
    #[cfg(windows)]
    {
        let started = Instant::now();
        let targets = targets.normalized();
        let (before_used, total_phys) = query_memory_usage();
        let _ = crate::privilege::enable_privilege(SE_PROF_SINGLE_PROCESS_NAME);
        let _ = crate::privilege::enable_privilege(SE_INCREASE_QUOTA_NAME);

        let mut denied_targets = Vec::new();
        let mut denied = |name: &str| {
            let name = name.to_owned();
            if !denied_targets.contains(&name) {
                denied_targets.push(name);
            }
        };

        if targets.system_file_cache {
            match unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) } {
                Ok(()) => {}
                Err(error) if permission_denied_hresult(error.code()) => denied("systemFileCache"),
                Err(_) => {}
            }
        }

        if targets.modified_page_list {
            if let Err(status) = set_memory_list(MEMORY_FLUSH_MODIFIED_LIST)
                && denied_ntstatus(status)
            {
                denied("modifiedPageList");
            }
        }
        if targets.standby_list {
            if let Err(status) = set_memory_list(MEMORY_PURGE_STANDBY_LIST)
                && denied_ntstatus(status)
            {
                denied("standbyList");
            }
        } else if targets.low_priority_standby {
            if let Err(status) = set_memory_list(MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST)
                && denied_ntstatus(status)
            {
                denied("lowPriorityStandby");
            }
        }
        if targets.combine_pages {
            if let Err(status) = combine_physical_memory()
                && denied_ntstatus(status)
            {
                denied("combinePages");
            }
        }

        let (trimmed_processes, skipped_processes, ws_denied) = if targets.working_sets {
            empty_other_working_sets()
        } else {
            (0, 0, false)
        };
        if ws_denied {
            denied("workingSets");
        }

        let (after_used, _) = query_memory_usage();
        let before_percent = memory_usage_percent(before_used, total_phys);
        let after_percent = memory_usage_percent(after_used, total_phys);
        let duration_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
        MemoryCleanReport {
            preset,
            before_used,
            after_used,
            freed_bytes: before_used.saturating_sub(after_used),
            before_percent,
            after_percent,
            trimmed_processes,
            skipped_processes,
            admin_required: !denied_targets.is_empty(),
            denied_targets,
            duration_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_match_expected_targets() {
        let gentle = MemoryCleanPreset::Gentle.targets(MemoryCleanTargets::default());
        assert!(gentle.working_sets && gentle.low_priority_standby && gentle.combine_pages);
        assert!(!gentle.standby_list && !gentle.system_file_cache && !gentle.modified_page_list);
        let deep = MemoryCleanPreset::Deep.targets(MemoryCleanTargets::default());
        assert!(
            deep.working_sets
                && deep.standby_list
                && deep.system_file_cache
                && deep.modified_page_list
                && deep.combine_pages
        );
        assert!(!deep.low_priority_standby);
        let ws = MemoryCleanPreset::WorkingSets.targets(MemoryCleanTargets::default());
        assert_eq!(ws, MemoryCleanTargets::working_sets_only());
        assert!(ws.working_sets && !ws.low_priority_standby && !ws.combine_pages);
    }

    #[test]
    fn standby_targets_are_normalized_and_counted() {
        let both = MemoryCleanTargets {
            standby_list: true,
            low_priority_standby: true,
            ..MemoryCleanTargets::default()
        }
        .normalized();
        assert!(both.standby_list);
        assert!(!both.low_priority_standby);
        assert_eq!(both.count(), 3);
        assert!(both.any());
        assert!(
            !MemoryCleanTargets {
                working_sets: false,
                low_priority_standby: false,
                standby_list: false,
                system_file_cache: false,
                modified_page_list: false,
                combine_pages: false,
            }
            .any()
        );
    }

    #[test]
    fn percentages_round_and_clamp() {
        assert_eq!(memory_usage_percent(0, 0), 0);
        assert_eq!(memory_usage_percent(12, 16), 75);
        assert_eq!(memory_usage_percent(500, 100), 100);
        assert_eq!(memory_usage_percent(1, 3), 33);
    }

    #[test]
    fn log_entry_copies_report_figures() {
        let report = MemoryCleanReport {
            preset: MemoryCleanPreset::Deep,
            before_used: 12,
            after_used: 9,
            freed_bytes: 3,
            before_percent: 75,
            after_percent: 56,
            trimmed_processes: 4,
            skipped_processes: 2,
            admin_required: false,
            denied_targets: Vec::new(),
            duration_ms: 12,
        };
        let entry = MemoryCleanLogEntry::from_report(1234, "manual".into(), &report);
        assert_eq!(entry.at, 1234);
        assert_eq!(entry.trigger, "manual");
        assert_eq!(entry.preset, MemoryCleanPreset::Deep);
        assert_eq!(entry.freed_bytes, 3);
        assert_eq!(entry.before_percent, 75);
        assert_eq!(entry.after_percent, 56);
    }

    #[test]
    fn targets_round_trip_with_defaults() {
        let parsed: MemoryCleanTargets = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, MemoryCleanTargets::gentle());
        let parsed: MemoryCleanTargets = serde_json::from_str(r#"{"standbyList":true}"#).unwrap();
        assert!(parsed.standby_list);
        assert!(parsed.working_sets);
    }
}
