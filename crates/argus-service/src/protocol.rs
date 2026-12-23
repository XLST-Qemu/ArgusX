use argus_core::actions::{self, ActionError, IoPriority, MemoryPriority, Priority};
use argus_core::connections;
use argus_core::dpc::DpcThresholds;
use argus_core::dpc_tweaks::{DpcTweakReport, DpcTweakState, DpcTweakTargets};
use argus_core::memory::{MemoryCleanPreset, MemoryCleanReport, MemoryCleanTargets};
use argus_core::rules::{self, ProcessRule};
use argus_core::scheduling::{self, is_valid_thread_priority};
pub use argus_core::scheduling::{SchedulingChange, ThreadAction};
use argus_core::services::{ServiceAction, ServiceCatalog, StartType};
use argus_core::{BirthTime, ProcessBirthMs};
use serde::{Deserialize, Serialize};

pub const MAX_FRAME: usize = 64 * 1024;
pub const MAX_REPLY: usize = 4 * 1024 * 1024;
const MAX_CPU_SETS: usize = 1024;
const MAX_THREAD_RULES: usize = 64;
const MAX_PATTERN_LEN: usize = 256;

pub(crate) struct Context {
    services: ServiceCatalog,
    network: crate::network::NetworkMonitor,
    sensors: crate::sensors::SensorMonitor,
    disk: crate::disk::DiskMonitor,
    dpc: crate::dpc::ServiceDpcMonitor,
    memory_timing: crate::memory_timing::MemoryTimingMonitor,
}

impl Context {
    pub fn new() -> Self {
        Self {
            services: ServiceCatalog::default(),
            network: crate::network::NetworkMonitor::spawn(),
            sensors: crate::sensors::SensorMonitor::spawn(),
            disk: crate::disk::DiskMonitor::new(),
            dpc: crate::dpc::ServiceDpcMonitor::spawn(),
            memory_timing: crate::memory_timing::MemoryTimingMonitor::new(),
        }
    }

    #[cfg(test)]
    pub fn testing() -> Self {
        Self {
            services: ServiceCatalog::default(),
            network: crate::network::NetworkMonitor::disabled(),
            sensors: crate::sensors::SensorMonitor::disabled(),
            disk: crate::disk::DiskMonitor::disabled(),
            dpc: crate::dpc::ServiceDpcMonitor::disabled(),
            memory_timing: crate::memory_timing::MemoryTimingMonitor::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_readers(
        network: crate::network::NetworkMonitor,
        sensors: crate::sensors::SensorMonitor,
        disk: crate::disk::DiskMonitor,
    ) -> Self {
        Self {
            services: ServiceCatalog::default(),
            network,
            sensors,
            disk,
            dpc: crate::dpc::ServiceDpcMonitor::disabled(),
            memory_timing: crate::memory_timing::MemoryTimingMonitor::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Operation {
    Ping,
    RestoreTaskManager,
    NetworkSnapshot,
    SensorSnapshot {},
    DiskSnapshot {},
    DiskDetails {
        index: u32,
    },
    MemoryTimingSnapshot,
    FindHandles {
        paths: Vec<String>,
    },
    ApplyRule {
        pid: u32,
        create_time: ProcessBirthMs,
        rule: Box<ProcessRule>,
    },
    SchedulingState {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    SetScheduling {
        pid: u32,
        create_time: ProcessBirthMs,
        change: SchedulingChange,
    },
    SuspendProcess {
        pid: u32,
        create_time: ProcessBirthMs,
        resume: bool,
        tree: bool,
    },
    ProcessThreads {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    WaitChains {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    ProcessModules {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    ProcessMemoryMap {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    TrimWorkingSet {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    CleanMemory {
        preset: MemoryCleanPreset,
        targets: MemoryCleanTargets,
    },
    SyncBlockedPrograms {
        blocked: Vec<String>,
        #[serde(default = "default_active_true")]
        active: bool,
    },
    ThreadCpuSets {
        pid: u32,
        create_time: ProcessBirthMs,
        tid: u32,
    },
    ThreadAction {
        pid: u32,
        create_time: ProcessBirthMs,
        tid: u32,
        action: ThreadAction,
    },
    DpcStart {
        thresholds: DpcThresholds,
        #[serde(default)]
        background: bool,
    },
    DpcStop,
    DpcSetThresholds {
        thresholds: DpcThresholds,
    },
    DpcClearEvents,
    DpcPoll,
    DpcModules,
    DpcTweaksStatus,
    ApplyDpcTweaks {
        targets: DpcTweakTargets,
    },
    RevertDpcTweaks,
    Terminate {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    Priority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Priority,
    },
    Efficiency {
        pid: u32,
        create_time: ProcessBirthMs,
        on: bool,
    },
    IoPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: IoPriority,
    },
    MemoryPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: MemoryPriority,
    },
    Suspend {
        pid: u32,
        create_time: ProcessBirthMs,
        suspend: bool,
    },
    ControlService {
        name: String,
        action: ServiceAction,
    },
    ServiceStartType {
        name: String,
        start_type: StartType,
    },
    /// Removes a service; a running one goes once it has stopped.
    DeleteService {
        name: String,
    },
    /// Writes `Start` in the registry key of a packaged service whose SCM
    /// security descriptor refuses the change.
    ServiceStartTypeRegistry {
        name: String,
        start_type: StartType,
    },
    CloseConnection {
        local_address: String,
        local_port: u16,
        remote_address: String,
        remote_port: u16,
    },
    SetStartupEnabled {
        id: String,
        enabled: bool,
    },
    DeleteStartupItem {
        id: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub protocol: u32,
    pub operation: Operation,
}

fn default_active_true() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Reply {
    Pong {
        version: String,
        protocol: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagnostics: Option<crate::ServiceDiagnostics>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sensor_driver_version: Option<u32>,
    },
    Done,
    Network(Option<crate::NetworkFrame>),
    Disk(Option<argus_core::disk_process::DiskSnapshot>),
    /// The service's disk query failed: why, in fixed words and codes.
    DiskFailed(argus_core::disk_process::DiskFailure),
    DiskDetails(Box<argus_core::hardware::disk_details::DiskDetails>),
    MemoryTimings(Box<argus_core::hardware::memory_timing::MemoryTimingReport>),
    Sensors(Box<argus_core::hardware::CpuSensors>),
    Handles(argus_core::handles::HandleReport),
    Priority(Priority),
    Scheduling(Box<argus_core::scheduling::SchedulingState>),
    Threads(Vec<argus_core::scheduling::ThreadRow>),
    WaitChains(Box<argus_core::inspect::WaitChainReport>),
    ProcessModules(Vec<argus_core::inspect::ProcessModule>),
    MemoryMap(Box<argus_core::inspect::MemoryMapReport>),
    ReclaimedBytes(u64),
    MemoryClean(Box<MemoryCleanReport>),
    CpuSets(Vec<u32>),
    DpcSnapshot(Box<argus_core::dpc::DpcSnapshot>),
    DpcModules(Vec<argus_core::dpc::DpcModule>),
    DpcTweaks(Vec<DpcTweakState>),
    DpcTweakReport(Box<DpcTweakReport>),
    Error(ActionError),
    ProtocolMismatch {
        protocol: u32,
    },
}

/// Typed binding between a wire `Operation` and the `Reply` variant expected
/// from the service (`PROTOCOL = 13`).
pub trait RpcOperation {
    type Output;
    fn into_operation(self) -> Operation;
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output>;
}

pub(crate) struct PingOp;
impl RpcOperation for PingOp {
    type Output = Option<u32>;
    fn into_operation(self) -> Operation {
        Operation::Ping
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Pong {
                sensor_driver_version,
                ..
            } => Ok(sensor_driver_version),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct NetworkSnapshotOp;
impl RpcOperation for NetworkSnapshotOp {
    type Output = Option<crate::NetworkFrame>;
    fn into_operation(self) -> Operation {
        Operation::NetworkSnapshot
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Network(frame) => Ok(frame),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct SensorSnapshotOp;
impl RpcOperation for SensorSnapshotOp {
    type Output = Box<argus_core::hardware::CpuSensors>;
    fn into_operation(self) -> Operation {
        Operation::SensorSnapshot {}
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Sensors(frame) => Ok(frame),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct DiskSnapshotOp;
impl RpcOperation for DiskSnapshotOp {
    type Output = Reply;
    fn into_operation(self) -> Operation {
        Operation::DiskSnapshot {}
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        Ok(reply)
    }
}

pub(crate) struct ApplyRuleOp {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub rule: ProcessRule,
}
impl RpcOperation for ApplyRuleOp {
    type Output = Result<(), ActionError>;
    fn into_operation(mut self) -> Operation {
        self.rule.launch = None;
        Operation::ApplyRule {
            pid: self.pid,
            create_time: self.create_time,
            rule: Box::new(self.rule),
        }
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Done => Ok(Ok(())),
            Reply::Error(e) => Ok(Err(e)),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct SchedulingStateOp {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
}
impl RpcOperation for SchedulingStateOp {
    type Output = Result<Box<argus_core::scheduling::SchedulingState>, ActionError>;
    fn into_operation(self) -> Operation {
        Operation::SchedulingState {
            pid: self.pid,
            create_time: self.create_time,
        }
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Scheduling(state) => Ok(Ok(state)),
            Reply::Error(e) => Ok(Err(e)),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct TrimWorkingSetOp {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
}
impl RpcOperation for TrimWorkingSetOp {
    type Output = Result<u64, ActionError>;
    fn into_operation(self) -> Operation {
        Operation::TrimWorkingSet {
            pid: self.pid,
            create_time: self.create_time,
        }
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::ReclaimedBytes(bytes) => Ok(Ok(bytes)),
            Reply::Error(e) => Ok(Err(e)),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

fn validate_rule(rule: &ProcessRule) -> Result<(), ActionError> {
    if rule.id.len() > MAX_PATTERN_LEN
        || rule.name.len() > MAX_PATTERN_LEN
        || rule
            .service
            .as_ref()
            .is_some_and(|s| s.len() > MAX_PATTERN_LEN)
        || rule
            .cpu_sets
            .as_ref()
            .is_some_and(|v| v.len() > MAX_CPU_SETS)
        || rule.io_priority.is_some_and(|p| !p.settable())
        || rule
            .cpu_cap
            .is_some_and(|p| !p.is_finite() || !(0.1..=100.0).contains(&p))
        || rule
            .memory_cap_mb
            .is_some_and(|mb| mb == 0 || mb > 16 * 1024 * 1024)
        || rule.when.is_some_and(|cond| {
            cond.cpu_above
                .is_some_and(|c| !c.is_finite() || !(0.1..=100.0).contains(&c))
                || cond
                    .memory_above_mb
                    .is_some_and(|mb| mb == 0 || mb > 16 * 1024 * 1024)
        })
        || rule.threads.len() > MAX_THREAD_RULES
    {
        return Err(ActionError::Refused);
    }
    for tr in &rule.threads {
        if tr.description.len() > MAX_PATTERN_LEN
            || tr.module.len() > MAX_PATTERN_LEN
            || tr.priority.is_some_and(|p| !is_valid_thread_priority(p))
            || tr.cpu_sets.as_ref().is_some_and(|v| v.len() > MAX_CPU_SETS)
        {
            return Err(ActionError::Refused);
        }
    }
    Ok(())
}

impl Operation {
    pub fn validate(&self) -> Result<(), ActionError> {
        match self {
            Self::DiskDetails { index } => {
                if *index > 4095 {
                    return Err(ActionError::Refused);
                }
            }
            Self::FindHandles { paths } => argus_core::handles::validate_paths(paths)?,
            Self::ApplyRule {
                pid,
                create_time,
                rule,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
                validate_rule(rule)?;
            }
            Self::SchedulingState { pid, create_time }
            | Self::ProcessThreads { pid, create_time } => {
                if *pid == 0 || create_time.is_pending() {
                    return Err(ActionError::Refused);
                }
            }
            Self::ProcessModules { pid, create_time }
            | Self::ProcessMemoryMap { pid, create_time } => {
                if *pid <= 4 || create_time.is_pending() {
                    return Err(ActionError::Refused);
                }
            }
            Self::WaitChains { pid, create_time } => {
                if *pid <= 4 || *pid == std::process::id() || create_time.is_pending() {
                    return Err(ActionError::Refused);
                }
            }
            Self::TrimWorkingSet { pid, create_time } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::CleanMemory { targets, .. } => {
                if !targets.any() {
                    return Err(ActionError::Refused);
                }
            }
            Self::ApplyDpcTweaks { targets } => {
                if !targets.any() {
                    return Err(ActionError::Refused);
                }
            }
            Self::SyncBlockedPrograms { blocked, .. } => {
                argus_core::block::normalize_blocked_list(blocked)?;
            }
            Self::ThreadCpuSets {
                pid,
                create_time,
                tid,
            } => {
                if *pid == 0 || *tid == 0 || create_time.is_pending() {
                    return Err(ActionError::Refused);
                }
            }
            Self::SetScheduling {
                pid,
                create_time,
                change,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
                match change {
                    SchedulingChange::Affinity { mask } if *mask == 0 => {
                        return Err(ActionError::Refused);
                    }
                    SchedulingChange::CpuSets { cpu_sets } if cpu_sets.len() > MAX_CPU_SETS => {
                        return Err(ActionError::Refused);
                    }
                    SchedulingChange::IoPriority { priority } if !priority.settable() => {
                        return Err(ActionError::Refused);
                    }
                    SchedulingChange::JobQuota { quota } if quota.normalized().is_err() => {
                        return Err(ActionError::Refused);
                    }
                    _ => {}
                }
            }
            Self::ThreadAction {
                pid,
                create_time,
                tid,
                action,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || *tid == 0
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
                match action {
                    ThreadAction::Priority { priority } if !is_valid_thread_priority(*priority) => {
                        return Err(ActionError::Refused);
                    }
                    ThreadAction::CpuSets { cpu_sets } if cpu_sets.len() > MAX_CPU_SETS => {
                        return Err(ActionError::Refused);
                    }
                    _ => {}
                }
            }
            Self::Terminate { pid, create_time }
            | Self::Priority {
                pid, create_time, ..
            }
            | Self::Efficiency {
                pid, create_time, ..
            }
            | Self::MemoryPriority {
                pid, create_time, ..
            }
            | Self::Suspend {
                pid, create_time, ..
            }
            | Self::SuspendProcess {
                pid, create_time, ..
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
            }
            // Kernel-reserved Critical I/O priority is rejected.
            Self::IoPriority {
                pid,
                create_time,
                priority,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                    || !priority.settable()
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::DpcStart { thresholds, .. } | Self::DpcSetThresholds { thresholds } => {
                if !thresholds.is_valid() {
                    return Err(ActionError::Refused);
                }
            }
            Self::ControlService { name, .. }
            | Self::ServiceStartType { name, .. }
            | Self::DeleteService { name }
            | Self::ServiceStartTypeRegistry { name, .. } => {
                if name.is_empty()
                    || name.len() > 256
                    || name.contains(['\0', '/', '\\'])
                    || crate::is_own_service(name)
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::CloseConnection {
                local_address,
                remote_address,
                ..
            } => {
                if local_address.parse::<std::net::Ipv4Addr>().is_err()
                    || remote_address.parse::<std::net::Ipv4Addr>().is_err()
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::SetStartupEnabled { id, .. } | Self::DeleteStartupItem { id } => {
                validate_startup_id(id)?;
            }
            Self::Ping
            | Self::NetworkSnapshot
            | Self::SensorSnapshot {}
            | Self::DiskSnapshot {}
            | Self::RestoreTaskManager
            | Self::DpcStop
            | Self::DpcClearEvents
            | Self::DpcPoll
            | Self::DpcModules
            | Self::DpcTweaksStatus
            | Self::RevertDpcTweaks
            | Self::MemoryTimingSnapshot => {}
        }
        Ok(())
    }
}

fn validate_startup_id(id: &str) -> Result<(), ActionError> {
    let Some((loc, entry)) = id.split_once('|') else {
        return Err(ActionError::Refused);
    };
    if entry.is_empty() || entry.len() > 1024 || entry.contains('\0') {
        return Err(ActionError::Refused);
    }
    match loc {
        "hklmRun" | "hklmRun32" => Ok(()),
        "commonFolder" => {
            if matches!(entry, "." | "..") || entry.contains(['\\', '/', ':']) {
                return Err(ActionError::Refused);
            }
            Ok(())
        }
        "commonTask" | "systemTask" | "otherTask" | "userTask" | "task" => {
            if entry.len() < 2
                || !entry.starts_with('\\')
                || entry.ends_with('\\')
                || entry.contains('/')
                || entry.chars().any(char::is_control)
                || entry[1..]
                    .split('\\')
                    .any(|part| part.is_empty() || part == "." || part == "..")
            {
                return Err(ActionError::Refused);
            }
            let lower = entry.to_ascii_lowercase();
            if lower == r"\microsoft\windows" || lower.starts_with(r"\microsoft\windows\") {
                return Err(ActionError::Refused);
            }
            Ok(())
        }
        _ => Err(ActionError::Refused),
    }
}

pub fn execute(operation: Operation, context: &Context, client_pid: u32) -> Reply {
    if let Err(e) = operation.validate() {
        return Reply::Error(e);
    }
    let result = match operation {
        Operation::DiskDetails { index } => {
            // Bound hardware work across clients; a blocked storage driver must
            // not consume every connection or start concurrent reads of a disk.
            static READING: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let Ok(_reading) = READING.try_lock() else {
                return Reply::Error(ActionError::Refused);
            };
            return Reply::DiskDetails(Box::new(
                argus_core::hardware::disk_details::query_privileged(index),
            ));
        }
        Operation::MemoryTimingSnapshot => {
            return Reply::MemoryTimings(Box::new(context.memory_timing.snapshot()));
        }
        Operation::RestoreTaskManager => crate::taskmgr::restore()
            .map_err(|error| ActionError::Os(error.diagnostic().into_owned())),
        Operation::FindHandles { paths } => {
            return Reply::Handles(crate::handles::scan_local(paths));
        }
        Operation::NetworkSnapshot => return Reply::Network(context.network.snapshot()),
        Operation::SensorSnapshot {} => {
            return Reply::Sensors(Box::new(context.sensors.snapshot()));
        }
        Operation::DiskSnapshot {} => {
            return match context.disk.snapshot() {
                Some(Ok(frame)) => Reply::Disk(Some(frame)),
                Some(Err(failure)) => Reply::DiskFailed(failure),
                None => Reply::Disk(None),
            };
        }
        Operation::ApplyRule { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::ApplyRule {
            pid,
            create_time,
            mut rule,
        } => {
            // Never run LaunchAction inside the LocalSystem service.
            rule.launch = None;
            rules::apply_rule(&rule, pid, create_time)
        }
        Operation::SchedulingState { pid, create_time } => {
            return Reply::Scheduling(Box::new(scheduling::query(pid, create_time)));
        }
        Operation::SetScheduling {
            pid,
            create_time,
            change,
        } => scheduling::apply_change(&change, pid, create_time),
        Operation::SuspendProcess {
            pid, resume: false, ..
        } if pid == client_pid => Err(ActionError::Refused),
        Operation::SuspendProcess {
            pid,
            create_time,
            resume,
            tree,
        } => match (resume, tree) {
            (false, false) => scheduling::suspend(pid, create_time),
            (true, false) => scheduling::resume(pid, create_time),
            (false, true) => scheduling::suspend_tree_guarded(pid, create_time, &[client_pid]),
            (true, true) => scheduling::resume_tree(pid, create_time),
        },
        Operation::ProcessThreads { pid, create_time } => {
            return match scheduling::threads(pid, create_time) {
                Ok(rows) => Reply::Threads(rows),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::WaitChains { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::WaitChains { pid, create_time } => {
            return match argus_core::inspect::wait_chains(pid, create_time) {
                Ok(report) => Reply::WaitChains(Box::new(report)),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::ProcessModules { pid, create_time } => {
            return match argus_core::inspect::process_modules(pid, create_time) {
                Ok(modules) => Reply::ProcessModules(modules),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::ProcessMemoryMap { pid, create_time } => {
            return match argus_core::inspect::process_memory_map(pid, create_time) {
                Ok(report) => Reply::MemoryMap(Box::new(report)),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::TrimWorkingSet { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::TrimWorkingSet { pid, create_time } => {
            return match actions::trim_working_set(pid, create_time) {
                Ok(bytes) => Reply::ReclaimedBytes(bytes),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::CleanMemory { preset, targets } => {
            return Reply::MemoryClean(Box::new(argus_core::memory::clean_system_memory(
                preset, targets,
            )));
        }
        Operation::SyncBlockedPrograms { blocked, active } => match std::env::current_exe() {
            Ok(exe) => argus_core::block::sync_blocked_programs(&blocked, &exe, active),
            Err(e) => Err(ActionError::Os(e.to_string())),
        },
        Operation::ThreadCpuSets {
            pid,
            create_time,
            tid,
        } => {
            return match scheduling::thread_cpu_sets(pid, create_time, tid) {
                Ok(sets) => Reply::CpuSets(sets),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::ThreadAction { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::ThreadAction {
            pid,
            create_time,
            tid,
            action,
        } => scheduling::apply_thread(&action, pid, create_time, tid),
        Operation::DpcStart {
            thresholds,
            background,
        } => context.dpc.start(thresholds, background),
        Operation::DpcStop => {
            context.dpc.stop();
            Ok(())
        }
        Operation::DpcSetThresholds { thresholds } => {
            context.dpc.set_thresholds(thresholds);
            Ok(())
        }
        Operation::DpcClearEvents => {
            context.dpc.clear_events();
            Ok(())
        }
        Operation::DpcPoll => {
            return match context.dpc.poll() {
                Ok(snapshot) => Reply::DpcSnapshot(Box::new(snapshot)),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::DpcModules => {
            return match context.dpc.modules() {
                Ok(modules) => Reply::DpcModules(modules),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::DpcTweaksStatus => {
            return Reply::DpcTweaks(argus_core::dpc_tweaks::dpc_tweak_states());
        }
        Operation::ApplyDpcTweaks { targets } => {
            return Reply::DpcTweakReport(Box::new(argus_core::dpc_tweaks::apply_dpc_tweaks(
                targets,
            )));
        }
        Operation::RevertDpcTweaks => {
            return Reply::DpcTweakReport(Box::new(argus_core::dpc_tweaks::revert_dpc_tweaks()));
        }
        Operation::Ping => {
            return Reply::Pong {
                version: crate::VERSION.into(),
                protocol: crate::PROTOCOL,
                diagnostics: crate::diagnostics::snapshot(),
                sensor_driver_version: crate::driver::running_device_version(),
            };
        }
        // A client cannot ask the broker to bypass the host's self-protection.
        Operation::Terminate { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::Terminate { pid, create_time } => actions::terminate(pid, create_time, false),
        Operation::Priority {
            pid,
            create_time,
            priority,
        } => {
            return match actions::set_priority(pid, create_time, priority) {
                Ok(p) => Reply::Priority(p),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::Efficiency {
            pid,
            create_time,
            on,
        } => actions::set_efficiency_mode(pid, create_time, on),
        Operation::IoPriority {
            pid,
            create_time,
            priority,
        } => actions::set_io_priority(pid, create_time, priority).map(|_| ()),
        Operation::MemoryPriority {
            pid,
            create_time,
            priority,
        } => actions::set_memory_priority(pid, create_time, priority).map(|_| ()),
        // Suspending the host would freeze the window that asked.
        Operation::Suspend { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::Suspend {
            pid,
            create_time,
            suspend,
        } => actions::set_suspended(pid, create_time, suspend),
        Operation::ControlService { name, action } => context.services.control(&name, action),
        Operation::ServiceStartType { name, start_type } => {
            context.services.set_start_type(&name, start_type)
        }
        Operation::DeleteService { name } => context.services.delete(&name),
        Operation::ServiceStartTypeRegistry { name, start_type } => context
            .services
            .set_start_type_in_registry(&name, start_type),
        Operation::CloseConnection {
            local_address,
            local_port,
            remote_address,
            remote_port,
        } => connections::close_tcp(&local_address, local_port, &remote_address, remote_port),
        Operation::SetStartupEnabled { id, enabled } => {
            argus_core::startup::set_enabled(&id, enabled)
        }
        Operation::DeleteStartupItem { id } => argus_core::startup::delete(&id),
    };
    result.map_or_else(Reply::Error, |_| Reply::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_start_type_guards_the_name_like_the_scm_operation() {
        let op = |name: &str| Operation::ServiceStartTypeRegistry {
            name: name.into(),
            start_type: StartType::Manual,
        };
        for name in [
            "",
            "ArgusXPrivileged",
            "argusxprivilegeddev",
            r"Foo\..\Bar",
            "a/b",
            "x\0",
        ] {
            assert!(
                matches!(op(name).validate(), Err(ActionError::Refused)),
                "{name}"
            );
        }
        assert!(op("CoworkVMService").validate().is_ok());
        let json =
            r#"{"op":"serviceStartTypeRegistry","name":"CoworkVMService","start_type":"manual"}"#;
        assert!(serde_json::from_str::<Operation>(json).is_ok());
        assert!(serde_json::from_str::<Operation>(&json.replace("manual", "boot")).is_err());
    }

    #[test]
    fn disk_details_accept_only_a_bounded_disk_number() {
        for input in [
            r#"{"op":"diskDetails","index":0,"command":176}"#,
            r#"{"op":"diskDetails","index":0,"path":"C:"}"#,
            r#"{"op":"diskDetails","index":-1}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(input).is_err());
        }
        assert!(Operation::DiskDetails { index: 0 }.validate().is_ok());
        assert!(Operation::DiskDetails { index: 4096 }.validate().is_err());
    }

    #[test]
    fn suspend_refuses_system_service_unresolved_and_client_targets() {
        let suspend = |pid, create_time| Operation::Suspend {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            suspend: true,
        };
        for (pid, create_time) in [(0, 1), (4, 1), (std::process::id(), 1), (1234, 0)] {
            assert!(matches!(
                suspend(pid, create_time).validate(),
                Err(ActionError::Refused)
            ));
        }
        assert!(suspend(1234, 1).validate().is_ok());
        assert!(matches!(
            execute(suspend(1234, 1), &Context::testing(), 1234),
            Reply::Error(ActionError::Refused)
        ));
        let valid = r#"{"op":"suspend","pid":1234,"create_time":1,"suspend":true"#;
        assert!(serde_json::from_str::<Operation>(&format!("{valid}}}")).is_ok());
        assert!(serde_json::from_str::<Operation>(&format!(r#"{valid},"tree":true}}"#)).is_err());
    }

    #[test]
    fn io_and_memory_priority_refuse_reserved_levels_and_protected_targets() {
        let io = |pid, create_time, priority| Operation::IoPriority {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            priority,
        };
        let memory = |pid, create_time| Operation::MemoryPriority {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            priority: MemoryPriority::VeryLow,
        };
        for (pid, create_time) in [(0, 1), (4, 1), (std::process::id(), 1), (1234, 0)] {
            assert!(matches!(
                io(pid, create_time, IoPriority::Low).validate(),
                Err(ActionError::Refused)
            ));
            assert!(matches!(
                memory(pid, create_time).validate(),
                Err(ActionError::Refused)
            ));
        }
        assert!(matches!(
            io(1234, 1, IoPriority::Critical).validate(),
            Err(ActionError::Refused)
        ));
        assert!(io(1234, 1, IoPriority::High).validate().is_ok());
        assert!(io(1234, 1, IoPriority::VeryLow).validate().is_ok());
        assert!(memory(1234, 1).validate().is_ok());
        for valid in [
            r#"{"op":"ioPriority","pid":1234,"create_time":1,"priority":"veryLow"}"#,
            r#"{"op":"memoryPriority","pid":1234,"create_time":1,"priority":"belowNormal"}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(valid).is_ok());
        }
        for invalid in [
            r#"{"op":"ioPriority","pid":1234,"create_time":1,"priority":"idle"}"#,
            r#"{"op":"memoryPriority","pid":1234,"create_time":1,"priority":6}"#,
            r#"{"op":"memoryPriority","pid":1234,"create_time":1,"priority":"low","tree":true}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(invalid).is_err());
        }
    }

    #[test]
    fn disk_details_round_trip_preserves_protocol_specific_fields() {
        let details = serde_json::from_value(serde_json::json!({
            "index": 0, "queriedAt": 1, "volumes": [], "viaService": false, "queries": [],
            "ataIdentity": {"model":"Disk", "serialNumber":"0000Factory", "smartSupported":true,
                "smartEnabled":true, "rotationRpm":7200, "solidState":false},
            "smartHealth": {"source":"sat", "predictFailure":null, "attributes":[
                {"id":5,"flags":1,"current":100,"worst":90,"threshold":null,"raw":[1,2,3,4,5,6],"failing":false}
            ],"counters":[]}
        })).unwrap();
        let bytes = serde_json::to_vec(&Reply::DiskDetails(Box::new(details))).unwrap();
        assert!(bytes.len() < MAX_REPLY);
        let Reply::DiskDetails(decoded) = serde_json::from_slice::<Reply>(&bytes).unwrap() else {
            panic!("wrong reply");
        };
        assert_eq!(
            decoded.ata_identity.unwrap().serial_number.as_deref(),
            Some("0000Factory")
        );
        let health = decoded.smart_health.unwrap();
        assert_eq!(health.predict_failure, None);
        assert_eq!(health.attributes[0].raw, [1, 2, 3, 4, 5, 6]);
        assert_eq!(health.attributes[0].threshold, None);
    }

    #[test]
    fn disk_snapshot_is_fixed_and_fits_the_reply_budget() {
        assert!(serde_json::from_str::<Operation>(r#"{"op":"diskSnapshot","pid":42}"#).is_err());
        let reply = Reply::Disk(Some(argus_core::disk_process::DiskSnapshot {
            sampled_at_ms: u64::MAX,
            counters: vec![
                (
                    u32::MAX,
                    ProcessBirthMs::from_raw(i64::MAX),
                    u64::MAX,
                    u64::MAX
                );
                argus_core::disk_process::MAX_PROCESSES
            ],
            operations: vec![(u64::MAX, u64::MAX); argus_core::disk_process::MAX_PROCESSES],
        }));
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() < MAX_REPLY);
        assert!(serde_json::from_slice::<Reply>(&bytes).is_ok());
        assert!(matches!(
            execute(Operation::DiskSnapshot {}, &Context::testing(), 123),
            Reply::Disk(None)
        ));
        // A failure crosses as its category and code, nothing else.
        use argus_core::disk_process::DiskFailure;
        for failure in [
            DiskFailure::Query(0xC000_0022_u32 as i32),
            DiskFailure::Length,
            DiskFailure::Misaligned,
            DiskFailure::Truncated,
            DiskFailure::ProcessId,
            DiskFailure::TooMany,
        ] {
            let bytes = serde_json::to_vec(&Reply::DiskFailed(failure)).unwrap();
            assert!(matches!(
                serde_json::from_slice::<Reply>(&bytes).unwrap(),
                Reply::DiskFailed(back) if back == failure
            ));
        }
        assert_eq!(
            serde_json::to_string(&Reply::DiskFailed(DiskFailure::Query(-1073741790))).unwrap(),
            r#"{"kind":"diskFailed","value":{"query":-1073741790}}"#
        );
        assert!(serde_json::from_str::<Reply>(r#"{"kind":"diskFailed","value":"path"}"#).is_err());
    }

    #[test]
    fn expanded_cpu_snapshot_stays_within_the_reply_budget() {
        use argus_core::hardware::{
            CoreTemperature, CpuCoreSensors, CpuMetric, CpuMetricKind, CpuSensorSource, CpuSensors,
        };
        let value = CpuCoreSensors {
            core: 255,
            group: 3,
            processor: 63,
            celsius: Some(125.0),
            distance_to_limit: Some(127.0),
            clock_mhz: Some(12000.0),
            effective_mhz: Some(12000.0),
            watts: Some(2000.0),
            vid: Some(2.0),
            multiplier: Some(120.0),
            c0_percent: Some(100.0),
            thermal_throttling: Some(true),
            voltage: Some(2.0),
            smu_c0_percent: Some(100.0),
            c1_percent: Some(100.0),
            c6_percent: Some(100.0),
            os_c1_percent: Some(100.0),
            os_c2_percent: Some(100.0),
            os_c3_percent: Some(100.0),
            efficient: true,
            limits: [
                argus_core::hardware::CpuLimitReason::Thermal,
                argus_core::hardware::CpuLimitReason::Prochot,
                argus_core::hardware::CpuLimitReason::CriticalTemperature,
                argus_core::hardware::CpuLimitReason::Power,
                argus_core::hardware::CpuLimitReason::Current,
                argus_core::hardware::CpuLimitReason::CrossDomain,
            ]
            .into_iter()
            .map(|reason| argus_core::hardware::CpuLimitStatus {
                reason,
                active: true,
                occurred: true,
            })
            .collect(),
        };
        let reply = Reply::Sensors(Box::new(CpuSensors {
            cores: vec![value; 256],
            core_temperatures: vec![
                CoreTemperature {
                    group: 3,
                    processor: 63,
                    celsius: 125.0
                };
                256
            ],
            metrics: vec![
                CpuMetric {
                    kind: CpuMetricKind::SecondCoreVrmCelsius,
                    value: 1234.5678,
                    source: CpuSensorSource::Svi3
                };
                64
            ],
            ..Default::default()
        }));
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() < 256 * 1024);
        assert!(bytes.len() < MAX_REPLY);
        assert!(serde_json::from_slice::<Reply>(&bytes).is_ok());
        // Boxing affects in-process layout only; older wire snapshots still decode.
        assert!(matches!(
            serde_json::from_str::<Reply>(r#"{"kind":"sensors","value":{"state":"ready"}}"#).unwrap(),
            Reply::Sensors(frame) if frame.state == argus_core::hardware::SensorState::Ready
        ));
    }

    #[test]
    fn handle_queries_validate_paths_and_bound_the_reply() {
        assert!(
            Operation::FindHandles {
                paths: vec![r"\\server\share".into()]
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::FindHandles {
                paths: vec![r"C:\folder".into()]
            }
            .validate()
            .is_ok()
        );
        let reply = Reply::Handles(argus_core::handles::HandleReport {
            lockers: (0..argus_core::handles::MAX_LOCKERS)
                .map(|pid| argus_core::handles::HandleLocker {
                    pid: pid as u32,
                    create_time: ProcessBirthMs::from_raw(i64::MAX),
                    name: "\u{0001}".repeat(256),
                    path: "\u{0001}".repeat(1024),
                    count: usize::MAX,
                })
                .collect(),
            summary: Default::default(),
        });
        assert!(serde_json::to_vec(&reply).unwrap().len() < MAX_REPLY);
    }

    #[test]
    fn largest_network_snapshot_fits_the_reply_budget() {
        let reply = Reply::Network(Some(crate::NetworkFrame {
            epoch: "0".repeat(38),
            elapsed_us: u64::MAX,
            counters: (0..crate::network::MAX_COUNTERS)
                .map(|_| (u32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX))
                .collect(),
        }));
        assert!(serde_json::to_vec(&reply).unwrap().len() < MAX_REPLY);
    }

    #[test]
    fn rejects_unchecked_processes_and_service_self_control() {
        assert!(
            Operation::Terminate {
                pid: 100,
                create_time: ProcessBirthMs::KERNEL_BOOT
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::Terminate {
                pid: 4,
                create_time: ProcessBirthMs::from_raw(1)
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::ControlService {
                name: "argusxprivilegedDEV".into(),
                action: ServiceAction::Stop
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::ControlService {
                name: "Spooler\0other".into(),
                action: ServiceAction::Start
            }
            .validate()
            .is_err()
        );
        // ArgusX's own service is never deleted through itself.
        for name in ["ArgusXPrivileged", "argusxprivilegeddev", "", r"a\b"] {
            assert!(
                Operation::DeleteService { name: name.into() }
                    .validate()
                    .is_err()
            );
        }
        assert!(
            Operation::DeleteService {
                name: "Spooler".into()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn rejects_unknown_operations_and_force_flag() {
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"sensorSnapshot","register":416}"#).is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"sensorSnapshot","module":"untrusted.bin"}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"sensorSnapshot"}"#)
                .unwrap()
                .validate()
                .is_ok()
        );
        assert!(
            serde_json::from_str::<Request>(
                r#"{"protocol":1,"operation":{"op":"execute","command":"cmd"}}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"terminate","pid":5,"create_time":1,"force":true}"#
            )
            .is_err()
        );
    }

    #[test]
    fn startup_operations_allow_machine_entries_and_reject_packages_per_user_and_os_tasks() {
        for allowed in [
            "hklmRun|VendorUpdater",
            "hklmRun32|LegacyHelper",
            "commonFolder|Vendor Tray.lnk",
            r"commonTask|\Vendor\AutoUpdater",
            r"task|\ContosoTask",
            r"systemTask|\Microsoft\EdgeUpdate\MicrosoftEdgeUpdateTaskMachineCore",
        ] {
            assert!(
                Operation::SetStartupEnabled {
                    id: allowed.into(),
                    enabled: false,
                }
                .validate()
                .is_ok(),
                "{allowed}"
            );
            assert!(
                Operation::DeleteStartupItem { id: allowed.into() }
                    .validate()
                    .is_ok(),
                "{allowed}"
            );
        }
        for rejected in [
            "",
            "no_separator",
            "package|Contoso.App!Startup",
            "service|Spooler",
            "hkcuRun|UserEntry",
            "hkcuRun32|UserEntry32",
            "userFolder|Shortcut.lnk",
            r"commonFolder|..\Shortcut.lnk",
            "commonFolder|sub/Shortcut.lnk",
            r"commonTask|\Microsoft\Windows\Defrag\ScheduledDefrag",
            r"task|\Microsoft\Windows\Shell\CreateObjectTask",
            r"task|\Microsoft\Windows",
            r"task|\Vendor\..\Microsoft\Windows\Foo",
            "hklmRun|",
            "hklmRun|bad\0name",
        ] {
            assert!(
                matches!(
                    Operation::SetStartupEnabled {
                        id: rejected.into(),
                        enabled: true,
                    }
                    .validate(),
                    Err(ActionError::Refused)
                ),
                "{rejected}"
            );
            assert!(
                matches!(
                    Operation::DeleteStartupItem {
                        id: rejected.into(),
                    }
                    .validate(),
                    Err(ActionError::Refused)
                ),
                "{rejected}"
            );
        }
    }

    #[test]
    fn scheduling_threads_and_dpc_operations_validate_self_protection_and_bounds() {
        let birth = ProcessBirthMs::from_raw(100);
        let me = std::process::id();

        // SuspendProcess blocks system, service, and client_pid (including tree).
        for bad_pid in [0, 4, me] {
            assert_eq!(
                Operation::SuspendProcess {
                    pid: bad_pid,
                    create_time: birth,
                    resume: false,
                    tree: false,
                }
                .validate(),
                Err(ActionError::Refused)
            );
        }
        assert!(matches!(
            execute(
                Operation::SuspendProcess {
                    pid: 2222,
                    create_time: birth,
                    resume: false,
                    tree: true,
                },
                &Context::testing(),
                2222,
            ),
            Reply::Error(ActionError::Refused)
        ));

        // ThreadAction validates tid != 0, legal thread priority, CPU set length, and client_pid.
        assert_eq!(
            Operation::ThreadAction {
                pid: 2222,
                create_time: birth,
                tid: 0,
                action: ThreadAction::Suspend,
            }
            .validate(),
            Err(ActionError::Refused)
        );
        assert_eq!(
            Operation::ThreadAction {
                pid: 2222,
                create_time: birth,
                tid: 9,
                action: ThreadAction::Priority { priority: 7 },
            }
            .validate(),
            Err(ActionError::Refused)
        );
        assert!(
            Operation::ThreadAction {
                pid: 2222,
                create_time: birth,
                tid: 9,
                action: ThreadAction::Priority { priority: -15 },
            }
            .validate()
            .is_ok()
        );
        assert!(matches!(
            execute(
                Operation::ThreadAction {
                    pid: 2222,
                    create_time: birth,
                    tid: 9,
                    action: ThreadAction::Terminate,
                },
                &Context::testing(),
                2222,
            ),
            Reply::Error(ActionError::Refused)
        ));

        // ApplyRule blocks oversized cpu_sets, illegal thread priorities, and client_pid.
        let oversized = ProcessRule {
            cpu_sets: Some(vec![0; MAX_CPU_SETS + 1]),
            ..ProcessRule::default()
        };
        assert_eq!(
            Operation::ApplyRule {
                pid: 2222,
                create_time: birth,
                rule: Box::new(oversized),
            }
            .validate(),
            Err(ActionError::Refused)
        );
        assert!(matches!(
            execute(
                Operation::ApplyRule {
                    pid: 2222,
                    create_time: birth,
                    rule: Box::new(ProcessRule {
                        priority: Some(Priority::BelowNormal),
                        launch: Some(argus_core::rules::LaunchAction {
                            command: "should-be-stripped".into(),
                            ..Default::default()
                        }),
                        ..ProcessRule::default()
                    }),
                },
                &Context::testing(),
                2222,
            ),
            Reply::Error(ActionError::Refused)
        ));

        // DpcPoll on stopped monitor returns NotFound; malformed DpcStart thresholds are refused.
        assert!(matches!(
            execute(Operation::DpcPoll, &Context::testing(), 2222),
            Reply::Error(ActionError::NotFound)
        ));
        assert_eq!(
            Operation::DpcStart {
                thresholds: DpcThresholds {
                    warning: 2000.0,
                    critical: 500.0,
                    ..DpcThresholds::default()
                },
                background: false,
            }
            .validate(),
            Err(ActionError::Refused)
        );

        // WaitChains, TrimWorkingSet, and SyncBlockedPrograms enforce strict guards.
        assert_eq!(
            Operation::WaitChains {
                pid: std::process::id(),
                create_time: birth,
            }
            .validate(),
            Err(ActionError::Refused)
        );
        assert!(matches!(
            execute(
                Operation::TrimWorkingSet {
                    pid: 2222,
                    create_time: birth,
                },
                &Context::testing(),
                2222,
            ),
            Reply::Error(ActionError::Refused)
        ));
        assert_eq!(
            Operation::SyncBlockedPrograms {
                blocked: vec!["explorer.exe".into()],
                active: true,
            }
            .validate(),
            Err(ActionError::Refused)
        );
        assert!(
            Operation::SyncBlockedPrograms {
                blocked: vec!["bloat.exe".into()],
                active: true,
            }
            .validate()
            .is_ok()
        );
    }
}
