//! Configuration export and import (`argusConfig` JSON bundle).
//!
//! Machine-bound, installation-bound and security-sensitive settings stay on
//! the machine: export omits them, import copies the running machine's values
//! back over whatever the file held. Preferences learned from what ran on this
//! computer (`history.kinds`) follow the same rule.

use serde::Serialize;
use serde_json::{Map, Value};

use super::Settings;
use super::store::saved_value;
use crate::preferences::Preferences;

pub const FORMAT_VERSION: u64 = 1;
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
pub const HISTORY_KINDS: &str = "history.kinds";

/// Copies machine-local settings from `local` onto `target`.
pub fn keep_local(target: &mut Settings, local: &Settings) {
    target.onboarding = local.onboarding;
    target.seen_version.clone_from(&local.seen_version);
    target.history_dir.clone_from(&local.history_dir);
    target.hardware_acceleration = local.hardware_acceleration;
    target.graphics_adapter = local.graphics_adapter.clone();
    target.kernel_sensors = local.kernel_sensors;
    target.tray_visible = local.tray_visible;
}

pub fn merge_settings(imported: &Settings, local: &Settings) -> Settings {
    let mut merged = imported.clone();
    keep_local(&mut merged, local);
    merged
}

pub fn keep_local_preferences(target: &mut Preferences, local: &Preferences) {
    match local.get(HISTORY_KINDS) {
        Some(value) => target.insert(HISTORY_KINDS.to_owned(), value.clone()),
        None => target.remove(HISTORY_KINDS),
    };
}

pub fn merge_preferences(imported: &Preferences, local: &Preferences) -> Preferences {
    let mut merged = imported.clone();
    keep_local_preferences(&mut merged, local);
    merged
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedFile<'a> {
    argus_config: u64,
    app_version: &'a str,
    exported_at: u64,
    settings: Value,
    preferences: Preferences,
}

/// Serializes `settings` and `preferences` into a pretty-printed UTF-8 JSON
/// bundle, omitting default settings and local-only fields and preferences.
pub fn export(
    settings: &Settings,
    preferences: &Preferences,
    app_version: &str,
    exported_at: u64,
) -> serde_json::Result<Vec<u8>> {
    let mut clean = settings.clone();
    keep_local(&mut clean, &Settings::default());
    let mut clean_preferences = preferences.clone();
    keep_local_preferences(&mut clean_preferences, &Preferences::new());
    serde_json::to_vec_pretty(&ExportedFile {
        argus_config: FORMAT_VERSION,
        app_version,
        exported_at,
        settings: saved_value(&clean)?,
        preferences: clean_preferences,
    })
}

#[derive(Debug, Clone)]
pub struct ImportedConfig {
    pub app_version: Option<String>,
    pub exported_at: Option<u64>,
    pub settings: Settings,
    pub preferences: Preferences,
}

/// Validates and parses an exported configuration bundle.
pub fn parse(bytes: &[u8]) -> Result<ImportedConfig, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("configuration file is too large".into());
    }
    let root: Map<String, Value> =
        serde_json::from_slice(bytes).map_err(|_| "configuration file is not valid JSON".to_string())?;
    let version = root
        .get("argusConfig")
        .and_then(Value::as_u64)
        .ok_or_else(|| "this is not an Argus configuration file".to_string())?;
    if version > FORMAT_VERSION {
        return Err(format!(
            "configuration file version {version} is newer than supported ({FORMAT_VERSION})"
        ));
    }
    let settings: Settings = serde_json::from_value(
        root.get("settings").cloned().unwrap_or_else(|| Value::Object(Map::new())),
    )
    .map_err(|error| format!("invalid settings: {error}"))?;
    let mut settings = settings;
    settings.migrate();
    let preferences: Preferences = match root.get("preferences") {
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid preferences: {error}"))?,
        None => Preferences::new(),
    };
    if preferences
        .keys()
        .any(|key| !crate::preferences::valid_key(key))
    {
        return Err("invalid preference key".into());
    }
    Ok(ImportedConfig {
        app_version: root
            .get("appVersion")
            .and_then(Value::as_str)
            .map(str::to_owned),
        exported_at: root.get("exportedAt").and_then(Value::as_u64),
        settings,
        preferences,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Settings, Preferences) {
        let mut settings = Settings::default();
        settings.theme = super::super::Theme::Light;
        settings.close_to_tray = false;
        settings.kernel_sensors = true;
        settings.history_dir = Some("D:\\elsewhere".into());
        let mut prefs = Preferences::new();
        prefs.insert("view".into(), Value::from("list"));
        prefs.insert(HISTORY_KINDS.into(), Value::from("{\"x\":1}"));
        (settings, prefs)
    }

    #[test]
    fn export_omits_local_fields_and_import_keeps_the_machines() {
        let (settings, prefs) = sample();
        let bytes = export(&settings, &prefs, "0.8.0", 42).unwrap();
        let imported = parse(&bytes).unwrap();
        assert_eq!(imported.app_version.as_deref(), Some("0.8.0"));
        assert_eq!(imported.settings.theme, super::super::Theme::Light);
        assert!(!imported.settings.close_to_tray);
        assert!(!imported.settings.kernel_sensors);
        assert!(imported.settings.history_dir.is_none());
        assert_eq!(imported.preferences.get("view"), Some(&Value::from("list")));
        assert!(!imported.preferences.contains_key(HISTORY_KINDS));

        let mut local = Settings::default();
        local.kernel_sensors = true;
        local.history_dir = Some("C:\\local".into());
        let merged = merge_settings(&imported.settings, &local);
        assert_eq!(merged.theme, super::super::Theme::Light);
        assert!(merged.kernel_sensors);
        assert_eq!(merged.history_dir, Some("C:\\local".into()));
        let mut local_prefs = Preferences::new();
        local_prefs.insert(HISTORY_KINDS.into(), Value::from("local"));
        let merged_prefs = merge_preferences(&imported.preferences, &local_prefs);
        assert_eq!(merged_prefs.get(HISTORY_KINDS), Some(&Value::from("local")));
    }

    #[test]
    fn rejects_other_files_and_future_versions() {
        assert!(parse(b"{}").is_err());
        assert!(parse(br#"{"argusConfig":2}"#).is_err());
        assert!(parse(b"not json").is_err());
    }
}
