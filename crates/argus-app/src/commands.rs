//! Application command use-cases orchestrated over core state and host ports.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use argus_core::actions;
use argus_core::actions::{ActionError, IoPriority, MemoryPriority, Priority, TreeKillReport};
#[cfg(windows)]
use argus_core::app_windows;
use argus_core::app_windows::WindowAction;
#[cfg(windows)]
use argus_core::connections;
use argus_core::connections::Connection;
use argus_core::details::{self, ProcessDetails};
use argus_core::dpc::{DpcModule, DpcThresholds};
use argus_core::dpc_tweaks::{DpcTweakReport, DpcTweakState, DpcTweakTargets};
#[cfg(windows)]
use argus_core::filelock;
use argus_core::filelock::LockReport;
use argus_core::history::{self, HistoryUsage};
use argus_core::i18n::Locale;
use argus_core::inspect::{
    self, MemoryMapReport, ProcessFileReport, ProcessHandleReport, ProcessModule, WaitChainReport,
};
use argus_core::process::ProcessRow;
use argus_core::rules::{
    GovernanceEvent, LaunchAction, MemoryGuardConfig, MemoryGuardStats, ProBalanceConfig,
    ProBalanceStats, ProcessRule, RuleStats,
};
use argus_core::scheduling::{
    self, CpuTopology, SchedulingChange, SchedulingState, ThreadAction, ThreadRow,
};
use argus_core::services::{ServiceAction, ServiceCatalog, ServiceInfo, StartType};
#[cfg(windows)]
use argus_core::startup;
use argus_core::startup::StartupItem;
use argus_core::xlst::{self, XlstStatus};
use argus_core::{ProcessBirthMs, tr};

use crate::config::BuildKind;
use crate::dpc::{DpcPoll, DpcSession, DpcSessionState};
use crate::explorer::{self, RestartError};
use crate::ports::{
    GraphicsPort, PrivilegeRouter, PrivilegedOperation, PrivilegedReply, PrivilegedRoute, ShellPort,
};
use crate::sampler::{ClearHistoryError, Control, Sampler, StorageController};
use crate::settings::{
    BACKGROUND_INTERVALS, DEFAULT_GAMEMODE_HOTKEY, GOVERNOR_INTERVALS, Governor, GovernorProfile,
    GraphicsAdapter, HistoryOptionsPatch, Language, PROFILE_COUNT, SettingsStore, Theme, TrayIcon,
};
use crate::tasks::TaskError;

static OUTDATED_LOGGED: AtomicBool = AtomicBool::new(false);
static SENSOR_CHANGE: AtomicBool = AtomicBool::new(false);

/// Application-layer failure independent of UI-only errors (such as hotkeys or updater transport).
#[derive(Debug, Clone)]
pub enum AppActionError {
    Action(ActionError),
    ServiceOutdated,
    AccessDeniedPrivileged,
    Task(TaskError),
    Restart(RestartError),
    Message(String),
}

impl From<ActionError> for AppActionError {
    fn from(error: ActionError) -> Self {
        Self::Action(error)
    }
}

impl From<TaskError> for AppActionError {
    fn from(error: TaskError) -> Self {
        Self::Task(error)
    }
}

impl From<RestartError> for AppActionError {
    fn from(error: RestartError) -> Self {
        Self::Restart(error)
    }
}

impl From<String> for AppActionError {
    fn from(error: String) -> Self {
        Self::Message(error)
    }
}

impl AppActionError {
    pub fn diagnostic(&self) -> Cow<'static, str> {
        match self {
            Self::Action(error) => error.diagnostic(),
            Self::ServiceOutdated => "privileged service protocol incompatible".into(),
            Self::AccessDeniedPrivileged => "access denied with administrator rights".into(),
            Self::Task(error) => format!("task error {:?} ({})", error.kind, error.code).into(),
            Self::Restart(_) => "explorer restart error".into(),
            Self::Message(message) => argus_core::diagnostics::failure(message),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// The release version, for comparisons.
    pub version: &'static str,
    /// The version shown: a build that is not of a release adds its commit
    /// (`build-support/build-version.rs`).
    pub build: &'static str,
    pub build_kind: BuildKind,
    pub windows: Option<&'static str>,
    pub elevated: bool,
    /// Relaunched by the installer of an update.
    pub updated: bool,
    /// Started by the task manager replacement: the system may be struggling,
    /// so the UI holds back what is not urgent.
    pub task_manager: bool,
    /// The standalone exe of a release or test build, which the interface
    /// tells what it lacks beside the installed version. Not a development
    /// build: it is no download either.
    pub portable: bool,
    /// Whether embedded PawnIO CPU/board sensor modules support this target.
    pub kernel_sensors_supported: bool,
}

/// What deleting a service came to: gone, or `pending` until it has
/// stopped and every handle to it is closed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceDeletion {
    pub pending: bool,
}

/// What the history keeps, and where: the settings show the folder and
/// whether it is the default one.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryUsageView {
    #[serde(flatten)]
    pub usage: HistoryUsage,
    pub dir: String,
    pub default_dir: String,
    pub custom: bool,
}

pub struct HistoryLocation<'a> {
    pub path: &'a RwLock<PathBuf>,
    pub default: &'a Path,
    pub recording_allowed: bool,
}

impl HistoryLocation<'_> {
    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, PathBuf> {
        self.path.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn write(&self) -> std::sync::RwLockWriteGuard<'_, PathBuf> {
        self.path.write().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn desktop_shell() -> Option<explorer::Identity> {
    explorer::current()
}

pub fn restart_explorer(pid: u32, create_time: i64) -> Result<(), RestartError> {
    explorer::restart(pid, ProcessBirthMs::from_raw(create_time))
}

pub fn set_interval(sampler: &Sampler, ms: u64) {
    let ms = ms.clamp(250, 10_000);
    sampler.send(Control::SetInterval(Duration::from_millis(ms)));
}

pub fn set_paused(sampler: &Sampler, paused: bool) {
    sampler.send(Control::SetPaused(paused));
}

pub fn set_extra_counters(sampler: &Sampler, rows: argus_core::ExtraCounters, fill: bool) {
    sampler.send(Control::SetExtraCounters { rows, fill });
}

pub fn process_details(pid: u32, path: Option<String>) -> ProcessDetails {
    #[cfg(windows)]
    {
        details::query(pid, path.as_deref())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, path);
        let _ = details::ProcessDetails::default();
        ProcessDetails::default()
    }
}

pub fn sign_out_user(
    sampler: &Sampler,
    user: String,
    domain: String,
    sessions: Vec<u32>,
) -> Result<(), AppActionError> {
    #[cfg(windows)]
    let raw = argus_core::sessions::sign_out(&user, &domain, &sessions);
    #[cfg(not(windows))]
    let raw = {
        let _ = (user, domain, sessions);
        unsupported()
    };
    let result = action_result("sign out user", "local", raw.map_err(AppActionError::from));
    sampler.send(Control::Refresh);
    result
}

/// A denial with administrator rights in hand: the target guards itself.
pub fn guarded<T>(
    with_rights: bool,
    result: Result<T, AppActionError>,
) -> Result<T, AppActionError> {
    result.map_err(|e| match e {
        AppActionError::Action(ActionError::AccessDenied) if with_rights => {
            AppActionError::AccessDeniedPrivileged
        }
        e => e,
    })
}

pub fn action_result<T>(
    operation: &'static str,
    source: &'static str,
    result: Result<T, AppActionError>,
) -> Result<T, AppActionError> {
    if let Err(error) = &result {
        argus_core::diagnostics::warn(
            operation,
            format!("source={source}; {}", error.diagnostic()),
        );
    }
    result
}

/// What an operation comes to once the service has `routed` it.
pub fn settle<T>(
    routed: PrivilegedRoute,
    replied: impl FnOnce(PrivilegedReply) -> Option<T>,
    local: impl FnOnce() -> Result<T, ActionError>,
) -> Result<T, AppActionError> {
    match routed {
        PrivilegedRoute::Absent => local().map_err(AppActionError::from),
        PrivilegedRoute::Outdated => {
            if !OUTDATED_LOGGED.swap(true, Ordering::Relaxed) {
                log::warn!("privileged service: incompatible protocol; acting with own rights");
            }
            outdated(local())
        }
        PrivilegedRoute::Replied(reply) => match *reply {
            PrivilegedReply::Error(e) => Err(AppActionError::from(e)),
            reply => replied(reply)
                .ok_or_else(|| AppActionError::Action(ActionError::Os(tr!("host.serviceReply")))),
        },
    }
}

/// The outdated service refused the operation without running it, so it ran
/// here: where Argus's own rights fall short, updating the service helps, and
/// the UI offers it.
fn outdated<T>(result: Result<T, ActionError>) -> Result<T, AppActionError> {
    result.map_err(|e| match e {
        ActionError::AccessDenied => AppActionError::ServiceOutdated,
        e => AppActionError::from(e),
    })
}

pub fn done(reply: PrivilegedReply) -> Option<()> {
    matches!(reply, PrivilegedReply::Done).then_some(())
}

fn operation_name(operation: &PrivilegedOperation) -> &'static str {
    match operation {
        PrivilegedOperation::Terminate { .. } => "terminate process",
        PrivilegedOperation::Priority { .. } => "set process priority",
        PrivilegedOperation::Efficiency { .. } => "set process efficiency",
        PrivilegedOperation::IoPriority { .. } => "set process I/O priority",
        PrivilegedOperation::MemoryPriority { .. } => "set process memory priority",
        PrivilegedOperation::Suspend { .. } | PrivilegedOperation::SuspendProcess { .. } => {
            "suspend or resume process"
        }
        PrivilegedOperation::SchedulingState { .. } => "query process scheduling",
        PrivilegedOperation::SetScheduling { .. } => "set process scheduling",
        PrivilegedOperation::ProcessThreads { .. } => "list process threads",
        PrivilegedOperation::WaitChains { .. } => "inspect process wait chains",
        PrivilegedOperation::ProcessModules { .. } => "list process modules",
        PrivilegedOperation::ProcessMemoryMap { .. } => "inspect process memory map",
        PrivilegedOperation::TrimWorkingSet { .. } => "trim process working set",
        PrivilegedOperation::CleanMemory { .. } => "clean system memory",
        PrivilegedOperation::SyncBlockedPrograms { .. } => "sync blocked programs",
        PrivilegedOperation::ThreadCpuSets { .. } => "query thread CPU sets",
        PrivilegedOperation::ThreadAction { .. } => "control process thread",
        PrivilegedOperation::DpcStart { .. } => "start DPC monitor",
        PrivilegedOperation::DpcStop => "stop DPC monitor",
        PrivilegedOperation::DpcSetThresholds { .. } => "set DPC thresholds",
        PrivilegedOperation::DpcClearEvents => "clear DPC events",
        PrivilegedOperation::DpcPoll => "poll DPC monitor",
        PrivilegedOperation::DpcModules => "list DPC kernel modules",
        PrivilegedOperation::DpcTweaksStatus => "query DPC latency tweaks",
        PrivilegedOperation::ApplyDpcTweaks { .. } => "apply DPC latency tweaks",
        PrivilegedOperation::RevertDpcTweaks => "revert DPC latency tweaks",
        PrivilegedOperation::ControlService { .. } => "control Windows service",
        PrivilegedOperation::ServiceStartType { .. } => "set service start type",
        PrivilegedOperation::DeleteService { .. } => "delete Windows service",
        PrivilegedOperation::ServiceStartTypeRegistry { .. } => {
            "set packaged service start type in registry"
        }
        PrivilegedOperation::CloseConnection { .. } => "close TCP connection",
        PrivilegedOperation::SetStartupEnabled { enabled: true, .. } => "enable startup item",
        PrivilegedOperation::SetStartupEnabled { enabled: false, .. } => "disable startup item",
        PrivilegedOperation::DeleteStartupItem { .. } => "delete startup item",
    }
}

/// Runs `operation` through [`PrivilegeRouter`] when not elevated, else `local`
/// with Argus's own rights.
pub fn privileged<T>(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    operation: PrivilegedOperation,
    replied: impl FnOnce(PrivilegedReply) -> Option<T>,
    local: impl FnOnce() -> Result<T, ActionError>,
) -> Result<T, AppActionError> {
    let name = operation_name(&operation);
    let service = matches!(
        operation,
        PrivilegedOperation::ControlService { .. }
            | PrivilegedOperation::DeleteService { .. }
            | PrivilegedOperation::ServiceStartType { .. }
            | PrivilegedOperation::ServiceStartTypeRegistry { .. }
    );
    if elevated {
        return action_result(
            name,
            "local elevated",
            guarded(service, local().map_err(AppActionError::from)),
        );
    }
    let routed = router
        .route(&operation)
        .map_err(|e| AppActionError::Action(ActionError::Os(e)));
    let routed = action_result(name, "service routing", routed)?;
    let (source, with_rights) = match &routed {
        PrivilegedRoute::Absent => ("local fallback (no service)", false),
        PrivilegedRoute::Outdated => ("local fallback (incompatible service)", false),
        PrivilegedRoute::Replied(_) => ("privileged service", true),
    };
    let result = settle(routed, replied, local);
    action_result(name, source, guarded(service && with_rights, result))
}

/// What an action answers where nothing carries it out: never a success,
/// and the variant the interface can tell from a failed attempt.
#[cfg(not(windows))]
fn unsupported<T>() -> Result<T, ActionError> {
    Err(ActionError::UnsupportedPlatform)
}

fn terminate(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: ProcessBirthMs,
    force: bool,
) -> Result<(), AppActionError> {
    if pid == std::process::id() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    explorer::check_termination(pid).map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        PrivilegedOperation::Terminate { pid, create_time },
        done,
        || {
            #[cfg(windows)]
            {
                actions::terminate(pid, create_time, force)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, force);
                unsupported()
            }
        },
    )
}

pub fn kill_process(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    force: bool,
) -> Result<(), AppActionError> {
    let result = terminate(
        elevated,
        router,
        pid,
        ProcessBirthMs::from_raw(create_time),
        force,
    );
    sampler.send(Control::Refresh);
    result
}

pub fn kill_process_tree(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<TreeKillReport, AppActionError> {
    explorer::check_termination(pid).map_err(AppActionError::from)?;
    #[cfg(windows)]
    let result = actions::terminate_tree_with(
        pid,
        ProcessBirthMs::from_raw(create_time),
        |pid, created| terminate(elevated, router, pid, created, false),
        |err| {
            (
                matches!(err, AppActionError::Action(ActionError::CriticalityUnknown)),
                matches!(err, AppActionError::ServiceOutdated),
            )
        },
    );
    #[cfg(not(windows))]
    let result = {
        let _ = (elevated, router, pid, create_time);
        unsupported().map_err(AppActionError::from)
    };
    sampler.send(Control::Refresh);
    result
}

pub fn set_priority(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    priority: Priority,
) -> Result<Priority, AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::Priority {
            pid,
            create_time,
            priority,
        },
        |reply| match reply {
            PrivilegedReply::Priority(p) => Some(p),
            _ => None,
        },
        || {
            #[cfg(windows)]
            {
                actions::set_priority(pid, create_time, priority)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, priority);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_efficiency_mode(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    on: bool,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::Efficiency {
            pid,
            create_time,
            on,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_efficiency_mode(pid, create_time, on)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, on);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_io_priority(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    priority: IoPriority,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::IoPriority {
            pid,
            create_time,
            priority,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_io_priority(pid, create_time, priority).map(|_| ())
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, priority);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_memory_priority(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    priority: MemoryPriority,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::MemoryPriority {
            pid,
            create_time,
            priority,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_memory_priority(pid, create_time, priority).map(|_| ())
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, priority);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_suspended(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    suspend: bool,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::Suspend {
            pid,
            create_time,
            suspend,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_suspended(pid, create_time, suspend)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, suspend);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn create_dump(elevated: bool, pid: u32, create_time: i64) -> Result<String, AppActionError> {
    #[cfg(windows)]
    {
        action_result(
            "create memory dump",
            if elevated { "local elevated" } else { "local" },
            guarded(
                elevated,
                argus_core::dump::create(pid, ProcessBirthMs::from_raw(create_time))
                    .map_err(AppActionError::from),
            ),
        )
        .map(|path| path.to_string_lossy().into_owned())
    }
    #[cfg(not(windows))]
    {
        let _ = (elevated, pid, create_time);
        unsupported().map_err(AppActionError::from)
    }
}

pub fn registered_debugger() -> Option<String> {
    #[cfg(windows)]
    {
        argus_core::debugger::registered()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn debug_process(elevated: bool, pid: u32, create_time: i64) -> Result<(), AppActionError> {
    #[cfg(windows)]
    {
        action_result(
            "debug process",
            if elevated { "local elevated" } else { "local" },
            guarded(
                elevated,
                argus_core::debugger::attach(pid, ProcessBirthMs::from_raw(create_time))
                    .map_err(AppActionError::from),
            ),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (elevated, pid, create_time);
        unsupported().map_err(AppActionError::from)
    }
}

pub fn control_process_window(
    elevated: bool,
    sampler: &Sampler,
    shell: &dyn ShellPort,
    pid: u32,
    create_time: i64,
    action: WindowAction,
) -> Result<(), AppActionError> {
    if shell.windows_system_pointer_ignored() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    #[cfg(windows)]
    let raw = app_windows::control(pid, ProcessBirthMs::from_raw(create_time), action);
    #[cfg(not(windows))]
    let raw = {
        let _ = (pid, create_time);
        unsupported()
    };
    let result = action_result(
        "control process window",
        if elevated { "local elevated" } else { "local" },
        guarded(elevated, raw.map_err(AppActionError::from)),
    );
    if result.is_ok() && action == WindowAction::Close {
        sampler.send(Control::Refresh);
    }
    result
}

pub fn reveal_in_explorer(shell: &dyn ShellPort, path: String) -> Result<(), String> {
    shell.reveal_in_explorer(&path)
}

pub fn set_language(
    store: &SettingsStore,
    shell: &dyn ShellPort,
    language: Language,
    apply_catalog: impl FnOnce(Locale),
) -> Result<(), String> {
    store
        .update(|s| s.language = language)
        .map_err(|e| e.to_string())?;
    apply_catalog(language.resolve());
    shell.apply_language();
    Ok(())
}

pub fn set_theme(store: &SettingsStore, shell: &dyn ShellPort, theme: Theme) -> Result<(), String> {
    store
        .update(|s| s.theme = theme)
        .map_err(|e| e.to_string())?;
    shell.apply_theme(theme);
    Ok(())
}

pub fn complete_onboarding(store: &SettingsStore, version: u32) -> Result<(), String> {
    store
        .update(|s| s.onboarding = s.onboarding.max(version))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_whats_new(store: &SettingsStore, enabled: bool) -> Result<(), String> {
    store
        .update(|s| s.whats_new = enabled)
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_update_notify(store: &SettingsStore, enabled: bool) -> Result<(), String> {
    store
        .update(|s| s.update_notify = enabled)
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_hardware_acceleration(
    store: &SettingsStore,
    graphics: &dyn GraphicsPort,
    enabled: bool,
) -> Result<(), String> {
    let updated = store
        .update(|s| s.hardware_acceleration = enabled)
        .map_err(|e| e.to_string())?;
    log::info!("hardware acceleration set; enabled={enabled}");
    graphics.apply(&updated);
    Ok(())
}

pub fn set_graphics_adapter(
    store: &SettingsStore,
    graphics: &dyn GraphicsPort,
    adapter: GraphicsAdapter,
    log_id: &str,
) -> Result<(), String> {
    let updated = store
        .update(|s| s.graphics_adapter = adapter)
        .map_err(|e| e.to_string())?;
    log::info!("graphics adapter set; adapter={log_id}");
    graphics.apply(&updated);
    Ok(())
}

pub fn note_version_seen(store: &SettingsStore, version: &str) -> Result<(), String> {
    if store.get().seen_version != version {
        store
            .update(|s| s.seen_version = version.into())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_close_to_tray(store: &SettingsStore, value: bool) -> Result<(), String> {
    store
        .update(|s| s.close_to_tray = value)
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_tray(
    store: &SettingsStore,
    shell: &dyn ShellPort,
    icon: Option<TrayIcon>,
    visible: Option<bool>,
) -> Result<(), String> {
    let saved = store
        .update(|s| {
            if let Some(visible) = visible {
                s.tray_visible = visible;
            }
            if let Some(icon) = icon {
                s.tray_icon = icon;
            }
        })
        .map_err(|e| e.to_string())?;
    shell.apply_tray(&saved);
    Ok(())
}

pub fn set_background_intervals(
    store: &SettingsStore,
    sampler: &Sampler,
    minimized: u64,
    tray: u64,
) -> Result<(), String> {
    if !BACKGROUND_INTERVALS.contains(&minimized)
        || (!BACKGROUND_INTERVALS.contains(&tray) && !GOVERNOR_INTERVALS.contains(&tray))
    {
        return Err(tr!("host.invalidInterval"));
    }
    let saved = store
        .update(|s| {
            s.minimized_interval = minimized;
            s.tray_interval = tray;
        })
        .map_err(|e| e.to_string())?;
    sampler.send(saved.background_intervals());
    Ok(())
}

pub fn set_rules(
    store: &SettingsStore,
    sampler: &Sampler,
    rules: Vec<ProcessRule>,
    apply_rules: impl FnOnce(Vec<ProcessRule>),
) -> Result<(), String> {
    store
        .update(|s| s.governor.active_mut().rules = rules.clone())
        .map_err(|e| e.to_string())?;
    apply_rules(rules);
    sampler.send(Control::Refresh);
    Ok(())
}

// ---- Governor, Scheduling & DPC -------------------------------------------------

fn default_gamemode_hotkey_str() -> &'static str {
    DEFAULT_GAMEMODE_HOTKEY
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GovernorStateView<E> {
    #[serde(flatten)]
    pub settings: Governor,
    /// Single source of truth from `Settings::tray_interval`.
    pub tray_refresh_ms: u64,
    pub gamemode_active: bool,
    pub stats: HashMap<String, RuleStats>,
    pub probalance_stats: ProBalanceStats,
    pub memory_guard_stats: MemoryGuardStats,
    pub events: Vec<GovernanceEvent>,
    pub xlst: XlstStatus,
    pub gamemode_hotkey_error: Option<E>,
    #[serde(skip_deserializing, default = "default_gamemode_hotkey_str")]
    pub default_gamemode_hotkey: &'static str,
}

impl<E> Default for GovernorStateView<E> {
    fn default() -> Self {
        Self {
            settings: Governor::default(),
            tray_refresh_ms: crate::settings::DEFAULT_BACKGROUND_INTERVAL,
            gamemode_active: false,
            stats: HashMap::new(),
            probalance_stats: ProBalanceStats::default(),
            memory_guard_stats: MemoryGuardStats::default(),
            events: Vec::new(),
            xlst: XlstStatus::default(),
            gamemode_hotkey_error: None,
            default_gamemode_hotkey: DEFAULT_GAMEMODE_HOTKEY,
        }
    }
}

pub fn governor_state_view<E>(
    store: &SettingsStore,
    gamemode_active: bool,
    stats: HashMap<String, RuleStats>,
    probalance_stats: ProBalanceStats,
    gamemode_hotkey_error: Option<E>,
) -> GovernorStateView<E> {
    governor_state_view_full(
        store,
        gamemode_active,
        stats,
        probalance_stats,
        MemoryGuardStats::default(),
        Vec::new(),
        XlstStatus::default(),
        gamemode_hotkey_error,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn governor_state_view_full<E>(
    store: &SettingsStore,
    gamemode_active: bool,
    stats: HashMap<String, RuleStats>,
    probalance_stats: ProBalanceStats,
    memory_guard_stats: MemoryGuardStats,
    events: Vec<GovernanceEvent>,
    xlst: XlstStatus,
    gamemode_hotkey_error: Option<E>,
) -> GovernorStateView<E> {
    let saved = store.get();
    GovernorStateView {
        settings: saved.governor,
        tray_refresh_ms: saved.tray_interval,
        gamemode_active,
        stats,
        probalance_stats,
        memory_guard_stats,
        events,
        xlst,
        gamemode_hotkey_error,
        default_gamemode_hotkey: DEFAULT_GAMEMODE_HOTKEY,
    }
}

pub fn set_governor_profile(
    store: &SettingsStore,
    sampler: &Sampler,
    profile: usize,
    gamemode_active: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig),
) -> Result<(), String> {
    if profile >= PROFILE_COUNT {
        return Err(tr!("app.invalidRequest"));
    }
    let saved = store
        .update(|s| s.governor.active_profile = profile)
        .map_err(|e| e.to_string())?;
    sync_runner(
        saved.governor.rules(gamemode_active),
        saved.governor.probalance,
    );
    sampler.send(Control::Refresh);
    Ok(())
}

pub fn save_governor_profile(
    store: &SettingsStore,
    sampler: &Sampler,
    mut profile: GovernorProfile,
    gamemode_active: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig),
) -> Result<(), String> {
    profile.validate_and_normalize()?;
    let saved = store
        .update(|s| *s.governor.active_mut() = profile)
        .map_err(|e| e.to_string())?;
    sync_runner(
        saved.governor.rules(gamemode_active),
        saved.governor.probalance,
    );
    sampler.send(Control::Refresh);
    Ok(())
}

pub fn set_governor_intervals(
    store: &SettingsStore,
    sampler: &Sampler,
    gui_refresh_ms: u64,
    tray_refresh_ms: u64,
) -> Result<(), String> {
    if !GOVERNOR_INTERVALS.contains(&gui_refresh_ms)
        || !GOVERNOR_INTERVALS.contains(&tray_refresh_ms)
    {
        return Err(tr!("host.invalidInterval"));
    }
    let saved = store
        .update(|s| {
            s.governor.gui_refresh_ms = gui_refresh_ms;
            s.tray_interval = tray_refresh_ms;
        })
        .map_err(|e| e.to_string())?;
    sampler.send(saved.background_intervals());
    Ok(())
}

pub fn export_governor_profile(store: &SettingsStore, path: &Path) -> Result<(), String> {
    let profile = store.get().governor.active().clone();
    let bytes = serde_json::to_vec_pretty(&profile).map_err(|e| e.to_string())?;
    crate::settings::write_atomic(path, &bytes).map_err(|e| e.to_string())
}

pub fn import_governor_profile(
    store: &SettingsStore,
    sampler: &Sampler,
    path: &Path,
    gamemode_active: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig),
) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err(tr!("app.invalidRequest"));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut profile: GovernorProfile = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    profile.validate_and_normalize()?;
    save_governor_profile(store, sampler, profile, gamemode_active, sync_runner)
}

pub fn set_gamemode_actions(
    store: &SettingsStore,
    on_enable: Vec<LaunchAction>,
    on_disable: Vec<LaunchAction>,
) -> Result<(), String> {
    if on_enable.len() > 64 || on_disable.len() > 64 {
        return Err(tr!("app.invalidRequest"));
    }
    store
        .update(|s| {
            s.governor.gamemode.on_enable = on_enable;
            s.governor.gamemode.on_disable = on_disable;
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_probalance_config(
    store: &SettingsStore,
    sampler: &Sampler,
    mut config: ProBalanceConfig,
    gamemode_active: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig),
) -> Result<(), String> {
    config.normalize();
    let saved = store
        .update(|s| s.governor.probalance = config)
        .map_err(|e| e.to_string())?;
    sync_runner(
        saved.governor.rules(gamemode_active),
        saved.governor.probalance,
    );
    sampler.send(Control::Refresh);
    Ok(())
}

pub fn set_memory_guard_config(
    store: &SettingsStore,
    sampler: &Sampler,
    mut config: MemoryGuardConfig,
    gamemode_active: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig, MemoryGuardConfig, bool),
) -> Result<(), String> {
    config.normalize();
    let saved = store
        .update(|s| s.governor.memory_guard = config)
        .map_err(|e| e.to_string())?;
    sync_runner(
        saved.governor.rules(gamemode_active),
        saved.governor.probalance,
        saved.governor.memory_guard,
        saved.governor.dry_run,
    );
    sampler.send(Control::Refresh);
    Ok(())
}

pub fn sync_blocked_programs(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    blocked: Vec<String>,
    active: bool,
) -> Result<(), AppActionError> {
    let normalized = if blocked.is_empty() {
        Vec::new()
    } else {
        argus_core::block::normalize_blocked_list(&blocked).map_err(AppActionError::from)?
    };
    let local_blocked = normalized.clone();
    privileged(
        elevated,
        router,
        PrivilegedOperation::SyncBlockedPrograms {
            blocked: normalized,
            active,
        },
        done,
        || {
            let exe = std::env::current_exe().map_err(|e| ActionError::Os(e.to_string()))?;
            argus_core::block::sync_blocked_programs(&local_blocked, &exe, active)
        },
    )
}

pub fn set_governor_dry_run(
    elevated: bool,
    store: &SettingsStore,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    dry_run: bool,
    gamemode_active: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig, MemoryGuardConfig, bool),
) -> Result<(), String> {
    let saved = store
        .update(|s| s.governor.dry_run = dry_run)
        .map_err(|e| e.to_string())?;
    sync_runner(
        saved.governor.rules(gamemode_active),
        saved.governor.probalance,
        saved.governor.memory_guard,
        saved.governor.dry_run,
    );
    // Clean up IFEO blocks when entering dry_run (`active = false`), or re-apply when leaving it.
    if !saved.governor.blocked_programs.is_empty() || dry_run {
        let _ = sync_blocked_programs(
            elevated,
            router,
            saved.governor.blocked_programs.clone(),
            !dry_run,
        );
    }
    sampler.send(Control::Refresh);
    Ok(())
}

pub fn set_blocked_programs(
    elevated: bool,
    store: &SettingsStore,
    router: &dyn PrivilegeRouter,
    blocked: Vec<String>,
) -> Result<(), AppActionError> {
    let normalized = argus_core::block::normalize_blocked_list(&blocked)?;
    let dry_run = store.get().governor.dry_run;
    sync_blocked_programs(elevated, router, normalized.clone(), !dry_run)?;
    store
        .update(|s| s.governor.blocked_programs = normalized)
        .map_err(|e| AppActionError::Message(e.to_string()))?;
    Ok(())
}

pub fn governance_events(
    runner: &argus_service::RuleRunner,
    from: Option<i64>,
    to: Option<i64>,
) -> Vec<GovernanceEvent> {
    runner.events_in_range(from, to)
}

pub fn clear_governance_events(runner: &argus_service::RuleRunner) {
    runner.clear_events();
}

pub fn xlst_status(processes: &[ProcessRow]) -> XlstStatus {
    xlst::inspect_xlst(processes)
}

pub fn xlst_open_main() -> Result<(), AppActionError> {
    action_result(
        "open XLST-ACE main window",
        "local",
        xlst::open_main().map_err(AppActionError::from),
    )
}

pub fn xlst_open_gamemode() -> Result<(), AppActionError> {
    action_result(
        "open XLST-ACE GameMode window",
        "local",
        xlst::open_gamemode().map_err(AppActionError::from),
    )
}

pub fn xlst_clean_memory() -> Result<(), AppActionError> {
    action_result(
        "trigger XLST-ACE memory clean",
        "local",
        xlst::trigger_clean_memory().map_err(AppActionError::from),
    )
}

/// Switches Game Mode ON or OFF, updating active scheduling rules (which
/// automatically restores `OriginalProcessState` on exit) and running any
/// configured `on_enable` / `on_disable` launch actions. Returns any launch errors.
pub fn apply_gamemode_transition(
    store: &SettingsStore,
    sampler: &Sampler,
    gamemode_flag: &AtomicBool,
    enabled: bool,
    sync_runner: impl FnOnce(Vec<ProcessRule>, ProBalanceConfig),
) -> Vec<String> {
    let previous = gamemode_flag.swap(enabled, Ordering::AcqRel);
    let mut errors = Vec::new();
    if previous != enabled {
        let saved = store.get();
        sync_runner(saved.governor.rules(enabled), saved.governor.probalance);
        sampler.send(Control::Refresh);
        let actions = if enabled {
            saved.governor.gamemode.on_enable
        } else {
            saved.governor.gamemode.on_disable
        };
        for action in actions {
            if let Err(error) = argus_core::rules::launch_action(&action) {
                argus_core::diagnostics::warn(
                    "game mode launch action",
                    argus_core::diagnostics::io(&error),
                );
                errors.push(error.to_string());
            }
        }
    }
    errors
}

pub fn cpu_topology() -> CpuTopology {
    scheduling::topology()
}

pub fn scheduling_state(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> SchedulingState {
    let birth = ProcessBirthMs::from_raw(create_time);
    if !elevated
        && let Ok(PrivilegedRoute::Replied(reply)) =
            router.route(&PrivilegedOperation::SchedulingState {
                pid,
                create_time: birth,
            })
        && let PrivilegedReply::Scheduling(state) = *reply
    {
        return *state;
    }
    scheduling::query(pid, birth)
}

pub fn set_scheduling(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    change: SchedulingChange,
) -> Result<(), AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    let local_change = change.clone();
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::SetScheduling {
            pid,
            create_time: birth,
            change,
        },
        done,
        || scheduling::apply_change(&local_change, pid, birth),
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_process_suspension(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    resume: bool,
    tree: bool,
) -> Result<(), AppActionError> {
    if !resume && pid == std::process::id() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    let birth = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::SuspendProcess {
            pid,
            create_time: birth,
            resume,
            tree,
        },
        done,
        || match (resume, tree) {
            (false, false) => scheduling::suspend(pid, birth),
            (true, false) => scheduling::resume(pid, birth),
            (false, true) => scheduling::suspend_tree(pid, birth),
            (true, true) => scheduling::resume_tree(pid, birth),
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn process_threads(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<Vec<ThreadRow>, AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    privileged(
        elevated,
        router,
        PrivilegedOperation::ProcessThreads {
            pid,
            create_time: birth,
        },
        |reply| match reply {
            PrivilegedReply::Threads(rows) => Some(rows),
            _ => None,
        },
        || scheduling::threads(pid, birth),
    )
}

pub fn wait_chains(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<WaitChainReport, AppActionError> {
    if pid <= 4 || pid == std::process::id() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    let birth = ProcessBirthMs::from_raw(create_time);
    privileged(
        elevated,
        router,
        PrivilegedOperation::WaitChains {
            pid,
            create_time: birth,
        },
        |reply| match reply {
            PrivilegedReply::WaitChains(report) => Some(*report),
            _ => None,
        },
        || inspect::wait_chains(pid, birth),
    )
}

pub fn process_modules(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<Vec<ProcessModule>, AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    privileged(
        elevated,
        router,
        PrivilegedOperation::ProcessModules {
            pid,
            create_time: birth,
        },
        |reply| match reply {
            PrivilegedReply::ProcessModules(modules) => Some(modules),
            _ => None,
        },
        || inspect::process_modules(pid, birth),
    )
}

pub fn process_memory_map(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<MemoryMapReport, AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    privileged(
        elevated,
        router,
        PrivilegedOperation::ProcessMemoryMap {
            pid,
            create_time: birth,
        },
        |reply| match reply {
            PrivilegedReply::MemoryMap(report) => Some(*report),
            _ => None,
        },
        || inspect::process_memory_map(pid, birth),
    )
}

pub fn process_handles(
    pid: u32,
    create_time: i64,
) -> Result<ProcessHandleReport, AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    Ok(inspect::process_handles(pid, birth)?)
}

pub fn process_files(pid: u32, create_time: i64) -> Result<ProcessFileReport, AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    Ok(inspect::process_files(pid, birth)?)
}

pub fn clean_memory(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    preset: argus_core::memory::MemoryCleanPreset,
    targets: argus_core::memory::MemoryCleanTargets,
) -> Result<argus_core::memory::MemoryCleanReport, AppActionError> {
    if !targets.any() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::CleanMemory { preset, targets },
        |reply| match reply {
            PrivilegedReply::MemoryClean(report) => Some(*report),
            _ => None,
        },
        || {
            #[cfg(windows)]
            {
                Ok(argus_core::memory::clean_system_memory(preset, targets))
            }
            #[cfg(not(windows))]
            {
                let _ = (preset, targets);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn dpc_tweaks_status(
    elevated: bool,
    router: &dyn PrivilegeRouter,
) -> Result<Vec<DpcTweakState>, AppActionError> {
    privileged(
        elevated,
        router,
        PrivilegedOperation::DpcTweaksStatus,
        |reply| match reply {
            PrivilegedReply::DpcTweaks(states) => Some(states),
            _ => None,
        },
        || Ok(argus_core::dpc_tweaks::dpc_tweak_states()),
    )
}

pub fn apply_dpc_tweaks(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    targets: DpcTweakTargets,
) -> Result<DpcTweakReport, AppActionError> {
    if !targets.any() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    privileged(
        elevated,
        router,
        PrivilegedOperation::ApplyDpcTweaks { targets },
        |reply| match reply {
            PrivilegedReply::DpcTweakReport(report) => Some(*report),
            _ => None,
        },
        || {
            #[cfg(windows)]
            {
                Ok(argus_core::dpc_tweaks::apply_dpc_tweaks(targets))
            }
            #[cfg(not(windows))]
            {
                let _ = targets;
                unsupported()
            }
        },
    )
}

pub fn revert_dpc_tweaks(
    elevated: bool,
    router: &dyn PrivilegeRouter,
) -> Result<DpcTweakReport, AppActionError> {
    privileged(
        elevated,
        router,
        PrivilegedOperation::RevertDpcTweaks,
        |reply| match reply {
            PrivilegedReply::DpcTweakReport(report) => Some(*report),
            _ => None,
        },
        || {
            #[cfg(windows)]
            {
                Ok(argus_core::dpc_tweaks::revert_dpc_tweaks())
            }
            #[cfg(not(windows))]
            {
                unsupported()
            }
        },
    )
}

pub fn trim_working_set(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<u64, AppActionError> {
    if pid <= 4 || pid == std::process::id() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    let birth = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::TrimWorkingSet {
            pid,
            create_time: birth,
        },
        |reply| match reply {
            PrivilegedReply::ReclaimedBytes(bytes) => Some(bytes),
            _ => None,
        },
        || {
            #[cfg(windows)]
            {
                actions::trim_working_set(pid, birth)
            }
            #[cfg(not(windows))]
            {
                let _ = birth;
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn thread_cpu_sets(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    tid: u32,
) -> Result<Vec<u32>, AppActionError> {
    let birth = ProcessBirthMs::from_raw(create_time);
    privileged(
        elevated,
        router,
        PrivilegedOperation::ThreadCpuSets {
            pid,
            create_time: birth,
            tid,
        },
        |reply| match reply {
            PrivilegedReply::CpuSets(sets) => Some(sets),
            _ => None,
        },
        || scheduling::thread_cpu_sets(pid, birth, tid),
    )
}

pub fn control_thread(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    tid: u32,
    action: ThreadAction,
) -> Result<(), AppActionError> {
    if pid == std::process::id()
        && matches!(action, ThreadAction::Suspend | ThreadAction::Terminate)
    {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    let birth = ProcessBirthMs::from_raw(create_time);
    let local_action = action.clone();
    privileged(
        elevated,
        router,
        PrivilegedOperation::ThreadAction {
            pid,
            create_time: birth,
            tid,
            action,
        },
        done,
        || scheduling::apply_thread(&local_action, pid, birth, tid),
    )
}

pub fn dpc_start(
    store: &SettingsStore,
    dpc: &DpcSession,
    router: &dyn PrivilegeRouter,
) -> DpcSessionState {
    let saved = store.get();
    dpc.start(router, saved.dpc_thresholds, saved.dpc_background)
}

pub fn dpc_stop(dpc: &DpcSession, router: &dyn PrivilegeRouter) {
    dpc.stop(router);
}

pub fn dpc_poll(store: &SettingsStore, dpc: &DpcSession, router: &dyn PrivilegeRouter) -> DpcPoll {
    let saved = store.get();
    dpc.poll(router, saved.dpc_thresholds, saved.dpc_background)
}

pub fn dpc_modules(dpc: &DpcSession, router: &dyn PrivilegeRouter) -> Vec<DpcModule> {
    dpc.modules(router)
}

pub fn dpc_clear(dpc: &DpcSession, router: &dyn PrivilegeRouter) {
    dpc.clear_events(router);
}

pub fn set_dpc_thresholds(
    store: &SettingsStore,
    dpc: &DpcSession,
    router: &dyn PrivilegeRouter,
    mut thresholds: DpcThresholds,
) -> Result<(), String> {
    thresholds.normalize();
    store
        .update(|s| s.dpc_thresholds = thresholds)
        .map_err(|e| e.to_string())?;
    dpc.set_thresholds(router, thresholds);
    Ok(())
}

pub fn set_dpc_background(
    store: &SettingsStore,
    dpc: &DpcSession,
    router: &dyn PrivilegeRouter,
    enabled: bool,
) -> Result<(), String> {
    let saved = store
        .update(|s| s.dpc_background = enabled)
        .map_err(|e| e.to_string())?;
    dpc.sync_background(router, saved.dpc_thresholds, enabled);
    Ok(())
}

pub fn dpc_set_window_active(
    store: &SettingsStore,
    dpc: &DpcSession,
    router: &dyn PrivilegeRouter,
    active: bool,
) -> Option<DpcSessionState> {
    let saved = store.get();
    dpc.set_window_active(router, saved.dpc_thresholds, saved.dpc_background, active)
}

// ---- History --------------------------------------------------------------------

pub fn history_range(dir: &Path) -> Option<(i64, i64)> {
    history::range(dir)
}

pub fn history_points(
    dir: &Path,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: Vec<String>,
) -> history::HistorySeries {
    history::series(dir, from, to, bucket, origin, &keys)
}

pub fn history_events(dir: &Path, from: i64, to: i64) -> Result<history::HistoryEvents, String> {
    history::events(dir, from, to).ok_or_else(|| tr!("app.invalidRequest"))
}

pub fn history_channels(dir: &Path, from: i64, to: i64) -> Vec<history::HistoryChannel> {
    history::channels(dir, from, to)
}

pub fn history_frame(dir: &Path, ts: i64) -> Option<history::HistoryFrame> {
    history::frame(dir, ts)
}

pub fn history_table(
    dir: &Path,
    from: i64,
    to: i64,
    trend: String,
    points: usize,
) -> Result<history::HistoryTable, String> {
    if points > 4096 || !matches!(trend.as_str(), "cpu" | "mem" | "disk" | "net" | "gpu") {
        return Err(tr!("app.invalidRequest"));
    }
    Ok(history::table(dir, from, to, &trend, points))
}

pub fn history_usage(store: &SettingsStore, location: &HistoryLocation<'_>) -> HistoryUsageView {
    let path = location.read().clone();
    HistoryUsageView {
        usage: history::usage_with(&path, store.get().history_options()),
        dir: path.display().to_string(),
        default_dir: location.default.display().to_string(),
        custom: path != location.default,
    }
}

/// Typed failure for process-watch commands before desktop catalog translation.
#[derive(Debug)]
pub enum WatchCommandError {
    Unavailable,
    Watch(argus_core::watch::WatchError),
}

/// Typed failure for history settings and storage commands before desktop
/// catalog translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryCommandError {
    InvalidRequest,
    SamplerStalled,
    Save,
    Directory,
    Move,
    Open,
    Clear,
}

pub fn watch_process(
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    action: argus_core::watch::WatchAction,
) -> Result<Option<argus_core::watch::WatchView>, WatchCommandError> {
    let history_dir = location.read();
    let (tx, rx) = std::sync::mpsc::channel();
    sampler.send(Control::Watch(history_dir.clone(), action, tx));
    let result = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| WatchCommandError::Unavailable)?;
    drop(history_dir);
    result.map_err(WatchCommandError::Watch)
}

#[allow(clippy::too_many_arguments)]
pub fn watch_points(
    dir: &Path,
    pid: u32,
    create_time: i64,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: Vec<String>,
) -> Result<history::HistorySeries, WatchCommandError> {
    let query = argus_core::watch::SeriesQuery {
        pid,
        create_time: ProcessBirthMs::from_raw(create_time),
        from,
        to,
        bucket,
        origin,
        keys,
    };
    argus_core::watch::WatchRecorder::query_series(dir, &query)
        .map_err(|_| WatchCommandError::Watch(argus_core::watch::WatchError::Missing))
}

pub fn set_history_enabled(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    enabled: bool,
) -> Result<(), String> {
    let path = location.write();
    store
        .update(|s| s.history = enabled)
        .map_err(|e| e.to_string())?;
    sampler.send(Control::SetHistoryDir(
        (enabled && location.recording_allowed).then(|| path.clone()),
    ));
    Ok(())
}

pub fn set_history_options(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    options: HistoryOptionsPatch,
) -> Result<(), HistoryCommandError> {
    if !options.valid() {
        return Err(HistoryCommandError::InvalidRequest);
    }
    let path = location.write();
    let saved = store
        .update(|s| options.apply(s))
        .map_err(|_| HistoryCommandError::Save)?;
    if location.recording_allowed {
        sampler.send(Control::SetHistoryOptions(
            path.clone(),
            saved.history_options(),
        ));
    }
    Ok(())
}

pub fn history_move(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    dir: String,
    move_records: bool,
) -> Result<(), HistoryCommandError> {
    let mut current = location.write();
    let saved = store.get();
    let requested = (!dir.is_empty()).then(|| PathBuf::from(dir));
    let destination = match &requested {
        Some(path) => path.clone(),
        None => location.default.to_path_buf(),
    };
    if destination == *current && requested.is_none() {
        store
            .update(|s| s.history_dir = None)
            .map_err(|_| HistoryCommandError::Save)?;
        return Ok(());
    }
    let destination = history::select_directory(&current, location.default, requested.as_deref())
        .map_err(|e| {
        argus_core::diagnostics::file_failure("history validate directory", &destination, &e);
        HistoryCommandError::Directory
    })?;
    StorageController::pause_history(
        sampler,
        &current,
        location.recording_allowed,
        saved.history,
        saved.history_options(),
    )
    .map_err(|_| HistoryCommandError::SamplerStalled)?;
    let requested = requested.map(|_| destination.clone());
    let mut save_failed = false;
    let save = || {
        store
            .update(|s| s.history_dir = requested)
            .inspect_err(|_| save_failed = true)
    };
    let result = if move_records {
        history::move_records(&current, &destination, save)
    } else {
        save()
    };
    if result.is_ok() {
        *current = destination;
    }
    StorageController::resume_history(
        sampler,
        &current,
        location.recording_allowed,
        saved.history,
        saved.history_options(),
        move_records || result.is_err(),
    );
    result.map_err(|e| {
        argus_core::diagnostics::file_failure("history move", &current, &e);
        if save_failed {
            HistoryCommandError::Save
        } else {
            HistoryCommandError::Move
        }
    })?;
    Ok(())
}

pub fn history_open_dir(shell: &dyn ShellPort, dir: &Path) -> Result<(), HistoryCommandError> {
    shell
        .open_folder(dir)
        .map_err(|_| HistoryCommandError::Open)
}

pub fn set_kernel_sensors(
    store: &SettingsStore,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    enabled: bool,
) -> Result<(), String> {
    if SENSOR_CHANGE.swap(true, Ordering::AcqRel) {
        return Err(tr!("sensorSetup.busy"));
    }
    struct Change;
    impl Drop for Change {
        fn drop(&mut self) {
            SENSOR_CHANGE.store(false, Ordering::Release);
        }
    }
    let _change = Change;
    if enabled {
        router.ensure_kernel_sensors_ready().inspect_err(|error| {
            argus_core::diagnostics::warn(
                "kernel sensor preparation failed",
                format!(
                    "{}; PawnIO state after failure: {}",
                    argus_core::diagnostics::failure(error),
                    router.kernel_sensors_diagnostic_status()
                ),
            );
        })?;
    }
    store
        .update(|s| s.kernel_sensors = enabled)
        .map_err(|e| e.to_string())?;
    sampler.send(Control::SetKernelSensors(enabled));
    Ok(())
}

pub fn clear_history(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
) -> Result<(), HistoryCommandError> {
    let path = location.write();
    let saved = store.get();
    StorageController::clear_history(
        sampler,
        &path,
        location.recording_allowed,
        saved.history,
        saved.history_options(),
    )
    .map_err(|err| match err {
        ClearHistoryError::SamplerStalled => HistoryCommandError::SamplerStalled,
        ClearHistoryError::Io(_) => HistoryCommandError::Clear,
    })
}

pub fn quit(shell: &dyn ShellPort) {
    shell.quit();
}

// ---- Web links & folders --------------------------------------------------------

/// The address of one of the pages the About page's repository card leads to,
/// by the name the interface gives it; `None` for any other name, so the
/// interface can only open these.
pub fn project_page(repository: &str, page: &str) -> Option<String> {
    let repository = repository.trim_end_matches('/');
    if repository.is_empty() {
        return None;
    }
    Some(match page {
        "issues" => format!("{repository}/issues/new/choose"),
        "discussions" => format!("{repository}/discussions"),
        "releases" => format!("{repository}/releases"),
        _ => return None,
    })
}

pub fn open_sensor_driver_page(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url("https://pawnio.eu/")
}

pub fn open_repository(shell: &dyn ShellPort, repository: &str) -> Result<(), String> {
    shell.open_url(repository)
}

pub fn open_upstream_repository(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url(crate::config::upstream_repository())
}

/// Opens the maintainer's own page, the one the About page links beside the
/// repository.
pub fn open_author_page(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url(crate::config::author_page())
}

pub fn open_project_page(
    shell: &dyn ShellPort,
    repository: &str,
    page: String,
) -> Result<(), String> {
    let url =
        project_page(repository, &page).ok_or_else(|| format!("unknown project page {page}"))?;
    shell.open_url(&url)
}

pub fn open_latest_release(shell: &dyn ShellPort, repository: &str) -> Result<(), String> {
    shell.open_url(&format!(
        "{}/releases/latest",
        repository.trim_end_matches('/')
    ))
}

pub fn open_log_dir(shell: &dyn ShellPort, app_log_dir: &Path) -> Result<(), String> {
    shell.open_folder(&app_log_dir.join("diagnostics"))
}

// ---- Services, Startup, Connections, File locks ---------------------------------

pub fn list_services(services: &ServiceCatalog) -> Result<Vec<ServiceInfo>, AppActionError> {
    #[cfg(windows)]
    let raw = services.list();
    #[cfg(not(windows))]
    let raw = {
        let _ = services;
        unsupported()
    };
    action_result(
        "list Windows services",
        "local",
        raw.map_err(AppActionError::from),
    )
}

pub fn control_service(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    name: String,
    action: ServiceAction,
) -> Result<(), AppActionError> {
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::ControlService {
            name: name.clone(),
            action,
        },
        |reply| {
            done(reply)?;
            services.invalidate(&name);
            Some(())
        },
        || {
            #[cfg(windows)]
            {
                services.control(&name, action)
            }
            #[cfg(not(windows))]
            {
                let _ = (services, &name, action);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

fn apply_service_start_type(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    name: String,
    start_type: StartType,
) -> Result<(), AppActionError> {
    privileged(
        elevated,
        router,
        PrivilegedOperation::ServiceStartType {
            name: name.clone(),
            start_type,
        },
        |reply| {
            done(reply)?;
            services.invalidate(&name);
            Some(())
        },
        || {
            #[cfg(windows)]
            {
                services.set_start_type(&name, start_type)
            }
            #[cfg(not(windows))]
            {
                let _ = (services, &name, start_type);
                unsupported()
            }
        },
    )
}

fn forget_disabled_startup_service(store: &SettingsStore, name: &str) {
    if store
        .get()
        .disabled_startup_services
        .keys()
        .any(|k| k.eq_ignore_ascii_case(name))
    {
        let _ = store.update(|s| {
            s.disabled_startup_services
                .retain(|k, _| !k.eq_ignore_ascii_case(name));
        });
    }
}

pub fn set_service_start_type(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    store: &SettingsStore,
    name: String,
    start_type: StartType,
) -> Result<(), AppActionError> {
    let result = apply_service_start_type(elevated, router, services, name.clone(), start_type);
    if result.is_ok() {
        forget_disabled_startup_service(store, &name);
    }
    result
}

pub fn delete_service(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    store: &SettingsStore,
    name: String,
) -> Result<ServiceDeletion, AppActionError> {
    let result = if router.is_own_service(&name) {
        action_result(
            "delete Windows service",
            "local",
            Err(AppActionError::Action(ActionError::Refused)),
        )
    } else {
        privileged(
            elevated,
            router,
            PrivilegedOperation::DeleteService { name: name.clone() },
            |reply| {
                done(reply)?;
                services.invalidate(&name);
                Some(())
            },
            || {
                #[cfg(windows)]
                {
                    services.delete(&name)
                }
                #[cfg(not(windows))]
                {
                    let _ = (services, &name);
                    unsupported()
                }
            },
        )
    };
    if result.is_ok() {
        forget_disabled_startup_service(store, &name);
    }
    sampler.send(Control::Refresh);
    #[cfg(windows)]
    let pending = argus_core::services::remains(&name);
    #[cfg(not(windows))]
    let pending = false;
    result.map(|()| ServiceDeletion { pending })
}

pub fn set_service_start_type_registry(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    store: &SettingsStore,
    name: String,
    start_type: StartType,
) -> Result<(), AppActionError> {
    let operation = PrivilegedOperation::ServiceStartTypeRegistry {
        name: name.clone(),
        start_type,
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    let result = privileged(
        elevated,
        router,
        operation,
        |reply| {
            done(reply)?;
            services.invalidate(&name);
            Some(())
        },
        || {
            #[cfg(windows)]
            {
                services.set_start_type_in_registry(&name, start_type)
            }
            #[cfg(not(windows))]
            {
                let _ = (services, &name, start_type);
                unsupported()
            }
        },
    );
    if result.is_ok() {
        forget_disabled_startup_service(store, &name);
    }
    result
}

pub fn open_services_console(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_services_console()
}

pub fn list_startup(
    meta: &argus_core::MetaStore,
    services: &ServiceCatalog,
    store: &SettingsStore,
) -> Vec<StartupItem> {
    #[cfg(windows)]
    {
        let mut items = startup::list(meta);
        let disabled = store.get().disabled_startup_services;
        match services.list() {
            Ok(list) => items.extend(startup::service_entries(meta, &list, &disabled)),
            Err(error) => {
                argus_core::diagnostics::warn("startup service list", error.diagnostic());
            }
        }
        items
    }
    #[cfg(not(windows))]
    {
        let _ = (meta, services, store);
        Vec::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartupScope {
    LocalOnly,
    MachineWide,
    UserTaskWithFallback,
    Service,
}

fn startup_scope(id: &str) -> StartupScope {
    match id.split_once('|').map(|(loc, _)| loc) {
        Some("service") => StartupScope::Service,
        Some(
            "hklmRun" | "hklmRun32" | "commonFolder" | "commonTask" | "systemTask" | "otherTask"
            | "task",
        ) => StartupScope::MachineWide,
        Some("userTask") => StartupScope::UserTaskWithFallback,
        _ => StartupScope::LocalOnly,
    }
}

pub fn set_startup_enabled(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    store: &SettingsStore,
    id: String,
    enabled: bool,
) -> Result<(), AppActionError> {
    if let Some(name) = id.strip_prefix("service|") {
        let target = if enabled {
            store
                .get()
                .disabled_startup_services
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .and_then(|(_, prior)| StartType::from_name(prior))
                .filter(|t| matches!(t, StartType::Auto | StartType::AutoDelayed))
                .unwrap_or(StartType::Auto)
        } else {
            StartType::Disabled
        };
        let prior = (!enabled).then(|| {
            #[cfg(windows)]
            let current = services
                .list()
                .ok()
                .and_then(|list| list.into_iter().find(|s| s.name.eq_ignore_ascii_case(name)))
                .and_then(|s| s.pending_start_type.or(s.start_type))
                .and_then(StartType::from_name)
                .filter(|t| matches!(t, StartType::Auto | StartType::AutoDelayed));
            #[cfg(not(windows))]
            let current: Option<StartType> = None;
            current.unwrap_or(StartType::Auto)
        });
        apply_service_start_type(elevated, router, services, name.to_owned(), target)?;
        if let Some(prior) = prior {
            let _ = store.update(|s| {
                s.disabled_startup_services
                    .retain(|k, _| !k.eq_ignore_ascii_case(name));
                s.disabled_startup_services
                    .insert(name.to_owned(), prior.as_str().to_owned());
            });
        } else {
            forget_disabled_startup_service(store, name);
        }
        return Ok(());
    }

    let local_toggle = |target_id: &str| -> Result<(), ActionError> {
        #[cfg(windows)]
        {
            startup::set_enabled(target_id, enabled)
        }
        #[cfg(not(windows))]
        {
            let _ = (target_id, enabled);
            unsupported()
        }
    };

    match startup_scope(&id) {
        StartupScope::MachineWide => privileged(
            elevated,
            router,
            PrivilegedOperation::SetStartupEnabled {
                id: id.clone(),
                enabled,
            },
            done,
            || local_toggle(&id),
        ),
        StartupScope::UserTaskWithFallback if !elevated => match local_toggle(&id) {
            Ok(()) => Ok(()),
            Err(ActionError::AccessDenied) => privileged(
                elevated,
                router,
                PrivilegedOperation::SetStartupEnabled {
                    id: id.clone(),
                    enabled,
                },
                done,
                || Err(ActionError::AccessDenied),
            ),
            Err(err) => action_result(
                if enabled {
                    "enable startup item"
                } else {
                    "disable startup item"
                },
                "local",
                Err(AppActionError::from(err)),
            ),
        },
        _ => action_result(
            if enabled {
                "enable startup item"
            } else {
                "disable startup item"
            },
            if elevated { "local elevated" } else { "local" },
            local_toggle(&id).map_err(AppActionError::from),
        ),
    }
}

pub fn delete_startup_item(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    id: String,
) -> Result<(), AppActionError> {
    let local_delete = |target_id: &str| -> Result<(), ActionError> {
        #[cfg(windows)]
        {
            startup::delete(target_id)
        }
        #[cfg(not(windows))]
        {
            let _ = target_id;
            unsupported()
        }
    };

    match startup_scope(&id) {
        StartupScope::MachineWide => privileged(
            elevated,
            router,
            PrivilegedOperation::DeleteStartupItem { id: id.clone() },
            done,
            || local_delete(&id),
        ),
        StartupScope::UserTaskWithFallback if !elevated => match local_delete(&id) {
            Ok(()) => Ok(()),
            Err(ActionError::AccessDenied) => privileged(
                elevated,
                router,
                PrivilegedOperation::DeleteStartupItem { id: id.clone() },
                done,
                || Err(ActionError::AccessDenied),
            ),
            Err(err) => action_result(
                "delete startup item",
                "local",
                Err(AppActionError::from(err)),
            ),
        },
        _ => action_result(
            "delete startup item",
            if elevated { "local elevated" } else { "local" },
            local_delete(&id).map_err(AppActionError::from),
        ),
    }
}

pub fn list_connections() -> Vec<Connection> {
    #[cfg(windows)]
    {
        connections::list()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

pub fn close_connection(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    local_address: String,
    local_port: u16,
    remote_address: String,
    remote_port: u16,
) -> Result<(), AppActionError> {
    privileged(
        elevated,
        router,
        PrivilegedOperation::CloseConnection {
            local_address: local_address.clone(),
            local_port,
            remote_address: remote_address.clone(),
            remote_port,
        },
        done,
        || {
            #[cfg(windows)]
            {
                connections::close_tcp(&local_address, local_port, &remote_address, remote_port)
            }
            #[cfg(not(windows))]
            {
                let _ = (&local_address, local_port, &remote_address, remote_port);
                unsupported()
            }
        },
    )
}

pub fn find_lockers(
    router: &dyn PrivilegeRouter,
    paths: Vec<String>,
) -> Result<LockReport, AppActionError> {
    #[cfg(windows)]
    let base = filelock::find_lockers(&paths);
    #[cfg(not(windows))]
    let base = unsupported();
    action_result(
        "find file locks",
        "Restart Manager and handle scan",
        LockReport::combine(base, router.find_handle_lockers(paths)).map_err(AppActionError::from),
    )
}

pub fn pick_path(shell: &dyn ShellPort, folder: bool, task: Option<bool>) -> Option<String> {
    shell.pick_path(folder, task)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denied() -> Result<(), ActionError> {
        Err(ActionError::AccessDenied)
    }

    #[test]
    fn a_denial_while_the_service_is_outdated_asks_for_its_update() {
        assert!(matches!(
            settle(PrivilegedRoute::Outdated, done, denied),
            Err(AppActionError::ServiceOutdated)
        ));
        // Other failures and success are what they are.
        assert!(matches!(
            settle(PrivilegedRoute::Outdated, done, || Err(
                ActionError::NotFound
            )),
            Err(AppActionError::Action(ActionError::NotFound))
        ));
        assert!(matches!(
            settle(PrivilegedRoute::Outdated, done, || Ok(())),
            Ok(())
        ));
    }

    #[test]
    fn only_a_denial_with_administrator_rights_says_so() {
        assert!(matches!(
            guarded(true, denied().map_err(AppActionError::from)),
            Err(AppActionError::AccessDeniedPrivileged)
        ));
        // Acting with its own rights, Argus may still lack them.
        assert!(matches!(
            guarded(false, denied().map_err(AppActionError::from)),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
        assert!(matches!(
            guarded(
                true,
                Err::<(), _>(AppActionError::Action(ActionError::NotFound))
            ),
            Err(AppActionError::Action(ActionError::NotFound))
        ));
        assert!(matches!(guarded(true, Ok(())), Ok(())));
    }

    #[test]
    fn other_denials_stay_plain() {
        // Without a service, updating one would not help.
        assert!(matches!(
            settle(PrivilegedRoute::Absent, done, denied),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
        // The service itself was denied (a protected process, say).
        let replied =
            PrivilegedRoute::Replied(Box::new(PrivilegedReply::Error(ActionError::AccessDenied)));
        assert!(matches!(
            settle(replied, done, || unreachable!("acted locally")),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
    }

    #[test]
    fn the_link_cards_open_only_their_own_pages() {
        let repo = "https://github.com/example/argusx";
        let page = |name| project_page(repo, name);
        for name in ["issues", "discussions", "releases"] {
            let address = page(name).expect("repository page");
            assert!(address.starts_with(&format!("{repo}/")), "{address}");
        }
        // Nothing else, so a request cannot name an address of its own.
        assert_eq!(page("download"), None);
        assert_eq!(page("changelog"), None);
        assert_eq!(page("guide"), None);
        assert_eq!(page("https://example.com"), None);
        assert_eq!(page(""), None);
    }

    #[test]
    fn machine_startup_routes_through_service_and_disabled_services_persist_across_restarts() {
        use std::sync::Mutex;

        struct RecordingRouter {
            ops: Mutex<Vec<PrivilegedOperation>>,
        }
        impl PrivilegeRouter for RecordingRouter {
            fn is_own_service(&self, name: &str) -> bool {
                name.eq_ignore_ascii_case("ArgusXPrivileged")
            }
            fn validate_operation(&self, _op: &PrivilegedOperation) -> Result<(), ActionError> {
                Ok(())
            }
            fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
                self.ops.lock().unwrap().push(op.clone());
                Ok(PrivilegedRoute::Replied(Box::new(PrivilegedReply::Done)))
            }
            fn ensure_kernel_sensors_ready(&self) -> Result<(), String> {
                Ok(())
            }
            fn kernel_sensors_diagnostic_status(&self) -> String {
                String::new()
            }
            fn find_handle_lockers(
                &self,
                _paths: Vec<String>,
            ) -> argus_core::handles::HandleReport {
                Default::default()
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "argus-startup-service-persist-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings_path = dir.join("settings.json");
        let store = SettingsStore::load(settings_path.clone());
        let services = ServiceCatalog::default();
        let router = RecordingRouter {
            ops: Mutex::new(Vec::new()),
        };

        set_startup_enabled(
            false,
            &router,
            &services,
            &store,
            "hklmRun|ContosoUpdater".into(),
            false,
        )
        .unwrap();
        delete_startup_item(false, &router, r"commonTask|\Contoso\Startup".into()).unwrap();
        // Per-user packaged items never route to the privileged service.
        let _ = delete_startup_item(false, &router, "package|Contoso.App!Task".into());
        assert_eq!(
            *router.ops.lock().unwrap(),
            vec![
                PrivilegedOperation::SetStartupEnabled {
                    id: "hklmRun|ContosoUpdater".into(),
                    enabled: false,
                },
                PrivilegedOperation::DeleteStartupItem {
                    id: r"commonTask|\Contoso\Startup".into(),
                },
            ]
        );

        router.ops.lock().unwrap().clear();
        store
            .update(|s| {
                s.disabled_startup_services
                    .insert("VendorSvc".into(), "autoDelayed".into());
            })
            .unwrap();

        // Reloading SettingsStore preserves the disabled service's prior start type.
        let reloaded = SettingsStore::load(settings_path.clone());
        set_startup_enabled(
            false,
            &router,
            &services,
            &reloaded,
            "service|VendorSvc".into(),
            true,
        )
        .unwrap();
        assert_eq!(
            *router.ops.lock().unwrap(),
            vec![PrivilegedOperation::ServiceStartType {
                name: "VendorSvc".into(),
                start_type: StartType::AutoDelayed,
            }]
        );
        assert!(reloaded.get().disabled_startup_services.is_empty());

        // Changing a recorded service's start type on the Services page clears the startup record.
        reloaded
            .update(|s| {
                s.disabled_startup_services
                    .insert("VendorSvc".into(), "auto".into());
            })
            .unwrap();
        set_service_start_type(
            false,
            &router,
            &services,
            &reloaded,
            "VendorSvc".into(),
            StartType::Manual,
        )
        .unwrap();
        assert!(reloaded.get().disabled_startup_services.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    fn own_watch_start() -> argus_core::watch::WatchAction {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id()) }
                .unwrap();
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            .unwrap();
        unsafe {
            let _ = CloseHandle(handle);
        }
        let ticks =
            ((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)) as i64;
        argus_core::watch::WatchAction::Start {
            pid: std::process::id(),
            create_time: ProcessBirthMs::from_raw(ticks / 10_000 - 11_644_473_600_000),
            name: "watch-race-self.exe".into(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn start_watch_and_move_history_interleavings_never_write_to_old_directory() {
        use crate::sampler::WatchSlot;
        use argus_core::watch::{FILE_NAME, WatchAction};
        use std::sync::{Arc, mpsc};

        let root = std::env::temp_dir().join(format!(
            "argus-watch-move-race-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let default_dir = root.join("default-history");
        let moved_dir_1 = root.join("moved-history-1");
        let moved_dir_2 = root.join("moved-history-2");
        history::prepare_directory(&default_dir, None).unwrap();

        let store = Arc::new(SettingsStore::load(root.join("settings.json")));
        let path_lock = Arc::new(RwLock::new(default_dir.clone()));

        let (ctrl_tx, ctrl_rx) = mpsc::channel::<Control>();
        let (watch_entered_tx, watch_entered_rx) = mpsc::channel::<()>();
        let (watch_release_tx, watch_release_rx) = mpsc::channel::<()>();
        let (pause_entered_tx, pause_entered_rx) = mpsc::channel::<()>();
        let (pause_release_tx, pause_release_rx) = mpsc::channel::<()>();

        let sampler_worker = std::thread::spawn(move || {
            let mut slot = WatchSlot::default();
            let mut gate_first_watch = true;
            let mut gate_second_pause = false;
            let mut pause_count = 0usize;
            while let Ok(control) = ctrl_rx.recv() {
                match control {
                    Control::SetHistoryOptions(dir, _) => slot.set_active_dir(dir),
                    Control::SetHistoryDir(Some(dir)) => slot.set_active_dir(dir),
                    Control::SetHistoryDir(None) => {}
                    Control::PauseHistory(reply) => {
                        pause_count += 1;
                        if pause_count == 2 {
                            gate_second_pause = true;
                        }
                        slot.pause();
                        if gate_second_pause {
                            gate_second_pause = false;
                            let _ = pause_entered_tx.send(());
                            let _ = pause_release_rx.recv_timeout(Duration::from_secs(5));
                        }
                        let _ = reply.send(());
                    }
                    Control::ResumeWatch {
                        dir,
                        keep_observation,
                    } => {
                        slot.resume(dir, keep_observation);
                    }
                    Control::Watch(dir, action, reply) => {
                        if gate_first_watch {
                            gate_first_watch = false;
                            let _ = watch_entered_tx.send(());
                            let _ = watch_release_rx.recv_timeout(Duration::from_secs(5));
                        }
                        let _ = reply.send(slot.action(dir, action));
                    }
                    Control::Shutdown(reply) => {
                        let _ = reply.send(());
                        break;
                    }
                    _ => {}
                }
            }
        });

        let sampler = Arc::new(Sampler::from_sender(ctrl_tx));
        sampler.send(Control::SetHistoryOptions(
            default_dir.clone(),
            Default::default(),
        ));

        // Interleaving A: `watch_process(Start)` enters first and waits for sampler
        // confirmation while `history_move(..., move_records=true)` starts concurrently.
        let watch_thread = {
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                watch_process(&sampler, &loc, own_watch_start())
            })
        };
        watch_entered_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();

        let (move_started_tx, move_started_rx) = mpsc::channel();
        let move_thread = {
            let store = Arc::clone(&store);
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            let target = moved_dir_1.to_string_lossy().into_owned();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                let _ = move_started_tx.send(());
                history_move(&store, &sampler, &loc, target, true)
            })
        };
        move_started_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        // Give `history_move` a moment to contend on `location.write()` while `watch_process` holds `read()`.
        std::thread::sleep(Duration::from_millis(25));
        let _ = watch_release_tx.send(());

        let started_view = watch_thread.join().unwrap().unwrap().unwrap();
        assert_eq!(started_view.pid, std::process::id());
        move_thread.join().unwrap().unwrap();

        assert_eq!(*path_lock.read().unwrap(), moved_dir_1);
        assert!(
            !default_dir.join(FILE_NAME).exists(),
            "old directory must not retain or receive watch file after migration"
        );
        assert!(
            moved_dir_1.join(FILE_NAME).exists(),
            "migrated directory must hold the active watch file"
        );

        // Delete the first watch cleanly before testing the reverse interleaving.
        {
            let loc = HistoryLocation {
                path: &path_lock,
                default: &default_dir,
                recording_allowed: true,
            };
            assert!(
                watch_process(&sampler, &loc, WatchAction::Delete)
                    .unwrap()
                    .is_none()
            );
        }
        assert!(!moved_dir_1.join(FILE_NAME).exists());

        // Interleaving B: `history_move(..., move_records=false)` holds `location.write()`
        // mid-migration while `watch_process(Start)` races concurrently.
        let move_thread_2 = {
            let store = Arc::clone(&store);
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            let target = moved_dir_2.to_string_lossy().into_owned();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                history_move(&store, &sampler, &loc, target, false)
            })
        };
        pause_entered_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();

        let (watch_started_tx, watch_started_rx) = mpsc::channel();
        let watch_thread_2 = {
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                let _ = watch_started_tx.send(());
                watch_process(&sampler, &loc, own_watch_start())
            })
        };
        watch_started_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        std::thread::sleep(Duration::from_millis(25));
        let _ = pause_release_tx.send(());

        move_thread_2.join().unwrap().unwrap();
        let started_view_2 = watch_thread_2.join().unwrap().unwrap().unwrap();
        assert_eq!(started_view_2.pid, std::process::id());
        assert_eq!(*path_lock.read().unwrap(), moved_dir_2);
        assert!(
            !moved_dir_1.join(FILE_NAME).exists(),
            "superseded directory must not receive a concurrent StartWatch write"
        );
        assert!(
            moved_dir_2.join(FILE_NAME).exists(),
            "concurrent StartWatch must bind the newly migrated directory"
        );

        sampler.shutdown();
        sampler_worker.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn watch_status_and_folder_move_stay_functional_when_background_recording_is_disallowed() {
        use crate::sampler::WatchSlot;
        use argus_core::watch::{FILE_NAME, WatchAction, WatchError};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        };

        let root = std::env::temp_dir().join(format!(
            "argus-watch-no-bg-record-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let default_dir = root.join("default-history");
        let moved_dir = root.join("moved-history");
        history::prepare_directory(&default_dir, None).unwrap();

        let store = SettingsStore::load(root.join("settings.json"));
        let path_lock = RwLock::new(default_dir.clone());

        // Fixture / inactive sampler: `watch_process` fails immediately with `Unavailable`
        // and `history_move(..., recording_allowed=false)` succeeds without waiting on `_rx`.
        let inactive = Sampler::inactive();
        {
            let loc = HistoryLocation {
                path: &path_lock,
                default: &default_dir,
                recording_allowed: false,
            };
            assert!(matches!(
                watch_process(&inactive, &loc, WatchAction::Status),
                Err(WatchCommandError::Unavailable)
            ));
        }

        // Live `--test` sampler (`recording_allowed == false`): `WatchAction::Status` returns
        // `Ok(None)`, and `history_move` updates `WatchSlot::active_dir` via `ResumeWatch`
        // without ever dispatching `SetHistoryOptions` or `SetHistoryDir`.
        let (ctrl_tx, ctrl_rx) = mpsc::channel::<Control>();
        let history_recorder_started = Arc::new(AtomicBool::new(false));
        let started_flag = Arc::clone(&history_recorder_started);

        let worker = std::thread::spawn(move || {
            let mut slot = WatchSlot::default();
            while let Ok(control) = ctrl_rx.recv() {
                match control {
                    Control::SetHistoryOptions(_, _) | Control::SetHistoryDir(_) => {
                        started_flag.store(true, Ordering::SeqCst);
                    }
                    Control::PauseHistory(reply) => {
                        slot.pause();
                        let _ = reply.send(());
                    }
                    Control::ResumeWatch {
                        dir,
                        keep_observation,
                    } => {
                        slot.resume(dir, keep_observation);
                    }
                    Control::Watch(dir, action, reply) => {
                        let _ = reply.send(slot.action(dir, action));
                    }
                    Control::Shutdown(reply) => {
                        let _ = reply.send(());
                        break;
                    }
                    _ => {}
                }
            }
        });

        let sampler = Sampler::from_sender(ctrl_tx);
        let loc = HistoryLocation {
            path: &path_lock,
            default: &default_dir,
            recording_allowed: false,
        };

        assert!(
            watch_process(&sampler, &loc, WatchAction::Status)
                .unwrap()
                .is_none()
        );

        history_move(
            &store,
            &sampler,
            &loc,
            moved_dir.to_string_lossy().into_owned(),
            true,
        )
        .unwrap();
        assert!(!history_recorder_started.load(Ordering::SeqCst));
        assert_eq!(*path_lock.read().unwrap(), moved_dir);

        // Stale command against the superseded `default_dir` is rejected by `WatchSlot::active_dir`.
        let (stale_tx, stale_rx) = mpsc::channel();
        sampler.send(Control::Watch(
            default_dir.clone(),
            own_watch_start(),
            stale_tx,
        ));
        assert!(matches!(
            stale_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(WatchError::Storage)
        ));
        assert!(!default_dir.join(FILE_NAME).exists());

        // Current migrated directory works for both Status and Start even with `recording_allowed == false`.
        assert!(
            watch_process(&sampler, &loc, WatchAction::Status)
                .unwrap()
                .is_none()
        );
        assert!(
            watch_process(&sampler, &loc, own_watch_start())
                .unwrap()
                .is_some()
        );
        assert!(moved_dir.join(FILE_NAME).exists());

        clear_history(&store, &sampler, &loc).unwrap();
        assert!(!history_recorder_started.load(Ordering::SeqCst));
        assert!(!moved_dir.join(FILE_NAME).exists());

        sampler.shutdown();
        worker.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dpc_session_and_scheduling_route_through_privileged_service_when_not_elevated() {
        use argus_core::dpc::DpcSnapshot;
        use std::sync::Mutex;

        struct MockDpcRouter {
            running: Mutex<bool>,
            calls: Mutex<Vec<PrivilegedOperation>>,
        }
        impl PrivilegeRouter for MockDpcRouter {
            fn is_own_service(&self, _: &str) -> bool {
                false
            }
            fn validate_operation(&self, _: &PrivilegedOperation) -> Result<(), ActionError> {
                Ok(())
            }
            fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
                self.calls.lock().unwrap().push(op.clone());
                match op {
                    PrivilegedOperation::DpcPoll => {
                        if *self.running.lock().unwrap() {
                            let mut snap = DpcSnapshot::empty();
                            snap.total_events = 42;
                            snap.warmup = false;
                            Ok(PrivilegedRoute::Replied(Box::new(
                                PrivilegedReply::DpcSnapshot(Box::new(snap)),
                            )))
                        } else {
                            Ok(PrivilegedRoute::Replied(Box::new(PrivilegedReply::Error(
                                ActionError::NotFound,
                            ))))
                        }
                    }
                    PrivilegedOperation::DpcStart { .. } => {
                        *self.running.lock().unwrap() = true;
                        Ok(PrivilegedRoute::Replied(Box::new(PrivilegedReply::Done)))
                    }
                    PrivilegedOperation::DpcStop => {
                        *self.running.lock().unwrap() = false;
                        Ok(PrivilegedRoute::Replied(Box::new(PrivilegedReply::Done)))
                    }
                    PrivilegedOperation::SchedulingState { .. } => Ok(PrivilegedRoute::Replied(
                        Box::new(PrivilegedReply::Scheduling(Box::new(SchedulingState {
                            affinity: Some(0xAA),
                            ..SchedulingState::default()
                        }))),
                    )),
                    _ => Ok(PrivilegedRoute::Replied(Box::new(PrivilegedReply::Done))),
                }
            }
            fn ensure_kernel_sensors_ready(&self) -> Result<(), String> {
                Ok(())
            }
            fn kernel_sensors_diagnostic_status(&self) -> String {
                String::new()
            }
            fn find_handle_lockers(&self, _: Vec<String>) -> argus_core::handles::HandleReport {
                Default::default()
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "argus-dpc-app-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::load(dir.join("settings.json"));
        let session = DpcSession::new("test.dpc", false);
        let router = MockDpcRouter {
            running: Mutex::new(false),
            calls: Mutex::new(Vec::new()),
        };

        // First poll sees NotFound -> auto-starts service DPC session -> returns live snapshot!
        let polled = dpc_poll(&store, &session, &router);
        assert_eq!(polled.state, DpcSessionState::Running);
        assert_eq!(polled.snapshot.total_events, 42);

        let sched = scheduling_state(false, &router, 1234, 99);
        assert_eq!(sched.affinity, Some(0xAA));

        // Window hidden/minimized while dpc_background == false -> suspends ETW (0% overhead).
        assert_eq!(
            dpc_set_window_active(&store, &session, &router, false),
            None
        );
        assert!(!*router.running.lock().unwrap());

        // Window shown again -> immediately resumes ETW without needing tab click.
        assert_eq!(
            dpc_set_window_active(&store, &session, &router, true),
            Some(DpcSessionState::Running)
        );
        assert!(*router.running.lock().unwrap());

        // With dpc_background == true, hiding/minimizing keeps ETW running continuously.
        set_dpc_background(&store, &session, &router, true).unwrap();
        assert_eq!(
            dpc_set_window_active(&store, &session, &router, false),
            None
        );
        assert!(*router.running.lock().unwrap());
        let _ = dpc_set_window_active(&store, &session, &router, true);

        // Explicit manual pause (`dpc_stop`) prevents auto-resume until manually started.
        dpc_stop(&session, &router);
        assert!(!*router.running.lock().unwrap());
        assert_eq!(dpc_set_window_active(&store, &session, &router, true), None);
        assert!(!*router.running.lock().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn blocked_programs_dry_run_and_inspect_commands_route_and_guard_cleanly() {
        use std::sync::Mutex;

        struct InspectRouter {
            ops: Mutex<Vec<PrivilegedOperation>>,
        }
        impl PrivilegeRouter for InspectRouter {
            fn is_own_service(&self, _: &str) -> bool {
                false
            }
            fn validate_operation(&self, _: &PrivilegedOperation) -> Result<(), ActionError> {
                Ok(())
            }
            fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
                self.ops.lock().unwrap().push(op.clone());
                let reply = match op {
                    PrivilegedOperation::TrimWorkingSet { .. } => {
                        PrivilegedReply::ReclaimedBytes(4_194_304)
                    }
                    PrivilegedOperation::WaitChains { .. } => {
                        PrivilegedReply::WaitChains(Box::default())
                    }
                    PrivilegedOperation::ProcessModules { .. } => {
                        PrivilegedReply::ProcessModules(Vec::new())
                    }
                    PrivilegedOperation::ProcessMemoryMap { .. } => {
                        PrivilegedReply::MemoryMap(Box::default())
                    }
                    _ => PrivilegedReply::Done,
                };
                Ok(PrivilegedRoute::Replied(Box::new(reply)))
            }
            fn ensure_kernel_sensors_ready(&self) -> Result<(), String> {
                Ok(())
            }
            fn kernel_sensors_diagnostic_status(&self) -> String {
                String::new()
            }
            fn find_handle_lockers(&self, _: Vec<String>) -> argus_core::handles::HandleReport {
                Default::default()
            }
        }

        let dir =
            std::env::temp_dir().join(format!("argus-governor-dryrun-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::load(dir.join("settings.json"));
        let sampler = Sampler::inactive();
        let router = InspectRouter {
            ops: Mutex::new(Vec::new()),
        };

        // Self-PID wait chains refused before IPC.
        assert!(matches!(
            wait_chains(false, &router, std::process::id(), 123),
            Err(AppActionError::Action(ActionError::Refused))
        ));

        // Protected binaries refused in blocked_programs.
        assert!(matches!(
            set_blocked_programs(false, &store, &router, vec!["explorer.exe".into()]),
            Err(AppActionError::Action(ActionError::Refused))
        ));

        // Valid blocked program normalizes & routes with active = true.
        set_blocked_programs(false, &store, &router, vec![" BloatWare.EXE ".into()]).unwrap();
        assert_eq!(store.get().governor.blocked_programs, vec!["bloatware.exe"]);

        // Enabling dry_run sends SyncBlockedPrograms with active = false!
        set_governor_dry_run(
            false,
            &store,
            &sampler,
            &router,
            true,
            false,
            |_, _, _, _| {},
        )
        .unwrap();
        assert!(store.get().governor.dry_run);

        let reclaimed = trim_working_set(false, &sampler, &router, 9999, 123).unwrap();
        assert_eq!(reclaimed, 4_194_304);

        let recorded = router.ops.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![
                PrivilegedOperation::SyncBlockedPrograms {
                    blocked: vec!["bloatware.exe".into()],
                    active: true,
                },
                PrivilegedOperation::SyncBlockedPrograms {
                    blocked: vec!["bloatware.exe".into()],
                    active: false,
                },
                PrivilegedOperation::TrimWorkingSet {
                    pid: 9999,
                    create_time: ProcessBirthMs::from_raw(123),
                },
            ]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
