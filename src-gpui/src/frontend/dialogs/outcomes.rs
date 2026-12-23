//! Command completion/failure routing and shared task/service/process metadata helpers.
use super::super::*;
use super::ModalKind;
use widgets::ToastKind;

/// Whether a service's command runs a program in the Windows folder, which
/// a service of Windows's own does.
pub(in crate::frontend::dialogs) fn runs_from_windows(command: &str) -> bool {
    let command = command.trim();
    let binary = command
        .strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .or_else(|| command.split_whitespace().next())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .to_ascii_lowercase();
    binary.starts_with(&format!("{}\\", root.trim_end_matches('\\')))
        || binary.starts_with(r"\systemroot\")
        || binary.starts_with(r"system32\")
}

/// The name a deletion's notices give what it deleted: a service by its
/// display name where it has one, a startup entry by the name it shows.
pub(in crate::frontend) fn deleted_name(
    command: &str,
    meta: &crate::app_command::RequestMeta,
) -> String {
    if command == "delete_service"
        && let Some(title) = meta.title.as_deref().filter(|t| !t.is_empty())
    {
        title.to_owned()
    } else {
        meta.target_name.clone().unwrap_or_default()
    }
}

pub(in crate::frontend::dialogs) const PRIORITIES: [&str; 6] = [
    "idle",
    "belowNormal",
    "normal",
    "aboveNormal",
    "high",
    "realtime",
];

/// Executables that host other programs; a rule on one reaches them all.
pub(in crate::frontend::dialogs) const SHARED_HOSTS: [&str; 21] = [
    "msedgewebview2.exe",
    "svchost.exe",
    "dllhost.exe",
    "rundll32.exe",
    "conhost.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "taskhostw.exe",
    "taskhost.exe",
    "wudfhost.exe",
    "node.exe",
    "python.exe",
    "pythonw.exe",
    "java.exe",
    "javaw.exe",
    "dotnet.exe",
    "wscript.exe",
    "cscript.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
];

pub(in crate::frontend::dialogs) fn valid_task(command: &str) -> bool {
    !command.trim().is_empty() && command.len() <= 8192 && !command.contains(['\0', '\r', '\n'])
}

pub(in crate::frontend::dialogs) fn hex_code(code: &Value) -> Option<String> {
    code.as_i64()
        .filter(|code| *code != 0)
        .map(|code| tr!("tasks.code", code = format!("0x{:08X}", code as u32)))
}

/// The executable name as the processes report it, else as given.
pub(in crate::frontend::dialogs) fn name_of(same: &[&argus_core::ProcessRow]) -> Option<String> {
    same.first().map(|p| p.name.to_string())
}

impl Desktop {
    pub(in crate::frontend) fn command_completed(
        &mut self,
        pending: &crate::app_command::PendingCommand,
        meta: &crate::app_command::RequestMeta,
        reply: &crate::app_command::AppReply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app_command::{AppCommand, AppReply, PendingCommand, RequestMeta};
        if let AppReply::MemoryClean(report) = reply {
            self.notify_memory_clean_toast(report);
            self.request(
                AppCommand::GetSettings,
                Some("settings"),
                RequestMeta::default(),
                window,
                cx,
            );
            return;
        }
        if let AppReply::DpcTweakReport(report) = reply {
            let reverting = matches!(pending, PendingCommand::Unit("revert_dpc_tweaks"));
            self.notify_dpc_tweak_toast(report, reverting);
            self.request(
                AppCommand::DpcTweaksStatus,
                Some("dpcTweaks"),
                RequestMeta::default(),
                window,
                cx,
            );
            return;
        }
        if self.scheduling_command_completed(pending, meta, reply, window, cx) {
            return;
        }
        match pending {
            PendingCommand::Pid {
                command: "suspend_process",
                ..
            } => {
                let name = meta.target_name.as_deref().unwrap_or("");
                let msg = match (meta.tree, meta.resume) {
                    (true, true) => tr!("actions.suspendTree.resumed", name = name),
                    (true, false) => tr!("actions.suspendTree.done", name = name),
                    (false, true) => tr!("actions.suspend.off.done", name = name),
                    (false, false) => tr!("actions.suspend.on.done", name = name),
                };
                self.notify_toast(ToastKind::Success, msg);
            }
            PendingCommand::Pid {
                command: "trim_working_set",
                ..
            } => {
                let reclaimed = match reply {
                    AppReply::ReclaimedBytes(bytes) => *bytes,
                    _ => 0,
                };
                let name = meta.target_name.as_deref().unwrap_or("");
                self.notify_toast(
                    ToastKind::Success,
                    tr!(
                        "actions.trimMemory.done",
                        name = name,
                        size = theme::bytes(reclaimed as f64, false)
                    ),
                );
            }
            PendingCommand::Pid {
                command: "control_process_window",
                ..
            } if meta.window_action.is_some() => {
                let name = meta.target_name.as_deref().unwrap_or("");
                let msg = match meta.window_action {
                    Some("toggleTopmost") => tr!("actions.window.done.topmost", name = name),
                    _ => tr!("actions.window.done.center", name = name),
                };
                self.notify_toast(ToastKind::Success, msg);
            }
            PendingCommand::Unit("xlst_clean_memory") => {
                self.notify_toast(ToastKind::Success, label("governor.xlst.cleanTriggered"));
            }
            PendingCommand::Unit("import_governor_profile") => {
                if let AppReply::OptionalGovernorState(Some(state)) = reply {
                    if let Ok(val) = serde_json::to_value(state) {
                        self.data.insert("governor".into(), val);
                    }
                    self.request(
                        AppCommand::GetSettings,
                        Some("settings"),
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                    self.notify_toast(ToastKind::Success, label("governor.profile.imported"));
                }
            }
            PendingCommand::Unit("export_governor_profile") => {
                if matches!(reply, AppReply::Bool(true)) {
                    self.notify_toast(ToastKind::Success, label("governor.profile.exported"));
                }
            }
            PendingCommand::Unit("export_config") => {
                if matches!(reply, AppReply::Bool(true)) {
                    self.notify_toast(ToastKind::Success, label("settings.data.config.exported"));
                }
            }
            PendingCommand::Unit("import_config") => {
                if matches!(reply, AppReply::Bool(true)) {
                    self.request(
                        AppCommand::GetSettings,
                        Some("settings"),
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                    self.notify_toast(ToastKind::Success, label("settings.data.config.imported"));
                }
            }
            PendingCommand::Unit("set_gamemode" | "toggle_gamemode") => {
                if let AppReply::GamemodeToggle(outcome) = reply {
                    if let Ok(val) = serde_json::to_value(&outcome.view) {
                        self.data.insert("governor".into(), val);
                    }
                    self.notify_gamemode_transition(
                        outcome.enabled,
                        outcome.launched,
                        &outcome.errors,
                    );
                }
            }
            PendingCommand::Unit(
                "save_governor_profile"
                | "set_governor_profile"
                | "set_probalance"
                | "set_memory_guard"
                | "set_governor_dry_run"
                | "sync_blocked_programs"
                | "clear_governance_events"
                | "set_gamemode_actions"
                | "set_gamemode_hotkey"
                | "set_gamemode_hotkey_enabled",
            ) => {
                if let AppReply::GovernorState(state) = reply
                    && let Ok(val) = serde_json::to_value(state)
                {
                    self.data.insert("governor".into(), val);
                }
                self.request(
                    AppCommand::GetSettings,
                    Some("settings"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            PendingCommand::Unit("delete_service") => {
                let name = deleted_name("delete_service", meta);
                let pending_delete = matches!(reply, AppReply::ServiceDeletion(del) if del.pending);
                self.notify_toast(
                    ToastKind::Success,
                    if pending_delete {
                        tr!("services.delete.pending", name = name)
                    } else {
                        tr!("services.delete.done", name = name)
                    },
                );
                self.poll_page(window, cx);
            }
            PendingCommand::Unit("delete_startup_item") => {
                let name = deleted_name("delete_startup_item", meta);
                self.notify_toast(ToastKind::Success, tr!("startup.delete.done", name = name));
                self.poll_page(window, cx);
            }
            PendingCommand::Unit("complete_onboarding") => self.onboarding_saved(window, cx),
            PendingCommand::Unit("batch") => {
                if let AppReply::Batch(batch) = reply {
                    self.batch_done(batch);
                }
            }
            PendingCommand::Unit("pick_path") => {
                self.overlay.busy.remove("pick");
                let AppReply::OptionalText(Some(path)) = reply else {
                    self.overlay.busy.remove("pickHistory");
                    return;
                };
                let path = path.as_str();
                match self.overlay.modal.as_ref().map(|m| m.kind) {
                    Some(ModalKind::Task) => {
                        if let Some(input) = self.overlay.forms.get("value") {
                            let quoted = format!("\"{path}\"");
                            input.update(cx, |state, cx| {
                                state.set_value(quoted, window, cx);
                                state.focus(window, cx);
                            });
                        }
                        if let Some(modal) = &mut self.overlay.modal {
                            modal.args["failure"] = Value::Null;
                        }
                    }
                    Some(ModalKind::FileLock) => {
                        self.search_lockers(vec![path.to_owned()], window, cx)
                    }
                    // A folder for the history, from its settings card.
                    None if self.overlay.busy.remove("pickHistory") => {
                        self.data.insert("historyMoveTo".into(), json!(path));
                        self.data.insert("historyMoveRecords".into(), json!(true));
                    }
                    _ => {}
                }
            }
            PendingCommand::Unit("run_task") => {
                self.overlay.busy.remove("task");
                self.close_overlay(window, cx);
                self.notify_toast(ToastKind::Success, label("tasks.started"));
            }
            PendingCommand::Unit("sign_out_user") => self.signed_out(None),
            PendingCommand::CreateDump { pid, create_time } => {
                if let AppReply::Text(path) = reply {
                    self.dump_finished(
                        *pid,
                        *create_time,
                        meta.target_name.as_deref().unwrap_or(""),
                        Ok(path),
                    );
                }
            }
            PendingCommand::Pid {
                command: "debug_process",
                ..
            } => self.notify_toast_for(
                ToastKind::Success,
                tr!(
                    "actions.debug.started",
                    name = meta.target_name.as_deref().unwrap_or(""),
                    debugger = meta.debugger.as_deref().unwrap_or("")
                ),
                2500,
            ),
            PendingCommand::Unit("restart_explorer") => {
                let from_lockers = self.overlay.explorer_locker;
                self.explorer_finished(None);
                if from_lockers {
                    self.recheck_lockers(window, cx);
                }
            }
            PendingCommand::Unit("set_theme") => {
                let saved = self.host.settings().get();
                self.set_theme(
                    crate::platform::is_dark(saved.theme),
                    saved.theme == crate::settings::Theme::Black,
                    window,
                    cx,
                );
            }
            PendingCommand::Unit("privileged_service_status") => {
                if let AppReply::PrivilegedServiceStatus(status) = reply {
                    self.overlay.errors.remove("privilegeStatus");
                    self.notice_service_damage(status);
                    if !self.perf.dpc.paused
                        && !self.options.test
                        && self.options.fixture.is_none()
                        && self.dpc_window_active
                        && self.privileged()
                        && self.perf.dpc.state != argus_app::dpc::DpcSessionState::Running
                    {
                        self.poll_dpc(window, cx);
                    }
                }
            }
            PendingCommand::Pid {
                command: "kill_process",
                ..
            } => {
                if let Some(name) = self.overlay.locker_end_name.take() {
                    self.notify_toast_for(
                        ToastKind::Success,
                        tr!("actions.end.done", name = name),
                        2500,
                    );
                    self.recheck_lockers(window, cx);
                }
            }
            PendingCommand::Unit(
                "control_service" | "set_startup_enabled" | "close_connection",
            )
            | PendingCommand::ServiceStartType { .. } => self.poll_page(window, cx),
            PendingCommand::Unit("set_service_start_type_registry") => {
                self.notify_toast(ToastKind::Success, label("services.packaged.done"));
                self.poll_page(window, cx);
            }
            _ => self.settings_completed(pending.command_name(), reply, window, cx),
        }
    }

    /// A failed command: shown where it belongs (a card, the open dialog), or
    /// as a notice.
    pub(in crate::frontend) fn command_failed(
        &mut self,
        pending: &crate::app_command::PendingCommand,
        meta: &crate::app_command::RequestMeta,
        error: &crate::app_command::HostActionError,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app_command::{AppCommand, HostActionError, PendingCommand, RequestMeta};
        if self.scheduling_command_failed(pending, meta, &message, window, cx) {
            window.refresh();
            return;
        }
        match pending {
            PendingCommand::Unit("set_gamemode_hotkey" | "set_gamemode_hotkey_enabled") => {
                self.overlay.errors.insert("gamemodeHotkey".into(), message);
                self.request(
                    AppCommand::GovernorState,
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
                self.request(
                    AppCommand::GetSettings,
                    Some("settings"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            }
            PendingCommand::Unit("sync_blocked_programs") => {
                self.overlay
                    .errors
                    .insert("blockedPrograms".into(), message);
                cx.notify();
            }
            PendingCommand::Unit("run_task") => {
                self.overlay.busy.remove("task");
                let err_kind = error.kind();
                let target_field = match err_kind {
                    "logonFailed" => "taskPassword",
                    "emptyUser" => "taskUser",
                    _ => "value",
                };
                if let Some(input) = self
                    .overlay
                    .forms
                    .get(target_field)
                    .or_else(|| self.overlay.forms.get("value"))
                {
                    input.update(cx, |state, cx| state.focus(window, cx));
                }
                if let Some(modal) = self.task_modal_mut() {
                    modal.args["failure"] = if matches!(error, HostActionError::Message(_)) {
                        json!({"kind": "os"})
                    } else {
                        error.to_value()
                    };
                }
            }
            PendingCommand::Unit("pick_path") => {
                self.overlay.busy.remove("pick");
                self.overlay.busy.remove("pickHistory");
                self.notify_toast(ToastKind::Error, message);
            }
            PendingCommand::Unit("find_lockers") => {
                let text_error = if error.kind() == "notFound" {
                    label("fileLock.error.notFound")
                } else if error.kind() == "os" {
                    message
                } else {
                    tr!("fileLock.error.failed", error = message)
                };
                if let Some(modal) = &mut self.overlay.modal
                    && modal.kind == ModalKind::FileLock
                {
                    modal.error = Some(text_error);
                }
            }
            PendingCommand::Unit("restart_explorer") => self.explorer_finished(Some(error)),
            PendingCommand::CreateDump { pid, create_time } => self.dump_finished(
                *pid,
                *create_time,
                meta.target_name.as_deref().unwrap_or(""),
                Err(error),
            ),
            PendingCommand::Pid {
                command: "debug_process",
                pid,
            } => {
                let message = self.single_error(
                    "debug",
                    "debug_process",
                    Some(*pid),
                    meta.target_name.as_deref().unwrap_or(""),
                    error,
                );
                self.notify_toast_for(ToastKind::Error, message, 8000);
            }
            PendingCommand::Unit("sign_out_user") => self.signed_out(Some((error, &message))),
            PendingCommand::Unit("open_user_accounts") => {
                self.notify_toast(ToastKind::Error, label("processes.user.manageFailed"));
            }
            PendingCommand::Pid {
                command: "kill_process",
                ..
            } if meta.locker => {
                self.overlay.locker_end_name = None;
                self.notify_toast(ToastKind::Error, message);
            }
            // A packaged service's security descriptor keeps the SCM from
            // changing it even for administrators: offer its registry value,
            // which takes the same rights. The host says whether it acted with
            // them (`accessDeniedPrivileged`); without them the usual guidance shows.
            PendingCommand::ServiceStartType { name, start_type }
                if meta.registry_start_type_allowed
                    && matches!(error, HostActionError::AccessDeniedPrivileged) =>
            {
                self.offer_registry_start_type(
                    name.clone(),
                    *start_type,
                    meta.display.clone(),
                    window,
                    cx,
                );
            }
            _ => {
                if !self.settings_failed(pending.command_name(), error, &message, window, cx) {
                    self.notify_toast(ToastKind::Error, message);
                }
            }
        }
        window.refresh();
    }

    /// A preference write finished: when saving starts to fail, says so once
    ///.
    pub(in crate::frontend) fn preferences_written(
        &mut self,
        saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prefs.record(saved) {
            self.notify_toast(ToastKind::Error, label("settings.appearance.saveFailed"));
            window.refresh();
            cx.notify();
        }
    }
}

#[cfg(test)]
mod delete_tests {
    use super::runs_from_windows;

    #[test]
    fn services_of_windows_are_told_by_their_program() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert!(runs_from_windows(&format!(
            r"{root}\system32\svchost.exe -k netsvcs -p"
        )));
        assert!(runs_from_windows(&format!(
            r#""{}\System32\spoolsv.exe""#,
            root.to_uppercase()
        )));
        assert!(runs_from_windows(r"\SystemRoot\System32\drivers\x.sys"));
        assert!(runs_from_windows(r"System32\drivers\x.sys"));
        assert!(!runs_from_windows(
            r#""C:\Program Files\Vendor\Windows Helper\agent.exe" /service"#
        ));
        assert!(!runs_from_windows(&format!(r"{root}Old\x.exe")));
        assert!(!runs_from_windows(""));
    }
}
