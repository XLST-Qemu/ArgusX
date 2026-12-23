use argus_app::commands as app_commands;
use argus_app::dpc::{DpcPoll, DpcSessionState};
use argus_core::dpc::{DpcModule, DpcThresholds};
use argus_core::dpc_tweaks::{DpcTweakReport, DpcTweakState, DpcTweakTargets};

use super::ServicePrivilegeRouter;
use super::settings::settings_view;
use crate::AppState;
use crate::app_command::HostActionError;
use crate::native_runtime::Host;
use crate::settings::SettingsView;

pub fn dpc_start(host: &Host) -> DpcSessionState {
    app_commands::dpc_start(host.settings(), &host.app().dpc, &ServicePrivilegeRouter)
}

pub fn dpc_stop(state: &AppState) {
    app_commands::dpc_stop(&state.dpc, &ServicePrivilegeRouter);
}

pub fn dpc_poll(host: &Host) -> DpcPoll {
    app_commands::dpc_poll(host.settings(), &host.app().dpc, &ServicePrivilegeRouter)
}

pub fn dpc_modules(state: &AppState) -> Vec<DpcModule> {
    app_commands::dpc_modules(&state.dpc, &ServicePrivilegeRouter)
}

pub fn dpc_clear(state: &AppState) {
    app_commands::dpc_clear(&state.dpc, &ServicePrivilegeRouter);
}

pub fn set_dpc_thresholds(host: &Host, thresholds: DpcThresholds) -> Result<SettingsView, String> {
    app_commands::set_dpc_thresholds(
        host.settings(),
        &host.app().dpc,
        &ServicePrivilegeRouter,
        thresholds,
    )?;
    Ok(settings_view(host))
}

pub fn set_dpc_background(host: &Host, enabled: bool) -> Result<SettingsView, String> {
    app_commands::set_dpc_background(
        host.settings(),
        &host.app().dpc,
        &ServicePrivilegeRouter,
        enabled,
    )?;
    Ok(settings_view(host))
}

pub fn dpc_set_window_active(host: &Host, active: bool) -> Option<DpcSessionState> {
    app_commands::dpc_set_window_active(
        host.settings(),
        &host.app().dpc,
        &ServicePrivilegeRouter,
        active,
    )
}

pub fn dpc_tweaks_status(host: &Host) -> Result<Vec<DpcTweakState>, HostActionError> {
    app_commands::dpc_tweaks_status(host.app().elevated, &ServicePrivilegeRouter)
        .map_err(HostActionError::from)
}

pub fn apply_dpc_tweaks(
    host: &Host,
    targets: DpcTweakTargets,
) -> Result<DpcTweakReport, HostActionError> {
    app_commands::apply_dpc_tweaks(host.app().elevated, &ServicePrivilegeRouter, targets)
        .map_err(HostActionError::from)
}

pub fn revert_dpc_tweaks(host: &Host) -> Result<DpcTweakReport, HostActionError> {
    app_commands::revert_dpc_tweaks(host.app().elevated, &ServicePrivilegeRouter)
        .map_err(HostActionError::from)
}
