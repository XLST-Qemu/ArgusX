//! Host command adapters: wires [`argus_app::commands`] to GPUI/Win32 ports
//! (`HostShellPort`, `ServicePrivilegeRouter`, `HostGraphicsPort`) and keeps
//! host-only operations (hotkeys, autostart, updater, admin/taskmgr bridges).

mod dpc;
mod governor;
mod history;
mod memory;
mod memory_timing;
mod process;
mod services;
mod settings;
mod updates;

use std::os::windows::process::CommandExt;

use crate::native_runtime::Host;
use crate::settings::{Settings, Theme};

use argus_app::commands as app_commands;
pub use argus_app::commands::{AppInfo, HistoryUsageView, ServiceDeletion};
use argus_app::ports::{
    PrivilegeRouter, PrivilegedOperation, PrivilegedReply, PrivilegedRoute, ShellPort,
};
use argus_core::actions::ActionError;
use argus_core::handles::HandleReport;
use argus_core::tr;
use argus_service::{Operation, Reply, Routed};

pub use dpc::{
    apply_dpc_tweaks, dpc_clear, dpc_modules, dpc_poll, dpc_set_window_active, dpc_start, dpc_stop,
    dpc_tweaks_status, revert_dpc_tweaks, set_dpc_background, set_dpc_thresholds,
};
pub use governor::{
    GamemodeToggleReply, clear_governance_events, cpu_topology, export_config,
    export_governor_profile, governor_state, import_config, import_governor_profile,
    process_files, process_handles, process_memory_map, process_modules, process_threads,
    save_governor_profile, scheduling_state, set_gamemode, set_gamemode_actions,
    set_gamemode_hotkey, set_gamemode_hotkey_enabled, set_governor_dry_run, set_governor_profile,
    set_memory_guard, set_probalance, set_scheduling, suspend_process, sync_blocked_programs,
    sync_blocked_programs_startup, thread_action, thread_cpu_sets, toggle_gamemode,
    toggle_gamemode_from_hotkey, wait_chains, xlst_clean_memory, xlst_open_gamemode,
    xlst_open_main,
};
pub use history::{
    clear_history, history_channels, history_events, history_frame, history_move, history_open_dir,
    history_points, history_range, history_reset_dir, history_table, history_usage,
    set_history_enabled, set_history_options, watch_points, watch_process,
};
pub use memory::{
    clean_memory, clean_memory_from_hotkey, set_memory_cleaner_config, set_memory_hotkey,
    set_memory_hotkey_enabled,
};
pub use memory_timing::memory_timing;
pub(crate) use process::set_extra_counters;
pub use process::{
    app_info, control_process_window, create_dump, debug_process, desktop_shell, disk_details,
    kill_process, kill_process_tree, manage_task_manager, open_native_task_manager,
    open_user_accounts, process_details, registered_debugger, restart_explorer, reveal_in_explorer,
    run_task, set_efficiency_mode, set_interval, set_io_priority, set_memory_priority, set_paused,
    set_priority, set_suspended, sign_out_user, task_manager_ready, task_manager_status,
    trim_working_set,
};
pub use services::{
    close_connection, control_service, delete_service, delete_startup_item, find_lockers,
    list_connections, list_services, list_startup, open_services_console, set_service_start_type,
    set_service_start_type_registry, set_startup_enabled,
};
pub use settings::{
    administrator_status, apply_administrator_mode, complete_onboarding, get_settings,
    manage_privileged_service, note_version_seen, privileged_service_status, resume_hotkey,
    rule_stats, set_administrator_mode, set_autostart, set_background_intervals, set_close_to_tray,
    set_graphics_adapter, set_hardware_acceleration, set_hotkey, set_hotkey_enabled,
    set_kernel_sensors, set_language, set_rules, set_theme, set_tray, set_update_notify,
    set_whats_new, suspend_hotkey,
};
pub use updates::{
    check_update, install_update, open_author_page, open_latest_release, open_project_page,
    open_release_page, open_repository, open_sensor_driver_page, open_upstream_repository,
    set_update_settings, update_status,
};

use crate::shell;

struct HwndOwner(std::num::NonZeroIsize);

impl raw_window_handle::HasWindowHandle for HwndOwner {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let handle = raw_window_handle::Win32WindowHandle::new(self.0);
        let raw = raw_window_handle::RawWindowHandle::Win32(handle);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

impl raw_window_handle::HasDisplayHandle for HwndOwner {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let raw = raw_window_handle::RawDisplayHandle::Windows(
            raw_window_handle::WindowsDisplayHandle::new(),
        );
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(raw) })
    }
}

pub(super) fn parented_file_dialog(host: Option<&Host>) -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new();
    if let Some(nz) = host
        .and_then(Host::hwnd)
        .and_then(|hwnd| std::num::NonZeroIsize::new(hwnd.0 as isize))
    {
        dialog.set_parent(&HwndOwner(nz))
    } else {
        dialog
    }
}

pub(super) struct HostShellPort<'a>(pub(super) Option<&'a Host>);

impl ShellPort for HostShellPort<'_> {
    fn open_url(&self, url: &str) -> Result<(), String> {
        crate::shell::open_url(url)
    }

    fn open_folder(&self, dir: &std::path::Path) -> Result<(), String> {
        open_folder(dir)
    }

    fn reveal_in_explorer(&self, path: &str) -> Result<(), String> {
        if !std::path::Path::new(path).exists() {
            return Err(tr!("host.fileMissing"));
        }
        // Windows paths cannot contain `"`, so quoting is safe; explorer needs the
        // `/select,"path"` form verbatim, hence raw_arg.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn open_services_console(&self) -> Result<(), String> {
        std::process::Command::new("mmc.exe")
            .arg("services.msc")
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn pick_path(&self, folder: bool, task: Option<bool>) -> Option<String> {
        let dialog = parented_file_dialog(self.0).set_title(if folder {
            tr!("host.pickFolder")
        } else if task.unwrap_or(false) {
            tr!("host.pickTask")
        } else {
            tr!("host.pickFile")
        });
        let picked = if folder {
            dialog.pick_folder()
        } else {
            dialog.pick_file()
        };
        picked.map(|p| p.to_string_lossy().into_owned())
    }

    fn apply_language(&self) {
        if let Some(app) = self.0 {
            shell::apply_language(app);
        }
    }

    fn apply_theme(&self, theme: Theme) {
        if let Some(app) = self.0 {
            shell::apply_theme(app, theme);
        }
    }

    fn apply_tray(&self, settings: &Settings) {
        shell::apply_tray(settings);
    }

    fn show_main(&self) {
        if let Some(app) = self.0 {
            shell::show_main(app);
        }
    }

    fn quit(&self) {
        if let Some(app) = self.0 {
            app.exit(0);
        }
    }

    fn windows_system_pointer_ignored(&self) -> bool {
        gpui_kit::gpui::windows_system_pointer_ignored()
    }
}

pub(super) struct ServicePrivilegeRouter;

fn to_service_operation(op: &PrivilegedOperation) -> Operation {
    match op {
        PrivilegedOperation::Terminate { pid, create_time } => Operation::Terminate {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::Priority {
            pid,
            create_time,
            priority,
        } => Operation::Priority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::Efficiency {
            pid,
            create_time,
            on,
        } => Operation::Efficiency {
            pid: *pid,
            create_time: *create_time,
            on: *on,
        },
        PrivilegedOperation::IoPriority {
            pid,
            create_time,
            priority,
        } => Operation::IoPriority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::MemoryPriority {
            pid,
            create_time,
            priority,
        } => Operation::MemoryPriority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::Suspend {
            pid,
            create_time,
            suspend,
        } => Operation::Suspend {
            pid: *pid,
            create_time: *create_time,
            suspend: *suspend,
        },
        PrivilegedOperation::SchedulingState { pid, create_time } => Operation::SchedulingState {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::SetScheduling {
            pid,
            create_time,
            change,
        } => Operation::SetScheduling {
            pid: *pid,
            create_time: *create_time,
            change: change.clone(),
        },
        PrivilegedOperation::SuspendProcess {
            pid,
            create_time,
            resume,
            tree,
        } => Operation::SuspendProcess {
            pid: *pid,
            create_time: *create_time,
            resume: *resume,
            tree: *tree,
        },
        PrivilegedOperation::ProcessThreads { pid, create_time } => Operation::ProcessThreads {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::WaitChains { pid, create_time } => Operation::WaitChains {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::ProcessModules { pid, create_time } => Operation::ProcessModules {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::ProcessMemoryMap { pid, create_time } => Operation::ProcessMemoryMap {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::TrimWorkingSet { pid, create_time } => Operation::TrimWorkingSet {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::CleanMemory { preset, targets } => Operation::CleanMemory {
            preset: *preset,
            targets: *targets,
        },
        PrivilegedOperation::SyncBlockedPrograms { blocked, active } => {
            Operation::SyncBlockedPrograms {
                blocked: blocked.clone(),
                active: *active,
            }
        }
        PrivilegedOperation::ThreadCpuSets {
            pid,
            create_time,
            tid,
        } => Operation::ThreadCpuSets {
            pid: *pid,
            create_time: *create_time,
            tid: *tid,
        },
        PrivilegedOperation::ThreadAction {
            pid,
            create_time,
            tid,
            action,
        } => Operation::ThreadAction {
            pid: *pid,
            create_time: *create_time,
            tid: *tid,
            action: action.clone(),
        },
        PrivilegedOperation::DpcStart {
            thresholds,
            background,
        } => Operation::DpcStart {
            thresholds: *thresholds,
            background: *background,
        },
        PrivilegedOperation::DpcStop => Operation::DpcStop,
        PrivilegedOperation::DpcSetThresholds { thresholds } => Operation::DpcSetThresholds {
            thresholds: *thresholds,
        },
        PrivilegedOperation::DpcClearEvents => Operation::DpcClearEvents,
        PrivilegedOperation::DpcPoll => Operation::DpcPoll,
        PrivilegedOperation::DpcModules => Operation::DpcModules,
        PrivilegedOperation::DpcTweaksStatus => Operation::DpcTweaksStatus,
        PrivilegedOperation::ApplyDpcTweaks { targets } => {
            Operation::ApplyDpcTweaks { targets: *targets }
        }
        PrivilegedOperation::RevertDpcTweaks => Operation::RevertDpcTweaks,
        PrivilegedOperation::ControlService { name, action } => Operation::ControlService {
            name: name.clone(),
            action: *action,
        },
        PrivilegedOperation::ServiceStartType { name, start_type } => Operation::ServiceStartType {
            name: name.clone(),
            start_type: *start_type,
        },
        PrivilegedOperation::DeleteService { name } => {
            Operation::DeleteService { name: name.clone() }
        }
        PrivilegedOperation::ServiceStartTypeRegistry { name, start_type } => {
            Operation::ServiceStartTypeRegistry {
                name: name.clone(),
                start_type: *start_type,
            }
        }
        PrivilegedOperation::CloseConnection {
            local_address,
            local_port,
            remote_address,
            remote_port,
        } => Operation::CloseConnection {
            local_address: local_address.clone(),
            local_port: *local_port,
            remote_address: remote_address.clone(),
            remote_port: *remote_port,
        },
        PrivilegedOperation::SetStartupEnabled { id, enabled } => Operation::SetStartupEnabled {
            id: id.clone(),
            enabled: *enabled,
        },
        PrivilegedOperation::DeleteStartupItem { id } => {
            Operation::DeleteStartupItem { id: id.clone() }
        }
    }
}

impl PrivilegeRouter for ServicePrivilegeRouter {
    fn is_own_service(&self, name: &str) -> bool {
        argus_service::is_own_service(name)
    }

    fn validate_operation(&self, op: &PrivilegedOperation) -> Result<(), ActionError> {
        to_service_operation(op).validate()
    }

    fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
        let routed = argus_service::route(to_service_operation(op))
            .map_err(|issue| crate::errors::format_service_issue(&issue))?;
        Ok(match routed {
            Routed::Absent => PrivilegedRoute::Absent,
            Routed::Outdated => PrivilegedRoute::Outdated,
            Routed::Replied(reply) => PrivilegedRoute::Replied(Box::new(match *reply {
                Reply::Done => PrivilegedReply::Done,
                Reply::Priority(p) => PrivilegedReply::Priority(p),
                Reply::Scheduling(s) => PrivilegedReply::Scheduling(s),
                Reply::Threads(rows) => PrivilegedReply::Threads(rows),
                Reply::WaitChains(report) => PrivilegedReply::WaitChains(report),
                Reply::ProcessModules(modules) => PrivilegedReply::ProcessModules(modules),
                Reply::MemoryMap(report) => PrivilegedReply::MemoryMap(report),
                Reply::ReclaimedBytes(bytes) => PrivilegedReply::ReclaimedBytes(bytes),
                Reply::MemoryClean(report) => PrivilegedReply::MemoryClean(report),
                Reply::CpuSets(sets) => PrivilegedReply::CpuSets(sets),
                Reply::DpcSnapshot(snap) => PrivilegedReply::DpcSnapshot(snap),
                Reply::DpcModules(modules) => PrivilegedReply::DpcModules(modules),
                Reply::DpcTweaks(states) => PrivilegedReply::DpcTweaks(states),
                Reply::DpcTweakReport(report) => PrivilegedReply::DpcTweakReport(report),
                Reply::Error(e) => PrivilegedReply::Error(e),
                _ => PrivilegedReply::Error(ActionError::Os(tr!("host.serviceReply"))),
            })),
        })
    }

    fn ensure_kernel_sensors_ready(&self) -> Result<(), String> {
        argus_service::driver::ensure_ready()
            .map_err(|error| crate::errors::format_driver_error(&error))
    }

    fn kernel_sensors_diagnostic_status(&self) -> String {
        argus_service::driver::diagnostic_status()
    }

    fn find_handle_lockers(&self, paths: Vec<String>) -> HandleReport {
        argus_service::find_handle_lockers(paths)
    }
}

fn open_folder(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let explorer = argus_app::explorer::system_explorer().map_err(|_| tr!("host.fileMissing"))?;
    let quote = argus_app::tasks::quote;
    let command = format!(
        "{} {}",
        quote(&explorer),
        quote(dir.to_str().ok_or_else(|| tr!("host.fileMissing"))?)
    );
    argus_app::tasks::launch(0, command, false)
        .map_err(|e| std::io::Error::from_raw_os_error(e.code as i32).to_string())
}

pub fn quit(app: &Host) {
    app_commands::quit(&HostShellPort(Some(app)));
}

/// Opens the folder with `argusx.log`, for attaching to bug reports.
pub fn open_log_dir(app: &Host) -> Result<(), String> {
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    app_commands::open_log_dir(&HostShellPort(None), &dir)
}

/// Native file or folder picker.
pub fn pick_path(_app: &Host, folder: bool, task: Option<bool>) -> Option<String> {
    app_commands::pick_path(&HostShellPort(None), folder, task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppState;
    use crate::app_command::{AppCommand, AppReply, HostActionError, execute};
    use crate::native_runtime::Host;
    use crate::settings::SettingsView;
    use argus_core::history as core_history;
    use std::time::Duration;

    fn unwrap_series(reply: AppReply) -> core_history::HistorySeries {
        match reply {
            AppReply::Series(series) => series,
            _ => panic!("expected Series reply"),
        }
    }

    fn unwrap_settings(reply: AppReply) -> SettingsView {
        match reply {
            AppReply::Settings(settings) => settings,
            _ => panic!("expected Settings reply"),
        }
    }

    #[test]
    fn history_dispatch_serves_page_contracts() {
        use serde_json::json;
        let base = 1_800_000_000_000i64;
        let dir =
            std::env::temp_dir().join(format!("argusx-history-dispatch-{}", std::process::id()));
        core_history::prepare_directory(&dir, None).unwrap();
        let host = Host::for_test("dev.argusx.taskmanager.test.history-dispatch", &dir);
        let mut rec = core_history::HistoryRecorder::new(dir.clone());
        for n in 0..10 {
            rec.record(&argus_core::Snapshot {
                seq: n as u64,
                timestamp: base + n * 1000,
                system: argus_core::SystemStats {
                    cpu: 25.,
                    mem_used: 85,
                    mem_total: 100,
                    ..Default::default()
                },
                hardware: Default::default(),
                processes: Vec::new(),
                sessions: Vec::new(),
                leaks: Vec::new(),
                process_network: false,
            });
        }
        let live = unwrap_series(
            execute(
                &host,
                AppCommand::HistoryPoints {
                    from: base,
                    to: base + 9000,
                    bucket: 1000,
                    origin: base,
                    keys: vec!["cpu".into(), "absent".into()],
                },
            )
            .unwrap(),
        );
        assert_eq!(live.ts.len(), 10);
        assert_eq!(live.series["cpu"].mean[0], Some(25.));
        assert!(live.series["absent"].mean[0].is_none());
        drop(rec);
        assert_eq!(
            serde_json::to_value(
                execute(
                    &host,
                    AppCommand::HistoryEvents {
                        from: base,
                        to: base + 10_000,
                    }
                )
                .unwrap()
                .into_value()
            )
            .unwrap(),
            json!({"events":[], "truncated":false})
        );
        assert_eq!(
            execute(
                &host,
                AppCommand::HistoryEvents {
                    from: base,
                    to: base + 60_000,
                }
            )
            .unwrap()
            .into_value(),
            json!({"events":[{"kind":"mem","from":base,"to":base+60_000,"peak":85.0,"peakAt":base,"top":null}],"truncated":false})
        );
        for invalid in [
            json!({"from":base,"to":base}),
            json!({"from":2,"to":1}),
            json!({"from":0,"to":34_560_000_001i64}),
            json!({"from":i64::MIN,"to":i64::MAX}),
            json!({"from":"0","to":1}),
            json!({"to":1}),
        ] {
            let parsed = AppCommand::from_test_control("history_events", &invalid)
                .and_then(|(cmd, _)| execute(&host, cmd));
            assert!(parsed.is_err());
        }
        assert!(
            execute(
                &host,
                AppCommand::HistoryEvents {
                    from: 0,
                    to: 34_560_000_000i64,
                }
            )
            .is_ok()
        );
        assert_eq!(
            execute(&host, AppCommand::HistoryRange)
                .unwrap()
                .into_value(),
            json!([base, base + 5000])
        );
        let series = unwrap_series(
            execute(
                &host,
                AppCommand::HistoryPoints {
                    from: base,
                    to: base + 10_000,
                    bucket: 5000,
                    origin: base,
                    keys: vec!["cpu".into(), "cpuPeak".into()],
                },
            )
            .unwrap(),
        );
        assert_eq!(series.series["cpuPeak"].mean, vec![Some(25.0), Some(25.0)]);
        let frame = execute(&host, AppCommand::HistoryFrame { ts: base })
            .unwrap()
            .into_value();
        assert_eq!(frame["system"]["cpuKernel"], 0.);
        assert_eq!(frame["system"]["cpuPeak"], 25.);
        assert!(
            execute(
                &host,
                AppCommand::HistoryChannels {
                    from: base,
                    to: base + 10_000,
                }
            )
            .unwrap()
            .into_value()
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["key"] == "cpuVoltage" && v["service"] == true)
        );
        assert_eq!(
            execute(
                &host,
                AppCommand::HistoryTable {
                    from: base,
                    to: base + 10_000,
                    trend: "cpu".into(),
                    points: 4,
                }
            )
            .unwrap()
            .into_value()["recorded"],
            10_000
        );
        let usage = execute(&host, AppCommand::HistoryUsage)
            .unwrap()
            .into_value();
        assert_eq!(usage["days"], 1);
        assert_eq!(usage["breakdown"]["watch"], 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_settings_move_clear_and_reset_through_sampler_and_dispatch() {
        use serde_json::json;
        use std::sync::{Arc, mpsc};
        let root = std::env::temp_dir().join(format!(
            "argus-history-host-{:?}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
        ));
        let default = root.join("default");
        let other = root.join("other");
        core_history::prepare_directory(&default, None).unwrap();
        let meta = argus_core::MetaStore::new();
        let rules = Arc::new(argus_service::RuleRunner::spawn(false));
        let sampler = crate::sampler::Sampler::spawn(
            {
                let meta = meta.clone();
                move || argus_core::Collector::new(meta)
            },
            rules.clone(),
        );
        let (tx, rx) = mpsc::channel();
        sampler.send(crate::sampler::Control::Subscribe(
            argus_app::channel::Channel::new(move |s: argus_core::Snapshot| {
                tx.send(
                    s.processes
                        .iter()
                        .find(|p| p.pid == std::process::id())
                        .map(|p| p.create_time),
                )?;
                Ok(())
            }),
        ));
        let host = Host::for_test_with(
            "dev.argusx.taskmanager.test.history-options",
            &root.join("settings.json"),
            &default,
            true,
            AppState {
                meta,
                signatures: argus_core::SignatureStore::inactive(),
                rules,
                sampler,
                elevated: false,
                task_manager_start: false,
                services: Default::default(),
                dpc: argus_app::dpc::DpcSession::new("test", false),
                gamemode_active: std::sync::atomic::AtomicBool::new(false),
                gamemode_lock: std::sync::Mutex::new(()),
            },
        );
        let ask = |cmd: AppCommand| execute(&host, cmd).unwrap();
        ask(AppCommand::SetHistoryEnabled { enabled: true });
        let options: crate::settings::HistoryOptionsPatch = serde_json::from_value(
            json!({"keepDays":null,"keepBytes":null,"record":{"cpuExtra":false},"processes":40}),
        )
        .unwrap();
        let v = unwrap_settings(ask(AppCommand::SetHistoryOptions { options }));
        assert_eq!(v.settings.history_processes, 40);
        assert!(!v.settings.history_record.cpu_extra);
        assert!(v.settings.history_dir.is_none() && v.settings.history_keep_days.is_none());
        let bad_options: crate::settings::HistoryOptionsPatch =
            serde_json::from_value(json!({"processes":2})).unwrap();
        assert!(
            execute(
                &host,
                AppCommand::SetHistoryOptions {
                    options: bad_options
                }
            )
            .is_err()
        );
        let sample = || rx.recv_timeout(Duration::from_secs(25)).unwrap();
        sample();
        let created = sample().unwrap();
        ask(AppCommand::WatchProcess {
            action: argus_core::watch::WatchAction::Start {
                pid: std::process::id(),
                create_time: created,
                name: "test".into(),
            },
        });
        core_history::prepare_directory(&default, Some(&other)).unwrap();
        let existing = std::fs::read_dir(&default)
            .unwrap()
            .flatten()
            .find(|f| f.path().extension().is_some_and(|ext| ext == "hist"))
            .unwrap()
            .file_name();
        std::fs::write(other.join(&existing), b"existing").unwrap();
        assert!(
            execute(
                &host,
                AppCommand::HistoryMove {
                    dir: other.display().to_string(),
                    move_records: true,
                }
            )
            .is_err()
        );
        assert!(host.settings().get().history_dir.is_none());
        assert_eq!(
            ask(AppCommand::WatchProcess {
                action: argus_core::watch::WatchAction::Status,
            })
            .into_value()["liveRuns"],
            1
        );
        assert_eq!(std::fs::read(other.join(&existing)).unwrap(), b"existing");
        std::fs::remove_file(other.join(existing)).unwrap();
        // The move barrier flushes the just-observed frame and closes its writer.
        let v = ask(AppCommand::HistoryMove {
            dir: other.display().to_string(),
            move_records: true,
        })
        .into_value();
        assert_eq!(v["historyDir"], json!(other));
        assert_eq!(
            ask(AppCommand::WatchProcess {
                action: argus_core::watch::WatchAction::Status,
            })
            .into_value()["liveRuns"],
            1
        );
        assert!(other.join("program-watch.v1.bin").is_file());
        assert_eq!(std::fs::read_dir(&default).unwrap().count(), 1);
        let range = ask(AppCommand::HistoryRange).into_value();
        let frame = ask(AppCommand::HistoryFrame {
            ts: range[1].as_i64().unwrap(),
        })
        .into_value();
        assert!(frame["system"].get("cpuKernel").is_none());
        assert!(frame["system"]["cpu"].is_number());
        let usage = ask(AppCommand::HistoryUsage).into_value();
        assert_eq!(usage["limit"], json!({"days":null,"bytes":null}));
        assert!(usage["estimate"]["bytesPerDay"].as_u64().unwrap() > 0);
        assert!(
            execute(
                &host,
                AppCommand::HistoryMove {
                    dir: other.join("child").display().to_string(),
                    move_records: true,
                }
            )
            .is_err()
        );
        ask(AppCommand::SetHistoryEnabled { enabled: false });
        let v = unwrap_settings(ask(AppCommand::HistoryResetDir {
            move_records: false,
        }));
        assert!(v.settings.history_dir.is_none());
        assert!(ask(AppCommand::HistoryRange).into_value().is_null());
        ask(AppCommand::HistoryMove {
            dir: other.display().to_string(),
            move_records: false,
        });
        assert!(ask(AppCommand::HistoryRange).into_value().is_array());
        assert!(ask(AppCommand::ClearHistory).into_value().is_null());
        assert_eq!(ask(AppCommand::HistoryUsage).into_value()["bytes"], 0);
        let expired = other.join("2001-01-01.hist");
        std::fs::write(&expired, b"ARGH\x03").unwrap();
        let opt2: crate::settings::HistoryOptionsPatch =
            serde_json::from_value(json!({"keepDays":1})).unwrap();
        ask(AppCommand::SetHistoryOptions { options: opt2 });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while expired.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!expired.exists());
        let shared = root.join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join("notes"), b"keep").unwrap();
        let view = ask(AppCommand::HistoryMove {
            dir: shared.display().to_string(),
            move_records: false,
        })
        .into_value();
        let actual = shared.join("ArgusX History");
        assert_eq!(view["historyDir"], json!(actual));
        assert_eq!(
            ask(AppCommand::HistoryUsage).into_value()["dir"],
            json!(actual)
        );
        assert_eq!(
            crate::settings::SettingsStore::load(root.join("settings.json"))
                .get()
                .history_dir,
            Some(actual)
        );
        host.app().sampler.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A deletion that fails comes back with its cause, which the log keeps
    /// too, with the stage that failed but not the entry's name.
    #[test]
    fn a_failed_deletion_is_logged_with_its_cause() {
        argus_core::diagnostics::capture_helper_failures();
        let root =
            std::env::temp_dir().join(format!("argus-del-startup-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&root);
        let host = Host::for_test("dev.argusx.taskmanager.test.startup", &root);
        let name = format!("ArgusX missing entry {}", std::process::id());
        let result = delete_startup_item(host.app(), format!("hklmRun|{name}"));
        let _ = std::fs::remove_dir_all(&root);
        let log = argus_core::diagnostics::take_helper_failures();
        // Nothing of that name is there, so nothing is deleted either way:
        // without administrator rights the key does not open.
        if argus_core::privilege::is_elevated() {
            assert!(matches!(
                result,
                Err(HostActionError::Action(ActionError::NotFound))
            ));
        } else {
            assert!(matches!(
                result,
                Err(HostActionError::Action(ActionError::AccessDenied))
            ));
            assert!(
                log.iter()
                    .any(|line| line.contains("startup delete RegOpenKeyExW: ")
                        && line.contains("(0x80070005)")),
                "{log:#?}"
            );
        }
        assert!(
            log.iter()
                .any(|line| line.contains("delete startup item: source=local")),
            "{log:#?}"
        );
        assert!(log.iter().all(|line| !line.contains(&name)));
    }

    #[test]
    fn the_link_cards_open_only_their_own_pages() {
        let repo = argus_app::config::repository();
        for name in ["issues", "discussions", "releases"] {
            let address = app_commands::project_page(repo, name).expect("repository page");
            assert!(address.starts_with(&format!("{repo}/")), "{address}");
        }
        // Nothing else, so a request cannot name an address of its own.
        assert_eq!(
            app_commands::project_page(repo, "https://example.com"),
            None
        );
        assert_eq!(app_commands::project_page(repo, ""), None);
    }
}
