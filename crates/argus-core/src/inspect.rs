//! On-demand deep process inspection: Wait Chain Traversal (deadlock & hung-window
//! detection), loaded DLL module enumeration, and virtual memory map aggregation.

#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(windows)]
use std::sync::{Arc, mpsc};
#[cfg(windows)]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Wdk::Foundation::{NtQueryObject, OBJECT_INFORMATION_CLASS};
#[cfg(windows)]
use windows::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, ERROR_BAD_LENGTH,
    ERROR_INVALID_PARAMETER, ERROR_PARTIAL_COPY, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
#[cfg(windows)]
use windows::Win32::System::Diagnostics::Debug::{
    CloseThreadWaitChainSession, GetThreadWaitChain, OPEN_THREAD_WAIT_CHAIN_SESSION_FLAGS,
    OpenThreadWaitChainSession, WAIT_CHAIN_THREAD_OPTIONS, WAITCHAIN_NODE_INFO, WCT_MAX_NODE_COUNT,
    WCT_NETWORK_IO_FLAG, WCT_OBJECT_STATUS, WCT_OBJECT_TYPE, WCT_OUT_OF_PROC_CS_FLAG,
    WCT_OUT_OF_PROC_FLAG, WctAlpcType, WctComActivationType, WctComType, WctCriticalSectionType,
    WctMutexType, WctProcessWaitType, WctSendMessageType, WctSmbIoType, WctSocketIoType,
    WctStatusAbandoned, WctStatusBlocked, WctStatusError, WctStatusNoAccess, WctStatusNotOwned,
    WctStatusOwned, WctStatusPidOnly, WctStatusPidOnlyRpcss, WctStatusRunning, WctThreadType,
    WctThreadWaitType,
};
#[cfg(windows)]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
#[cfg(windows)]
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_IMAGE, MEM_MAPPED, MEM_RESERVE, MEMORY_BASIC_INFORMATION,
    PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    VirtualQueryEx,
};
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};
#[cfg(windows)]
use windows::Win32::System::ProcessStatus::K32GetMappedFileNameW;
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETTEXT,
};
#[cfg(windows)]
use windows::core::BOOL;

use crate::actions::ActionError;
#[cfg(windows)]
use crate::identity::NtBirthTicks;
use crate::identity::ProcessBirthMs;
#[cfg(windows)]
use crate::util::{AlignedBuf, OwnedHandle, from_wide};

/// Maximum concurrent Wait Chain Traversal worker threads across the process.
#[cfg(windows)]
const MAX_WALKERS: usize = 4;
/// Bounded wall-clock budget for one Wait Chain Traversal query.
#[cfg(windows)]
const WCT_BUDGET: Duration = Duration::from_millis(1500);
/// Maximum `VirtualQueryEx` iterations per memory map scan.
#[cfg(windows)]
const MOST_REGIONS: usize = 150_000;
/// Maximum `GetMappedFileNameW` lookups per memory map scan.
#[cfg(windows)]
const MOST_NAMES: usize = 4_000;
/// Bounded wall-clock budget for one virtual memory map scan.
#[cfg(windows)]
const MEMORY_MAP_BUDGET: Duration = Duration::from_secs(2);
/// Maximum handle table entries reported by one handle/file scan.
#[cfg(windows)]
const MOST_HANDLES: usize = 4_000;
/// Bounded wall-clock budget for one handle/file scan.
#[cfg(windows)]
const HANDLE_SCAN_BUDGET: Duration = Duration::from_secs(4);
/// Upper bound for reading a process handle table snapshot.
#[cfg(windows)]
const MAX_HANDLE_TABLE_BYTES: usize = 32 * 1024 * 1024;

#[cfg(windows)]
static ACTIVE_WALKERS: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HungWindowInfo {
    pub tid: u32,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaitObjectKind {
    CriticalSection,
    SendMessage,
    Mutex,
    Alpc,
    Com,
    ThreadWait,
    ProcessWait,
    ComActivation,
    SocketIo,
    SmbIo,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaitStatus {
    NoAccess,
    Running,
    Blocked,
    PidOnly,
    PidOnlyRpcss,
    Owned,
    NotOwned,
    Abandoned,
    Unknown,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WaitLink {
    #[serde(rename_all = "camelCase")]
    Thread {
        pid: u32,
        tid: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        status: WaitStatus,
        wait_time: u32,
        context_switches: u32,
    },
    #[serde(rename_all = "camelCase")]
    Object {
        object_type: WaitObjectKind,
        status: WaitStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        alertable: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitChain {
    pub cycle: bool,
    pub links: Vec<WaitLink>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WaitChainReport {
    pub hung_windows: Vec<HungWindowInfo>,
    pub chains: Vec<WaitChain>,
    pub total_threads: u32,
    pub analyzed_threads: u32,
    pub skipped_threads: u32,
    pub complete: bool,
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessModule {
    pub name: String,
    pub path: String,
    pub base: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryRegionKind {
    Image,
    Mapped,
    Shareable,
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRegion {
    pub base: u64,
    pub kind: MemoryRegionKind,
    pub reserved: u64,
    pub committed: u64,
    pub regions: u32,
    pub protection: u32,
    pub executable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped_file: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryMapReport {
    pub regions: Vec<MemoryRegion>,
    pub private_committed: u64,
    pub image_committed: u64,
    pub mapped_committed: u64,
    pub shareable_committed: u64,
    pub total_reserved: u64,
    pub incomplete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessHandle {
    pub handle: u64,
    pub object_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub access: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProcessHandleReport {
    pub handles: Vec<ProcessHandle>,
    pub incomplete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessFile {
    pub handle: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProcessFileReport {
    pub files: Vec<ProcessFile>,
    pub incomplete: bool,
}

#[cfg(windows)]
fn open_verified_process(
    pid: u32,
    create_time: ProcessBirthMs,
    access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS,
) -> Result<OwnedHandle, ActionError> {
    let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
    crate::actions::open_with_policy(pid, policy, access)
}

#[cfg(windows)]
struct WalkerPermit;

#[cfg(windows)]
impl WalkerPermit {
    fn try_acquire() -> Option<Self> {
        ACTIVE_WALKERS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                (cur < MAX_WALKERS).then_some(cur + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

#[cfg(windows)]
impl Drop for WalkerPermit {
    fn drop(&mut self) {
        ACTIVE_WALKERS.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(windows)]
struct WctSession(*mut core::ffi::c_void);

#[cfg(windows)]
impl Drop for WctSession {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseThreadWaitChainSession(self.0) };
        }
    }
}

#[cfg(windows)]
fn map_object_kind(kind: WCT_OBJECT_TYPE) -> WaitObjectKind {
    if kind == WctCriticalSectionType {
        WaitObjectKind::CriticalSection
    } else if kind == WctSendMessageType {
        WaitObjectKind::SendMessage
    } else if kind == WctMutexType {
        WaitObjectKind::Mutex
    } else if kind == WctAlpcType {
        WaitObjectKind::Alpc
    } else if kind == WctComType {
        WaitObjectKind::Com
    } else if kind == WctThreadWaitType {
        WaitObjectKind::ThreadWait
    } else if kind == WctProcessWaitType {
        WaitObjectKind::ProcessWait
    } else if kind == WctComActivationType {
        WaitObjectKind::ComActivation
    } else if kind == WctSocketIoType {
        WaitObjectKind::SocketIo
    } else if kind == WctSmbIoType {
        WaitObjectKind::SmbIo
    } else {
        WaitObjectKind::Unknown
    }
}

#[cfg(windows)]
fn map_wait_status(status: WCT_OBJECT_STATUS) -> WaitStatus {
    if status == WctStatusNoAccess {
        WaitStatus::NoAccess
    } else if status == WctStatusRunning {
        WaitStatus::Running
    } else if status == WctStatusBlocked {
        WaitStatus::Blocked
    } else if status == WctStatusPidOnly {
        WaitStatus::PidOnly
    } else if status == WctStatusPidOnlyRpcss {
        WaitStatus::PidOnlyRpcss
    } else if status == WctStatusOwned {
        WaitStatus::Owned
    } else if status == WctStatusNotOwned {
        WaitStatus::NotOwned
    } else if status == WctStatusAbandoned {
        WaitStatus::Abandoned
    } else if status == WctStatusError {
        WaitStatus::Error
    } else {
        WaitStatus::Unknown
    }
}

#[cfg(windows)]
fn collect_hung_windows(target_pid: u32) -> Vec<HungWindowInfo> {
    struct EnumCtx {
        target_pid: u32,
        hung: Vec<HungWindowInfo>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut owner_pid = 0u32;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner_pid)) };
        if owner_pid != ctx.target_pid || tid == 0 {
            return BOOL(1);
        }
        if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
            let mut buf = [0u16; 256];
            let mut copied = 0usize;
            let ok = unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_GETTEXT,
                    WPARAM(buf.len()),
                    LPARAM(buf.as_mut_ptr() as isize),
                    SMTO_ABORTIFHUNG,
                    30,
                    Some(&mut copied),
                )
            };
            let title = if ok.0 != 0 && copied > 0 {
                let len = copied.min(buf.len());
                from_wide(&buf[..len])
            } else {
                String::new()
            };
            ctx.hung.push(HungWindowInfo { tid, title });
        }
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        target_pid,
        hung: Vec::new(),
    };
    let _ = unsafe { EnumWindows(Some(callback), LPARAM((&mut ctx as *mut EnumCtx) as isize)) };
    ctx.hung
}

/// Inspects wait chains, cross-process deadlocks, and hung top-level windows for
/// `(pid, create_time)` on a bounded worker thread (`1500ms` timeout, max 4 walkers).
pub fn wait_chains(pid: u32, create_time: ProcessBirthMs) -> Result<WaitChainReport, ActionError> {
    if pid <= 4 || pid == std::process::id() {
        return Err(ActionError::Refused);
    }
    #[cfg(windows)]
    {
        let _process = open_verified_process(pid, create_time, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let hung_windows = collect_hung_windows(pid);

        let (tids, pid_names) = crate::nt::with_system_processes(|iter| {
            let mut names: HashMap<u32, String> = HashMap::new();
            names.insert(0, "Idle".into());
            names.insert(4, "System".into());
            let mut target_tids = Vec::new();
            for entry in iter {
                let p = entry.info.unique_process_id.0 as usize as u32;
                let name = unsafe { entry.info.image_name.to_string_lossy() };
                if !name.is_empty() {
                    names.insert(p, name);
                }
                if p == pid && NtBirthTicks(entry.info.create_time).to_birth_ms() == create_time {
                    target_tids.extend(
                        entry
                            .threads
                            .iter()
                            .map(|t| t.unique_thread.0 as usize as u32)
                            .filter(|&tid| tid != 0),
                    );
                }
            }
            (target_tids, names)
        })
        .map_err(|code| ActionError::Os(format!("NTSTATUS {code:#x}")))?;

        let total_threads = tids.len() as u32;
        if tids.is_empty() {
            return Ok(WaitChainReport {
                hung_windows,
                chains: Vec::new(),
                total_threads: 0,
                analyzed_threads: 0,
                skipped_threads: 0,
                complete: true,
                busy: false,
            });
        }

        let Some(permit) = WalkerPermit::try_acquire() else {
            return Ok(WaitChainReport {
                hung_windows,
                chains: Vec::new(),
                total_threads,
                analyzed_threads: 0,
                skipped_threads: total_threads,
                complete: false,
                busy: true,
            });
        };

        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let (tx, rx) = mpsc::sync_channel(1);

        let spawned = std::thread::Builder::new()
            .name("argus-wct-walker".into())
            .spawn(move || {
                let _permit = permit;
                let session = WctSession(unsafe {
                    OpenThreadWaitChainSession(OPEN_THREAD_WAIT_CHAIN_SESSION_FLAGS(0), None)
                });
                if session.0.is_null() {
                    let _ = tx.send(Err(ActionError::Os(
                        "OpenThreadWaitChainSession failed".into(),
                    )));
                    return;
                }

                let flags = WAIT_CHAIN_THREAD_OPTIONS(
                    WCT_OUT_OF_PROC_FLAG.0 | WCT_OUT_OF_PROC_CS_FLAG.0 | WCT_NETWORK_IO_FLAG,
                );
                let deadline = Instant::now() + WCT_BUDGET;
                let mut chains = Vec::new();
                let mut analyzed_threads = 0u32;
                let mut skipped_threads = 0u32;
                let mut complete = true;

                for (idx, &tid) in tids.iter().enumerate() {
                    if worker_cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
                        complete = false;
                        skipped_threads = skipped_threads.saturating_add((tids.len() - idx) as u32);
                        break;
                    }
                    let mut count = WCT_MAX_NODE_COUNT;
                    let mut nodes = [WAITCHAIN_NODE_INFO::default(); WCT_MAX_NODE_COUNT as usize];
                    let mut is_cycle = BOOL::default();
                    let ok = unsafe {
                        GetThreadWaitChain(
                            session.0,
                            None,
                            flags,
                            tid,
                            &mut count,
                            nodes.as_mut_ptr(),
                            &mut is_cycle,
                        )
                    };
                    if ok.is_err() || count == 0 {
                        skipped_threads = skipped_threads.saturating_add(1);
                        continue;
                    }
                    analyzed_threads = analyzed_threads.saturating_add(1);
                    let n = (count as usize).min(WCT_MAX_NODE_COUNT as usize);
                    let cycle = is_cycle.as_bool();
                    let first_status = nodes[0].ObjectStatus;
                    let first_blocked = first_status == WctStatusBlocked
                        || first_status == WctStatusAbandoned
                        || first_status == WctStatusError;
                    if !cycle && n <= 1 && !first_blocked {
                        continue;
                    }

                    let mut links = Vec::with_capacity(n);
                    for node in &nodes[..n] {
                        let status = map_wait_status(node.ObjectStatus);
                        if node.ObjectType == WctThreadType {
                            let th = unsafe { node.Anonymous.ThreadObject };
                            let resolved = pid_names.get(&th.ProcessId).cloned().or_else(|| {
                                (th.ProcessId != 0)
                                    .then(|| crate::details::image_path_of(th.ProcessId))
                                    .flatten()
                                    .and_then(|p| p.rsplit('\\').next().map(str::to_owned))
                            });
                            links.push(WaitLink::Thread {
                                pid: th.ProcessId,
                                tid: th.ThreadId,
                                name: resolved,
                                status,
                                wait_time: th.WaitTime,
                                context_switches: th.ContextSwitches,
                            });
                        } else {
                            let lock = unsafe { node.Anonymous.LockObject };
                            let raw_name = from_wide(&lock.ObjectName);
                            let name = (!raw_name.trim().is_empty()).then_some(raw_name);
                            links.push(WaitLink::Object {
                                object_type: map_object_kind(node.ObjectType),
                                status,
                                name,
                                alertable: lock.Alertable.as_bool(),
                            });
                        }
                    }
                    chains.push(WaitChain { cycle, links });
                }

                chains.sort_by(|a, b| {
                    b.cycle
                        .cmp(&a.cycle)
                        .then_with(|| b.links.len().cmp(&a.links.len()))
                });

                let _ = tx.send(Ok((chains, analyzed_threads, skipped_threads, complete)));
            });

        if let Err(err) = spawned {
            return Err(ActionError::Os(err.to_string()));
        }

        match rx.recv_timeout(WCT_BUDGET) {
            Ok(Ok((chains, analyzed_threads, skipped_threads, complete))) => Ok(WaitChainReport {
                hung_windows,
                chains,
                total_threads,
                analyzed_threads,
                skipped_threads,
                complete,
                busy: false,
            }),
            Ok(Err(err)) => Err(err),
            Err(_) => {
                cancelled.store(true, Ordering::Release);
                Ok(WaitChainReport {
                    hung_windows,
                    chains: Vec::new(),
                    total_threads,
                    analyzed_threads: 0,
                    skipped_threads: total_threads,
                    complete: false,
                    busy: false,
                })
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = create_time;
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Enumerates loaded 32-bit and 64-bit DLL/EXE modules of `(pid, create_time)`,
/// retrying `ERROR_BAD_LENGTH` up to 8 times when the target loader table is changing.
pub fn process_modules(
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<Vec<ProcessModule>, ActionError> {
    if pid <= 4 {
        return Err(ActionError::Refused);
    }
    #[cfg(windows)]
    {
        let _process = open_verified_process(pid, create_time, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut snap = None;
        let mut last_err = None;
        for attempt in 0..8u8 {
            match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
            {
                Ok(h) if !h.is_invalid() => {
                    snap = Some(OwnedHandle(h));
                    break;
                }
                Ok(_) => break,
                Err(err) => {
                    if err.code() == ERROR_BAD_LENGTH.to_hresult() && attempt < 7 {
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    last_err = Some(err);
                    break;
                }
            }
        }
        let Some(snap) = snap else {
            return Err(match last_err {
                Some(err)
                    if err.code() == ERROR_ACCESS_DENIED.to_hresult()
                        || err.code() == ERROR_PARTIAL_COPY.to_hresult() =>
                {
                    ActionError::AccessDenied
                }
                Some(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
                    ActionError::NotFound
                }
                Some(err) => ActionError::from(err),
                None => ActionError::Os("CreateToolhelp32Snapshot failed".into()),
            });
        };

        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Module32FirstW(snap.0, &mut entry) }.is_err() {
            return Ok(Vec::new());
        }

        let mut version_cache: HashMap<String, crate::meta::VersionInfo> = HashMap::new();
        let mut modules = Vec::new();
        loop {
            let name = from_wide(&entry.szModule);
            let path = from_wide(&entry.szExePath);
            let ver = if path.is_empty() {
                crate::meta::VersionInfo::default()
            } else {
                let key = path.to_lowercase();
                version_cache
                    .entry(key)
                    .or_insert_with(|| crate::meta::version_info(&path))
                    .clone()
            };
            modules.push(ProcessModule {
                name,
                path,
                base: entry.modBaseAddr as usize as u64,
                size: u64::from(entry.modBaseSize),
                version: ver.file_version,
                publisher: ver.company,
                description: ver.description,
            });
            entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
            if unsafe { Module32NextW(snap.0, &mut entry) }.is_err() {
                break;
            }
        }

        if modules.len() > 2 {
            modules[1..].sort_by(|a, b| {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.base.cmp(&b.base))
            });
        }
        Ok(modules)
    }
    #[cfg(not(windows))]
    {
        let _ = create_time;
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
fn is_executable_protection(protect: u32) -> bool {
    let base = protect & 0xFF;
    base == PAGE_EXECUTE.0
        || base == PAGE_EXECUTE_READ.0
        || base == PAGE_EXECUTE_READWRITE.0
        || base == PAGE_EXECUTE_WRITECOPY.0
}

#[cfg(windows)]
fn query_mapped_dos_path(
    process: HANDLE,
    addr: usize,
    resolver: &crate::paths::PathResolver,
) -> Option<String> {
    let mut buf = [0u16; 1024];
    let len = unsafe { K32GetMappedFileNameW(process, addr as *const _, &mut buf) } as usize;
    if len == 0 {
        return None;
    }
    let raw = from_wide(&buf[..len.min(buf.len())]);
    if raw.is_empty() {
        return None;
    }
    Some(resolver.to_dos(&raw).unwrap_or(raw))
}

/// Walks the virtual address space of `(pid, create_time)` via `VirtualQueryEx`,
/// coalescing contiguous/shared `AllocationBase` blocks into [`MemoryRegion`]s.
pub fn process_memory_map(
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<MemoryMapReport, ActionError> {
    if pid <= 4 {
        return Err(ActionError::Refused);
    }
    #[cfg(windows)]
    {
        let process =
            open_verified_process(pid, create_time, PROCESS_QUERY_INFORMATION).or_else(|err| {
                match err {
                    ActionError::AccessDenied => {
                        open_verified_process(pid, create_time, PROCESS_QUERY_LIMITED_INFORMATION)
                    }
                    other => Err(other),
                }
            })?;

        let resolver = crate::paths::PathResolver::new();
        let start = Instant::now();
        let mut address = 0usize;
        let mut scanned = 0usize;
        let mut names_queried = 0usize;
        let mut incomplete = false;
        let mut regions: Vec<MemoryRegion> = Vec::new();
        let mut index_by_base: HashMap<u64, usize> = HashMap::new();

        loop {
            if scanned >= MOST_REGIONS
                || (scanned & 255 == 255 && start.elapsed() >= MEMORY_MAP_BUDGET)
            {
                incomplete = true;
                break;
            }
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            let written = unsafe {
                VirtualQueryEx(
                    process.0,
                    Some(address as *const _),
                    &mut mbi,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if written == 0 {
                let err = unsafe { GetLastError() };
                if scanned == 0 && err == ERROR_ACCESS_DENIED {
                    return Err(ActionError::AccessDenied);
                }
                break;
            }
            scanned += 1;

            let base_addr = mbi.BaseAddress as usize;
            let Some(next) = base_addr
                .checked_add(mbi.RegionSize)
                .filter(|&n| n > address)
            else {
                break;
            };
            address = next;

            if mbi.State == MEM_FREE {
                continue;
            }

            let alloc_base = if mbi.AllocationBase.is_null() {
                base_addr as u64
            } else {
                mbi.AllocationBase as usize as u64
            };
            let size = mbi.RegionSize as u64;
            let committed = if mbi.State == MEM_COMMIT { size } else { 0 };
            let protect = if mbi.State == MEM_COMMIT {
                mbi.Protect.0
            } else if mbi.State == MEM_RESERVE {
                mbi.AllocationProtect.0
            } else {
                0
            };
            let executable = mbi.State == MEM_COMMIT && is_executable_protection(mbi.Protect.0);

            if let Some(&idx) = index_by_base.get(&alloc_base) {
                let reg = &mut regions[idx];
                reg.reserved = reg.reserved.saturating_add(size);
                reg.committed = reg.committed.saturating_add(committed);
                reg.regions = reg.regions.saturating_add(1);
                if reg.protection == 0 && protect != 0 {
                    reg.protection = protect;
                }
                reg.executable |= executable;
                if reg.mapped_file.is_none()
                    && mbi.State == MEM_COMMIT
                    && (mbi.Type == MEM_IMAGE || mbi.Type == MEM_MAPPED)
                    && names_queried < MOST_NAMES
                {
                    names_queried += 1;
                    if let Some(mapped) = query_mapped_dos_path(process.0, base_addr, &resolver) {
                        if reg.kind == MemoryRegionKind::Shareable {
                            reg.kind = MemoryRegionKind::Mapped;
                        }
                        reg.mapped_file = Some(mapped);
                    }
                }
            } else {
                let mut mapped_file = None;
                if (mbi.Type == MEM_IMAGE || mbi.Type == MEM_MAPPED) && names_queried < MOST_NAMES {
                    names_queried += 1;
                    mapped_file = query_mapped_dos_path(process.0, base_addr, &resolver);
                }
                let kind = if mbi.Type == MEM_IMAGE {
                    MemoryRegionKind::Image
                } else if mbi.Type == MEM_MAPPED {
                    if mapped_file.is_some() {
                        MemoryRegionKind::Mapped
                    } else {
                        MemoryRegionKind::Shareable
                    }
                } else {
                    MemoryRegionKind::Private
                };
                let idx = regions.len();
                index_by_base.insert(alloc_base, idx);
                regions.push(MemoryRegion {
                    base: alloc_base,
                    kind,
                    reserved: size,
                    committed,
                    regions: 1,
                    protection: protect,
                    executable,
                    mapped_file,
                });
            }
        }

        let mut private_committed = 0u64;
        let mut image_committed = 0u64;
        let mut mapped_committed = 0u64;
        let mut shareable_committed = 0u64;
        let mut total_reserved = 0u64;

        for reg in &regions {
            total_reserved = total_reserved.saturating_add(reg.reserved);
            match reg.kind {
                MemoryRegionKind::Private => {
                    private_committed = private_committed.saturating_add(reg.committed);
                }
                MemoryRegionKind::Image => {
                    image_committed = image_committed.saturating_add(reg.committed);
                }
                MemoryRegionKind::Mapped => {
                    mapped_committed = mapped_committed.saturating_add(reg.committed);
                }
                MemoryRegionKind::Shareable => {
                    shareable_committed = shareable_committed.saturating_add(reg.committed);
                }
            }
        }

        Ok(MemoryMapReport {
            regions,
            private_committed,
            image_committed,
            mapped_committed,
            shareable_committed,
            total_reserved,
            incomplete,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = create_time;
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
fn query_object_text(handle: HANDLE, class: i32) -> Option<String> {
    let mut buffer = AlignedBuf::with_capacity(1024);
    for _ in 0..3 {
        let mut needed = 0u32;
        let status = unsafe {
            NtQueryObject(
                Some(handle),
                OBJECT_INFORMATION_CLASS(class),
                Some(buffer.as_mut_ptr()),
                buffer.len() as u32,
                Some(&mut needed),
            )
        };
        if matches!(
            status.0,
            crate::nt::STATUS_INFO_LENGTH_MISMATCH
                | crate::nt::STATUS_BUFFER_TOO_SMALL
                | crate::nt::STATUS_BUFFER_OVERFLOW
        ) {
            if needed as usize <= buffer.len() || needed > 128 * 1024 {
                return None;
            }
            buffer.grow_to(needed as usize);
            continue;
        }
        if status.0 < 0 {
            return None;
        }
        let text = unsafe { *(buffer.as_ptr().cast::<crate::nt::UnicodeString>()) };
        if text.length == 0 {
            return Some(String::new());
        }
        let start = text.buffer as usize;
        let base = buffer.as_ptr() as usize;
        if !text.length.is_multiple_of(2)
            || !start.is_multiple_of(2)
            || start < base
            || start.checked_add(text.length as usize)? > base + buffer.len()
        {
            return None;
        }
        return Some(unsafe { text.to_string_lossy() });
    }
    None
}

#[cfg(windows)]
fn duplicate_process_handle(process: HANDLE, raw: u64) -> Option<OwnedHandle> {
    let mut duplicate = HANDLE::default();
    unsafe {
        DuplicateHandle(
            process,
            HANDLE(raw as usize as *mut core::ffi::c_void),
            GetCurrentProcess(),
            &mut duplicate,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    }
    .ok()?;
    Some(OwnedHandle(duplicate))
}

#[cfg(windows)]
fn scan_process_handles(
    pid: u32,
    create_time: ProcessBirthMs,
    files_only: bool,
) -> Result<(Vec<ProcessHandle>, Vec<ProcessFile>, bool), ActionError> {
    let process =
        open_verified_process(pid, create_time, PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE)?;
    let mut buffer = AlignedBuf::with_capacity(64 * 1024);
    let entries = crate::nt::process_handles(process.0, 0, MAX_HANDLE_TABLE_BYTES, &mut buffer)
        .map_err(|status| ActionError::Os(format!("NTSTATUS {:#x}", status.0)))?;
    let mut snapshot: Vec<(u64, u32, u32)> = entries
        .iter()
        .map(|entry| (entry.handle as u64, entry.object_type, entry.granted_access))
        .collect();
    snapshot.sort_unstable_by_key(|&(handle, _, _)| handle);

    let start = Instant::now();
    let resolver = crate::paths::PathResolver::new();
    let mut type_names: HashMap<u32, String> = HashMap::new();
    let mut handles = Vec::new();
    let mut files = Vec::new();
    let mut incomplete = snapshot.len() > MOST_HANDLES;

    for (idx, &(raw, type_index, access)) in snapshot.iter().take(MOST_HANDLES).enumerate() {
        if idx & 63 == 0 && start.elapsed() >= HANDLE_SCAN_BUDGET {
            incomplete = true;
            break;
        }
        let type_name = if let Some(name) = type_names.get(&type_index) {
            name.clone()
        } else {
            let resolved = duplicate_process_handle(process.0, raw)
                .and_then(|dup| query_object_text(dup.0, 2))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "Unknown".to_owned());
            type_names.insert(type_index, resolved.clone());
            resolved
        };
        let is_file = type_name.eq_ignore_ascii_case("File");
        let mut name = None;
        if is_file {
            if let Some(dup) = duplicate_process_handle(process.0, raw)
                && query_object_text(dup.0, 2).is_some_and(|t| t.eq_ignore_ascii_case("File"))
                && unsafe { GetFileType(dup.0) } == FILE_TYPE_DISK
                && let Some(raw_name) = query_object_text(dup.0, 1)
            {
                let path = resolver.to_dos(&raw_name).unwrap_or(raw_name);
                if !path.is_empty() {
                    files.push(ProcessFile {
                        handle: raw,
                        path: Some(path.clone()),
                        access: Some(access),
                    });
                    name = Some(path);
                }
            }
        } else if !files_only
            && let Some(dup) = duplicate_process_handle(process.0, raw)
        {
            name = query_object_text(dup.0, 1).filter(|s| !s.is_empty());
        }
        if files_only {
            continue;
        }
        handles.push(ProcessHandle {
            handle: raw,
            object_type: type_name,
            name,
            access,
        });
    }
    Ok((handles, files, incomplete))
}

/// Enumerates the handle table of `(pid, create_time)` with object type names,
/// resolving names for non-file objects and disk paths for file handles.
pub fn process_handles(
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<ProcessHandleReport, ActionError> {
    if pid <= 4 {
        return Err(ActionError::Refused);
    }
    #[cfg(windows)]
    {
        let (handles, _, incomplete) = scan_process_handles(pid, create_time, false)?;
        Ok(ProcessHandleReport {
            handles,
            incomplete,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = create_time;
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Lists disk-file handles held by `(pid, create_time)` with resolved DOS paths.
pub fn process_files(
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<ProcessFileReport, ActionError> {
    if pid <= 4 {
        return Err(ActionError::Refused);
    }
    #[cfg(windows)]
    {
        let (_, files, incomplete) = scan_process_handles(pid, create_time, true)?;
        Ok(ProcessFileReport { files, incomplete })
    }
    #[cfg(not(windows))]
    {
        let _ = create_time;
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_chains_refuses_self_and_kernel_pids() {
        let birth = ProcessBirthMs::from_raw(1_700_000_000_000);
        assert_eq!(wait_chains(0, birth), Err(ActionError::Refused));
        assert_eq!(wait_chains(4, birth), Err(ActionError::Refused));
        assert_eq!(
            wait_chains(std::process::id(), birth),
            Err(ActionError::Refused)
        );
    }

    #[cfg(windows)]
    #[test]
    fn own_process_modules_and_memory_map_resolve_cleanly() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let birth = NtBirthTicks(crate::util::filetime_ticks(created)).to_birth_ms();
        let me = std::process::id();

        let modules = process_modules(me, birth).unwrap();
        assert!(!modules.is_empty());
        assert!(
            modules
                .iter()
                .any(|m| m.name.eq_ignore_ascii_case("ntdll.dll"))
        );

        let map = process_memory_map(me, birth).unwrap();
        assert!(!map.regions.is_empty());
        assert!(map.private_committed > 0);
        assert!(map.image_committed > 0);
        assert!(map.total_reserved >= map.private_committed + map.image_committed);
        assert!(
            map.regions
                .iter()
                .any(|r| r.kind == MemoryRegionKind::Image && r.mapped_file.is_some())
        );
    }

    #[cfg(windows)]
    #[test]
    fn own_process_handles_and_files_resolve_cleanly() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let birth = NtBirthTicks(crate::util::filetime_ticks(created)).to_birth_ms();
        let me = std::process::id();

        let exe = std::env::current_exe().unwrap();
        let _held = std::fs::File::open(&exe).unwrap();
        let file_name = exe
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();

        let handles = process_handles(me, birth).unwrap();
        assert!(!handles.handles.is_empty());
        assert!(
            handles
                .handles
                .iter()
                .any(|h| h.object_type.eq_ignore_ascii_case("File"))
        );

        let files = process_files(me, birth).unwrap();
        assert!(files.files.iter().any(|f| {
            f.path
                .as_deref()
                .is_some_and(|p| p.to_ascii_lowercase().ends_with(&file_name))
        }));
    }
}
