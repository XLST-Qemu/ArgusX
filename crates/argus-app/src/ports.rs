//! Host/platform ports inverted out of the application layer (`argus-app`).

use std::path::Path;

use argus_core::ProcessBirthMs;
use argus_core::actions::{ActionError, IoPriority, MemoryPriority, Priority};
use argus_core::dpc::{DpcModule, DpcSnapshot, DpcThresholds};
use argus_core::dpc_tweaks::{DpcTweakReport, DpcTweakState, DpcTweakTargets};
use argus_core::handles::HandleReport;
use argus_core::inspect::{MemoryMapReport, ProcessModule, WaitChainReport};
use argus_core::memory::{MemoryCleanPreset, MemoryCleanReport, MemoryCleanTargets};
use argus_core::scheduling::{SchedulingChange, SchedulingState, ThreadAction, ThreadRow};
use argus_core::services::{ServiceAction, StartType};

use crate::settings::{SelectedAdapter, Settings, Theme};

/// Visual tone & button layout for modal confirmation dialogs requested by
/// pre-window application flows (such as installer preflight prompts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    YesNoWarningDefaultNo,
    RetryCancelWarning,
}

/// Port for showing synchronous modal confirmation prompts on a host window.
pub trait DialogPromptPort {
    /// Returns `true` when the positive/affirmative button (`Yes` / `Retry`) was selected.
    fn confirm(&self, owner_window: usize, title: &str, message: &str, kind: PromptKind) -> bool;
}

/// Port for applying renderer graphics configuration and enumerating adapters.
pub trait GraphicsPort: Send + Sync {
    fn apply(&self, settings: &Settings);
    fn list_adapters(&self, refresh: bool) -> Vec<SelectedAdapter>;
}

/// Port for desktop shell integration, URL/folder opening, file dialogs, and
/// main-window/tray visual synchronization.
pub trait ShellPort: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn open_folder(&self, dir: &Path) -> Result<(), String>;
    fn reveal_in_explorer(&self, path: &str) -> Result<(), String>;
    fn open_services_console(&self) -> Result<(), String>;
    fn pick_path(&self, folder: bool, task: Option<bool>) -> Option<String>;
    fn apply_language(&self);
    fn apply_theme(&self, theme: Theme);
    fn apply_tray(&self, settings: &Settings);
    fn show_main(&self);
    fn quit(&self);
    fn windows_system_pointer_ignored(&self) -> bool;
}

/// Operations that may be routed to the privileged background service when the
/// current process lacks administrator rights.
#[derive(Debug, Clone, PartialEq)]
pub enum PrivilegedOperation {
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
    ControlService {
        name: String,
        action: ServiceAction,
    },
    ServiceStartType {
        name: String,
        start_type: StartType,
    },
    DeleteService {
        name: String,
    },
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

/// Reply returned by a privileged service execution.
#[derive(Debug, Clone)]
pub enum PrivilegedReply {
    Done,
    Priority(Priority),
    Scheduling(Box<SchedulingState>),
    Threads(Vec<ThreadRow>),
    WaitChains(Box<WaitChainReport>),
    ProcessModules(Vec<ProcessModule>),
    MemoryMap(Box<MemoryMapReport>),
    ReclaimedBytes(u64),
    MemoryClean(Box<MemoryCleanReport>),
    CpuSets(Vec<u32>),
    DpcSnapshot(Box<DpcSnapshot>),
    DpcModules(Vec<DpcModule>),
    DpcTweaks(Vec<DpcTweakState>),
    DpcTweakReport(Box<DpcTweakReport>),
    Error(ActionError),
}

/// Routing outcome returned by [`PrivilegeRouter::route`].
#[derive(Debug, Clone)]
pub enum PrivilegedRoute {
    Absent,
    Outdated,
    Replied(Box<PrivilegedReply>),
}

/// Port abstracting privilege escalation routing, service identity/driver setup,
/// and privileged handle scans.
pub trait PrivilegeRouter: Send + Sync {
    fn is_own_service(&self, name: &str) -> bool;
    fn validate_operation(&self, op: &PrivilegedOperation) -> Result<(), ActionError>;
    fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String>;
    fn ensure_kernel_sensors_ready(&self) -> Result<(), String>;
    fn kernel_sensors_diagnostic_status(&self) -> String;
    fn find_handle_lockers(&self, paths: Vec<String>) -> HandleReport;
}
