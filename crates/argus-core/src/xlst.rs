//! `XLST-ACE` detection, anti-conflict yielding, and live window/CLI linkage.
//!
//! Principle: "以 XLST-ACE 为主，不过多干涉" — whenever `XLST-ACE` is running and
//! actively governing CPU affinity, dynamic core isolation, Game Mode, or automatic
//! memory cleanup, ArgusX yields conflicting controls automatically.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::{Mutex, OnceLock};
#[cfg(windows)]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_SUCCESS, LPARAM, WPARAM,
};
#[cfg(windows)]
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_READ,
    RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_QWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
#[cfg(windows)]
use windows::Win32::UI::Shell::ShellExecuteW;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, PostMessageW, RegisterWindowMessageW, SW_SHOWNORMAL,
};
#[cfg(windows)]
use windows::core::{PCWSTR, PWSTR, w};

use crate::actions::{self, ActionError};
use crate::process::ProcessRow;
#[cfg(windows)]
use crate::util::{OwnedHandle, from_wide, wide};

#[cfg(windows)]
const CACHE_TTL: Duration = Duration::from_secs(2);

/// One active `CPUAffinityConfig` parsed from `%LOCALAPPDATA%\XLST-ACE\settings.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct XlstAffinityRule {
    pub name: String,
    pub process_path: String,
    pub cores: Vec<u32>,
    pub main_cores: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    pub summary: String,
}

/// Live detection & configuration snapshot of `XLST-ACE`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct XlstStatus {
    pub installed: bool,
    pub running: bool,
    pub deluxe: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe_path: Option<String>,
    pub affinity_rules: Vec<XlstAffinityRule>,
    /// Live `pid -> rule summary` for processes matched by `affinity_rules`.
    pub bound_pids: HashMap<u32, String>,
    pub auto_cleanup_enabled: bool,
    pub memory_threshold: u32,
    pub cleanup_interval_min: u32,
    pub gpu_auto_priority: bool,
    pub core_isolation_active: bool,
    pub reserved_mask: u64,
    pub gamemode_watch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamemode_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamemode_active_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamemode_active_pid: Option<u32>,
    /// Sorted lowercase `.exe` names carrying `HKLM\...\IFEO\<exe>\PerfOptions`.
    pub ifeo_perf_exes: Vec<String>,
    pub probalance_yielded: bool,
    pub memory_guard_yielded: bool,
}

impl XlstStatus {
    /// Whether `name` is one of the 10 `XLST-ACE` suite executables.
    pub fn is_ecosystem_image(name: &str) -> bool {
        actions::is_xlst_ecosystem_image(name)
    }

    /// Whether `name` has static `IFEO\*\PerfOptions` configured.
    pub fn has_ifeo_perf(&self, name: &str) -> bool {
        let lower = name.trim().to_ascii_lowercase();
        self.ifeo_perf_exes.binary_search(&lower).is_ok()
    }

    /// Whether `RuleEngine` must yield affinity / CPU Sets / ideal processor /
    /// thread affinity writes on `pid` to `XLST-ACE`.
    pub fn yields_affinity_for(&self, pid: u32) -> Option<&str> {
        if !self.running {
            return None;
        }
        self.bound_pids.get(&pid).map(String::as_str)
    }

    /// Whether `ProBalance` should yield background demotions globally to `XLST-ACE`.
    pub fn yields_probalance_globally(&self) -> bool {
        self.running && (self.gamemode_active_target.is_some() || self.core_isolation_active)
    }

    /// Whether `ProBalance` should skip `pid` / `name` due to `XLST-ACE`.
    pub fn skips_probalance_process(&self, pid: u32, name: &str, path: Option<&str>) -> bool {
        if Self::is_ecosystem_image(name) {
            return true;
        }
        if !self.running {
            return false;
        }
        if self.yields_probalance_globally()
            || self.bound_pids.contains_key(&pid)
            || self.gamemode_active_pid == Some(pid)
            || self.has_ifeo_perf(name)
        {
            return true;
        }
        if let Some(target) = self.gamemode_active_target.as_deref()
            && target_matches_process(target, name, path)
        {
            return true;
        }
        false
    }

    /// Whether `MemoryGuard` should yield automatic trimming globally to `XLST-ACE`.
    pub fn yields_memory_guard(&self) -> bool {
        self.running && self.auto_cleanup_enabled
    }

    /// Subtracts `self.reserved_mask` from a group-0 `affinity` mask when `XLST-ACE`
    /// core isolation is active, preserving the original mask if subtraction would empty it.
    pub fn filter_affinity_mask(&self, mask: u64) -> u64 {
        if !self.running || self.reserved_mask == 0 {
            return mask;
        }
        let filtered = mask & !self.reserved_mask;
        if filtered != 0 { filtered } else { mask }
    }
}

/// Maps `XLST-ACE` extension algorithm / scheduling strategy IDs to human-readable labels.
pub fn map_xlst_id_label(id: &str) -> Option<String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let known = match lower.as_str() {
        "cba.anchor" => "Anchor",
        "cba.falcon" => "Falcon",
        "cba.aegis" => "Aegis",
        "lya.echo" => "Echo",
        "lya.steady" => "Steady",
        "lya.flash" => "Flash",
        "lya.vigor" => "Vigor",
        "asa.v8.twin" => "Twin",
        "asa.v9.lunar" => "Lunar",
        _ => {
            let tail = trimmed.rsplit('.').next().unwrap_or(trimmed);
            let mut chars = tail.chars();
            return chars
                .next()
                .map(|first| format!("{}{}", first.to_uppercase(), chars.as_str()));
        }
    };
    Some(known.to_owned())
}

fn is_full_exe_path(target: &str) -> bool {
    let t = target.trim();
    t.contains('\\') || t.contains('/') || t.contains(':')
}

fn process_stem(s: &str) -> &str {
    let trimmed = s.trim().trim_matches('"');
    let file = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    if file.len() > 4 && file[file.len() - 4..].eq_ignore_ascii_case(".exe") {
        &file[..file.len() - 4]
    } else {
        file
    }
}

fn normalize_win_path(s: &str) -> String {
    s.trim().trim_matches('"').replace('/', "\\")
}

/// Exact port of `XLST-ACE`'s `MultiProcessAffinityManager.TargetMatches(ruleTarget, pageTarget)`.
pub fn target_matches(rule_target: &str, page_target: &str) -> bool {
    if rule_target.trim().is_empty() || page_target.trim().is_empty() {
        return false;
    }
    let rule_is_path = is_full_exe_path(rule_target);
    let page_is_path = is_full_exe_path(page_target);
    if rule_is_path && page_is_path {
        return normalize_win_path(rule_target)
            .eq_ignore_ascii_case(&normalize_win_path(page_target));
    }
    if page_is_path {
        return !rule_is_path
            && process_stem(rule_target).eq_ignore_ascii_case(process_stem(page_target));
    }
    process_stem(rule_target).eq_ignore_ascii_case(process_stem(page_target))
}

pub fn target_matches_process(rule_target: &str, proc_name: &str, proc_path: Option<&str>) -> bool {
    if let Some(path) = proc_path.filter(|p| !p.trim().is_empty()) {
        target_matches(rule_target, path)
    } else {
        target_matches(rule_target, proc_name)
    }
}

/// Strips UTF-8 BOM, `//` line comments, `/* ... */` block comments, and trailing commas
/// so hand-edited or older `XLST-ACE` JSON files parse cleanly.
pub fn sanitize_json_lenient(raw: &str) -> String {
    let src = raw.trim_start_matches('\u{feff}');
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut in_string = false;

    while i < bytes.len() {
        if in_string {
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            if ch == '\\' {
                i += ch.len_utf8();
                if i < bytes.len() {
                    let escaped = src[i..].chars().next().unwrap();
                    out.push(escaped);
                    i += escaped.len_utf8();
                }
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            i += ch.len_utf8();
        } else if bytes[i] == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else if bytes[i] == b',' {
            // Check if only whitespace/comments precede `]` or `}`.
            let mut look = i + 1;
            while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            if look < bytes.len() && (bytes[look] == b']' || bytes[look] == b'}') {
                i += 1;
                continue;
            }
            out.push(',');
            i += 1;
        } else {
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct ParsedXlstSettings {
    pub affinity_rules: Vec<XlstAffinityRule>,
    pub auto_cleanup_enabled: bool,
    pub memory_threshold: u32,
    pub cleanup_interval_min: u32,
    pub gpu_auto_priority: bool,
}

/// Parses `%LOCALAPPDATA%\XLST-ACE\settings.json` content.
pub fn parse_xlst_settings_json(raw: &str) -> Option<ParsedXlstSettings> {
    let clean = sanitize_json_lenient(raw);
    let root: serde_json::Value = serde_json::from_str(&clean).ok()?;
    let obj = root.as_object()?;

    let auto_cleanup_enabled = obj
        .get("AutoCleanupEnabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let memory_threshold = obj
        .get("MemoryThreshold")
        .and_then(|v| v.as_i64())
        .map(|v| v.clamp(1, 100) as u32)
        .unwrap_or(80);
    let cleanup_interval_min = obj
        .get("CleanupInterval")
        .and_then(|v| v.as_i64())
        .map(|v| v.clamp(1, 1440) as u32)
        .unwrap_or(30);

    let gpu_auto_game = obj
        .get("GpuAutoGamePriority")
        .and_then(|v| v.as_i64())
        .unwrap_or(-1)
        >= 0;
    let gpu_rules_active = obj
        .get("GpuPriorityConfigs")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| {
            arr.iter().any(|item| {
                item.get("Enabled")
                    .and_then(|e| e.as_bool())
                    .unwrap_or(true)
                    && item
                        .get("ProcessPath")
                        .or_else(|| item.get("Name"))
                        .and_then(|s| s.as_str())
                        .is_some_and(|s| !s.trim().is_empty())
            })
        });

    let mut affinity_rules = Vec::new();
    if let Some(arr) = obj.get("CPUAffinityConfigs").and_then(|v| v.as_array()) {
        for item in arr {
            let enabled = item
                .get("Enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if !enabled {
                continue;
            }
            let cores: Vec<u32> = item
                .get("CoreNumbers")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|n| n.as_i64())
                        .filter(|&n| (0..512).contains(&n))
                        .map(|n| n as u32)
                        .collect()
                })
                .unwrap_or_default();
            if cores.is_empty() {
                continue;
            }
            let main_cores: Vec<u32> = item
                .get("MainCoreIds")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|n| n.as_i64())
                        .filter(|&n| (0..512).contains(&n))
                        .map(|n| n as u32)
                        .take(2)
                        .collect()
                })
                .unwrap_or_default();
            let name = item
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim()
                .to_owned();
            let process_path = item
                .get("ProcessPath")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim()
                .to_owned();
            if name.is_empty() && process_path.is_empty() {
                continue;
            }
            let algorithm = item
                .get("BindingAlgorithmId")
                .and_then(|v| v.as_str())
                .and_then(map_xlst_id_label);
            let strategy = item
                .get("SchedulingStrategyId")
                .and_then(|v| v.as_str())
                .and_then(map_xlst_id_label);
            let summary = format_rule_summary(
                &cores,
                &main_cores,
                algorithm.as_deref(),
                strategy.as_deref(),
            );
            affinity_rules.push(XlstAffinityRule {
                name,
                process_path,
                cores,
                main_cores,
                algorithm,
                strategy,
                summary,
            });
        }
    }

    Some(ParsedXlstSettings {
        affinity_rules,
        auto_cleanup_enabled,
        memory_threshold,
        cleanup_interval_min,
        gpu_auto_priority: gpu_auto_game || gpu_rules_active,
    })
}

fn format_rule_summary(
    cores: &[u32],
    main_cores: &[u32],
    algorithm: Option<&str>,
    strategy: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    if let Some(alg) = algorithm {
        parts.push(alg.to_owned());
    }
    if let Some(strat) = strategy {
        parts.push(strat.to_owned());
    }
    parts.push(format!("{} cores", cores.len()));
    if !main_cores.is_empty() {
        let joined = main_cores
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("main [{joined}]"));
    }
    parts.join(" · ")
}

/// Matches `affinity_rules` against live `processes`, populating `bound_pids`.
pub fn match_bound_processes(
    rules: &[XlstAffinityRule],
    processes: &[ProcessRow],
) -> HashMap<u32, String> {
    let mut bound = HashMap::new();
    if rules.is_empty() {
        return bound;
    }
    for proc in processes {
        if proc.pid <= 4 {
            continue;
        }
        for rule in rules {
            let rule_target = if !rule.process_path.is_empty() {
                rule.process_path.as_str()
            } else {
                rule.name.as_str()
            };
            if target_matches_process(rule_target, &proc.name, proc.path.as_deref()) {
                bound.insert(proc.pid, rule.summary.clone());
                break;
            }
        }
    }
    bound
}

#[cfg(windows)]
#[derive(Clone, Default)]
struct CachedProbe {
    probed_at: Option<Instant>,
    base: XlstStatus,
    raw_recovery_target: Option<String>,
    raw_recovery_pid: Option<u32>,
    raw_recovery_profile: Option<String>,
    watched_targets: Vec<String>,
}

#[cfg(windows)]
fn probe_cache() -> &'static Mutex<CachedProbe> {
    static CACHE: OnceLock<Mutex<CachedProbe>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(CachedProbe::default()))
}

#[cfg(windows)]
fn is_xlst_running_mutex() -> bool {
    match unsafe {
        OpenMutexW(
            SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000),
            false,
            w!("Global\\XLST-ACE-SingleInstance"),
        )
    } {
        Ok(h) => {
            let _ = OwnedHandle(h);
            true
        }
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

#[cfg(windows)]
fn reg_get_string(root: HKEY, subkey: &str, value: Option<&str>) -> Option<String> {
    let wsub = wide(subkey);
    let wval = value.map(wide);
    let val_ptr = wval.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let mut bytes = 0u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(wsub.as_ptr()),
            val_ptr,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS || bytes < 2 || bytes > 16_384 {
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(wsub.as_ptr()),
            val_ptr,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let s = from_wide(&buf);
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(windows)]
fn reg_key_exists(root: HKEY, subkey: &str) -> bool {
    let wsub = wide(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wsub.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if status == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        true
    } else {
        false
    }
}

#[cfg(windows)]
fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split_once('"').map(|(exe, _)| exe.trim())
    } else {
        let lower = trimmed.to_ascii_lowercase();
        lower.find(".exe").map(|idx| trimmed[..idx + 4].trim())
    }?;
    (!candidate.is_empty() && Path::new(candidate).exists()).then(|| candidate.to_owned())
}

#[cfg(windows)]
pub fn resolve_xlst_exe_path(processes: &[ProcessRow]) -> (bool, Option<String>) {
    let mut installed = false;
    for p in processes {
        if p.name.eq_ignore_ascii_case("XLST.exe") {
            installed = true;
            if let Some(path) = p.path.as_deref().filter(|s| !s.is_empty()) {
                return (true, Some(path.to_owned()));
            }
            if let Some(path) = crate::details::image_path_of(p.pid) {
                return (true, Some(path));
            }
        }
    }

    for (root, subkey, val) in [
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            Some("XLST-ACE ClockResolution"),
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Classes\DesktopBackground\Shell\XlstOpenAce\command",
            None,
        ),
    ] {
        if let Some(raw) = reg_get_string(root, subkey, val) {
            installed = true;
            if let Some(exe) = extract_exe_from_command(&raw) {
                return (true, Some(exe));
            }
        }
    }

    if reg_key_exists(HKEY_LOCAL_MACHINE, r"SOFTWARE\XLST-ACE\Activation") {
        installed = true;
        if let Some(raw) = reg_get_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\XLST-ACE\Activation",
            Some("InstallPath"),
        )
        .or_else(|| {
            reg_get_string(
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\XLST-ACE\Activation",
                Some("ExePath"),
            )
        }) && let Some(exe) = extract_exe_from_command(&raw).or_else(|| {
            let candidate = Path::new(&raw).join("XLST.exe");
            candidate
                .exists()
                .then(|| candidate.to_string_lossy().into_owned())
        }) {
            return (true, Some(exe));
        }
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let settings = PathBuf::from(local).join("XLST-ACE").join("settings.json");
        if settings.exists() {
            installed = true;
        }
    }

    for candidate in [
        r"C:\Program Files\XLST-ACE\XLST.exe",
        r"C:\XLST-ACE\XLST.exe",
    ] {
        if Path::new(candidate).exists() {
            return (true, Some(candidate.to_owned()));
        }
    }

    (installed, None)
}

#[cfg(windows)]
fn read_core_isolation() -> (bool, u64) {
    let mut dynamic_active = false;
    let mut dynamic_mask = 0u64;

    let mut dw = 0u32;
    let mut dw_size = size_of::<u32>() as u32;
    if unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\XLST_ACE\CoreIsolation"),
            w!("DynamicActive"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut dw as *mut u32).cast()),
            Some(&mut dw_size),
        )
    } == ERROR_SUCCESS
    {
        dynamic_active = dw == 1;
    }

    let mut qw = 0u64;
    let mut qw_size = size_of::<u64>() as u32;
    if unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\XLST_ACE\CoreIsolation"),
            w!("ReservedMask"),
            RRF_RT_REG_QWORD,
            None,
            Some((&mut qw as *mut u64).cast()),
            Some(&mut qw_size),
        )
    } == ERROR_SUCCESS
    {
        dynamic_mask = qw;
    } else {
        let mut dw_mask = 0u32;
        let mut dw_mask_size = size_of::<u32>() as u32;
        if unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\XLST_ACE\CoreIsolation"),
                w!("ReservedMask"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut dw_mask as *mut u32).cast()),
                Some(&mut dw_mask_size),
            )
        } == ERROR_SUCCESS
        {
            dynamic_mask = u64::from(dw_mask);
        }
    }

    let mut static_mask = 0u64;
    let mut bin = [0u8; 32];
    let mut bin_size = bin.len() as u32;
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel"),
            w!("ReservedCpuSets"),
            RRF_RT_REG_BINARY,
            None,
            Some(bin.as_mut_ptr().cast()),
            Some(&mut bin_size),
        )
    } == ERROR_SUCCESS
        && bin_size > 0
    {
        let mut le = [0u8; 8];
        let n = (bin_size as usize).min(8);
        le[..n].copy_from_slice(&bin[..n]);
        static_mask = u64::from_le_bytes(le);
    }

    let mask = (if dynamic_active { dynamic_mask } else { 0 }) | static_mask;
    (dynamic_active || static_mask != 0, mask)
}

#[cfg(windows)]
fn read_ifeo_perf_exes() -> Vec<String> {
    let mut out = BTreeSet::new();
    let mut ifeo = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options"),
            Some(0),
            KEY_ENUMERATE_SUB_KEYS,
            &mut ifeo,
        )
    } != ERROR_SUCCESS
    {
        return Vec::new();
    }
    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
    let ifeo = Guard(ifeo);

    let mut index = 0u32;
    let mut name_buf = [0u16; 260];
    loop {
        let mut len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                ifeo.0,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        index += 1;
        let exe_name = from_wide(&name_buf[..len as usize]);
        if !exe_name.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        let perf_sub = wide(&format!(r"{exe_name}\PerfOptions"));
        let mut perf_key = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                ifeo.0,
                PCWSTR(perf_sub.as_ptr()),
                Some(0),
                KEY_READ,
                &mut perf_key,
            )
        } == ERROR_SUCCESS
        {
            let perf_guard = Guard(perf_key);
            let mut values = 0u32;
            if unsafe {
                RegQueryInfoKeyW(
                    perf_guard.0,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(&mut values),
                    None,
                    None,
                    None,
                    None,
                )
            } == ERROR_SUCCESS
                && values > 0
            {
                out.insert(exe_name.to_ascii_lowercase());
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(windows)]
fn refresh_cached_probe(processes: &[ProcessRow]) -> CachedProbe {
    let mutex_running = is_xlst_running_mutex();
    let (installed_probe, exe_path) = resolve_xlst_exe_path(processes);

    let local_appdata = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_appdata = std::env::var_os("APPDATA").map(PathBuf::from);

    let deluxe = local_appdata
        .as_ref()
        .is_some_and(|dir| dir.join("XLST-ACE").join("license.json").exists())
        || reg_get_string(HKEY_CURRENT_USER, r"Software\XLST-ACE\License", Some("Key"))
            .is_some_and(|k| !k.is_empty());

    let parsed_settings = local_appdata
        .as_ref()
        .and_then(|dir| std::fs::read_to_string(dir.join("XLST-ACE").join("settings.json")).ok())
        .and_then(|raw| parse_xlst_settings_json(&raw))
        .unwrap_or_else(|| ParsedXlstSettings {
            memory_threshold: 80,
            cleanup_interval_min: 30,
            ..Default::default()
        });

    let (core_isolation_active, reserved_mask) = read_core_isolation();

    let mut gamemode_watch = false;
    let mut watched_targets = Vec::new();
    if let Some(roaming) = roaming_appdata.as_ref() {
        let gm_settings = roaming
            .join("XLST-ACE")
            .join("Extensions")
            .join("GameMode")
            .join("settings.json");
        if let Ok(raw) = std::fs::read_to_string(gm_settings)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&sanitize_json_lenient(&raw))
        {
            let watch = val
                .get("WatchEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let auto = val
                .get("AutoDetectEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            gamemode_watch = watch || auto;
            if let Some(profiles) = val.get("Profiles").and_then(|v| v.as_array()) {
                for p in profiles {
                    if let Some(t) = p
                        .get("Target")
                        .or_else(|| p.get("ProcessPath"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        watched_targets.push(t.trim().to_owned());
                    }
                }
            }
        }
    }

    let mut raw_recovery_profile = None;
    let mut raw_recovery_target = None;
    let mut raw_recovery_pid = None;
    if let Some(local) = local_appdata.as_ref() {
        let recovery_path = local
            .join("XLST-ACE")
            .join("GameMode")
            .join("crash-recovery.json");
        if let Ok(raw) = std::fs::read_to_string(recovery_path)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&sanitize_json_lenient(&raw))
        {
            raw_recovery_profile = val
                .get("ProfileName")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            raw_recovery_target = val
                .get("Target")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            raw_recovery_pid = val
                .get("TargetPid")
                .and_then(|v| v.as_u64())
                .filter(|&p| p > 0 && p <= u64::from(u32::MAX))
                .map(|p| p as u32);
        }
    }

    let ifeo_perf_exes = read_ifeo_perf_exes();
    let installed = installed_probe || mutex_running || deluxe;

    CachedProbe {
        probed_at: Some(Instant::now()),
        base: XlstStatus {
            installed,
            running: mutex_running,
            deluxe,
            pid: None,
            exe_path,
            affinity_rules: parsed_settings.affinity_rules,
            bound_pids: HashMap::new(),
            auto_cleanup_enabled: parsed_settings.auto_cleanup_enabled,
            memory_threshold: parsed_settings.memory_threshold,
            cleanup_interval_min: parsed_settings.cleanup_interval_min,
            gpu_auto_priority: parsed_settings.gpu_auto_priority,
            core_isolation_active,
            reserved_mask,
            gamemode_watch,
            gamemode_profile: None,
            gamemode_active_target: None,
            gamemode_active_pid: None,
            ifeo_perf_exes,
            probalance_yielded: false,
            memory_guard_yielded: false,
        },
        raw_recovery_target,
        raw_recovery_pid,
        raw_recovery_profile,
        watched_targets,
    }
}

/// Detects `XLST-ACE` status, bound PIDs, GameMode state, core isolation, and IFEO
/// `PerfOptions` (cached with a 2-second TTL while matching `processes` live).
pub fn inspect_xlst(processes: &[ProcessRow]) -> XlstStatus {
    #[cfg(windows)]
    {
        let probe = {
            let mut guard = probe_cache().lock().unwrap_or_else(|e| e.into_inner());
            if guard.probed_at.is_none_or(|at| at.elapsed() >= CACHE_TTL) {
                *guard = refresh_cached_probe(processes);
            }
            guard.clone()
        };

        let mut status = probe.base;
        if let Some(xlst_proc) = processes
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case("XLST.exe"))
        {
            status.running = true;
            status.installed = true;
            status.pid = Some(xlst_proc.pid);
            if status.exe_path.is_none()
                && let Some(path) = xlst_proc.path.as_deref().filter(|s| !s.is_empty())
            {
                status.exe_path = Some(path.to_owned());
            }
        }

        status.bound_pids = match_bound_processes(&status.affinity_rules, processes);

        // Resolve active GameMode target against live processes.
        if status.running {
            if let Some(rec_pid) = probe.raw_recovery_pid
                && let Some(proc) = processes.iter().find(|p| p.pid == rec_pid)
                && probe
                    .raw_recovery_target
                    .as_deref()
                    .is_none_or(|t| target_matches_process(t, &proc.name, proc.path.as_deref()))
            {
                status.gamemode_active_pid = Some(rec_pid);
                status.gamemode_active_target = probe
                    .raw_recovery_target
                    .clone()
                    .or_else(|| Some(proc.name.to_string()));
                status.gamemode_profile = probe.raw_recovery_profile.clone();
            } else if let Some(target) = probe.raw_recovery_target.as_deref()
                && let Some(proc) = processes
                    .iter()
                    .find(|p| target_matches_process(target, &p.name, p.path.as_deref()))
            {
                status.gamemode_active_pid = Some(proc.pid);
                status.gamemode_active_target = Some(target.to_owned());
                status.gamemode_profile = probe.raw_recovery_profile.clone();
            } else if status.gamemode_watch {
                for watched in &probe.watched_targets {
                    if let Some(proc) = processes
                        .iter()
                        .find(|p| target_matches_process(watched, &p.name, p.path.as_deref()))
                    {
                        status.gamemode_active_pid = Some(proc.pid);
                        status.gamemode_active_target = Some(watched.clone());
                        break;
                    }
                }
            }
        }

        status.probalance_yielded = status.yields_probalance_globally();
        status.memory_guard_yielded = status.yields_memory_guard();

        let mut locked: HashSet<u32> = HashSet::new();
        if status.running {
            locked.extend(status.bound_pids.keys().copied());
            if let Some(gm_pid) = status.gamemode_active_pid {
                locked.insert(gm_pid);
            }
        }
        actions::set_xlst_locked_pids(locked);

        status
    }
    #[cfg(not(windows))]
    {
        let _ = processes;
        XlstStatus::default()
    }
}

#[cfg(windows)]
fn shell_runas_xlst(args: Option<&str>) -> Result<(), ActionError> {
    let (_, exe_opt) = resolve_xlst_exe_path(&[]);
    let exe = exe_opt.ok_or(ActionError::NotFound)?;
    let exe_path = Path::new(&exe);
    if !exe_path.exists() {
        return Err(ActionError::NotFound);
    }
    let wexe = wide(&exe);
    let wargs = args.map(wide);
    let wdir = exe_path
        .parent()
        .map(|p| wide(&p.to_string_lossy()))
        .unwrap_or_else(|| vec![0]);

    let rc = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(wexe.as_ptr()),
            wargs
                .as_ref()
                .map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            PCWSTR(wdir.as_ptr()),
            SW_SHOWNORMAL,
        )
    };
    let code = rc.0 as isize;
    if code > 32 {
        Ok(())
    } else if code == 5
        || windows::core::Error::from_thread().code() == ERROR_CANCELLED.to_hresult()
    {
        Err(ActionError::AccessDenied)
    } else {
        Err(ActionError::Os(format!("ShellExecuteW failed ({code})")))
    }
}

/// Shows the `XLST-ACE` main window (broadcasting `XLST_ACE_SHOW_MAIN_WINDOW` if
/// running and elevated, otherwise launching `XLST.exe` via `ShellExecuteW("runas")`).
pub fn open_main() -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        if is_xlst_running_mutex() && crate::privilege::is_elevated() {
            let msg = unsafe { RegisterWindowMessageW(w!("XLST_ACE_SHOW_MAIN_WINDOW")) };
            if msg != 0
                && unsafe { PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)) }.is_ok()
            {
                return Ok(());
            }
        }
        shell_runas_xlst(None)
    }
    #[cfg(not(windows))]
    {
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Opens the `XLST-ACE` Game Mode extension window (`XLST_ACE_OPEN_GAME_MODE` when
/// running and elevated, otherwise `ShellExecuteW("runas", exe_path, "--game-mode")`).
pub fn open_gamemode() -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        if is_xlst_running_mutex() && crate::privilege::is_elevated() {
            let msg = unsafe { RegisterWindowMessageW(w!("XLST_ACE_OPEN_GAME_MODE")) };
            if msg != 0
                && unsafe { PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)) }.is_ok()
            {
                return Ok(());
            }
        }
        shell_runas_xlst(Some("--game-mode"))
    }
    #[cfg(not(windows))]
    {
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Triggers `XLST-ACE`'s one-shot memory & standby list cleaner (`--clean-memory`).
pub fn trigger_clean_memory() -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        shell_runas_xlst(Some("--clean-memory"))
    }
    #[cfg(not(windows))]
    {
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xlst_settings_with_bom_comments_algorithms_and_matches_targets() {
        let json = "\u{feff}{\n\
            // XLST-ACE settings comment\n\
            \"AutoCleanupEnabled\": true,\n\
            \"MemoryThreshold\": 85,\n\
            \"CleanupInterval\": 15,\n\
            \"GpuAutoGamePriority\": 3,\n\
            \"CPUAffinityConfigs\": [\n\
                {\n\
                    \"Name\": \"cs2\",\n\
                    \"ProcessPath\": \"D:\\\\Steam\\\\steamapps\\\\common\\\\Counter-Strike Global Offensive\\\\game\\\\bin\\\\win64\\\\cs2.exe\",\n\
                    \"CoreNumbers\": [0, 2, 4, 6, 8, 10, 12, 14],\n\
                    \"MainCoreIds\": [0, 2],\n\
                    \"BindingAlgorithmId\": \"cba.falcon\",\n\
                    \"SchedulingStrategyId\": \"asa.v9.lunar\",\n\
                    \"Enabled\": true,\n\
                },\n\
                {\n\
                    \"Name\": \"DisabledGame\",\n\
                    \"ProcessPath\": \"disabled.exe\",\n\
                    \"CoreNumbers\": [0, 1],\n\
                    \"Enabled\": false\n\
                }\n\
            ]\n\
        }";

        let parsed = parse_xlst_settings_json(json).expect("valid XLST settings");
        assert!(parsed.auto_cleanup_enabled);
        assert_eq!(parsed.memory_threshold, 85);
        assert_eq!(parsed.cleanup_interval_min, 15);
        assert!(parsed.gpu_auto_priority);
        assert_eq!(parsed.affinity_rules.len(), 1);
        let rule = &parsed.affinity_rules[0];
        assert_eq!(rule.algorithm.as_deref(), Some("Falcon"));
        assert_eq!(rule.strategy.as_deref(), Some("Lunar"));
        assert!(rule.summary.contains("Falcon"));
        assert!(rule.summary.contains("Lunar"));

        let matching_proc = ProcessRow {
            pid: 4242,
            name: "cs2.exe".into(),
            path: Some(
                r"d:\steam\steamapps\common\counter-strike global offensive\game\bin\win64\cs2.exe"
                    .into(),
            ),
            ..ProcessRow::default()
        };
        let different_path_proc = ProcessRow {
            pid: 5555,
            name: "cs2.exe".into(),
            path: Some(r"C:\OtherFolder\cs2.exe".into()),
            ..ProcessRow::default()
        };
        let no_path_proc = ProcessRow {
            pid: 6666,
            name: "CS2.EXE".into(),
            path: None,
            ..ProcessRow::default()
        };

        let bound = match_bound_processes(
            &parsed.affinity_rules,
            &[matching_proc, different_path_proc, no_path_proc],
        );
        assert!(bound.contains_key(&4242));
        // Full-path rule must NOT match a different full path with the same filename!
        assert!(!bound.contains_key(&5555));
        // Process without resolved path matches by stem (`TargetMatches` behavior).
        assert!(bound.contains_key(&6666));
    }

    #[test]
    fn algorithm_and_strategy_ids_map_to_expected_labels() {
        let cases = [
            ("cba.anchor", "Anchor"),
            ("cba.falcon", "Falcon"),
            ("cba.aegis", "Aegis"),
            ("lya.echo", "Echo"),
            ("lya.steady", "Steady"),
            ("lya.flash", "Flash"),
            ("lya.vigor", "Vigor"),
            ("asa.v8.twin", "Twin"),
            ("asa.v9.lunar", "Lunar"),
        ];
        for (id, expected) in cases {
            assert_eq!(map_xlst_id_label(id).as_deref(), Some(expected));
        }
    }
}
