//! Process and thread scheduling controls: CPU topology, affinity, CPU sets,
//! I/O and memory priority, priority boost, ideal processor, suspension, and
//! per-thread views. Everything here is on demand: sampling never calls it.

use std::collections::BTreeMap;
#[cfg(windows)]
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, GetLastError, HANDLE, HLOCAL, LocalFree,
};
#[cfg(windows)]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
#[cfg(windows)]
use windows::Win32::System::Kernel::PROCESSOR_NUMBER;
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{
    CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetPriorityClass, GetProcessAffinityMask, GetProcessDefaultCpuSets,
    GetProcessIdOfThread, GetProcessInformation, GetProcessPriorityBoost, GetThreadDescription,
    GetThreadIdealProcessorEx, GetThreadPriority, GetThreadPriorityBoost, GetThreadSelectedCpuSets,
    OpenThread, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_SET_LIMITED_INFORMATION, ProcessPowerThrottling, ResumeThread,
    SetProcessAffinityMask, SetProcessDefaultCpuSets, SetProcessPriorityBoost,
    SetThreadIdealProcessor, SetThreadIdealProcessorEx, SetThreadPriority, SetThreadPriorityBoost,
    SetThreadSelectedCpuSets, SuspendThread, THREAD_ACCESS_RIGHTS, THREAD_PRIORITY,
    THREAD_QUERY_INFORMATION, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_INFORMATION,
    THREAD_SET_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, THREAD_TERMINATE, TerminateThread,
};

use crate::actions::{ActionError, Priority};
pub use crate::actions::{IoPriority, MemoryPriority};
use crate::identity::ProcessBirthMs;
pub use crate::jobs::{JobQuota, query_job_quota, set_job_quota};
#[cfg(windows)]
use crate::nt::{THREAD_STATE_WAITING, WAIT_REASON_SUSPENDED};
#[cfg(windows)]
use crate::process::list_lineage;
#[cfg(windows)]
use crate::util::{AlignedBuf, OwnedHandle};

/// `SetThreadIdealProcessor`'s documented `MAXIMUM_PROCESSORS` ("no ideal processor") value on 64-bit Windows.
#[cfg(windows)]
const NO_IDEAL_PROCESSOR: u32 = 64;
#[cfg(windows)]
const THREAD_PRIORITY_ERROR_RETURN: i32 = i32::MAX;

/// Legal Win32 relative thread priority values (`THREAD_PRIORITY_IDLE` through `THREAD_PRIORITY_TIME_CRITICAL`).
pub const LEGAL_THREAD_PRIORITIES: [i32; 7] = [-15, -2, -1, 0, 1, 2, 15];

/// Whether `priority` is one of the 7 legal Win32 `THREAD_PRIORITY_*` constants.
pub fn is_valid_thread_priority(priority: i32) -> bool {
    LEGAL_THREAD_PRIORITIES.contains(&priority)
}

/// Snapshot of a process's pre-governance scheduling state, captured before
/// static rules, Game Mode rules, or ProBalance modify the process.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OriginalProcessState {
    pub priority: Option<Priority>,
    pub efficiency: Option<bool>,
    pub affinity: Option<u64>,
    pub cpu_sets: Option<Vec<u32>>,
    pub job_quota: JobQuota,
}

/// A thread's ideal processor: anywhere, on a performance, efficiency, or
/// low-power efficiency core, or one specific logical processor (CPU set id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "cpu")]
pub enum IdealProcessor {
    Any,
    PCore,
    ECore,
    LpECore,
    /// A CPU set id.
    Custom(u32),
}

/// One interactive process scheduling change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SchedulingChange {
    Affinity { mask: u64 },
    CpuSets { cpu_sets: Vec<u32> },
    IoPriority { priority: IoPriority },
    MemoryPriority { priority: MemoryPriority },
    PriorityBoost { enabled: bool },
    Ideal { ideal: IdealProcessor },
    JobQuota { quota: JobQuota },
}

/// One interactive thread action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ThreadAction {
    Suspend,
    Resume,
    Terminate,
    Priority { priority: i32 },
    Boost { enabled: bool },
    Ideal { ideal: IdealProcessor },
    CpuSets { cpu_sets: Vec<u32> },
}

/// One processor group's logical processors, as CPU set ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuGroup {
    pub index: u16,
    pub cpu_sets: Vec<u32>,
}

/// A CCD (AMD) or cluster, grouped by shared last-level cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheCluster {
    pub index: u8,
    pub cpu_sets: Vec<u32>,
}

/// Fast `(id, group, logical)` mapping cached inside [`CpuTopology`] so
/// `mask_of` and `ideal_of` perform zero syscalls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuSetEntry {
    pub id: u32,
    pub group: u16,
    pub logical: u8,
}

/// What the machine offers, read from `GetSystemCpuSetInformation`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CpuTopology {
    pub logical: u32,
    pub physical: u32,
    pub hybrid: bool,
    pub smt: bool,
    pub groups: Vec<CpuGroup>,
    /// Performance cores (highest efficiency class on hybrid CPUs); empty on homogeneous CPUs.
    pub p_cores: Vec<u32>,
    /// Efficiency cores (middle class on 3-tier hybrid CPUs, lowest class on 2-tier hybrid CPUs).
    pub e_cores: Vec<u32>,
    /// Low-power efficiency cores (lowest class when 3+ efficiency classes exist).
    pub lp_e_cores: Vec<u32>,
    /// Last-level cache clusters (always 1 or more on non-empty topologies, including single-LLC CPUs).
    pub clusters: Vec<CacheCluster>,
    /// One logical processor per physical core, for an SMT-off mask.
    pub without_smt: Vec<u32>,
    /// Cached `(id, group, logical)` lookup table.
    pub sets: Vec<CpuSetEntry>,
}

impl CpuTopology {
    pub fn set_by_id(&self, id: u32) -> Option<CpuSetEntry> {
        self.sets.iter().copied().find(|s| s.id == id)
    }

    pub fn id_for_processor(&self, group: u16, logical: u8) -> Option<u32> {
        self.sets
            .iter()
            .find(|s| s.group == group && s.logical == logical)
            .map(|s| s.id)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RawSetInfo {
    pub id: u32,
    pub group: u16,
    pub logical: u8,
    pub core: u8,
    pub cache: u8,
    pub efficiency: u8,
}

pub(crate) fn build_topology(sets: &[RawSetInfo]) -> CpuTopology {
    if sets.is_empty() {
        return CpuTopology::default();
    }
    let mut classes: Vec<u8> = sets.iter().map(|s| s.efficiency).collect();
    classes.sort_unstable();
    classes.dedup();
    let hybrid = classes.len() > 1;
    let low = classes[0];
    let high = classes[classes.len() - 1];
    let three_tier = classes.len() >= 3;

    let mut groups: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
    let mut clusters: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
    let mut cores: BTreeMap<(u16, u8), Vec<u32>> = BTreeMap::new();
    for set in sets {
        groups.entry(set.group).or_default().push(set.id);
        clusters.entry(set.cache).or_default().push(set.id);
        cores.entry((set.group, set.core)).or_default().push(set.id);
    }

    let mut p_cores = Vec::new();
    let mut e_cores = Vec::new();
    let mut lp_e_cores = Vec::new();
    if hybrid {
        for set in sets {
            if set.efficiency == high {
                p_cores.push(set.id);
            } else if three_tier && set.efficiency == low {
                lp_e_cores.push(set.id);
            } else {
                e_cores.push(set.id);
            }
        }
    }

    let without_smt = cores
        .values()
        .filter_map(|ids| ids.iter().copied().min())
        .collect::<Vec<_>>();

    // Always populate `clusters` (1 or more CacheClusters) so single-LLC consumer
    // CPUs also expose a complete cluster pool.
    let cluster_list = clusters
        .into_iter()
        .enumerate()
        .map(|(index, (_, mut cpu_sets))| {
            cpu_sets.sort_unstable();
            CacheCluster {
                index: index as u8,
                cpu_sets,
            }
        })
        .collect::<Vec<_>>();

    let mut entries: Vec<CpuSetEntry> = sets
        .iter()
        .map(|s| CpuSetEntry {
            id: s.id,
            group: s.group,
            logical: s.logical,
        })
        .collect();
    entries.sort_unstable_by_key(|e| e.id);

    CpuTopology {
        logical: sets.len() as u32,
        physical: cores.len() as u32,
        hybrid,
        smt: cores.values().any(|ids| ids.len() > 1),
        groups: groups
            .into_iter()
            .map(|(index, mut cpu_sets)| {
                cpu_sets.sort_unstable();
                CpuGroup { index, cpu_sets }
            })
            .collect(),
        p_cores,
        e_cores,
        lp_e_cores,
        clusters: cluster_list,
        without_smt,
        sets: entries,
    }
}

/// The machine's CPU sets, read on demand (CPU hotplug and virtual machines
/// can change them while Argus runs).
pub fn topology() -> CpuTopology {
    #[cfg(windows)]
    {
        build_topology(&raw_cpu_sets())
    }
    #[cfg(not(windows))]
    {
        CpuTopology::default()
    }
}

/// The group-0 affinity mask for a set of CPU set ids. Uses cached entries in
/// `topology` with zero syscalls.
pub fn mask_of(topology: &CpuTopology, cpu_sets: &[u32]) -> u64 {
    cpu_sets
        .iter()
        .filter_map(|&id| topology.set_by_id(id))
        .filter(|entry| entry.group == 0 && entry.logical < 64)
        .fold(0u64, |mask, entry| mask | (1u64 << entry.logical))
}

#[cfg(windows)]
fn raw_cpu_sets() -> Vec<RawSetInfo> {
    let mut needed = 0u32;
    let _ = unsafe { GetSystemCpuSetInformation(None, 0, &mut needed, None, None) };
    if needed == 0 {
        return Vec::new();
    }
    let mut buf = AlignedBuf::with_capacity(needed as usize);
    if !unsafe {
        GetSystemCpuSetInformation(
            Some(buf.as_mut_ptr().cast()),
            buf.len() as u32,
            &mut needed,
            None,
            None,
        )
    }
    .as_bool()
    {
        return Vec::new();
    }
    let mut sets = Vec::new();
    let mut offset = 0usize;
    while offset + size_of::<u32>() * 2 <= needed as usize {
        // SAFETY: the kernel wrote `needed` bytes of Size/Type-tagged records.
        let info = unsafe { &*(buf.as_ptr().add(offset) as *const SYSTEM_CPU_SET_INFORMATION) };
        let size = info.Size as usize;
        if size < 8 || offset + size > needed as usize {
            break;
        }
        if info.Type == CpuSetInformation {
            let set = unsafe { info.Anonymous.CpuSet };
            sets.push(RawSetInfo {
                id: set.Id,
                group: set.Group,
                logical: set.LogicalProcessorIndex,
                core: set.CoreIndex,
                cache: set.LastLevelCacheIndex,
                efficiency: set.EfficiencyClass,
            });
        }
        offset += size;
    }
    sets
}

/// A process's current scheduling attributes, as far as it can be read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SchedulingState {
    pub priority: Option<Priority>,
    pub efficiency: Option<bool>,
    /// Group 0's affinity mask.
    pub affinity: Option<u64>,
    /// The CPU sets Windows would assign to new threads; empty means all.
    pub cpu_sets: Option<Vec<u32>>,
    pub io_priority: Option<IoPriority>,
    pub memory_priority: Option<MemoryPriority>,
    /// False when priority boost is disabled.
    pub priority_boost: Option<bool>,
    /// The first thread's ideal processor, a CPU set id.
    pub ideal: Option<u32>,
    /// Active Windows Job Object hard CPU % / Memory MiB caps managed by ArgusX.
    pub job_quota: JobQuota,
}

impl SchedulingState {
    pub fn to_original_state(&self) -> OriginalProcessState {
        OriginalProcessState {
            priority: self.priority,
            efficiency: self.efficiency,
            affinity: self.affinity,
            cpu_sets: self.cpu_sets.clone(),
            job_quota: self.job_quota,
        }
    }
}

/// Reads one process's scheduling attributes; nothing is reported for what
/// the current rights cannot read.
pub fn query(pid: u32, create_time: ProcessBirthMs) -> SchedulingState {
    #[cfg(windows)]
    {
        let Ok(policy) = crate::actions::InstancePolicy::from_birth(create_time) else {
            return SchedulingState::default();
        };
        let Ok(handle) = crate::actions::open_with_policy(
            pid,
            policy,
            PROCESS_QUERY_INFORMATION | PROCESS_SET_LIMITED_INFORMATION,
        )
        .or_else(|_| {
            crate::actions::open_with_policy(pid, policy, PROCESS_QUERY_LIMITED_INFORMATION)
        }) else {
            return SchedulingState::default();
        };
        let topo = topology();
        let ideal = process_thread_ids(pid)
            .into_iter()
            .next()
            .and_then(|tid| open_thread(tid, THREAD_QUERY_LIMITED_INFORMATION).ok())
            .filter(|thread| unsafe { GetProcessIdOfThread(thread.0) } == pid)
            .and_then(|thread| ideal_of(&topo, thread.0));
        SchedulingState {
            priority: priority_of(handle.0),
            efficiency: efficiency_of(handle.0),
            affinity: affinity_of(handle.0),
            cpu_sets: default_cpu_sets(handle.0),
            io_priority: crate::actions::io_priority(handle.0),
            memory_priority: crate::actions::memory_priority(handle.0),
            priority_boost: priority_boost_of(handle.0),
            ideal,
            job_quota: query_job_quota(pid, create_time),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        SchedulingState::default()
    }
}

/// Captures the pre-governance priority, efficiency mode, affinity, and default
/// CPU sets of `(pid, create_time)` using `PROCESS_QUERY_LIMITED_INFORMATION`.
pub fn capture_original_state(
    pid: u32,
    create_time: ProcessBirthMs,
) -> Option<OriginalProcessState> {
    #[cfg(windows)]
    {
        let policy = crate::actions::InstancePolicy::from_birth(create_time).ok()?;
        let handle =
            crate::actions::open_with_policy(pid, policy, PROCESS_QUERY_LIMITED_INFORMATION)
                .ok()?;
        Some(OriginalProcessState {
            priority: priority_of(handle.0),
            efficiency: efficiency_of(handle.0),
            affinity: affinity_of(handle.0),
            cpu_sets: default_cpu_sets(handle.0),
            job_quota: query_job_quota(pid, create_time),
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        None
    }
}

#[cfg(windows)]
fn priority_of(process: HANDLE) -> Option<Priority> {
    let raw = unsafe { GetPriorityClass(process) };
    (raw != 0).then(|| Priority::from_class(raw)).flatten()
}

#[cfg(windows)]
fn efficiency_of(process: HANDLE) -> Option<bool> {
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    unsafe {
        GetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&mut state as *mut PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .ok()?;
    Some(
        state.ControlMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
            && state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0,
    )
}

#[cfg(windows)]
fn affinity_of(process: HANDLE) -> Option<u64> {
    let mut process_mask = 0usize;
    let mut system_mask = 0usize;
    unsafe { GetProcessAffinityMask(process, &mut process_mask, &mut system_mask) }
        .ok()
        .map(|_| process_mask as u64)
}

#[cfg(windows)]
fn default_cpu_sets(process: HANDLE) -> Option<Vec<u32>> {
    let mut needed = 0u32;
    let _ = unsafe { GetProcessDefaultCpuSets(process, None, &mut needed) };
    if needed == 0 {
        return Some(Vec::new());
    }
    let mut ids = vec![0u32; needed as usize + 8];
    if !unsafe { GetProcessDefaultCpuSets(process, Some(&mut ids), &mut needed) }.as_bool() {
        if needed as usize > ids.len() {
            ids.resize(needed as usize, 0);
            if !unsafe { GetProcessDefaultCpuSets(process, Some(&mut ids), &mut needed) }.as_bool()
            {
                return None;
            }
        } else {
            return None;
        }
    }
    ids.truncate(needed as usize);
    Some(ids)
}

#[cfg(windows)]
fn priority_boost_of(process: HANDLE) -> Option<bool> {
    let mut disabled = windows::core::BOOL::default();
    unsafe { GetProcessPriorityBoost(process, &mut disabled) }
        .ok()
        .map(|_| !disabled.as_bool())
}

#[cfg(windows)]
fn ideal_of(topology: &CpuTopology, thread: HANDLE) -> Option<u32> {
    let mut number = PROCESSOR_NUMBER::default();
    unsafe { GetThreadIdealProcessorEx(thread, &mut number) }.ok()?;
    if number.Number == u8::MAX {
        return None;
    }
    topology.id_for_processor(number.Group, number.Number)
}

/// Sets the process's group-0 affinity mask.
pub fn set_affinity(pid: u32, create_time: ProcessBirthMs, mask: u64) -> Result<(), ActionError> {
    if mask == 0 {
        return Err(ActionError::InvalidParameter);
    }
    #[cfg(windows)]
    {
        let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
        let handle = crate::actions::open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
        unsafe { SetProcessAffinityMask(handle.0, mask as usize) }?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Restricts the process's new threads to `cpu_sets`; an empty list hands the
/// choice back to Windows.
pub fn set_cpu_sets(
    pid: u32,
    create_time: ProcessBirthMs,
    cpu_sets: &[u32],
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
        let handle = crate::actions::open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
        let ids = (!cpu_sets.is_empty()).then_some(cpu_sets);
        if !unsafe { SetProcessDefaultCpuSets(handle.0, ids) }.as_bool() {
            return Err(last_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, cpu_sets);
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
fn last_error() -> ActionError {
    let code = unsafe { GetLastError() };
    if code == ERROR_ACCESS_DENIED {
        ActionError::AccessDenied
    } else if code == ERROR_INVALID_PARAMETER {
        ActionError::InvalidParameter
    } else {
        ActionError::Os(format!("Win32 error {}", code.0))
    }
}

/// Sets the I/O priority hint, delegating to [`crate::actions::set_io_priority`].
pub fn set_io_priority(
    pid: u32,
    create_time: ProcessBirthMs,
    priority: IoPriority,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        crate::actions::set_io_priority(pid, create_time, priority).map(|_| ())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, priority);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Sets the memory priority, delegating to [`crate::actions::set_memory_priority`].
pub fn set_memory_priority(
    pid: u32,
    create_time: ProcessBirthMs,
    priority: MemoryPriority,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        crate::actions::set_memory_priority(pid, create_time, priority).map(|_| ())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, priority);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Turns the dynamic priority boost on or off for the process's threads.
pub fn set_priority_boost(
    pid: u32,
    create_time: ProcessBirthMs,
    enabled: bool,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
        let handle = crate::actions::open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
        unsafe { SetProcessPriorityBoost(handle.0, !enabled) }?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, enabled);
        Err(ActionError::UnsupportedPlatform)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedIdeal<'a> {
    /// Leave existing thread ideal processors untouched (e.g. hybrid class on a non-hybrid CPU).
    Noop,
    /// Clear ideal processor (`SetThreadIdealProcessor(MAXIMUM_PROCESSORS)`).
    Clear,
    /// Round-robin across this non-empty CPU set slice.
    Pool(&'a [u32]),
    /// Pin to one specific CPU set entry.
    Single(CpuSetEntry),
}

pub(crate) fn resolve_ideal(
    topology: &CpuTopology,
    ideal: IdealProcessor,
) -> Result<ResolvedIdeal<'_>, ActionError> {
    match ideal {
        IdealProcessor::Any => Ok(ResolvedIdeal::Clear),
        IdealProcessor::PCore => {
            if !topology.hybrid || topology.p_cores.is_empty() {
                Ok(ResolvedIdeal::Noop)
            } else {
                Ok(ResolvedIdeal::Pool(&topology.p_cores))
            }
        }
        IdealProcessor::ECore => {
            if !topology.hybrid || topology.e_cores.is_empty() {
                Ok(ResolvedIdeal::Noop)
            } else {
                Ok(ResolvedIdeal::Pool(&topology.e_cores))
            }
        }
        IdealProcessor::LpECore => {
            if !topology.hybrid || topology.lp_e_cores.is_empty() {
                Ok(ResolvedIdeal::Noop)
            } else {
                Ok(ResolvedIdeal::Pool(&topology.lp_e_cores))
            }
        }
        IdealProcessor::Custom(id) => topology
            .set_by_id(id)
            .map(ResolvedIdeal::Single)
            .ok_or(ActionError::InvalidParameter),
    }
}

/// Sets every thread's ideal processor, distributing round-robin across core
/// pools (`sets[idx % sets.len()]`). On non-hybrid machines, `PCore` / `ECore` /
/// `LpECore` return `Ok(())` without clearing existing ideal processors.
pub fn set_ideal(
    pid: u32,
    create_time: ProcessBirthMs,
    ideal: IdealProcessor,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
        let _process =
            crate::actions::open_with_policy(pid, policy, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let topo = topology();
        let resolved = resolve_ideal(&topo, ideal)?;
        if matches!(resolved, ResolvedIdeal::Noop) {
            return Ok(());
        }
        let tids = process_thread_ids(pid);
        if tids.is_empty() {
            return Ok(());
        }
        let mut changed = 0u32;
        let mut denied = false;
        for (idx, tid) in tids.into_iter().enumerate() {
            let Ok(thread) = open_thread(
                tid,
                THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_INFORMATION,
            ) else {
                denied = true;
                continue;
            };
            if unsafe { GetProcessIdOfThread(thread.0) } != pid {
                continue;
            }
            if apply_resolved_ideal(&topo, thread.0, &resolved, idx) {
                changed += 1;
            } else {
                denied = true;
            }
        }
        if changed == 0 && denied {
            return Err(ActionError::AccessDenied);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, ideal);
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
fn apply_resolved_ideal(
    topology: &CpuTopology,
    thread: HANDLE,
    resolved: &ResolvedIdeal<'_>,
    index: usize,
) -> bool {
    let entry = match resolved {
        ResolvedIdeal::Noop => return true,
        ResolvedIdeal::Clear => {
            return unsafe { SetThreadIdealProcessor(thread, NO_IDEAL_PROCESSOR) } != u32::MAX;
        }
        ResolvedIdeal::Pool(sets) => {
            let id = sets[index % sets.len()];
            let Some(entry) = topology.set_by_id(id) else {
                return false;
            };
            entry
        }
        ResolvedIdeal::Single(entry) => *entry,
    };
    let number = PROCESSOR_NUMBER {
        Group: entry.group,
        Number: entry.logical,
        Reserved: 0,
    };
    unsafe { SetThreadIdealProcessorEx(thread, &number, None) }.is_ok()
}

/// Applies one [`SchedulingChange`] to `(pid, create_time)`.
pub fn apply_change(
    change: &SchedulingChange,
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<(), ActionError> {
    match change {
        SchedulingChange::Affinity { mask } => set_affinity(pid, create_time, *mask),
        SchedulingChange::CpuSets { cpu_sets } => set_cpu_sets(pid, create_time, cpu_sets),
        SchedulingChange::IoPriority { priority } => set_io_priority(pid, create_time, *priority),
        SchedulingChange::MemoryPriority { priority } => {
            set_memory_priority(pid, create_time, *priority)
        }
        SchedulingChange::PriorityBoost { enabled } => {
            set_priority_boost(pid, create_time, *enabled)
        }
        SchedulingChange::Ideal { ideal } => set_ideal(pid, create_time, *ideal),
        SchedulingChange::JobQuota { quota } => set_job_quota(pid, create_time, *quota).map(|_| ()),
    }
}

/// Suspends every thread of the process once, enforcing critical and system process guards.
pub fn suspend(pid: u32, create_time: ProcessBirthMs) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        crate::actions::set_suspended(pid, create_time, true)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Resumes every thread of the process once.
pub fn resume(pid: u32, create_time: ProcessBirthMs) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        crate::actions::set_suspended(pid, create_time, false)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Suspends the process and every descendant, refusing if the root or subtree
/// contains protected PIDs (including Argus itself).
pub fn suspend_tree(pid: u32, create_time: ProcessBirthMs) -> Result<(), ActionError> {
    suspend_tree_guarded(pid, create_time, &[])
}

/// Suspends the process and every descendant, additionally refusing if the root
/// or any descendant matches `exclude_pids` (e.g. an IPC client PID).
pub fn suspend_tree_guarded(
    pid: u32,
    create_time: ProcessBirthMs,
    exclude_pids: &[u32],
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let me = unsafe { GetCurrentProcessId() };
        if pid <= 4 || pid == me || exclude_pids.contains(&pid) {
            return Err(ActionError::Refused);
        }
        let crate::identity::BirthTime::Verified(birth) = create_time.birth() else {
            return Err(ActionError::NotFound);
        };
        // Validate root before touching any descendant.
        let root_handle =
            crate::actions::open_verified(pid, birth, PROCESS_QUERY_LIMITED_INFORMATION)?;
        if crate::process::frozen(root_handle.0) {
            return Err(ActionError::Refused);
        }
        crate::actions::require_suspendable(root_handle.0)?;
        drop(root_handle);

        tree_with_guard(pid, create_time, exclude_pids, true, suspend)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, exclude_pids);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Resumes the process and every descendant.
pub fn resume_tree(pid: u32, create_time: ProcessBirthMs) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        tree_with_guard(pid, create_time, &[], false, resume)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
fn tree_with_guard(
    pid: u32,
    create_time: ProcessBirthMs,
    exclude_pids: &[u32],
    forbid_protected_subtree: bool,
    run: impl Fn(u32, ProcessBirthMs) -> Result<(), ActionError>,
) -> Result<(), ActionError> {
    if create_time.is_pending() {
        return Err(ActionError::NotFound);
    }
    let lineage = list_lineage();
    let created: HashMap<u32, ProcessBirthMs> = lineage.iter().map(|&(p, _, c)| (p, c)).collect();
    if created.get(&pid) != Some(&create_time) {
        return Err(ActionError::NotFound);
    }
    let mut children: HashMap<u32, Vec<(u32, ProcessBirthMs)>> = HashMap::new();
    for &(p, parent, c) in &lineage {
        if let Some(&pc) = created.get(&parent)
            && pc.is_known()
            && c.is_known()
            && pc <= c
            && p != parent
        {
            children.entry(parent).or_default().push((p, c));
        }
    }
    let me = unsafe { GetCurrentProcessId() };
    let mut order = Vec::new();
    let mut stack = vec![(pid, create_time)];
    while let Some((p, c)) = stack.pop() {
        if forbid_protected_subtree && (p <= 4 || p == me || exclude_pids.contains(&p)) {
            return Err(ActionError::Refused);
        }
        order.push((p, c));
        if let Some(kids) = children.get(&p) {
            stack.extend(kids.iter().copied());
        }
    }
    for (p, c) in order.into_iter().rev() {
        if p == pid {
            continue;
        }
        let _ = run(p, c);
    }
    run(pid, create_time)
}

/// Checks whether a process tree rooted at `(pid, create_time)` contains any PID in `pids`.
#[cfg(windows)]
pub fn subtree_contains(pid: u32, create_time: ProcessBirthMs, pids: &[u32]) -> bool {
    if pids.contains(&pid) {
        return true;
    }
    let lineage = list_lineage();
    let created: HashMap<u32, ProcessBirthMs> = lineage.iter().map(|&(p, _, c)| (p, c)).collect();
    if create_time.is_known() && created.get(&pid) != Some(&create_time) {
        return false;
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(p, parent, c) in &lineage {
        if let Some(&pc) = created.get(&parent)
            && pc.is_known()
            && c.is_known()
            && pc <= c
            && p != parent
        {
            children.entry(parent).or_default().push(p);
        }
    }
    let mut stack = vec![pid];
    while let Some(current) = stack.pop() {
        if pids.contains(&current) {
            return true;
        }
        if let Some(kids) = children.get(&current) {
            stack.extend(kids.iter().copied());
        }
    }
    false
}

/// A process's threads, with what Windows tells about each without a driver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRow {
    pub tid: u32,
    pub description: Option<String>,
    /// The module containing the start address, when it can be named.
    pub module: Option<String>,
    pub address: u64,
    /// `running` | `ready` | `standby` | `waiting` | ...
    pub state: String,
    /// Suspended is a waiting thread whose wait reason is suspension.
    pub suspended: bool,
    /// Win32 relative thread priority (`-15, -2, -1, 0, 1, 2, 15`).
    pub priority: i32,
    /// Kernel dynamic priority from `SystemThreadInformation`.
    pub dynamic_priority: i32,
    pub base_priority: i32,
    /// False when priority boost is disabled.
    pub boost: Option<bool>,
    /// A CPU set id.
    pub ideal: Option<u32>,
    pub context_switches: u32,
}

/// Lists a process's threads; [`ActionError::NotFound`] when it is gone.
pub fn threads(pid: u32, create_time: ProcessBirthMs) -> Result<Vec<ThreadRow>, ActionError> {
    #[cfg(windows)]
    {
        let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
        let _process =
            crate::actions::open_with_policy(pid, policy, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let topo = topology();
        let modules = modules(pid);
        let raw_threads = crate::nt::with_system_processes(|mut iter| {
            iter.find(|entry| entry.info.unique_process_id.0 as usize as u32 == pid)
                .map(|entry| {
                    entry
                        .threads
                        .iter()
                        .map(|t| {
                            (
                                t.unique_thread.0 as usize as u32,
                                t.start_address as usize as u64,
                                t.thread_state,
                                t.wait_reason,
                                t.priority,
                                t.base_priority,
                                t.context_switches,
                            )
                        })
                        .collect::<Vec<_>>()
                })
        })
        .map_err(|_| ActionError::NotFound)?
        .ok_or(ActionError::NotFound)?;

        let mut rows = Vec::with_capacity(raw_threads.len());
        for (tid, address, raw_state, wait_reason, dynamic_priority, base_priority, switches) in
            raw_threads
        {
            if tid == 0 {
                continue;
            }
            let open = open_thread(
                tid,
                THREAD_QUERY_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
            )
            .or_else(|_| open_thread(tid, THREAD_QUERY_LIMITED_INFORMATION));
            let (description, boost, ideal, relative_priority) = match &open {
                Ok(handle) if unsafe { GetProcessIdOfThread(handle.0) } == pid => {
                    let rel = unsafe { GetThreadPriority(handle.0) };
                    let rel = if rel != THREAD_PRIORITY_ERROR_RETURN as i32 {
                        snap_relative_priority(rel)
                    } else {
                        0
                    };
                    (
                        thread_description(handle.0),
                        thread_boost(handle.0),
                        ideal_of(&topo, handle.0),
                        rel,
                    )
                }
                _ => (
                    None,
                    None,
                    None,
                    snap_relative_priority(dynamic_priority - base_priority),
                ),
            };
            rows.push(ThreadRow {
                tid,
                description,
                module: module_of(&modules, address),
                address,
                state: thread_state(raw_state).to_owned(),
                suspended: raw_state == THREAD_STATE_WAITING
                    && wait_reason == WAIT_REASON_SUSPENDED,
                priority: relative_priority,
                dynamic_priority,
                base_priority,
                boost,
                ideal,
                context_switches: switches,
            });
        }
        rows.sort_by_key(|thread| thread.tid);
        Ok(rows)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        Err(ActionError::UnsupportedPlatform)
    }
}

fn snap_relative_priority(raw: i32) -> i32 {
    if is_valid_thread_priority(raw) {
        return raw;
    }
    if raw <= -15 {
        -15
    } else if raw >= 15 {
        15
    } else {
        raw.clamp(-2, 2)
    }
}

#[cfg(windows)]
fn thread_state(state: u32) -> &'static str {
    match state {
        0 => "initialized",
        1 => "ready",
        2 => "running",
        3 => "standby",
        4 => "terminated",
        5 => "waiting",
        6 => "transition",
        7 => "deferredReady",
        _ => "unknown",
    }
}

#[cfg(windows)]
fn thread_description(thread: HANDLE) -> Option<String> {
    let description = unsafe { GetThreadDescription(thread) }.ok()?;
    if description.is_null() {
        return None;
    }
    let text = unsafe { description.to_string() }.ok();
    let _ = unsafe { LocalFree(Some(HLOCAL(description.0 as _))) };
    text.filter(|text| !text.is_empty())
}

#[cfg(windows)]
fn thread_boost(thread: HANDLE) -> Option<bool> {
    let mut disabled = windows::core::BOOL::default();
    unsafe { GetThreadPriorityBoost(thread, &mut disabled) }
        .ok()
        .map(|_| !disabled.as_bool())
}

/// `(start, end, name)` for the process's modules.
#[cfg(windows)]
fn modules(pid: u32) -> Vec<(u64, u64, String)> {
    let Ok(snapshot) =
        (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) })
    else {
        return Vec::new();
    };
    let snapshot = OwnedHandle(snapshot);
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut modules = Vec::new();
    if unsafe { Module32FirstW(snapshot.0, &mut entry) }.is_ok() {
        loop {
            let start = entry.modBaseAddr as usize as u64;
            let name = String::from_utf16_lossy(
                &entry.szModule[..entry
                    .szModule
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szModule.len())],
            );
            modules.push((start, start + u64::from(entry.modBaseSize), name));
            entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
            if unsafe { Module32NextW(snapshot.0, &mut entry) }.is_err() {
                break;
            }
        }
    }
    modules
}

fn module_of(modules: &[(u64, u64, String)], address: u64) -> Option<String> {
    modules
        .iter()
        .find(|(start, end, _)| address >= *start && address < *end)
        .map(|(_, _, name)| name.clone())
}

#[cfg(windows)]
fn process_thread_ids(pid: u32) -> Vec<u32> {
    crate::nt::with_system_processes(|mut iter| {
        iter.find(|entry| entry.info.unique_process_id.0 as usize as u32 == pid)
            .map(|entry| {
                entry
                    .threads
                    .iter()
                    .map(|thread| thread.unique_thread.0 as usize as u32)
                    .filter(|&tid| tid != 0)
                    .collect()
            })
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

#[cfg(windows)]
fn open_thread(tid: u32, access: THREAD_ACCESS_RIGHTS) -> Result<OwnedHandle, ActionError> {
    if tid == 0 {
        return Err(ActionError::InvalidParameter);
    }
    let handle = unsafe { OpenThread(access, false, tid) }.map_err(|error| {
        if error.code() == ERROR_ACCESS_DENIED.to_hresult() {
            ActionError::AccessDenied
        } else if error.code() == ERROR_INVALID_PARAMETER.to_hresult() {
            ActionError::NotFound
        } else {
            ActionError::from(error)
        }
    })?;
    Ok(OwnedHandle(handle))
}

/// Opens both the verified process instance and the target thread, confirming
/// `tid != 0` and `GetProcessIdOfThread(thread) == pid` without scanning
/// `SystemProcessInformation`.
#[cfg(windows)]
fn open_verified_thread(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
    access: THREAD_ACCESS_RIGHTS,
    guard_critical_and_system: bool,
) -> Result<(OwnedHandle, OwnedHandle), ActionError> {
    if tid == 0 {
        return Err(ActionError::InvalidParameter);
    }
    if guard_critical_and_system && (pid <= 4 || pid == unsafe { GetCurrentProcessId() }) {
        return Err(ActionError::Refused);
    }
    let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
    let process = crate::actions::open_with_policy(pid, policy, PROCESS_QUERY_LIMITED_INFORMATION)?;
    if guard_critical_and_system {
        crate::actions::require_suspendable(process.0)?;
    }
    let thread = open_thread(tid, access | THREAD_QUERY_LIMITED_INFORMATION)?;
    if unsafe { GetProcessIdOfThread(thread.0) } != pid {
        return Err(ActionError::NotFound);
    }
    Ok((process, thread))
}

/// Suspends or resumes one thread. Suspending enforces critical and system process guards.
pub fn control_thread(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
    suspend: bool,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let (_process, thread) =
            open_verified_thread(pid, create_time, tid, THREAD_SUSPEND_RESUME, suspend)?;
        let result = if suspend {
            unsafe { SuspendThread(thread.0) }
        } else {
            unsafe { ResumeThread(thread.0) }
        };
        if result == u32::MAX {
            return Err(last_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid, suspend);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Ends one thread, enforcing critical and system process guards.
pub fn terminate_thread(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let (_process, thread) =
            open_verified_thread(pid, create_time, tid, THREAD_TERMINATE, true)?;
        unsafe { TerminateThread(thread.0, 1) }?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Sets one thread's relative priority, validated against the 7 legal Win32
/// `THREAD_PRIORITY_*` constants (`-15, -2, -1, 0, 1, 2, 15`).
pub fn set_thread_priority(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
    priority: i32,
) -> Result<(), ActionError> {
    if !is_valid_thread_priority(priority) {
        return Err(ActionError::InvalidParameter);
    }
    #[cfg(windows)]
    {
        let (_process, thread) =
            open_verified_thread(pid, create_time, tid, THREAD_SET_INFORMATION, false)?;
        unsafe { SetThreadPriority(thread.0, THREAD_PRIORITY(priority)) }?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Sets one thread's priority boost.
pub fn set_thread_priority_boost(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
    enabled: bool,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let (_process, thread) =
            open_verified_thread(pid, create_time, tid, THREAD_SET_INFORMATION, false)?;
        unsafe { SetThreadPriorityBoost(thread.0, !enabled) }?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid, enabled);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Sets one thread's ideal processor.
pub fn set_thread_ideal(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
    ideal: IdealProcessor,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let (_process, thread) = open_verified_thread(
            pid,
            create_time,
            tid,
            THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION,
            false,
        )?;
        let topo = topology();
        let resolved = resolve_ideal(&topo, ideal)?;
        if matches!(resolved, ResolvedIdeal::Noop) {
            return Ok(());
        }
        if !apply_resolved_ideal(&topo, thread.0, &resolved, tid as usize) {
            return Err(last_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid, ideal);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// One thread's current selected CPU sets, dynamically sized for >64-CPU machines.
pub fn thread_cpu_sets(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
) -> Result<Vec<u32>, ActionError> {
    #[cfg(windows)]
    {
        let (_process, thread) = open_verified_thread(
            pid,
            create_time,
            tid,
            THREAD_QUERY_LIMITED_INFORMATION,
            false,
        )?;
        let mut required = 0u32;
        let _ = unsafe { GetThreadSelectedCpuSets(thread.0, None, &mut required) };
        if required == 0 {
            return Ok(Vec::new());
        }
        let mut ids = vec![0u32; required as usize + 8];
        if !unsafe { GetThreadSelectedCpuSets(thread.0, Some(&mut ids), &mut required) }.as_bool() {
            if required as usize > ids.len() {
                ids.resize(required as usize, 0);
                if !unsafe { GetThreadSelectedCpuSets(thread.0, Some(&mut ids), &mut required) }
                    .as_bool()
                {
                    return Err(last_error());
                }
            } else {
                return Err(last_error());
            }
        }
        ids.truncate(required as usize);
        Ok(ids)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Restricts one thread to `cpu_sets`; an empty list hands the choice back.
pub fn set_thread_cpu_sets(
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
    cpu_sets: &[u32],
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let (_process, thread) =
            open_verified_thread(pid, create_time, tid, THREAD_SET_LIMITED_INFORMATION, false)?;
        let slice = if cpu_sets.is_empty() { &[] } else { cpu_sets };
        if !unsafe { SetThreadSelectedCpuSets(thread.0, slice) }.as_bool() {
            return Err(last_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, tid, cpu_sets);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Applies one [`ThreadAction`] to `(pid, create_time, tid)`.
pub fn apply_thread(
    action: &ThreadAction,
    pid: u32,
    create_time: ProcessBirthMs,
    tid: u32,
) -> Result<(), ActionError> {
    match action {
        ThreadAction::Suspend => control_thread(pid, create_time, tid, true),
        ThreadAction::Resume => control_thread(pid, create_time, tid, false),
        ThreadAction::Terminate => terminate_thread(pid, create_time, tid),
        ThreadAction::Priority { priority } => {
            set_thread_priority(pid, create_time, tid, *priority)
        }
        ThreadAction::Boost { enabled } => {
            set_thread_priority_boost(pid, create_time, tid, *enabled)
        }
        ThreadAction::Ideal { ideal } => set_thread_ideal(pid, create_time, tid, *ideal),
        ThreadAction::CpuSets { cpu_sets } => set_thread_cpu_sets(pid, create_time, tid, cpu_sets),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_llc_topology_keeps_non_empty_clusters_and_zero_syscall_mask_lookup() {
        let raw = (0..8u8)
            .flat_map(|core| {
                [
                    RawSetInfo {
                        id: 256 + u32::from(core) * 2,
                        group: 0,
                        logical: core * 2,
                        core,
                        cache: 0,
                        efficiency: 0,
                    },
                    RawSetInfo {
                        id: 256 + u32::from(core) * 2 + 1,
                        group: 0,
                        logical: core * 2 + 1,
                        core,
                        cache: 0,
                        efficiency: 0,
                    },
                ]
            })
            .collect::<Vec<_>>();

        let topo = build_topology(&raw);
        assert_eq!(topo.logical, 16);
        assert_eq!(topo.physical, 8);
        assert!(!topo.hybrid);
        assert!(topo.smt);
        assert_eq!(
            topo.clusters.len(),
            1,
            "single-LLC CPUs must retain cluster 0"
        );
        assert_eq!(topo.clusters[0].cpu_sets.len(), 16);
        assert_eq!(topo.without_smt.len(), 8);
        assert!(topo.p_cores.is_empty());
        assert!(topo.e_cores.is_empty());
        assert!(topo.lp_e_cores.is_empty());
        assert_eq!(mask_of(&topo, &[256, 259]), (1u64 << 0) | (1u64 << 3));

        // Non-hybrid machines leave existing ideal processors alone for hybrid core pools.
        assert_eq!(
            resolve_ideal(&topo, IdealProcessor::PCore).unwrap(),
            ResolvedIdeal::Noop
        );
        assert_eq!(
            resolve_ideal(&topo, IdealProcessor::ECore).unwrap(),
            ResolvedIdeal::Noop
        );
        assert_eq!(
            resolve_ideal(&topo, IdealProcessor::LpECore).unwrap(),
            ResolvedIdeal::Noop
        );
        assert_eq!(
            resolve_ideal(&topo, IdealProcessor::Custom(9999)),
            Err(ActionError::InvalidParameter)
        );
    }

    #[test]
    fn two_tier_and_three_tier_hybrid_topologies_partition_all_efficiency_classes() {
        let two_tier = vec![
            RawSetInfo {
                id: 10,
                group: 0,
                logical: 0,
                core: 0,
                cache: 0,
                efficiency: 1,
            },
            RawSetInfo {
                id: 11,
                group: 0,
                logical: 1,
                core: 1,
                cache: 0,
                efficiency: 0,
            },
        ];
        let topo2 = build_topology(&two_tier);
        assert!(topo2.hybrid);
        assert_eq!(topo2.p_cores, vec![10]);
        assert_eq!(topo2.e_cores, vec![11]);
        assert!(topo2.lp_e_cores.is_empty());

        // 3-tier hybrid (e.g. Meteor Lake / Arrow Lake: P-Core = 2, E-Core = 1, LP E-Core = 0)
        let three_tier = vec![
            RawSetInfo {
                id: 100,
                group: 0,
                logical: 0,
                core: 0,
                cache: 0,
                efficiency: 2,
            },
            RawSetInfo {
                id: 101,
                group: 0,
                logical: 1,
                core: 0,
                cache: 0,
                efficiency: 2,
            },
            RawSetInfo {
                id: 102,
                group: 0,
                logical: 2,
                core: 1,
                cache: 0,
                efficiency: 1,
            },
            RawSetInfo {
                id: 103,
                group: 0,
                logical: 3,
                core: 2,
                cache: 0,
                efficiency: 1,
            },
            RawSetInfo {
                id: 104,
                group: 0,
                logical: 4,
                core: 3,
                cache: 1,
                efficiency: 0,
            },
        ];
        let topo3 = build_topology(&three_tier);
        assert!(topo3.hybrid);
        assert_eq!(topo3.p_cores, vec![100, 101]);
        assert_eq!(topo3.e_cores, vec![102, 103]);
        assert_eq!(topo3.lp_e_cores, vec![104]);
        assert_eq!(topo3.clusters.len(), 2);

        // Round-robin pool selection across P, E, and LP-E sets
        assert_eq!(
            resolve_ideal(&topo3, IdealProcessor::PCore).unwrap(),
            ResolvedIdeal::Pool(&[100, 101])
        );
        assert_eq!(
            resolve_ideal(&topo3, IdealProcessor::ECore).unwrap(),
            ResolvedIdeal::Pool(&[102, 103])
        );
        assert_eq!(
            resolve_ideal(&topo3, IdealProcessor::LpECore).unwrap(),
            ResolvedIdeal::Pool(&[104])
        );
    }

    #[cfg(windows)]
    #[test]
    fn live_topology_partitions_the_machine_and_preserves_clusters() {
        let topo = topology();
        if topo.logical == 0 {
            return;
        }
        assert!(topo.physical > 0);
        assert!(!topo.clusters.is_empty());
        assert_eq!(
            topo.groups.iter().map(|g| g.cpu_sets.len()).sum::<usize>() as u32,
            topo.logical
        );
        if topo.hybrid {
            assert!(!topo.p_cores.is_empty());
            assert!(!topo.e_cores.is_empty());
            assert_eq!(
                topo.p_cores.len() + topo.e_cores.len() + topo.lp_e_cores.len(),
                topo.logical as usize
            );
        }
        assert_eq!(topo.without_smt.len() as u32, topo.physical);
        let first = topo.groups[0].cpu_sets[0];
        assert_eq!(mask_of(&topo, &[first]).count_ones(), 1);
    }

    #[test]
    fn thread_priority_validation_accepts_only_seven_win32_constants() {
        for valid in [-15, -2, -1, 0, 1, 2, 15] {
            assert!(is_valid_thread_priority(valid), "{valid}");
        }
        for invalid in [-16, -14, -3, 3, 14, 16, 100] {
            assert!(!is_valid_thread_priority(invalid), "{invalid}");
            assert_eq!(
                set_thread_priority(1234, ProcessBirthMs::from_raw(1), 1, invalid),
                Err(ActionError::InvalidParameter)
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn self_and_system_guards_block_thread_and_tree_suspension() {
        let me = std::process::id();
        let birth = ProcessBirthMs::from_raw(1);
        assert_eq!(suspend(4, birth), Err(ActionError::Refused));
        assert_eq!(suspend(me, birth), Err(ActionError::Refused));
        assert_eq!(suspend_tree(me, birth), Err(ActionError::Refused));
        assert_eq!(terminate_thread(me, birth, 1), Err(ActionError::Refused));
        assert_eq!(
            control_thread(me, birth, 1, true),
            Err(ActionError::Refused)
        );
        assert_eq!(
            control_thread(1234, birth, 0, false),
            Err(ActionError::InvalidParameter)
        );
    }

    #[test]
    fn modules_resolve_the_containing_address() {
        let modules = vec![(0x1000, 0x2000, "a.dll".to_string())];
        assert_eq!(module_of(&modules, 0x1500).as_deref(), Some("a.dll"));
        assert_eq!(module_of(&modules, 0x2000), None);
    }
}
