use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use argus_app::commands::{self as app_commands, AppActionError};
use argus_app::settings::GovernorProfile;
use argus_core::inspect::{
    MemoryMapReport, ProcessFileReport, ProcessHandleReport, ProcessModule, WaitChainReport,
};
use argus_core::rules::{LaunchAction, MemoryGuardConfig, ProBalanceConfig};
use argus_core::scheduling::{
    CpuTopology, SchedulingChange, SchedulingState, ThreadAction, ThreadRow,
};
use argus_core::tr;
use serde::{Deserialize, Serialize};

use super::{ServicePrivilegeRouter, parented_file_dialog};
use crate::AppState;
use crate::hotkey::HotkeyError;
use crate::native_runtime::{Host, HostEvent};
use crate::sampler::Control;
use crate::settings::GovernorStateView;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamemodeToggleReply {
    pub view: GovernorStateView,
    pub enabled: bool,
    pub launched: usize,
    pub errors: Vec<String>,
}

pub fn governor_state(host: &Host) -> GovernorStateView {
    let app = host.app();
    let saved = host.settings().get();
    app.rules
        .set_core_isolation(saved.governor.core_isolation());
    let xlst = if let Some(snap) = host.latest().0.read().unwrap().clone() {
        app_commands::xlst_status(&snap.processes)
    } else {
        app.rules.xlst_status()
    };
    app_commands::governor_state_view_full(
        host.settings(),
        app.gamemode_active.load(Ordering::Acquire),
        app.rules.stats(),
        app.rules.probalance_stats(),
        app.rules.memory_guard_stats(),
        app.rules.events(),
        xlst,
        crate::hotkey::gamemode_error(host),
    )
}

pub fn set_governor_profile(host: &Host, profile: usize) -> Result<GovernorStateView, String> {
    let app = host.app();
    let gamemode = app.gamemode_active.load(Ordering::Acquire);
    app_commands::set_governor_profile(
        host.settings(),
        &app.sampler,
        profile,
        gamemode,
        |rules, _probalance| {
            app.rules.set_governor(rules, ProBalanceConfig::default());
        },
    )?;
    Ok(governor_state(host))
}

pub fn save_governor_profile(
    host: &Host,
    profile: GovernorProfile,
) -> Result<GovernorStateView, String> {
    let app = host.app();
    let gamemode = app.gamemode_active.load(Ordering::Acquire);
    app_commands::save_governor_profile(
        host.settings(),
        &app.sampler,
        profile,
        gamemode,
        |rules, _probalance| {
            app.rules.set_governor(rules, ProBalanceConfig::default());
        },
    )?;
    Ok(governor_state(host))
}

pub fn set_probalance(host: &Host, config: ProBalanceConfig) -> Result<GovernorStateView, String> {
    let app = host.app();
    let gamemode = app.gamemode_active.load(Ordering::Acquire);
    app_commands::set_probalance_config(
        host.settings(),
        &app.sampler,
        config,
        gamemode,
        |rules, _probalance| {
            app.rules.set_governor(rules, ProBalanceConfig::default());
        },
    )?;
    Ok(governor_state(host))
}

pub fn set_memory_guard(
    host: &Host,
    config: MemoryGuardConfig,
) -> Result<GovernorStateView, String> {
    let app = host.app();
    let gamemode = app.gamemode_active.load(Ordering::Acquire);
    app_commands::set_memory_guard_config(
        host.settings(),
        &app.sampler,
        config,
        gamemode,
        |rules, _probalance, memory_guard, dry_run| {
            app.rules
                .set_governor_full(rules, ProBalanceConfig::default(), memory_guard, dry_run);
        },
    )?;
    Ok(governor_state(host))
}

pub fn set_governor_dry_run(host: &Host, dry_run: bool) -> Result<GovernorStateView, String> {
    let app = host.app();
    let gamemode = app.gamemode_active.load(Ordering::Acquire);
    app_commands::set_governor_dry_run(
        app.elevated,
        host.settings(),
        &app.sampler,
        &ServicePrivilegeRouter,
        dry_run,
        gamemode,
        |rules, _probalance, memory_guard, dry_run| {
            app.rules
                .set_governor_full(rules, ProBalanceConfig::default(), memory_guard, dry_run);
        },
    )?;
    Ok(governor_state(host))
}

pub fn sync_blocked_programs(
    host: &Host,
    blocked: Vec<String>,
) -> Result<GovernorStateView, AppActionError> {
    let app = host.app();
    app_commands::set_blocked_programs(
        app.elevated,
        host.settings(),
        &ServicePrivilegeRouter,
        blocked,
    )?;
    Ok(governor_state(host))
}

pub fn sync_blocked_programs_startup(host: &Host) -> Result<(), AppActionError> {
    let app = host.app();
    let saved = host.settings().get();
    if saved.governor.blocked_programs.is_empty() && !saved.governor.dry_run {
        return Ok(());
    }
    app_commands::sync_blocked_programs(
        app.elevated,
        &ServicePrivilegeRouter,
        saved.governor.blocked_programs,
        !saved.governor.dry_run,
    )
}

pub fn clear_governance_events(host: &Host) -> GovernorStateView {
    app_commands::clear_governance_events(&host.app().rules);
    governor_state(host)
}

pub fn xlst_open_main() -> Result<(), AppActionError> {
    app_commands::xlst_open_main()
}

pub fn xlst_open_gamemode() -> Result<(), AppActionError> {
    app_commands::xlst_open_gamemode()
}

pub fn xlst_clean_memory() -> Result<(), AppActionError> {
    app_commands::xlst_clean_memory()
}

pub fn set_gamemode_actions(
    host: &Host,
    on_enable: Vec<LaunchAction>,
    on_disable: Vec<LaunchAction>,
) -> Result<GovernorStateView, String> {
    app_commands::set_gamemode_actions(host.settings(), on_enable, on_disable)?;
    Ok(governor_state(host))
}

pub fn set_gamemode_hotkey(host: &Host, hotkey: String) -> Result<GovernorStateView, HotkeyError> {
    crate::hotkey::set_gamemode(host, &hotkey)?;
    Ok(governor_state(host))
}

pub fn set_gamemode_hotkey_enabled(
    host: &Host,
    enabled: bool,
) -> Result<GovernorStateView, HotkeyError> {
    crate::hotkey::set_gamemode_enabled(host, enabled)?;
    Ok(governor_state(host))
}

fn transition_gamemode(host: &Host, target: Option<bool>) -> GamemodeToggleReply {
    let app = host.app();
    let (enabled, actions) = {
        let _guard = app.gamemode_lock.lock().unwrap_or_else(|e| e.into_inner());
        let previous = app.gamemode_active.load(Ordering::Acquire);
        let next = target.unwrap_or(!previous);
        let actions = if next != previous {
            app.gamemode_active.store(next, Ordering::Release);
            let saved = host.settings().get();
            app.rules
                .set_governor(saved.governor.rules(next), ProBalanceConfig::default());
            app.sampler.send(Control::Refresh);
            if next {
                saved.governor.gamemode.on_enable
            } else {
                saved.governor.gamemode.on_disable
            }
        } else {
            Vec::new()
        };
        (next, actions)
    };

    let mut launched = 0usize;
    let mut errors = Vec::new();
    for action in actions.into_iter().filter(|a| !a.is_empty()) {
        match argus_core::rules::launch_action(&action) {
            Ok(()) => launched += 1,
            Err(error) => {
                argus_core::diagnostics::warn(
                    "game mode launch action",
                    argus_core::diagnostics::io(&error),
                );
                errors.push(error.to_string());
            }
        }
    }

    GamemodeToggleReply {
        view: governor_state(host),
        enabled,
        launched,
        errors,
    }
}

pub fn set_gamemode(host: &Host, enabled: bool) -> GamemodeToggleReply {
    transition_gamemode(host, Some(enabled))
}

pub fn toggle_gamemode(host: &Host) -> GamemodeToggleReply {
    transition_gamemode(host, None)
}

/// Invoked from a dedicated background thread when `WM_HOTKEY` triggers the Game Mode shortcut.
pub fn toggle_gamemode_from_hotkey(host: &Host) {
    let reply = toggle_gamemode(host);
    host.emit(HostEvent::GamemodeToggled {
        enabled: reply.enabled,
        launched: reply.launched,
        errors: reply.errors,
    });
}

pub fn import_governor_profile(
    host: &Host,
    path: Option<String>,
) -> Result<Option<GovernorStateView>, String> {
    let chosen = match path {
        Some(p) => PathBuf::from(p),
        None => {
            let filter_name = tr!("governor.profile.jsonFilter");
            let Some(picked) = parented_file_dialog(Some(host))
                .set_title(tr!("governor.profile.import"))
                .add_filter(&filter_name, &["json"])
                .pick_file()
            else {
                return Ok(None);
            };
            picked
        }
    };
    let app = host.app();
    let gamemode = app.gamemode_active.load(Ordering::Acquire);
    app_commands::import_governor_profile(
        host.settings(),
        &app.sampler,
        &chosen,
        gamemode,
        |rules, _probalance| {
            app.rules.set_governor(rules, ProBalanceConfig::default());
        },
    )?;
    Ok(Some(governor_state(host)))
}

pub fn export_governor_profile(host: &Host, path: Option<String>) -> Result<bool, String> {
    let saved = host.settings().get();
    let index = saved.governor.active_profile + 1;
    let active = saved.governor.active().clone();
    let default_name = if active.name.trim().is_empty() {
        format!("argusx-profile-{index}.json")
    } else {
        let sanitized: String = active
            .name
            .trim()
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
                c if c.is_control() => '-',
                c => c,
            })
            .collect();
        format!("{sanitized}.json")
    };
    let chosen = match path {
        Some(p) => PathBuf::from(p),
        None => {
            let filter_name = tr!("governor.profile.jsonFilter");
            let Some(picked) = parented_file_dialog(Some(host))
                .set_title(tr!("governor.profile.export"))
                .add_filter(&filter_name, &["json"])
                .set_file_name(&default_name)
                .save_file()
            else {
                return Ok(false);
            };
            picked
        }
    };
    let bytes = serde_json::to_vec_pretty(&active).map_err(|e| e.to_string())?;
    write_profile_atomic(&chosen, &bytes).map_err(|e| e.to_string())?;
    Ok(true)
}

fn write_profile_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map(|_| ()).map_err(|e| e.error)
}

pub fn export_config(host: &Host, path: Option<String>) -> Result<bool, String> {
    let settings = host.settings().get();
    let prefs_path = host
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("preferences.json");
    let preferences = argus_app::preferences::load(&prefs_path).unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let bytes = argus_app::settings::export_config(
        &settings,
        &preferences,
        env!("CARGO_PKG_VERSION"),
        now,
    )
    .map_err(|e| e.to_string())?;
    let chosen = match path {
        Some(p) => PathBuf::from(p),
        None => {
            let filter_name = tr!("settings.data.config.jsonFilter");
            let Some(picked) = parented_file_dialog(Some(host))
                .set_title(tr!("settings.data.config.export"))
                .add_filter(&filter_name, &["json"])
                .set_file_name("argus-config.json")
                .save_file()
            else {
                return Ok(false);
            };
            picked
        }
    };
    write_profile_atomic(&chosen, &bytes).map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn import_config(host: &Host, path: Option<String>) -> Result<bool, String> {
    let chosen = match path {
        Some(p) => PathBuf::from(p),
        None => {
            let filter_name = tr!("settings.data.config.jsonFilter");
            let Some(picked) = parented_file_dialog(Some(host))
                .set_title(tr!("settings.data.config.import"))
                .add_filter(&filter_name, &["json"])
                .pick_file()
            else {
                return Ok(false);
            };
            picked
        }
    };
    let bytes = std::fs::read(&chosen).map_err(|e| e.to_string())?;
    let imported = argus_app::settings::parse_config(&bytes)?;
    let local = host.settings().get();
    let merged = argus_app::settings::merge_settings(&imported.settings, &local);
    let prefs_path = host
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("preferences.json");
    let local_prefs = argus_app::preferences::load(&prefs_path).unwrap_or_default();
    let merged_prefs = argus_app::settings::merge_preferences(&imported.preferences, &local_prefs);
    host.settings()
        .update(|settings| *settings = merged)
        .map_err(|e| e.to_string())?;
    let entries = merged_prefs
        .into_iter()
        .map(|(key, value)| (key, Some(value)))
        .collect();
    argus_app::preferences::apply(&prefs_path, entries).map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn cpu_topology() -> CpuTopology {
    app_commands::cpu_topology()
}

pub fn scheduling_state(state: &AppState, pid: u32, create_time: i64) -> SchedulingState {
    app_commands::scheduling_state(state.elevated, &ServicePrivilegeRouter, pid, create_time)
}

pub fn set_scheduling(
    state: &AppState,
    pid: u32,
    create_time: i64,
    change: SchedulingChange,
) -> Result<(), AppActionError> {
    app_commands::set_scheduling(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        change,
    )
}

pub fn suspend_process(
    state: &AppState,
    pid: u32,
    create_time: i64,
    resume: bool,
    tree: bool,
) -> Result<(), AppActionError> {
    app_commands::set_process_suspension(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        resume,
        tree,
    )
}

pub fn process_threads(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<Vec<ThreadRow>, AppActionError> {
    app_commands::process_threads(state.elevated, &ServicePrivilegeRouter, pid, create_time)
}

pub fn wait_chains(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<WaitChainReport, AppActionError> {
    app_commands::wait_chains(state.elevated, &ServicePrivilegeRouter, pid, create_time)
}

pub fn process_modules(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<Vec<ProcessModule>, AppActionError> {
    app_commands::process_modules(state.elevated, &ServicePrivilegeRouter, pid, create_time)
}

pub fn process_memory_map(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<MemoryMapReport, AppActionError> {
    app_commands::process_memory_map(state.elevated, &ServicePrivilegeRouter, pid, create_time)
}

pub fn process_handles(
    pid: u32,
    create_time: i64,
) -> Result<ProcessHandleReport, AppActionError> {
    app_commands::process_handles(pid, create_time)
}

pub fn process_files(pid: u32, create_time: i64) -> Result<ProcessFileReport, AppActionError> {
    app_commands::process_files(pid, create_time)
}

pub fn thread_cpu_sets(
    state: &AppState,
    pid: u32,
    create_time: i64,
    tid: u32,
) -> Result<Vec<u32>, AppActionError> {
    app_commands::thread_cpu_sets(
        state.elevated,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        tid,
    )
}

pub fn thread_action(
    state: &AppState,
    pid: u32,
    create_time: i64,
    tid: u32,
    action: ThreadAction,
) -> Result<(), AppActionError> {
    app_commands::control_thread(
        state.elevated,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        tid,
        action,
    )
}

#[cfg(test)]
mod tests {
    use crate::app_command::{AppCommand, AppReply, HostActionError, execute};
    use crate::hotkey::HotkeyError;
    use crate::native_runtime::Host;
    use crate::settings::{AffinityMask, GovernorProfile};
    use argus_core::actions::Priority;
    use argus_core::rules::{ProBalanceConfig, ProcessRule};

    #[test]
    fn governor_commands_roundtrip_profiles_export_import_probalance_and_gamemode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let host = Host::for_test("dev.argusx.test.governor", dir.path());

        let profile = GovernorProfile {
            name: "Latency Tuned".into(),
            rules: vec![ProcessRule {
                id: "r-ord".into(),
                name: "chrome.exe".into(),
                enabled: true,
                priority: Some(Priority::BelowNormal),
                efficiency: Some(true),
                ..Default::default()
            }],
            gamemode_rules: vec![ProcessRule {
                id: "r-gm".into(),
                name: "game.exe".into(),
                enabled: true,
                priority: Some(Priority::High),
                priority_boost: Some(true),
                ..Default::default()
            }],
            masks: vec![AffinityMask {
                id: "m-p".into(),
                name: "P-Cores".into(),
                mask: 0xFF,
                cpu_sets: vec![0, 1, 2, 3],
            }],
            core_isolation_mask: 0x0F,
        };

        let reply = execute(&host, AppCommand::SaveGovernorProfile { profile }).expect("save");
        let AppReply::GovernorState(state) = reply else {
            panic!("expected GovernorState");
        };
        assert_eq!(state.settings.profiles[0].name, "Latency Tuned");
        assert_eq!(state.settings.profiles[0].rules.len(), 1);
        assert_eq!(state.settings.profiles[0].gamemode_rules.len(), 1);
        assert_eq!(state.settings.profiles[0].masks.len(), 1);

        let export_path = dir.path().join("exported-profile.json");
        let exported = execute(
            &host,
            AppCommand::ExportGovernorProfile {
                path: Some(export_path.to_string_lossy().into_owned()),
            },
        )
        .expect("export");
        assert!(matches!(exported, AppReply::Bool(true)));
        assert!(export_path.is_file());

        let switched =
            execute(&host, AppCommand::SetGovernorProfile { profile: 2 }).expect("switch");
        let AppReply::GovernorState(switched_state) = switched else {
            panic!("expected GovernorState");
        };
        assert_eq!(switched_state.settings.active_profile, 2);
        assert!(switched_state.settings.profiles[2].rules.is_empty());

        let imported = execute(
            &host,
            AppCommand::ImportGovernorProfile {
                path: Some(export_path.to_string_lossy().into_owned()),
            },
        )
        .expect("import");
        let AppReply::OptionalGovernorState(Some(imported_state)) = imported else {
            panic!("expected OptionalGovernorState(Some)");
        };
        assert_eq!(imported_state.settings.profiles[2].name, "Latency Tuned");
        assert_eq!(
            imported_state.settings.profiles[2].rules[0].name,
            "chrome.exe"
        );
        assert_eq!(
            imported_state.settings.profiles[2].gamemode_rules[0].name,
            "game.exe"
        );
        assert_eq!(imported_state.settings.profiles[2].masks[0].mask, 0xFF);

        let pb_reply = execute(
            &host,
            AppCommand::SetProBalance {
                config: ProBalanceConfig {
                    enabled: true,
                    cpu_threshold: 75.0,
                    process_cpu_threshold: 20.0,
                    recovery_cpu_threshold: 12.0,
                    consecutive_samples: 3,
                    ..ProBalanceConfig::default()
                },
            },
        )
        .expect("set probalance");
        let AppReply::GovernorState(pb_state) = pb_reply else {
            panic!("expected GovernorState");
        };
        assert!(pb_state.settings.probalance.enabled);
        assert_eq!(pb_state.settings.probalance.cpu_threshold, 75.0);

        let gm_on = execute(&host, AppCommand::ToggleGamemode).expect("toggle on");
        let AppReply::GamemodeToggle(on_reply) = gm_on else {
            panic!("expected GamemodeToggle");
        };
        assert!(on_reply.enabled);
        assert!(on_reply.view.gamemode_active);

        let gm_off = execute(&host, AppCommand::ToggleGamemode).expect("toggle off");
        let AppReply::GamemodeToggle(off_reply) = gm_off else {
            panic!("expected GamemodeToggle");
        };
        assert!(!off_reply.enabled);
        assert!(!off_reply.view.gamemode_active);

        let mg_reply = execute(
            &host,
            AppCommand::SetMemoryGuard {
                config: argus_core::rules::MemoryGuardConfig {
                    enabled: true,
                    high_percent: 88.0,
                    sustain_secs: 12,
                    min_working_set_mb: 256,
                    cooldown_secs: 180,
                    max_processes: 4,
                },
            },
        )
        .expect("set memory guard");
        let AppReply::GovernorState(mg_state) = mg_reply else {
            panic!("expected GovernorState");
        };
        assert!(mg_state.settings.memory_guard.enabled);
        assert_eq!(mg_state.settings.memory_guard.high_percent, 88.0);
        assert_eq!(mg_state.settings.memory_guard.min_working_set_mb, 256);

        let cleared = execute(&host, AppCommand::ClearGovernanceEvents).expect("clear events");
        assert!(matches!(cleared, AppReply::GovernorState(_)));
    }

    #[test]
    fn set_gamemode_hotkey_detects_self_conflict_with_main_hotkey() {
        let dir = tempfile::tempdir().expect("tempdir");
        let host = Host::for_test("dev.argusx.test.governor-hotkey", dir.path());
        let main_hotkey = host.settings().get().hotkey;
        let err = match execute(
            &host,
            AppCommand::SetGamemodeHotkey {
                hotkey: main_hotkey,
            },
        ) {
            Err(err) => err,
            Ok(_) => panic!("expected self conflict error"),
        };
        assert!(matches!(
            err,
            HostActionError::Hotkey(HotkeyError::SelfConflict { .. })
        ));
    }
}
