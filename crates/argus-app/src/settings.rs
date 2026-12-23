//! User settings that the native side needs before the UI loads (language,
//! theme, hotkey, close behavior, autostart, process rules, history recording,
//! updates and what a new version shows first, onboarding), persisted as JSON
//! in the app config dir.
//!
//! A save writes only what differs from the defaults (`saved`): a setting
//! never changed follows the default of whichever version reads it, so a
//! changed default needs no migration. Files earlier versions wrote in full
//! shrink to that with their next save, and every version saves on its first
//! start (`seen_version`).

mod graphics;
mod store;
mod transfer;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use argus_core::dpc::DpcThresholds;
use argus_core::history::{HistoryDetail, HistoryLimit, HistoryOptions, RecordGroups, Recording};
use argus_core::i18n::Locale;
use argus_core::memory::{
    MAX_CLEAN_LOG_ENTRIES, MemoryCleanLogEntry, MemoryCleanPreset, MemoryCleanReport,
    MemoryCleanTargets,
};
use argus_core::rules::{LaunchAction, MemoryGuardConfig, ProBalanceConfig, ProcessRule};
use argus_core::scheduling::is_valid_thread_priority;
pub use graphics::{GraphicsAdapter, SelectedAdapter, adapter_ordinals};
use serde::{Deserialize, Serialize};
pub(crate) use store::write as write_atomic;
pub use store::{SettingsStore, SettingsView};
pub use transfer::{
    FORMAT_VERSION as CONFIG_FORMAT_VERSION, ImportedConfig, export as export_config,
    keep_local, merge_preferences, merge_settings, parse as parse_config,
};

pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Escape";
pub const DEFAULT_GAMEMODE_HOTKEY: &str = "Ctrl+Alt+G";
pub const DEFAULT_MEMORY_HOTKEY: &str = "Ctrl+Alt+M";
/// Number of scheduling profiles kept by Governor.
pub const PROFILE_COUNT: usize = 4;
/// Refresh cadences offered by Governor, ms.
pub const GOVERNOR_INTERVALS: [u64; 7] = [250, 500, 1000, 2000, 5000, 10_000, 30_000];
/// The cadences on offer while minimized or in the tray, ms (Settings and the
/// onboarding offer the same list).
pub const BACKGROUND_INTERVALS: [u64; 6] = [500, 1000, 2000, 5000, 10_000, 30_000];
pub const DEFAULT_BACKGROUND_INTERVAL: u64 = 5000;

/// The UI language: a locale, or the Windows display language. Stored as the
/// tag; one this version does not know (from a newer Argus) reads as `System`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Language {
    #[default]
    System,
    Locale(Locale),
}

impl Language {
    pub fn resolve(self) -> Locale {
        match self {
            Language::System => Locale::system(),
            Language::Locale(locale) => locale,
        }
    }
}

impl From<String> for Language {
    fn from(tag: String) -> Self {
        Locale::from_tag(&tag).map_or(Language::System, Language::Locale)
    }
}

impl From<Language> for String {
    fn from(language: Language) -> Self {
        match language {
            Language::System => "system".into(),
            Language::Locale(locale) => locale.tag().into(),
        }
    }
}

/// The color theme: light, dark, pure black, or the Windows app mode. Stored
/// as its name; one this version does not know reads as `System`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    Black,
}

impl Theme {
    pub fn is_black(self) -> bool {
        matches!(self, Self::Black)
    }
}

impl From<String> for Theme {
    fn from(name: String) -> Self {
        match name.as_str() {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            "black" => Theme::Black,
            _ => Theme::System,
        }
    }
}

impl From<Theme> for String {
    fn from(theme: Theme) -> Self {
        match theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Black => "black",
        }
        .into()
    }
}

/// What the tray icon shows: the app's icon, or the CPU load live as the
/// recent samples (`Load`), as the share of a hundred dots, or as a figure.
/// Stored as its name; one this version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum TrayIcon {
    #[default]
    Logo,
    Load,
    Share,
    Number,
}

impl From<String> for TrayIcon {
    fn from(name: String) -> Self {
        match name.as_str() {
            "logo" => TrayIcon::Logo,
            "load" => TrayIcon::Load,
            "share" => TrayIcon::Share,
            "number" => TrayIcon::Number,
            _ => Self::default(),
        }
    }
}

impl From<TrayIcon> for String {
    fn from(icon: TrayIcon) -> Self {
        match icon {
            TrayIcon::Logo => "logo",
            TrayIcon::Load => "load",
            TrayIcon::Share => "share",
            TrayIcon::Number => "number",
        }
        .into()
    }
}

/// Which releases count as updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    /// Prereleases as well as stable releases.
    Beta,
}

/// How update requests reach GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateRoute {
    /// GitHub first, then the proxies.
    #[default]
    Auto,
    Direct,
    /// Only the chosen proxy.
    Proxy,
}

/// A named affinity preset: a group-0 mask and the CPU sets it selects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AffinityMask {
    pub id: String,
    pub name: String,
    pub mask: u64,
    pub cpu_sets: Vec<u32>,
}

/// One Governor scheduling profile: ordinary process rules, Game Mode rules,
/// and reusable affinity/CPU-set presets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GovernorProfile {
    /// Empty uses the localized `"Profile N"`.
    pub name: String,
    pub rules: Vec<ProcessRule>,
    pub gamemode_rules: Vec<ProcessRule>,
    pub masks: Vec<AffinityMask>,
    /// Isolation-zone logical processors (group 0 bitmask) for core rules;
    /// 0 turns core isolation off.
    pub core_isolation_mask: u64,
}

impl GovernorProfile {
    /// Validates and sanitizes an imported or edited profile before persisting.
    pub fn validate_and_normalize(&mut self) -> Result<(), String> {
        const MAX_RULES: usize = 512;
        const MAX_MASKS: usize = 128;
        const MAX_CPU_SETS: usize = 1024;
        const MAX_TEXT: usize = 256;

        if self.name.len() > MAX_TEXT {
            return Err("profile name is too long".into());
        }
        if self.rules.len() > MAX_RULES || self.gamemode_rules.len() > MAX_RULES {
            return Err("profile exceeds maximum rule count".into());
        }
        if self.masks.len() > MAX_MASKS {
            return Err("profile exceeds maximum mask count".into());
        }
        for (idx, mask) in self.masks.iter_mut().enumerate() {
            if mask.name.len() > MAX_TEXT || mask.id.len() > MAX_TEXT {
                return Err("affinity mask name or id is too long".into());
            }
            if mask.cpu_sets.len() > MAX_CPU_SETS {
                return Err("affinity mask exceeds maximum CPU set count".into());
            }
            if mask.id.trim().is_empty() {
                mask.id = format!("mask-{idx}");
            }
        }
        for list in [&mut self.rules, &mut self.gamemode_rules] {
            for (idx, rule) in list.iter_mut().enumerate() {
                if rule.name.len() > MAX_TEXT
                    || rule.id.len() > MAX_TEXT
                    || rule.service.as_ref().is_some_and(|s| s.len() > MAX_TEXT)
                {
                    return Err("rule pattern is too long".into());
                }
                if rule.id.trim().is_empty() {
                    rule.id = format!("rule-{idx}");
                }
                if rule.affinity == Some(0) {
                    rule.affinity = None;
                }
                if rule
                    .cpu_sets
                    .as_ref()
                    .is_some_and(|s| s.len() > MAX_CPU_SETS)
                {
                    return Err("rule CPU sets exceed maximum count".into());
                }
                if rule.io_priority.is_some_and(|p| !p.settable()) {
                    return Err("rule specifies kernel-reserved I/O priority".into());
                }
                if let Some(cap) = &mut rule.cpu_cap {
                    if !cap.is_finite() || !(*cap >= 0.1 && *cap <= 100.0) {
                        return Err("rule specifies an out-of-range CPU cap".into());
                    }
                    *cap = (*cap * 10.0).round() / 10.0;
                }
                if rule
                    .memory_cap_mb
                    .is_some_and(|mb| mb == 0 || mb > 16 * 1024 * 1024)
                {
                    return Err("rule specifies an invalid memory cap".into());
                }
                if rule.scheduling_class.is_some_and(|class| class > 9) {
                    return Err("rule specifies an invalid time slice class".into());
                }
                if let Some(cond) = &mut rule.when {
                    cond.normalize();
                    if !cond.has_threshold() {
                        rule.when = None;
                    }
                }
                rule.restore_job_quota = false;
                if rule.threads.len() > 64 {
                    return Err("rule exceeds maximum thread rule count".into());
                }
                for tr in &rule.threads {
                    if tr.description.len() > MAX_TEXT || tr.module.len() > MAX_TEXT {
                        return Err("thread rule pattern is too long".into());
                    }
                    if tr.priority.is_some_and(|p| !is_valid_thread_priority(p)) {
                        return Err("thread rule specifies an invalid Win32 thread priority".into());
                    }
                    if tr.cpu_sets.as_ref().is_some_and(|s| s.len() > MAX_CPU_SETS) {
                        return Err("thread rule CPU sets exceed maximum count".into());
                    }
                }
            }
        }
        Ok(())
    }
}

/// Game Mode configuration: toggle hotkey and programs launched on enter/exit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gamemode {
    #[serde(deserialize_with = "lenient_gamemode_hotkey")]
    pub hotkey: String,
    pub hotkey_enabled: bool,
    pub on_enable: Vec<LaunchAction>,
    pub on_disable: Vec<LaunchAction>,
}

impl Default for Gamemode {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_GAMEMODE_HOTKEY.into(),
            hotkey_enabled: false,
            on_enable: Vec::new(),
            on_disable: Vec::new(),
        }
    }
}

/// User-editable part of the memory cleaner page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryCleanerPrefs {
    #[serde(deserialize_with = "lenient_memory_preset")]
    pub preset: MemoryCleanPreset,
    #[serde(deserialize_with = "lenient_default")]
    pub custom_targets: MemoryCleanTargets,
    pub auto_threshold_enabled: bool,
    pub auto_threshold_percent: u8,
    pub auto_interval_enabled: bool,
    pub auto_interval_minutes: u32,
    pub cooldown_seconds: u32,
    #[serde(deserialize_with = "lenient_memory_hotkey")]
    pub hotkey: String,
    pub hotkey_enabled: bool,
}

impl Default for MemoryCleanerPrefs {
    fn default() -> Self {
        Self {
            preset: MemoryCleanPreset::Gentle,
            custom_targets: MemoryCleanTargets::gentle(),
            auto_threshold_enabled: false,
            auto_threshold_percent: 80,
            auto_interval_enabled: false,
            auto_interval_minutes: 30,
            cooldown_seconds: 60,
            hotkey: DEFAULT_MEMORY_HOTKEY.into(),
            hotkey_enabled: false,
        }
    }
}

impl MemoryCleanerPrefs {
    pub fn normalize(&mut self) {
        self.custom_targets = self.custom_targets.normalized();
        if !self.custom_targets.any() {
            self.custom_targets = MemoryCleanTargets::gentle();
        }
        self.auto_threshold_percent = self.auto_threshold_percent.clamp(50, 95);
        self.auto_interval_minutes = self.auto_interval_minutes.clamp(5, 1440);
        self.cooldown_seconds = self.cooldown_seconds.clamp(10, 3600);
        if self.hotkey.trim().is_empty() {
            self.hotkey = DEFAULT_MEMORY_HOTKEY.into();
        }
        if self.hotkey.len() > 64 {
            self.hotkey = DEFAULT_MEMORY_HOTKEY.into();
        }
    }

    pub fn targets(&self) -> MemoryCleanTargets {
        self.preset.targets(self.custom_targets)
    }
}

/// Memory cleaner configuration, cleanup history and last auto-clean timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryCleanerSettings {
    #[serde(flatten)]
    pub prefs: MemoryCleanerPrefs,
    pub history: Vec<MemoryCleanLogEntry>,
    pub last_clean_at: Option<i64>,
}

impl Default for MemoryCleanerSettings {
    fn default() -> Self {
        Self {
            prefs: MemoryCleanerPrefs::default(),
            history: Vec::new(),
            last_clean_at: None,
        }
    }
}

impl MemoryCleanerSettings {
    pub fn normalize(&mut self) {
        self.prefs.normalize();
        self.history.truncate(MAX_CLEAN_LOG_ENTRIES);
    }

    pub fn record(&mut self, trigger: &str, report: &MemoryCleanReport, at: i64) {
        self.history.insert(
            0,
            MemoryCleanLogEntry::from_report(at, trigger.to_owned(), report),
        );
        self.history.truncate(MAX_CLEAN_LOG_ENTRIES);
        self.last_clean_at = Some(at);
    }
}

/// Process Governor configuration: 4 profiles, Game Mode, ProBalance, MemoryGuard,
/// IFEO blocked programs, dry-run simulation mode, and GUI refresh cadence
/// (tray cadence uses `Settings::tray_interval` directly).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Governor {
    pub active_profile: usize,
    pub profiles: Vec<GovernorProfile>,
    pub gamemode: Gamemode,
    pub probalance: ProBalanceConfig,
    pub memory_guard: MemoryGuardConfig,
    pub blocked_programs: Vec<String>,
    pub dry_run: bool,
    pub gui_refresh_ms: u64,
}

impl Default for Governor {
    fn default() -> Self {
        Self {
            active_profile: 0,
            profiles: vec![GovernorProfile::default(); PROFILE_COUNT],
            gamemode: Gamemode::default(),
            probalance: ProBalanceConfig::default(),
            memory_guard: MemoryGuardConfig::default(),
            blocked_programs: Vec::new(),
            dry_run: false,
            gui_refresh_ms: 1000,
        }
    }
}

impl Governor {
    pub fn normalize(&mut self) {
        self.profiles
            .resize_with(PROFILE_COUNT, GovernorProfile::default);
        self.profiles.truncate(PROFILE_COUNT);
        self.active_profile = self.active_profile.min(PROFILE_COUNT - 1);
        self.probalance.normalize();
        self.memory_guard.normalize();
        let mut dedup = std::collections::BTreeSet::new();
        for item in &self.blocked_programs {
            if let Ok(clean) = argus_core::block::validate_blocked_exe(item) {
                dedup.insert(clean);
                if dedup.len() >= argus_core::block::MAX_BLOCKED_PROGRAMS {
                    break;
                }
            }
        }
        self.blocked_programs = dedup.into_iter().collect();
        if self.gamemode.hotkey.trim().is_empty() {
            self.gamemode.hotkey = DEFAULT_GAMEMODE_HOTKEY.into();
        }
        if !GOVERNOR_INTERVALS.contains(&self.gui_refresh_ms) {
            self.gui_refresh_ms = 1000;
        }
    }

    pub fn active(&self) -> &GovernorProfile {
        self.profiles
            .get(self.active_profile)
            .unwrap_or(&self.profiles[0])
    }

    pub fn active_mut(&mut self) -> &mut GovernorProfile {
        let index = self
            .active_profile
            .min(self.profiles.len().saturating_sub(1));
        &mut self.profiles[index]
    }

    /// Scheduling rules in effect: when Game Mode is ON, `gamemode_rules` apply
    /// exclusively (and restore back to ordinary `rules` or `OriginalProcessState`
    /// when Game Mode turns OFF).
    pub fn rules(&self, gamemode: bool) -> Vec<ProcessRule> {
        let profile = self.active();
        if gamemode {
            profile.gamemode_rules.clone()
        } else {
            profile.rules.clone()
        }
    }

    pub fn masks(&self) -> &[AffinityMask] {
        &self.active().masks
    }

    /// Core-isolation configuration of the active profile.
    pub fn core_isolation(&self) -> argus_core::core_isolation::CoreIsolationConfig {
        argus_core::core_isolation::CoreIsolationConfig {
            isolation_mask: self.active().core_isolation_mask,
        }
    }
}

/// Groups of settings in it (such as what history records) are saved
/// without their defaults too: their structs read a missing field as its
/// default (`#[serde(default)]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: Language,
    pub theme: Theme,
    /// The onboarding version last completed or skipped; 0 before the first.
    /// The UI owns the numbering (`onboardingVersion` in resources/desktop.json).
    pub onboarding: u32,
    /// The version whose first start has been dealt with: its changes shown
    /// or announced, or nothing to show (a fresh install). Empty until a
    /// version that records it has run.
    pub seen_version: String,
    /// Closing the window keeps ArgusX running in the tray.
    pub close_to_tray: bool,
    /// Whether the tray icon shows. Off, ArgusX still runs in the background.
    pub tray_visible: bool,
    /// What the tray icon shows.
    pub tray_icon: TrayIcon,
    /// How often to sample while the window is minimized, ms; one of
    /// `BACKGROUND_INTERVALS`.
    pub minimized_interval: u64,
    /// How often to sample while ArgusX is in the tray, ms.
    pub tray_interval: u64,
    /// Global shortcut that shows/hides the window, e.g. `Ctrl+Alt+Escape`
    /// (see hotkey.rs); empty disables it.
    #[serde(deserialize_with = "lenient_hotkey")]
    pub hotkey: String,
    /// Whether `hotkey` is registered; turning it off keeps the combination.
    pub hotkey_enabled: bool,
    /// Process Governor profiles, Game Mode, and ProBalance configuration.
    #[serde(deserialize_with = "lenient_default")]
    pub governor: Governor,
    /// Legacy flat rules saved before Governor profiles existed; migrated into
    /// `governor.profiles[0].rules` on load and omitted when saving.
    #[serde(default, skip_serializing)]
    pub rules: Vec<ProcessRule>,
    /// Record history for the history page.
    pub history: bool,
    pub history_keep_days: Option<u32>,
    pub history_keep_bytes: Option<u64>,
    #[serde(deserialize_with = "lenient_default")]
    pub history_detail: HistoryDetail,
    pub history_dir: Option<PathBuf>,
    #[serde(deserialize_with = "lenient_default")]
    pub history_record: RecordGroups,
    pub history_processes: u32,
    /// Opt-in CPU sensors; an explicit enable action prepares PawnIO if needed.
    pub kernel_sensors: bool,
    /// Check for updates in the background.
    pub update_check: bool,
    /// Say in a Windows notification that an update waits while the window
    /// is not the one in use; off, only the window says it once shown.
    pub update_notify: bool,
    pub update_channel: UpdateChannel,
    pub update_route: UpdateRoute,
    /// GitHub proxy prefix, e.g. `https://gh-proxy.com/`.
    pub update_proxy: String,
    /// Show what a new version changed on its first start; off, a notice
    /// says it was updated instead.
    pub whats_new: bool,
    /// Draw the interface with the graphics card; off, the system's software
    /// rasterizer draws it on the processor.
    pub hardware_acceleration: bool,
    /// Which graphics card draws the interface while `hardware_acceleration` is on.
    #[serde(deserialize_with = "lenient_default")]
    pub graphics_adapter: GraphicsAdapter,
    /// Auto-start Windows services disabled from the Startup page, mapped to
    /// their prior start type (`"auto"` or `"autoDelayed"`).
    #[serde(deserialize_with = "lenient_default")]
    pub disabled_startup_services: BTreeMap<String, String>,
    /// DPC/ISR warning and critical latency thresholds (µs).
    #[serde(deserialize_with = "lenient_default")]
    pub dpc_thresholds: DpcThresholds,
    /// Keep the DPC ETW session running in the background while the DPC page is closed.
    pub dpc_background: bool,
    /// Memory cleaner presets, automatic cleanup, history and hotkey.
    #[serde(deserialize_with = "lenient_default")]
    pub memory_cleaner: MemoryCleanerSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: Theme::default(),
            onboarding: 0,
            seen_version: String::new(),
            close_to_tray: true,
            tray_visible: true,
            tray_icon: TrayIcon::default(),
            minimized_interval: DEFAULT_BACKGROUND_INTERVAL,
            tray_interval: DEFAULT_BACKGROUND_INTERVAL,
            hotkey: DEFAULT_HOTKEY.into(),
            hotkey_enabled: true,
            governor: Governor::default(),
            rules: Vec::new(),
            history: true,
            history_keep_days: HistoryLimit::default().days,
            history_keep_bytes: HistoryLimit::default().bytes,
            history_detail: HistoryDetail::default(),
            history_dir: None,
            history_record: RecordGroups::default(),
            history_processes: Recording::default().processes,
            kernel_sensors: false,
            update_check: true,
            update_notify: true,
            update_channel: UpdateChannel::default(),
            update_route: UpdateRoute::default(),
            update_proxy: crate::config::PROXY_PRESETS[0].into(),
            whats_new: true,
            hardware_acceleration: true,
            graphics_adapter: GraphicsAdapter::default(),
            disabled_startup_services: BTreeMap::new(),
            dpc_thresholds: DpcThresholds::default(),
            dpc_background: false,
            memory_cleaner: MemoryCleanerSettings::default(),
        }
    }
}

/// A missing limit is unchanged. An explicit JSON null clears that limit.
fn nullable_limit<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryOptionsPatch {
    #[serde(deserialize_with = "nullable_limit")]
    keep_days: Option<Option<u32>>,
    #[serde(deserialize_with = "nullable_limit")]
    keep_bytes: Option<Option<u64>>,
    detail: Option<HistoryDetail>,
    record: Option<RecordPatch>,
    processes: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct RecordPatch {
    cpu_extra: Option<bool>,
    sensors: Option<bool>,
    memory_detail: Option<bool>,
    counts: Option<bool>,
    disks: Option<bool>,
    nics: Option<bool>,
    gpus: Option<bool>,
    battery_detail: Option<bool>,
    process_disk: Option<bool>,
    process_network: Option<bool>,
    process_gpu: Option<bool>,
}
impl HistoryOptionsPatch {
    pub fn valid(&self) -> bool {
        self.processes.is_none_or(|p| matches!(p, 0 | 20 | 40))
    }
    pub fn apply(self, s: &mut Settings) {
        if let Some(n) = self.keep_days {
            s.history_keep_days = n;
        }
        if let Some(n) = self.keep_bytes {
            s.history_keep_bytes = n;
        }
        if let Some(detail) = self.detail {
            s.history_detail = detail;
        }
        if let Some(n) = self.processes {
            s.history_processes = n;
        }
        if let Some(p) = self.record {
            if let Some(on) = p.cpu_extra {
                s.history_record.cpu_extra = on;
            }
            if let Some(on) = p.sensors {
                s.history_record.sensors = on;
            }
            if let Some(on) = p.memory_detail {
                s.history_record.memory_detail = on;
            }
            if let Some(on) = p.counts {
                s.history_record.counts = on;
            }
            if let Some(on) = p.disks {
                s.history_record.disks = on;
            }
            if let Some(on) = p.nics {
                s.history_record.nics = on;
            }
            if let Some(on) = p.gpus {
                s.history_record.gpus = on;
            }
            if let Some(on) = p.battery_detail {
                s.history_record.battery_detail = on;
            }
            if let Some(on) = p.process_disk {
                s.history_record.process_disk = on;
            }
            if let Some(on) = p.process_network {
                s.history_record.process_network = on;
            }
            if let Some(on) = p.process_gpu {
                s.history_record.process_gpu = on;
            }
        }
    }
}

impl Settings {
    pub fn history_options(&self) -> HistoryOptions {
        HistoryOptions {
            limit: HistoryLimit {
                days: self.history_keep_days,
                bytes: self.history_keep_bytes,
            },
            detail: self.history_detail,
            recording: Recording {
                groups: self.history_record,
                processes: self.history_processes,
            },
        }
    }

    /// Brings settings saved by an older version up to date, in memory; they
    /// are written back with the next change. It runs with every load, so it
    /// only puts right what no version saves on purpose.
    fn migrate(&mut self) {
        self.governor.normalize();
        if !self.rules.is_empty() {
            if self.governor.profiles[0].rules.is_empty() {
                self.governor.profiles[0].rules = std::mem::take(&mut self.rules);
            } else {
                self.rules.clear();
            }
        }
        if !matches!(self.history_processes, 0 | 20 | 40) {
            self.history_processes = 20;
        }
        if self.history_dir.as_ref().is_some_and(|p| !p.is_absolute()) {
            self.history_dir = None;
        }
        if self.hotkey.trim().is_empty() {
            self.hotkey = DEFAULT_HOTKEY.into();
        }
        // A hand edit to an interval on offer nowhere; Governor also offers 250 ms in the tray.
        if !BACKGROUND_INTERVALS.contains(&self.minimized_interval) {
            self.minimized_interval = DEFAULT_BACKGROUND_INTERVAL;
        }
        if !BACKGROUND_INTERVALS.contains(&self.tray_interval)
            && !GOVERNOR_INTERVALS.contains(&self.tray_interval)
        {
            self.tray_interval = DEFAULT_BACKGROUND_INTERVAL;
        }
        self.dpc_thresholds.normalize();
        self.memory_cleaner.normalize();
    }

    /// The sampler's cadences while minimized and while in the tray.
    pub fn background_intervals(&self) -> crate::sampler::Control {
        crate::sampler::Control::SetBackgroundIntervals {
            minimized: Duration::from_millis(self.minimized_interval),
            tray: Duration::from_millis(self.tray_interval),
        }
    }
}

fn lenient_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// A hotkey that is not text (a hand edit) reads as the default instead of
/// sending every other setting back to its default too.
fn lenient_hotkey<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(hotkey) => hotkey,
        _ => DEFAULT_HOTKEY.into(),
    })
}

fn lenient_gamemode_hotkey<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(hotkey) => hotkey,
        _ => DEFAULT_GAMEMODE_HOTKEY.into(),
    })
}

fn lenient_memory_hotkey<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(hotkey) => hotkey,
        _ => DEFAULT_MEMORY_HOTKEY.into(),
    })
}

fn lenient_memory_preset<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<MemoryCleanPreset, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(name) => match name.as_str() {
            "gentle" => MemoryCleanPreset::Gentle,
            "deep" => MemoryCleanPreset::Deep,
            "workingSets" => MemoryCleanPreset::WorkingSets,
            "custom" => MemoryCleanPreset::Custom,
            _ => MemoryCleanPreset::Gentle,
        },
        _ => MemoryCleanPreset::Gentle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_does_not_enable_kernel_sensors_in_memory() {
        let directory = scratch();
        let store = SettingsStore::holding(directory.clone(), Settings::default());
        assert!(
            store
                .update(|settings| settings.kernel_sensors = true)
                .is_err()
        );
        assert!(!store.get().kernel_sensors);
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn a_read_does_not_wait_for_a_save_in_progress() {
        use std::sync::{Arc, mpsc};
        let directory = scratch();
        let store = Arc::new(SettingsStore::load(directory.join("settings.json")));
        let (entered, has_entered) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        // Stands for the time the file takes to reach the disk.
        let saver = std::thread::spawn({
            let store = store.clone();
            move || {
                store.update(|settings| {
                    settings.onboarding = 7;
                    entered.send(()).unwrap();
                    gate.recv().unwrap();
                })
            }
        });
        has_entered.recv_timeout(Duration::from_secs(5)).unwrap();

        let (read, seen) = mpsc::channel();
        std::thread::spawn({
            let store = store.clone();
            move || read.send(store.get().onboarding).unwrap()
        });
        // What was saved last, at once: the change shows when it is on disk.
        assert_eq!(seen.recv_timeout(Duration::from_secs(5)), Ok(0));

        release.send(()).unwrap();
        assert_eq!(saver.join().unwrap().unwrap().onboarding, 7);
        assert_eq!(store.get().onboarding, 7);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn changes_made_at_once_all_last() {
        use std::sync::Arc;
        let directory = scratch();
        let path = directory.join("settings.json");
        let store = Arc::new(SettingsStore::load(path.clone()));
        let changes: Vec<_> = (0..8)
            .map(|n| {
                let store = store.clone();
                std::thread::spawn(move || {
                    if n % 2 == 0 {
                        store.update(|settings| settings.onboarding += 1).unwrap();
                    } else {
                        store.amend(|settings| settings.onboarding += 1);
                    }
                })
            })
            .collect();
        for change in changes {
            change.join().unwrap();
        }
        assert_eq!(store.get().onboarding, 8);
        // What was only changed in memory reaches the file with the next save.
        store.update(|settings| settings.whats_new = false).unwrap();
        assert_eq!(SettingsStore::load(path).get().onboarding, 8);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_cleared_hotkey_reads_as_turned_off() {
        let mut settings: Settings = serde_json::from_str(r#"{"hotkey": ""}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        assert!(settings.hotkey_enabled);

        let mut settings: Settings =
            serde_json::from_str(r#"{"hotkey": "   ", "hotkeyEnabled": false}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        assert!(!settings.hotkey_enabled);

        let mut settings: Settings =
            serde_json::from_str(r#"{"hotkey": "Ctrl+Alt+KeyK"}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.hotkey, "Ctrl+Alt+KeyK");
        assert!(settings.hotkey_enabled);
    }

    #[test]
    fn tray_choices_round_trip_and_unknown_names_read_as_defaults() {
        // Settings saved before the tray choices existed.
        let settings: Settings = serde_json::from_str(r#"{"closeToTray": false}"#).unwrap();
        assert_eq!(settings.tray_icon, TrayIcon::Logo);
        // Names from a newer version keep the other settings.
        let settings: Settings = serde_json::from_str(
            r#"{"trayIcon": "sparkline", "trayMenu": "wheel", "closeToTray": false}"#,
        )
        .unwrap();
        assert_eq!(settings.tray_icon, TrayIcon::Logo);
        assert!(!settings.close_to_tray);
        for icon in [
            TrayIcon::Logo,
            TrayIcon::Load,
            TrayIcon::Share,
            TrayIcon::Number,
        ] {
            let saved = Settings {
                tray_icon: icon,
                ..Settings::default()
            };
            let read: Settings =
                serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
            assert_eq!(read.tray_icon, icon);
        }
    }

    #[test]
    fn a_hotkey_that_is_not_text_keeps_the_other_settings() {
        let settings: Settings =
            serde_json::from_str(r#"{"hotkey": 5, "closeToTray": false}"#).unwrap();
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        assert!(!settings.close_to_tray);
    }

    #[test]
    fn background_intervals_default_to_5_s_and_drop_odd_values() {
        // Settings from before these existed.
        let mut old: Settings = serde_json::from_str(r#"{"closeToTray": true}"#).unwrap();
        old.migrate();
        assert_eq!((old.minimized_interval, old.tray_interval), (5000, 5000));
        let mut edited: Settings =
            serde_json::from_str(r#"{"minimizedInterval": 3000, "trayInterval": 30000}"#).unwrap();
        edited.migrate();
        assert_eq!(
            (edited.minimized_interval, edited.tray_interval),
            (5000, 30_000)
        );
    }

    #[test]
    fn what_changed_shows_by_default_and_old_settings_have_seen_no_version() {
        let old: Settings =
            serde_json::from_str(r#"{"closeToTray": true, "onboarding": 1}"#).unwrap();
        assert!(old.whats_new);
        assert_eq!(old.seen_version, "");
        let saved: Settings =
            serde_json::from_str(r#"{"whatsNew": false, "seenVersion": "0.2.0"}"#).unwrap();
        assert!(!saved.whats_new);
        assert_eq!(saved.seen_version, "0.2.0");
    }

    #[test]
    fn update_notifications_are_on_until_turned_off() {
        // Settings saved before the choice existed.
        let old: Settings = serde_json::from_str(r#"{"updateCheck": true}"#).unwrap();
        assert!(old.update_notify);
        let saved: Settings = serde_json::from_str(r#"{"updateNotify": false}"#).unwrap();
        assert!(!saved.update_notify);
    }

    #[test]
    fn hardware_acceleration_is_on_until_turned_off() {
        // Settings saved before the choice existed.
        let old: Settings = serde_json::from_str(r#"{"closeToTray": true}"#).unwrap();
        assert!(old.hardware_acceleration);
        assert_eq!(old.graphics_adapter, super::GraphicsAdapter::Auto);
        let saved = Settings {
            hardware_acceleration: false,
            ..Settings::default()
        };
        let read: Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert!(!read.hardware_acceleration);
    }

    #[test]
    fn graphics_adapter_omits_auto_default_and_round_trips_selected_card() {
        let dir = scratch();
        let path = dir.join("settings.json");
        let store = SettingsStore::load(path.clone());
        store.update(|s| s.close_to_tray = false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("graphicsAdapter"));

        let chosen = super::SelectedAdapter {
            vendor_id: 0x10DE,
            device_id: 0x28A0,
            sub_sys_id: Some(0x17431043),
            pci: Some((1, 0, 0)),
            name: "Contoso RTX 4060 Laptop GPU".into(),
        };
        store
            .update(|s| s.graphics_adapter = super::GraphicsAdapter::Adapter(chosen.clone()))
            .unwrap();
        let reloaded = SettingsStore::load(path.clone()).get();
        assert_eq!(
            reloaded.graphics_adapter,
            super::GraphicsAdapter::Adapter(chosen.clone())
        );

        // Hand-edited invalid values fall back to Auto without losing other settings.
        std::fs::write(&path, br#"{"closeToTray":false,"graphicsAdapter":123}"#).unwrap();
        let lenient = SettingsStore::load(path).get();
        assert!(!lenient.close_to_tray);
        assert_eq!(lenient.graphics_adapter, super::GraphicsAdapter::Auto);
        assert!(serde_json::from_str::<super::GraphicsAdapter>(r#"{}"#).is_err());

        let second = super::SelectedAdapter {
            pci: Some((65, 0, 0)),
            ..chosen.clone()
        };
        let igpu = super::SelectedAdapter {
            vendor_id: 0x1002,
            device_id: 0x15BF,
            sub_sys_id: Some(0x1F121043),
            pci: Some((101, 0, 0)),
            name: "Contoso Radeon 780M Graphics".into(),
        };
        assert_eq!(
            super::adapter_ordinals(&[chosen.clone(), igpu.clone()]),
            vec![None, None]
        );
        assert_eq!(
            super::adapter_ordinals(&[chosen.clone(), second.clone(), igpu]),
            vec![Some(1), Some(2), None]
        );
        assert_eq!(second.select(&[chosen, second.clone()]), Some(1));
    }

    #[test]
    fn history_settings_and_partial_edits_round_trip_through_old_files() {
        let dir = scratch();
        let path = dir.join("settings.json");
        std::fs::write(&path, br#"{"history":false,"closeToTray":false}"#).unwrap();
        let store = SettingsStore::load(path.clone());
        let old = store.get();
        assert!(!old.history && !old.close_to_tray);
        assert_eq!(old.history_keep_days, Some(30));
        assert_eq!(old.history_keep_bytes, Some(2_u64 << 30));
        assert_eq!(old.history_detail, HistoryDetail::Minute7);
        assert_eq!(old.history_processes, 20);
        assert_eq!(old.history_record, RecordGroups::default());
        assert!(old.history_dir.is_none());
        for json in [
            r#"{"keepDays":null,"detail":"full","record":{"sensors":false},"processes":40}"#,
            r#"{"keepBytes":null,"record":{"nics":false}}"#,
        ] {
            let patch: HistoryOptionsPatch = serde_json::from_str(json).unwrap();
            assert!(patch.valid());
            store
                .update(|s| {
                    patch.apply(s);
                    s.history_dir = Some(dir.clone());
                })
                .unwrap();
        }
        let again = SettingsStore::load(path).get();
        assert_eq!(again.history_detail, HistoryDetail::Full);
        assert_eq!(again.history_dir, Some(dir.clone()));
        assert_eq!(
            (
                again.history_keep_days,
                again.history_keep_bytes,
                again.history_processes
            ),
            (None, None, 40)
        );
        assert!(
            !again.history_record.sensors
                && !again.history_record.nics
                && again.history_record.disks
        );
        assert!(
            serde_json::from_str::<HistoryOptionsPatch>(r#"{"record":{"unknown":true}}"#).is_err()
        );
        assert!(
            !serde_json::from_str::<HistoryOptionsPatch>(r#"{"processes":21}"#)
                .unwrap()
                .valid()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn scratch() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "argus-settings-{}-{id}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn saves_keep_only_what_differs_from_the_defaults() {
        let dir = scratch();
        let path = dir.join("settings.json");
        // A file an earlier version wrote in full, defaults and all.
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "language": "system", "theme": "dark", "onboarding": 1,
                "seenVersion": "0.5.0", "closeToTray": true, "minimizedInterval": 5000,
                "trayInterval": 30000, "hotkey": "Ctrl+Alt+Escape", "hotkeyEnabled": true,
                "rules": [], "history": true, "kernelSensors": false, "updateCheck": true,
                "updateChannel": "stable", "updateRoute": "auto",
                "updateProxy": crate::config::PROXY_PRESETS[0], "whatsNew": true,
            }))
            .unwrap(),
        )
        .unwrap();
        let store = SettingsStore::load(path.clone());
        store
            .update(|s| {
                s.seen_version = "0.6.0".into();
                s.history_keep_days = None;
                s.history_record.sensors = false;
            })
            .unwrap();
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            file,
            serde_json::json!({
                "theme": "dark", "onboarding": 1, "seenVersion": "0.6.0", "trayInterval": 30000,
                "historyKeepDays": null,
                "historyRecord": {"sensors": false},
            })
        );
        // What was left out reads back as the defaults, inside groups too.
        let again = SettingsStore::load(path).get();
        assert_eq!(
            serde_json::to_value(&again).unwrap(),
            serde_json::to_value(store.get()).unwrap()
        );
        assert_eq!(again.history_keep_days, None);
        assert_eq!(again.history_keep_bytes, HistoryLimit::default().bytes);
        assert!(!again.history_record.sensors && again.history_record.disks);
        // Every group reads a missing field as its default.
        assert_eq!(
            serde_json::from_str::<RecordGroups>("{}").unwrap(),
            RecordGroups::default()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_settings_come_back_and_leave_no_temporary_file() {
        let directory = scratch();
        let path = directory.join("settings.json");
        let store = SettingsStore::load(path.clone());
        store.update(|s| s.onboarding = 1).unwrap();
        store
            .update(|s| s.language = Language::Locale(Locale::EnUs))
            .unwrap();
        let again = SettingsStore::load(path).get();
        assert_eq!(again.onboarding, 1);
        assert_eq!(again.language, Language::Locale(Locale::EnUs));
        let names: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["settings.json"]);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_damaged_file_reads_as_defaults_and_is_kept_aside() {
        let directory = scratch();
        let path = directory.join("settings.json");
        let cut_off = b"{\"onboarding\": 1, \"lang";
        for damaged in [&b""[..], &[0; 300][..], &cut_off[..]] {
            std::fs::write(&path, damaged).unwrap();
            let store = SettingsStore::load(path.clone());
            assert_eq!(store.get().onboarding, 0);
            assert!(!path.exists());
            assert_eq!(
                std::fs::read(directory.join("settings.json.bad")).unwrap(),
                damaged
            );
            // The next change starts a new file and leaves the damaged one be.
            store.update(|s| s.onboarding = 1).unwrap();
            assert_eq!(SettingsStore::load(path.clone()).get().onboarding, 1);
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn theme_black_roundtrips_through_serde_and_settings_store() {
        for (theme, raw) in [
            (Theme::System, "system"),
            (Theme::Light, "light"),
            (Theme::Dark, "dark"),
            (Theme::Black, "black"),
        ] {
            assert_eq!(serde_json::to_value(theme).unwrap(), serde_json::json!(raw));
            assert_eq!(
                serde_json::from_value::<Theme>(serde_json::json!(raw)).unwrap(),
                theme
            );
            assert_eq!(theme.is_black(), matches!(theme, Theme::Black));
        }
        assert_eq!(
            serde_json::from_value::<Theme>(serde_json::json!("unknown")).unwrap(),
            Theme::System
        );
        let directory = scratch();
        let path = directory.join("settings.json");
        let store = SettingsStore::load(path.clone());
        store.update(|s| s.theme = Theme::Black).unwrap();
        assert_eq!(SettingsStore::load(path).get().theme, Theme::Black);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn legacy_rules_migrate_and_governor_profile_validation_rejects_bad_imports() {
        let mut legacy: Settings = serde_json::from_str(
            r#"{"rules":[{"id":"legacy","name":"old.exe","efficiency":true}]}"#,
        )
        .unwrap();
        legacy.migrate();
        assert!(legacy.rules.is_empty());
        assert_eq!(legacy.governor.profiles.len(), PROFILE_COUNT);
        assert_eq!(legacy.governor.profiles[0].rules.len(), 1);
        assert_eq!(legacy.governor.profiles[0].rules[0].id, "legacy");
        assert!(!legacy.dpc_background);
        assert_eq!(legacy.dpc_thresholds, DpcThresholds::default());

        // Game Mode exclusivity: when ON, only gamemode_rules are active.
        legacy.governor.profiles[0].gamemode_rules = vec![ProcessRule {
            id: "gm".into(),
            name: "game.exe".into(),
            ..ProcessRule::default()
        }];
        assert_eq!(legacy.governor.rules(false)[0].id, "legacy");
        assert_eq!(legacy.governor.rules(true)[0].id, "gm");

        // Invalid thread priority or reserved Critical I/O priority in imported profile is rejected.
        let mut bad_profile = GovernorProfile {
            rules: vec![ProcessRule {
                id: "r1".into(),
                name: "x.exe".into(),
                io_priority: Some(argus_core::actions::IoPriority::Critical),
                ..ProcessRule::default()
            }],
            ..GovernorProfile::default()
        };
        assert!(bad_profile.validate_and_normalize().is_err());
    }
}
