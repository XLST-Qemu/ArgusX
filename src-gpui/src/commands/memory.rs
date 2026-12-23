use argus_app::commands as app_commands;
use argus_core::memory::{MemoryCleanPreset, MemoryCleanReport, MemoryCleanTargets};

use super::{ServicePrivilegeRouter, settings::settings_view};
use crate::app_command::HostActionError;
use crate::hotkey::HotkeyError;
use crate::native_runtime::{Host, HostEvent};
use crate::settings::{MemoryCleanerPrefs, SettingsView};

/// Runs the system memory cleanup through the privileged service (or locally when
/// ArgusX itself is elevated), then records the result in persistent history.
pub fn clean_memory(
    host: &Host,
    preset: MemoryCleanPreset,
    targets: MemoryCleanTargets,
    trigger: &str,
) -> Result<MemoryCleanReport, HostActionError> {
    let app = host.app();
    let report = app_commands::clean_memory(
        app.elevated,
        &app.sampler,
        &ServicePrivilegeRouter,
        preset,
        targets,
    )
    .map_err(HostActionError::from)?;
    let at = argus_core::memory::now_unix_ms();
    if let Err(error) = host.settings().update(|settings| {
        settings.memory_cleaner.record(trigger, &report, at);
    }) {
        log::warn!("memory clean history not saved: {error}");
    }
    Ok(report)
}

/// Saves user-editable cleaner preferences while preserving history and timestamps.
pub fn set_memory_cleaner_config(
    host: &Host,
    mut prefs: MemoryCleanerPrefs,
) -> Result<SettingsView, HostActionError> {
    prefs.normalize();
    host.settings()
        .update(|settings| {
            settings.memory_cleaner.prefs = prefs;
        })
        .map_err(|error| HostActionError::from(error.to_string()))?;
    Ok(settings_view(host))
}

pub fn set_memory_hotkey(host: &Host, hotkey: String) -> Result<SettingsView, String> {
    crate::hotkey::set_memory(host, &hotkey).map_err(|error| hotkey_error_text(&error))?;
    Ok(settings_view(host))
}

pub fn set_memory_hotkey_enabled(host: &Host, enabled: bool) -> Result<SettingsView, String> {
    crate::hotkey::set_memory_enabled(host, enabled).map_err(|error| hotkey_error_text(&error))?;
    Ok(settings_view(host))
}

/// Invoked from a background thread when the memory cleanup hotkey fires.
pub fn clean_memory_from_hotkey(host: &Host) {
    let prefs = host.settings().get().memory_cleaner.prefs;
    let result = clean_memory(host, prefs.preset, prefs.targets(), "hotkey").map_err(|error| {
        error
            .localized_message()
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_else(|| error.kind().to_owned())
    });
    host.emit(HostEvent::MemoryCleanFinished(Box::new(result)));
}

fn hotkey_error_text(error: &HotkeyError) -> String {
    match error {
        HotkeyError::SelfConflict { .. } => "hotkey conflicts with another ArgusX shortcut".into(),
        HotkeyError::Taken { .. } => "hotkey is already used by another program".into(),
        HotkeyError::Invalid { .. } => "hotkey combination is not supported".into(),
        HotkeyError::Failed { code, .. } => format!("hotkey registration failed ({code})"),
        HotkeyError::SaveFailed => "hotkey could not be saved".into(),
    }
}
