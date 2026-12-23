//! Rules that give programs scheduling settings as they start (or after a
//! sustained `when` condition), restore their original state when rules or Game
//! Mode turn off, restrain background CPU hogs across a 3-step ProBalance ladder,
//! trim bloated background working sets under `MemoryGuard`, and yield cleanly
//! to `XLST-ACE` when running.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::actions::{self, ActionError, Priority};
use crate::identity::ProcessBirthMs;
use crate::jobs::{self, JobQuota};
#[cfg(windows)]
use crate::process::ProcessRow;
pub use crate::scheduling::OriginalProcessState;
use crate::scheduling::{self, IdealProcessor, IoPriority, MemoryPriority};
use crate::xlst::XlstStatus;

/// Per-(rule_id, exe_name_lower) cooldown preventing multi-process browsers or
/// launchers from spawning a `LaunchAction` dozens of times in one burst.
pub const LAUNCH_COOLDOWN: Duration = Duration::from_secs(3);

/// Maximum number of governance events retained in memory.
pub const GOVERNANCE_LOG_LIMIT: usize = 500;

const MIB: u64 = 1024 * 1024;

/// A program to start when a rule first matches or when Game Mode toggles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LaunchAction {
    /// A program path; when empty, `command` runs through the command processor.
    pub program: String,
    /// Command-line arguments for `program`.
    pub arguments: String,
    /// A command line, used when `program` is empty.
    pub command: String,
}

impl LaunchAction {
    pub fn is_empty(&self) -> bool {
        self.program.trim().is_empty() && self.command.trim().is_empty()
    }
}

/// Optional sustained threshold condition required before a [`ProcessRule`] engages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleCondition {
    /// Process CPU usage (%) threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_above: Option<f32>,
    /// Process private working set threshold in MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_above_mb: Option<u64>,
    /// Seconds the condition must hold continuously before applying the rule.
    #[serde(default)]
    pub for_secs: u32,
}

impl RuleCondition {
    pub fn has_threshold(&self) -> bool {
        self.cpu_above.is_some() || self.memory_above_mb.is_some()
    }

    pub fn satisfied(&self, cpu: f32, private_ws: u64) -> bool {
        let cpu_ok = self.cpu_above.is_none_or(|min| cpu >= min);
        let mem_ok = self
            .memory_above_mb
            .is_none_or(|mb| private_ws >= mb.saturating_mul(MIB));
        cpu_ok && mem_ok
    }

    pub fn normalize(&mut self) {
        if let Some(cpu) = &mut self.cpu_above {
            if !cpu.is_finite() || *cpu <= 0.0 {
                self.cpu_above = None;
            } else {
                *cpu = cpu.clamp(0.1, 100.0);
            }
        }
        if let Some(mb) = self.memory_above_mb
            && (mb == 0 || mb > 16 * 1024 * 1024)
        {
            self.memory_above_mb = None;
        }
        self.for_secs = self.for_secs.min(86_400);
    }
}

/// A rule for the threads of a matched process.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThreadRule {
    /// Thread description, wildcards allowed; empty matches every thread.
    pub description: String,
    /// The module containing the start address, wildcards allowed; empty
    /// matches every thread.
    pub module: String,
    /// Legal Win32 relative thread priority (`-15, -2, -1, 0, 1, 2, 15`).
    pub priority: Option<i32>,
    pub boost: Option<bool>,
    pub ideal: Option<IdealProcessor>,
    pub cpu_sets: Option<Vec<u32>>,
}

impl ThreadRule {
    pub fn is_empty(&self) -> bool {
        self.priority.is_none()
            && self.boost.is_none()
            && self.ideal.is_none()
            && self.cpu_sets.is_none()
    }

    pub fn matches(&self, description: Option<&str>, module: Option<&str>) -> bool {
        let field = |pattern: &str, value: Option<&str>| {
            pattern.trim().is_empty() || value.is_some_and(|v| wildcard_match(pattern.trim(), v))
        };
        field(&self.description, description) && field(&self.module, module)
    }
}

/// How a process participates in core isolation (the "core rule" of a game or
/// background workload).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoreRule {
    /// Runs in the foreground zone; while it is alive other ordinary processes
    /// are gathered into the isolation zone.
    Foreground,
    /// Runs in the isolation zone without gathering other processes.
    Background,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRule {
    pub id: String,
    /// Executable file name, matched case-insensitively (`chrome.exe`);
    /// wildcards (`*`, `?`) are allowed.
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub priority: Option<Priority>,
    /// `Some(true)` turns efficiency mode on, `Some(false)` off.
    #[serde(default)]
    pub efficiency: Option<bool>,
    /// Group 0's affinity mask; 0 is treated as unset.
    #[serde(default)]
    pub affinity: Option<u64>,
    /// CPU sets for new threads; an empty list hands the choice back to Windows.
    #[serde(default)]
    pub cpu_sets: Option<Vec<u32>>,
    #[serde(default)]
    pub io_priority: Option<IoPriority>,
    #[serde(default)]
    pub memory_priority: Option<MemoryPriority>,
    /// False disables the dynamic priority boost.
    #[serde(default)]
    pub priority_boost: Option<bool>,
    #[serde(default)]
    pub ideal: Option<IdealProcessor>,
    /// Hard CPU % cap via Windows Job Object (`0.1..=100.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_cap: Option<f32>,
    /// Per-process committed memory limit in MiB via Windows Job Object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_cap_mb: Option<u64>,
    /// Job Object `SchedulingClass` (`0..=9`); unset keeps the system default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduling_class: Option<u8>,
    /// Core isolation participation (foreground/background zone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_rule: Option<CoreRule>,
    /// Optional sustained resource threshold condition before applying this rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<RuleCondition>,
    /// Internal restoration flag instructing `apply_rule` to sync `JobQuota` back
    /// to `cpu_cap` / `memory_cap_mb` (including `None` to lift caps).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restore_job_quota: bool,
    /// A service name (wildcards allowed). When set, the rule binds to any
    /// process hosting a matching service instead of `name`.
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub launch: Option<LaunchAction>,
    #[serde(default)]
    pub threads: Vec<ThreadRule>,
}

fn default_enabled() -> bool {
    true
}

impl Default for ProcessRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            priority: None,
            efficiency: None,
            affinity: None,
            cpu_sets: None,
            io_priority: None,
            memory_priority: None,
            priority_boost: None,
            ideal: None,
            cpu_cap: None,
            memory_cap_mb: None,
            scheduling_class: None,
            core_rule: None,
            when: None,
            restore_job_quota: false,
            service: None,
            launch: None,
            threads: Vec::new(),
        }
    }
}

impl ProcessRule {
    /// Whether the rule changes any process, job, or thread scheduling attribute when it matches.
    pub fn is_active(&self) -> bool {
        self.enabled
            && (self.priority.is_some()
                || self.efficiency.is_some()
                || self.affinity.is_some_and(|mask| mask != 0)
                || self.cpu_sets.is_some()
                || self.io_priority.is_some()
                || self.memory_priority.is_some()
                || self.priority_boost.is_some()
                || self.ideal.is_some()
                || self.cpu_cap.is_some()
                || self.memory_cap_mb.is_some()
                || self.scheduling_class.is_some()
                || self.core_rule.is_some()
                || self.restore_job_quota
                || self.has_thread_rules())
    }

    pub fn has_thread_rules(&self) -> bool {
        self.enabled && self.threads.iter().any(|thread| !thread.is_empty())
    }

    /// Whether the rule touches CPU affinity, CPU sets, or ideal processors.
    pub fn touches_cpu_placement(&self) -> bool {
        self.affinity.is_some_and(|m| m != 0)
            || self.cpu_sets.is_some()
            || self.ideal.is_some()
            || self.core_rule.is_some()
            || self
                .threads
                .iter()
                .any(|t| t.ideal.is_some() || t.cpu_sets.is_some())
    }

    /// Returns a copy with all CPU placement fields (`affinity`, `cpu_sets`, `ideal`,
    /// `core_rule`, and thread `ideal` / `cpu_sets`) removed when yielding to `XLST-ACE`.
    pub fn without_cpu_placement(&self) -> Self {
        let mut out = self.clone();
        out.affinity = None;
        out.cpu_sets = None;
        out.ideal = None;
        out.core_rule = None;
        for tr in &mut out.threads {
            tr.ideal = None;
            tr.cpu_sets = None;
        }
        out
    }

    /// Whether the rule starts a program (counted separately from scheduling actions).
    pub fn launches(&self) -> bool {
        self.enabled
            && self
                .launch
                .as_ref()
                .is_some_and(|launch| !launch.is_empty())
    }

    pub fn uses_service(&self) -> bool {
        self.service
            .as_deref()
            .is_some_and(|service| !service.trim().is_empty())
    }

    /// Matches `name` or any hosted Windows service in `services` (for shared `svchost.exe`).
    pub fn matches(&self, name: &str, services: &[String]) -> bool {
        if self.uses_service() {
            let pattern = self.service.as_deref().unwrap_or_default().trim();
            services
                .iter()
                .any(|service| wildcard_match(pattern, service))
        } else if self.name.trim().is_empty() {
            false
        } else {
            wildcard_match(self.name.trim(), name)
        }
    }

    /// Builds a scheduling rule that restores `state` (including lifting Job Object caps).
    pub fn from_original_state(state: &OriginalProcessState) -> Self {
        Self {
            enabled: true,
            priority: state.priority,
            efficiency: state.efficiency,
            affinity: state.affinity.filter(|&mask| mask != 0),
            cpu_sets: state.cpu_sets.clone(),
            cpu_cap: state.job_quota.cpu_cap_percent,
            memory_cap_mb: state.job_quota.memory_cap_mb,
            scheduling_class: state.job_quota.scheduling_class,
            restore_job_quota: true,
            ..Self::default()
        }
    }

    /// Merges `self` over `baseline` so fields omitted by `self` revert to
    /// `baseline` when switching from another rule (e.g. Game Mode exit to ordinary rule).
    pub fn merged_with_original(&self, baseline: &OriginalProcessState) -> Self {
        let mut out = self.clone();
        out.launch = None;
        out.restore_job_quota = true;
        if out.priority.is_none() {
            out.priority = baseline.priority;
        }
        if out.efficiency.is_none() {
            out.efficiency = baseline.efficiency;
        }
        if out.affinity.filter(|&m| m != 0).is_none() {
            out.affinity = baseline.affinity.filter(|&m| m != 0);
        }
        if out.cpu_sets.is_none() {
            out.cpu_sets = baseline.cpu_sets.clone();
        }
        if out.cpu_cap.is_none() {
            out.cpu_cap = baseline.job_quota.cpu_cap_percent;
        }
        if out.memory_cap_mb.is_none() {
            out.memory_cap_mb = baseline.job_quota.memory_cap_mb;
        }
        if out.scheduling_class.is_none() {
            out.scheduling_class = baseline.job_quota.scheduling_class;
        }
        out
    }

    /// Returns a rule containing only this rule's thread rules, for re-checking
    /// late-spawned worker/render threads when a process's thread count changes.
    pub fn threads_only(&self) -> Self {
        Self {
            id: self.id.clone(),
            enabled: self.enabled,
            threads: self.threads.clone(),
            ..Self::default()
        }
    }
}

/// Matches `text` against a case-insensitive `*`/`?` pattern on Unicode scalar
/// characters (never raw UTF-8 bytes, so `?` matches one CJK/accented character
/// and context-sensitive letters such as Greek final sigma `ς`/`σ` fold identically).
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let fold = |c: char| if c == 'ς' { 'σ' } else { c };
    let p_chars: Vec<char> = pattern.to_lowercase().chars().map(fold).collect();
    let t_chars: Vec<char> = text.to_lowercase().chars().map(fold).collect();
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star, mut retry) = (None, 0usize);
    while t < t_chars.len() {
        if p < p_chars.len() && (p_chars[p] == '?' || p_chars[p] == t_chars[t]) {
            p += 1;
            t += 1;
        } else if p < p_chars.len() && p_chars[p] == '*' {
            star = Some(p);
            p += 1;
            retry = t;
        } else if let Some(at) = star {
            p = at + 1;
            retry += 1;
            t = retry;
        } else {
            return false;
        }
    }
    while p < p_chars.len() && p_chars[p] == '*' {
        p += 1;
    }
    p == p_chars.len()
}

/// Configurable ProBalance dynamic CPU restraint settings (3-step escalation ladder).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProBalanceConfig {
    pub enabled: bool,
    /// System total CPU usage (%) threshold to engage restraint (default `80.0`).
    pub cpu_threshold: f32,
    /// Per-process CPU usage (%) threshold sustained across consecutive samples (default `25.0`).
    pub process_cpu_threshold: f32,
    /// Per-process CPU usage (%) below which restraint is released (default `15.0`).
    pub recovery_cpu_threshold: f32,
    /// Consecutive samples exceeding `process_cpu_threshold` before restraining (default `2`).
    pub consecutive_samples: u8,
    /// Seconds between escalation steps when an offender stays above threshold (default `5`).
    #[serde(default = "default_step_cooldown_secs")]
    pub step_cooldown_secs: u32,
    /// Step 2: escalate persistent background offenders to Efficiency Mode (`EcoQoS`).
    #[serde(default = "default_true")]
    pub eco_qos_step: bool,
    /// Step 3: apply a hard relative `0.5x` Job Object CPU cap (`10.0%..=50.0%`).
    #[serde(default = "default_true")]
    pub cpu_cap_step: bool,
}

fn default_step_cooldown_secs() -> u32 {
    5
}

fn default_true() -> bool {
    true
}

impl Default for ProBalanceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cpu_threshold: 80.0,
            process_cpu_threshold: 25.0,
            recovery_cpu_threshold: 15.0,
            consecutive_samples: 2,
            step_cooldown_secs: 5,
            eco_qos_step: true,
            cpu_cap_step: true,
        }
    }
}

impl ProBalanceConfig {
    pub fn normalize(&mut self) {
        if !self.cpu_threshold.is_finite() {
            self.cpu_threshold = 80.0;
        } else {
            self.cpu_threshold = self.cpu_threshold.clamp(10.0, 100.0);
        }
        if !self.process_cpu_threshold.is_finite() {
            self.process_cpu_threshold = 25.0;
        } else {
            self.process_cpu_threshold = self.process_cpu_threshold.clamp(1.0, 100.0);
        }
        if !self.recovery_cpu_threshold.is_finite() {
            self.recovery_cpu_threshold = (self.process_cpu_threshold * 0.6).max(0.5);
        } else {
            self.recovery_cpu_threshold = self
                .recovery_cpu_threshold
                .clamp(0.5, (self.process_cpu_threshold * 0.9).max(0.5));
        }
        self.consecutive_samples = self.consecutive_samples.clamp(1, 10);
        self.step_cooldown_secs = self.step_cooldown_secs.clamp(1, 300);
    }
}

/// Runtime counters for ProBalance dynamic restraint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProBalanceStats {
    pub restrained_active: u32,
    pub restrained_total: u64,
    #[serde(default)]
    pub escalated_total: u64,
}

/// Automatic working-set trimming configuration under sustained physical RAM pressure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryGuardConfig {
    pub enabled: bool,
    pub high_percent: f32,
    pub sustain_secs: u32,
    pub min_working_set_mb: u64,
    pub cooldown_secs: u64,
    pub max_processes: u32,
}

impl Default for MemoryGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            high_percent: 90.0,
            sustain_secs: 15,
            min_working_set_mb: 300,
            cooldown_secs: 300,
            max_processes: 3,
        }
    }
}

impl MemoryGuardConfig {
    pub fn normalize(&mut self) {
        if !self.high_percent.is_finite() {
            self.high_percent = 90.0;
        } else {
            self.high_percent = self.high_percent.clamp(50.0, 99.0);
        }
        self.sustain_secs = self.sustain_secs.clamp(1, 600);
        self.min_working_set_mb = self.min_working_set_mb.clamp(32, 1_048_576);
        self.cooldown_secs = self.cooldown_secs.clamp(10, 86_400);
        self.max_processes = self.max_processes.clamp(1, 32);
    }
}

/// Runtime counters for `MemoryGuard`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryGuardStats {
    pub sweeps: u64,
    pub trimmed_processes: u64,
    pub reclaimed_bytes: u64,
}

/// Category of an automatic or dry-run governance event recorded by [`RuleEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GovernanceKind {
    RuleApplied,
    RuleRestored,
    RuleLaunch,
    ProBalanceRestrain,
    ProBalanceEscalate,
    ProBalanceRestore,
    MemoryGuardTrim,
    YieldedToXlst,
}

/// One governance log entry (`LOG_LIMIT = 500`), filterable by `[from, to]` Unix ms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernanceEvent {
    pub at: i64,
    pub kind: GovernanceKind,
    pub pid: u32,
    pub process: String,
    pub detail: String,
    pub dry_run: bool,
}

/// What a rule has done since Argus started (or since it was last edited).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleStats {
    pub applied: u32,
    /// Processes it could not change without administrator rights.
    pub denied: u32,
    /// Transport or other unexpected errors; never silently replayed.
    pub failed: u32,
    /// Programs it started (counted separately from scheduling actions).
    pub launched: u32,
}

/// Per-process observation passed into [`RuleEngine::evaluate`].
#[derive(Debug, Clone, Copy)]
pub struct ProcessObservation<'a> {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub name: &'a str,
    pub path: Option<&'a str>,
    pub services: &'a [String],
    pub threads: u32,
    pub cpu: f32,
    pub private_ws: u64,
}

/// Context for one [`RuleEngine::evaluate`] cycle.
#[derive(Debug, Clone, Copy, Default)]
pub struct EvalContext<'a> {
    pub system_cpu: f32,
    pub system_memory_percent: f32,
    pub foreground_pid: Option<u32>,
    pub now: Option<Instant>,
    pub timestamp_ms: Option<i64>,
    pub xlst: Option<&'a XlstStatus>,
    /// Optional CPU Set IDs corresponding to `xlst.reserved_mask`, subtracted from `cpu_sets`.
    pub reserved_cpu_sets: Option<&'a HashSet<u32>>,
}

#[derive(Debug, Clone, Copy)]
struct RestrainedEntry {
    step: u8,
    step_at: Instant,
    cpu_cap: Option<f32>,
}

#[derive(Default)]
struct ProBalanceState {
    streaks: HashMap<(u32, ProcessBirthMs), u8>,
    restrained: HashMap<(u32, ProcessBirthMs), RestrainedEntry>,
    stats: ProBalanceStats,
}

#[derive(Default)]
struct MemoryGuardState {
    high_since: Option<Instant>,
    cooldowns: HashMap<(u32, ProcessBirthMs), Instant>,
    yield_logged: bool,
    stats: MemoryGuardStats,
}

#[derive(Default)]
pub struct RuleEngine {
    rules: Vec<ProcessRule>,
    probalance: ProBalanceConfig,
    memory_guard: MemoryGuardConfig,
    dry_run: bool,
    /// Process instances checked in the previous cycle.
    seen: HashSet<(u32, ProcessBirthMs)>,
    /// Process instances already alive prior to a `recheck` (prevents re-launching `LaunchAction`).
    known_live: HashSet<(u32, ProcessBirthMs)>,
    /// `(rule_id, pid, birth)` already launched during the lifetime of that process instance.
    launched_instances: HashSet<(String, u32, ProcessBirthMs)>,
    /// Per-`(rule_id, match_target_lower)` 3-second launch cooldown.
    launch_cooldowns: HashMap<(String, String), Instant>,
    /// Sustained `when` condition start timestamps keyed by `(rule_id, pid, birth)`.
    when_timers: HashMap<(String, u32, ProcessBirthMs), Instant>,
    /// Last observed thread count for governed processes whose rule has `ThreadRule`s.
    thread_counts: HashMap<(u32, ProcessBirthMs), u32>,
    /// Pre-governance snapshot captured before Argus first modifies a process.
    originals: HashMap<(u32, ProcessBirthMs), OriginalProcessState>,
    /// Active scheduling rule currently governing each process instance.
    governed: HashMap<(u32, ProcessBirthMs), ProcessRule>,
    /// Simulated rule governance while `dry_run == true` (prevents duplicate log spam).
    dry_governed: HashMap<(u32, ProcessBirthMs), String>,
    /// Simulated ProBalance restraints while `dry_run == true`.
    dry_probalance: HashMap<(u32, ProcessBirthMs), RestrainedEntry>,
    /// Deduplicates `YieldedToXlst` events to once per process instance.
    xlst_yield_logged: HashSet<(u32, ProcessBirthMs)>,
    probalance_state: ProBalanceState,
    memory_guard_state: MemoryGuardState,
    stats: HashMap<String, RuleStats>,
    events: VecDeque<GovernanceEvent>,
    /// Check every process on the next call, not just new ones.
    recheck: bool,
}

fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn summarize_rule(rule: &ProcessRule) -> String {
    let mut parts = Vec::new();
    if !rule.id.is_empty() {
        parts.push(format!("rule={}", rule.id));
    }
    if let Some(p) = rule.priority {
        parts.push(format!("priority={p:?}"));
    }
    if let Some(eff) = rule.efficiency {
        parts.push(format!("ecoQos={eff}"));
    }
    if let Some(mask) = rule.affinity.filter(|&m| m != 0) {
        parts.push(format!("affinity=0x{mask:X}"));
    }
    if let Some(sets) = &rule.cpu_sets {
        parts.push(format!("cpuSets={}", sets.len()));
    }
    if let Some(cap) = rule.cpu_cap {
        parts.push(format!("cpuCap={cap:.1}%"));
    }
    if let Some(mb) = rule.memory_cap_mb {
        parts.push(format!("memCap={mb}MB"));
    }
    if parts.is_empty() {
        "rule applied".into()
    } else {
        parts.join(", ")
    }
}

impl RuleEngine {
    pub fn set_rules(&mut self, mut rules: Vec<ProcessRule>) {
        for r in &mut rules {
            if let Some(cond) = &mut r.when {
                cond.normalize();
            }
        }
        let old: HashMap<&str, &ProcessRule> =
            self.rules.iter().map(|r| (r.id.as_str(), r)).collect();
        self.stats.retain(|id, _| {
            rules
                .iter()
                .find(|r| &r.id == id)
                .is_some_and(|rule| old.get(id.as_str()).copied() == Some(rule))
        });
        self.when_timers
            .retain(|(id, _, _), _| rules.iter().any(|r| &r.id == id && r.enabled));
        self.rules = rules;
        self.recheck = true;
    }

    pub fn set_probalance(&mut self, mut config: ProBalanceConfig) {
        config.normalize();
        if self.probalance != config {
            self.probalance = config;
        }
    }

    pub fn probalance(&self) -> ProBalanceConfig {
        self.probalance
    }

    pub fn probalance_stats(&self) -> ProBalanceStats {
        self.probalance_state.stats
    }

    pub fn set_memory_guard(&mut self, mut config: MemoryGuardConfig) {
        config.normalize();
        if self.memory_guard != config {
            self.memory_guard = config;
            if !config.enabled {
                self.memory_guard_state.high_since = None;
                self.memory_guard_state.yield_logged = false;
            }
        }
    }

    pub fn memory_guard(&self) -> MemoryGuardConfig {
        self.memory_guard
    }

    pub fn memory_guard_stats(&self) -> MemoryGuardStats {
        self.memory_guard_state.stats
    }

    pub fn set_dry_run(&mut self, dry_run: bool) {
        if self.dry_run != dry_run {
            self.dry_run = dry_run;
            if !dry_run {
                self.dry_governed.clear();
                self.dry_probalance.clear();
            }
            self.recheck = true;
        }
    }

    pub fn dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn events(&self) -> Vec<GovernanceEvent> {
        self.events.iter().cloned().collect()
    }

    pub fn events_in_range(&self, from: Option<i64>, to: Option<i64>) -> Vec<GovernanceEvent> {
        self.events
            .iter()
            .filter(|ev| from.is_none_or(|lo| ev.at >= lo) && to.is_none_or(|hi| ev.at <= hi))
            .cloned()
            .collect()
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
    }

    fn record_event(
        &mut self,
        at: i64,
        kind: GovernanceKind,
        pid: u32,
        process: &str,
        detail: String,
        dry_run: bool,
    ) {
        if self.events.len() == GOVERNANCE_LOG_LIMIT {
            self.events.pop_front();
        }
        self.events.push_back(GovernanceEvent {
            at,
            kind,
            pid,
            process: process.to_owned(),
            detail,
            dry_run,
        });
    }

    /// Whether any active rule binds by service name or automatic restraint needs service exemptions.
    pub fn needs_services(&self) -> bool {
        self.probalance.enabled
            || self.memory_guard.enabled
            || self
                .rules
                .iter()
                .any(|rule| (rule.is_active() || rule.launches()) && rule.uses_service())
    }

    /// Whether `evaluate` has work to do on the next sample (including pending
    /// state restorations after rules, ProBalance, or `dry_run` changed).
    pub fn has_work(&self) -> bool {
        self.probalance.enabled
            || self.memory_guard.enabled
            || !self.governed.is_empty()
            || !self.probalance_state.restrained.is_empty()
            || self
                .rules
                .iter()
                .any(|rule| rule.is_active() || rule.launches())
    }

    /// Applies the rules to processes on Windows using direct local Win32 calls.
    #[cfg(windows)]
    pub fn apply(&mut self, processes: &[ProcessRow]) {
        let empty_services: [String; 0] = [];
        let ctx = EvalContext {
            system_cpu: 0.0,
            system_memory_percent: 0.0,
            foreground_pid: foreground_pid(),
            now: Some(Instant::now()),
            timestamp_ms: Some(current_unix_ms()),
            xlst: None,
            reserved_cpu_sets: None,
        };
        self.evaluate(
            processes.iter().map(|p| ProcessObservation {
                pid: p.pid,
                create_time: p.create_time,
                name: p.name.as_ref(),
                path: p.path.as_deref(),
                services: &empty_services,
                threads: p.threads,
                cpu: p.cpu,
                private_ws: p.private_ws,
            }),
            ctx,
            scheduling::capture_original_state,
            apply_rule,
            launch,
        );
    }

    /// Compatibility entry point for callers supplying `(pid, create_time, name)`.
    pub fn apply_with<'a>(
        &mut self,
        processes: impl IntoIterator<Item = (u32, ProcessBirthMs, &'a str)>,
        mut execute: impl FnMut(&ProcessRule, u32, ProcessBirthMs) -> Result<(), ActionError>,
    ) {
        let empty_services: [String; 0] = [];
        self.evaluate(
            processes
                .into_iter()
                .map(|(pid, create_time, name)| ProcessObservation {
                    pid,
                    create_time,
                    name,
                    path: None,
                    services: &empty_services,
                    threads: 1,
                    cpu: 0.0,
                    private_ws: 0,
                }),
            EvalContext::default(),
            |_, _| None,
            &mut execute,
            launch,
        );
    }

    /// Full evaluation pass using the default [`actions::trim_working_set`] trimmer.
    pub fn evaluate<'a>(
        &mut self,
        processes: impl IntoIterator<Item = ProcessObservation<'a>>,
        ctx: EvalContext<'_>,
        capture: impl FnMut(u32, ProcessBirthMs) -> Option<OriginalProcessState>,
        execute: impl FnMut(&ProcessRule, u32, ProcessBirthMs) -> Result<(), ActionError>,
        launcher: impl FnMut(&ProcessRule) -> Result<(), std::io::Error>,
    ) {
        self.evaluate_with_trim(
            processes,
            ctx,
            capture,
            execute,
            launcher,
            actions::trim_working_set,
        );
    }

    /// Full evaluation pass with injectable working-set `trimmer` (used by `RuleRunner`
    /// to route trims over IPC when non-elevated, and by deterministic unit tests).
    pub fn evaluate_with_trim<'a>(
        &mut self,
        processes: impl IntoIterator<Item = ProcessObservation<'a>>,
        ctx: EvalContext<'_>,
        mut capture: impl FnMut(u32, ProcessBirthMs) -> Option<OriginalProcessState>,
        mut execute: impl FnMut(&ProcessRule, u32, ProcessBirthMs) -> Result<(), ActionError>,
        mut launcher: impl FnMut(&ProcessRule) -> Result<(), std::io::Error>,
        mut trimmer: impl FnMut(u32, ProcessBirthMs) -> Result<u64, ActionError>,
    ) {
        let now = ctx.now.unwrap_or_else(Instant::now);
        let at_ms = ctx.timestamp_ms.unwrap_or_else(current_unix_ms);
        let obs_list: Vec<ProcessObservation<'a>> = processes.into_iter().collect();
        let current_live: HashSet<(u32, ProcessBirthMs)> =
            obs_list.iter().map(|o| (o.pid, o.create_time)).collect();
        let live_names: HashMap<(u32, ProcessBirthMs), &str> = obs_list
            .iter()
            .map(|o| ((o.pid, o.create_time), o.name))
            .collect();

        // Prune exited processes from all tracking maps.
        self.launched_instances
            .retain(|(_, pid, created)| current_live.contains(&(*pid, *created)));
        self.launch_cooldowns
            .retain(|_, last| now.saturating_duration_since(*last) < LAUNCH_COOLDOWN * 4);
        self.when_timers
            .retain(|(_, pid, created), _| current_live.contains(&(*pid, *created)));
        self.thread_counts
            .retain(|key, _| current_live.contains(key));
        self.governed.retain(|key, _| current_live.contains(key));
        self.dry_governed
            .retain(|key, _| current_live.contains(key));
        self.dry_probalance
            .retain(|key, _| current_live.contains(key));
        self.xlst_yield_logged
            .retain(|key| current_live.contains(key));
        self.memory_guard_state
            .cooldowns
            .retain(|key, _| current_live.contains(key));
        self.probalance_state
            .streaks
            .retain(|key, _| current_live.contains(key));
        self.probalance_state
            .restrained
            .retain(|key, _| current_live.contains(key));
        self.originals.retain(|key, _| {
            current_live.contains(key)
                && (self.governed.contains_key(key)
                    || self.probalance_state.restrained.contains_key(key))
        });

        // If `dry_run` is enabled while real restraints/governances remain active,
        // roll them back immediately before running dry-run simulation!
        if self.dry_run {
            self.rollback_all_live(&live_names, at_ms, &mut execute);
        }

        if !self.has_work() {
            self.seen.clone_from(&current_live);
            self.known_live = current_live;
            self.recheck = false;
            self.probalance_state.stats.restrained_active = 0;
            return;
        }

        let mut next_seen = HashSet::with_capacity(obs_list.len());
        let mut lower_name = String::new();

        for obs in &obs_list {
            let key = (obs.pid, obs.create_time);
            next_seen.insert(key);
            let was_already_live = self.known_live.contains(&key);
            let was_seen = self.seen.contains(&key);

            lower_name.clear();
            if obs.name.is_ascii() {
                lower_name.push_str(obs.name);
                lower_name.make_ascii_lowercase();
            } else {
                lower_name = obs.name.to_lowercase();
            }

            // 1. Launch actions: ONLY for newly started process instances.
            if !was_already_live {
                let launch_rules: Vec<ProcessRule> = self
                    .rules
                    .iter()
                    .filter(|r| r.launches() && r.matches(obs.name, obs.services))
                    .cloned()
                    .collect();
                for rule in launch_rules {
                    let instance_tag = (rule.id.clone(), obs.pid, obs.create_time);
                    if self.launched_instances.contains(&instance_tag) {
                        continue;
                    }
                    let cooldown_key = (
                        rule.id.clone(),
                        if rule.uses_service() {
                            rule.service
                                .as_deref()
                                .unwrap_or_default()
                                .trim()
                                .to_lowercase()
                        } else {
                            lower_name.clone()
                        },
                    );
                    let in_cooldown = self.launch_cooldowns.get(&cooldown_key).is_some_and(|t| {
                        now.checked_duration_since(*t)
                            .is_some_and(|elapsed| elapsed < LAUNCH_COOLDOWN)
                    });
                    self.launched_instances.insert(instance_tag);
                    if in_cooldown {
                        continue;
                    }
                    if self.dry_run {
                        self.launch_cooldowns.insert(cooldown_key, now);
                        self.record_event(
                            at_ms,
                            GovernanceKind::RuleLaunch,
                            obs.pid,
                            obs.name,
                            format!("Dry-run launch for rule {}", rule.id),
                            true,
                        );
                    } else if launcher(&rule).is_ok() {
                        self.launch_cooldowns.insert(cooldown_key, now);
                        self.stats.entry(rule.id.clone()).or_default().launched += 1;
                        self.record_event(
                            at_ms,
                            GovernanceKind::RuleLaunch,
                            obs.pid,
                            obs.name,
                            format!("Launched program for rule {}", rule.id),
                            false,
                        );
                    }
                }
            }

            // 2. Find first active scheduling rule matching this process whose `when`
            //    condition (if any) has been continuously satisfied for `for_secs`.
            let mut matched_rule: Option<ProcessRule> = None;
            let mut pending_when = false;
            for rule in &self.rules {
                if !rule.is_active() || !rule.matches(obs.name, obs.services) {
                    continue;
                }
                if self.governed.get(&key) == Some(rule) {
                    matched_rule = Some(rule.clone());
                    break;
                }
                if let Some(cond) = rule.when.filter(RuleCondition::has_threshold) {
                    let timer_key = (rule.id.clone(), obs.pid, obs.create_time);
                    if cond.satisfied(obs.cpu, obs.private_ws) {
                        let since = *self.when_timers.entry(timer_key).or_insert(now);
                        if now.saturating_duration_since(since)
                            >= Duration::from_secs(u64::from(cond.for_secs))
                        {
                            matched_rule = Some(rule.clone());
                            break;
                        }
                        pending_when = true;
                    } else {
                        self.when_timers.remove(&timer_key);
                    }
                } else {
                    matched_rule = Some(rule.clone());
                    break;
                }
            }

            if self.dry_run {
                match matched_rule {
                    Some(rule) => {
                        if self.dry_governed.get(&key) != Some(&rule.id) {
                            self.dry_governed.insert(key, rule.id.clone());
                            self.record_event(
                                at_ms,
                                GovernanceKind::RuleApplied,
                                obs.pid,
                                obs.name,
                                summarize_rule(&rule),
                                true,
                            );
                        }
                    }
                    None => {
                        if let Some(prev_id) = self.dry_governed.remove(&key) {
                            self.record_event(
                                at_ms,
                                GovernanceKind::RuleRestored,
                                obs.pid,
                                obs.name,
                                format!("Restored after rule {prev_id}"),
                                true,
                            );
                        }
                    }
                }
                continue;
            }

            match matched_rule {
                Some(rule) => {
                    // Release ProBalance ownership if a static/when rule now governs this process.
                    if let Some(entry) = self.probalance_state.restrained.remove(&key) {
                        self.probalance_state.streaks.remove(&key);
                        if entry.step >= 2
                            && let Some(orig) = self.originals.get_mut(&key)
                            && orig.efficiency.is_none()
                        {
                            orig.efficiency = Some(false);
                        }
                    }

                    let has_when = rule.when.is_some_and(|c| c.has_threshold());
                    let rule_changed = self.governed.get(&key) != Some(&rule);
                    if self.recheck || !was_seen || rule_changed || has_when {
                        if !rule_changed && self.governed.contains_key(&key) && !self.recheck {
                            // Already governed by this conditional rule.
                        } else {
                            let had_prior_governance = self.originals.contains_key(&key);
                            if !had_prior_governance
                                && let Some(orig) = capture(obs.pid, obs.create_time)
                            {
                                self.originals.insert(key, orig);
                            }
                            let mut effective = match self.originals.get(&key) {
                                Some(orig) if had_prior_governance => {
                                    rule.merged_with_original(orig)
                                }
                                _ => rule.clone(),
                            };

                            effective = self.adapt_rule_for_xlst(
                                effective,
                                obs.pid,
                                obs.create_time,
                                obs.name,
                                at_ms,
                                ctx.xlst,
                                ctx.reserved_cpu_sets,
                            );

                            let result = if effective.is_active() {
                                execute(&effective, obs.pid, obs.create_time)
                            } else {
                                // Entire rule was CPU placement yielded to XLST-ACE.
                                Ok(())
                            };
                            let stats = self.stats.entry(rule.id.clone()).or_default();
                            match result {
                                Ok(()) => {
                                    stats.applied += 1;
                                    self.governed.insert(key, rule.clone());
                                    if effective.has_thread_rules() {
                                        self.thread_counts.insert(key, obs.threads);
                                    } else {
                                        self.thread_counts.remove(&key);
                                    }
                                    if effective.is_active() {
                                        self.record_event(
                                            at_ms,
                                            GovernanceKind::RuleApplied,
                                            obs.pid,
                                            obs.name,
                                            summarize_rule(&effective),
                                            false,
                                        );
                                    }
                                }
                                Err(ActionError::AccessDenied) => stats.denied += 1,
                                Err(ActionError::NotFound) => {}
                                Err(_) => stats.failed += 1,
                            }
                        }
                    } else if rule.has_thread_rules()
                        && self.thread_counts.get(&key).copied() != Some(obs.threads)
                    {
                        self.thread_counts.insert(key, obs.threads);
                        let thread_only = self.adapt_rule_for_xlst(
                            rule.threads_only(),
                            obs.pid,
                            obs.create_time,
                            obs.name,
                            at_ms,
                            ctx.xlst,
                            ctx.reserved_cpu_sets,
                        );
                        if thread_only.has_thread_rules() {
                            let _ = execute(&thread_only, obs.pid, obs.create_time);
                        }
                    }
                }
                None => {
                    if !pending_when && self.governed.remove(&key).is_some() {
                        self.thread_counts.remove(&key);
                        if let Some(orig) = self.originals.remove(&key) {
                            let mut restore_rule = ProcessRule::from_original_state(&orig);
                            if ctx
                                .xlst
                                .is_some_and(|x| x.yields_affinity_for(obs.pid).is_some())
                            {
                                restore_rule = restore_rule.without_cpu_placement();
                            }
                            let _ = execute(&restore_rule, obs.pid, obs.create_time);
                            self.record_event(
                                at_ms,
                                GovernanceKind::RuleRestored,
                                obs.pid,
                                obs.name,
                                "Restored original process state".into(),
                                false,
                            );
                        }
                    }
                }
            }
        }

        // 3. ProBalance 3-step dynamic CPU restraint.
        self.evaluate_probalance(&obs_list, ctx, now, at_ms, &mut capture, &mut execute);

        // 4. MemoryGuard sustained RAM pressure working-set trim.
        self.evaluate_memory_guard(&obs_list, ctx, now, at_ms, &mut trimmer);

        self.seen = next_seen;
        self.known_live = current_live;
        self.recheck = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn adapt_rule_for_xlst(
        &mut self,
        mut rule: ProcessRule,
        pid: u32,
        create_time: ProcessBirthMs,
        proc_name: &str,
        at_ms: i64,
        xlst: Option<&XlstStatus>,
        reserved_cpu_sets: Option<&HashSet<u32>>,
    ) -> ProcessRule {
        let Some(xlst) = xlst.filter(|x| x.running) else {
            return rule;
        };

        // 1. Bound PID in XLST-ACE: skip ALL affinity / CPU Sets / ideal processor writes!
        if let Some(summary) = xlst.yields_affinity_for(pid) {
            if rule.touches_cpu_placement() {
                rule = rule.without_cpu_placement();
                if self.xlst_yield_logged.insert((pid, create_time)) {
                    self.record_event(
                        at_ms,
                        GovernanceKind::YieldedToXlst,
                        pid,
                        proc_name,
                        format!("Yielded CPU affinity/sets to XLST-ACE ({summary})"),
                        self.dry_run,
                    );
                }
            }
            return rule;
        }

        // 2. Subtract XLST-ACE reserved core isolation mask from ArgusX masks & CPU sets.
        if xlst.reserved_mask != 0 {
            if let Some(mask) = rule.affinity.filter(|&m| m != 0) {
                rule.affinity = Some(xlst.filter_affinity_mask(mask));
            }
            if let Some(res_ids) = reserved_cpu_sets.filter(|s| !s.is_empty()) {
                if let Some(sets) = &mut rule.cpu_sets
                    && !sets.is_empty()
                {
                    let filtered: Vec<u32> = sets
                        .iter()
                        .copied()
                        .filter(|id| !res_ids.contains(id))
                        .collect();
                    if !filtered.is_empty() {
                        *sets = filtered;
                    }
                }
                for tr in &mut rule.threads {
                    if let Some(sets) = &mut tr.cpu_sets
                        && !sets.is_empty()
                    {
                        let filtered: Vec<u32> = sets
                            .iter()
                            .copied()
                            .filter(|id| !res_ids.contains(id))
                            .collect();
                        if !filtered.is_empty() {
                            *sets = filtered;
                        }
                    }
                }
            }
        }
        rule
    }

    fn rollback_all_live(
        &mut self,
        live_names: &HashMap<(u32, ProcessBirthMs), &str>,
        at_ms: i64,
        execute: &mut impl FnMut(&ProcessRule, u32, ProcessBirthMs) -> Result<(), ActionError>,
    ) {
        let governed_keys: Vec<(u32, ProcessBirthMs)> = self.governed.keys().copied().collect();
        for key in governed_keys {
            self.governed.remove(&key);
            self.thread_counts.remove(&key);
            if let Some(orig) = self.originals.remove(&key) {
                let restore_rule = ProcessRule::from_original_state(&orig);
                let _ = execute(&restore_rule, key.0, key.1);
                if let Some(&name) = live_names.get(&key) {
                    self.record_event(
                        at_ms,
                        GovernanceKind::RuleRestored,
                        key.0,
                        name,
                        "Rolled back live rule on dry-run activation".into(),
                        false,
                    );
                }
            }
        }

        let restrained_entries: Vec<((u32, ProcessBirthMs), RestrainedEntry)> =
            self.probalance_state.restrained.drain().collect();
        for (key, entry) in restrained_entries {
            if let Some(mut orig) = self.originals.remove(&key) {
                if entry.step >= 2 && orig.efficiency.is_none() {
                    orig.efficiency = Some(false);
                }
                let restore_rule = ProcessRule::from_original_state(&orig);
                let _ = execute(&restore_rule, key.0, key.1);
                if let Some(&name) = live_names.get(&key) {
                    self.record_event(
                        at_ms,
                        GovernanceKind::ProBalanceRestore,
                        key.0,
                        name,
                        "Rolled back live ProBalance restraint on dry-run activation".into(),
                        false,
                    );
                }
            }
        }
        self.probalance_state.streaks.clear();
        self.probalance_state.stats.restrained_active = 0;
    }

    fn evaluate_probalance<'a>(
        &mut self,
        obs_list: &[ProcessObservation<'a>],
        ctx: EvalContext<'_>,
        now: Instant,
        at_ms: i64,
        capture: &mut impl FnMut(u32, ProcessBirthMs) -> Option<OriginalProcessState>,
        execute: &mut impl FnMut(&ProcessRule, u32, ProcessBirthMs) -> Result<(), ActionError>,
    ) {
        let global_xlst_yield = ctx.xlst.is_some_and(XlstStatus::yields_probalance_globally);

        if !self.probalance.enabled || global_xlst_yield {
            if !self.probalance_state.restrained.is_empty() {
                let live_names: HashMap<(u32, ProcessBirthMs), &str> = obs_list
                    .iter()
                    .map(|o| ((o.pid, o.create_time), o.name))
                    .collect();
                let to_restore: Vec<((u32, ProcessBirthMs), RestrainedEntry)> =
                    self.probalance_state.restrained.drain().collect();
                for (key, entry) in to_restore {
                    if let Some(mut orig) = self.originals.remove(&key) {
                        if entry.step >= 2 && orig.efficiency.is_none() {
                            orig.efficiency = Some(false);
                        }
                        let restore_rule = ProcessRule::from_original_state(&orig);
                        let _ = execute(&restore_rule, key.0, key.1);
                        if let Some(&name) = live_names.get(&key) {
                            self.record_event(
                                at_ms,
                                if global_xlst_yield {
                                    GovernanceKind::YieldedToXlst
                                } else {
                                    GovernanceKind::ProBalanceRestore
                                },
                                key.0,
                                name,
                                if global_xlst_yield {
                                    "Released ProBalance restraint to XLST-ACE GameMode/CoreIsolation"
                                        .into()
                                } else {
                                    "Released ProBalance restraint".into()
                                },
                                false,
                            );
                        }
                    }
                }
            }
            self.dry_probalance.clear();
            self.probalance_state.streaks.clear();
            self.probalance_state.stats.restrained_active = 0;
            return;
        }

        let me = std::process::id();
        let system_recovery = (self.probalance.cpu_threshold - 15.0).max(10.0);
        let step_cooldown = Duration::from_secs(u64::from(self.probalance.step_cooldown_secs));

        for obs in obs_list {
            let key = (obs.pid, obs.create_time);
            if self.governed.contains_key(&key) || self.dry_governed.contains_key(&key) {
                continue;
            }
            let is_foreground = ctx.foreground_pid == Some(obs.pid);
            let xlst_skips = ctx
                .xlst
                .is_some_and(|x| x.skips_probalance_process(obs.pid, obs.name, obs.path));

            if self.dry_run {
                if let Some(entry) = self.dry_probalance.get(&key).copied() {
                    if is_foreground
                        || xlst_skips
                        || obs.cpu < self.probalance.recovery_cpu_threshold
                        || ctx.system_cpu < system_recovery
                    {
                        self.dry_probalance.remove(&key);
                        self.probalance_state.streaks.remove(&key);
                        self.record_event(
                            at_ms,
                            GovernanceKind::ProBalanceRestore,
                            obs.pid,
                            obs.name,
                            format!("Dry-run rollback from Step {}", entry.step),
                            true,
                        );
                    } else if obs.cpu > self.probalance.process_cpu_threshold
                        && ctx.system_cpu >= self.probalance.cpu_threshold
                        && now.saturating_duration_since(entry.step_at) >= step_cooldown
                        && let Some((next_step, cap, desc)) =
                            self.next_probalance_step(entry.step, obs.cpu)
                    {
                        self.dry_probalance.insert(
                            key,
                            RestrainedEntry {
                                step: next_step,
                                step_at: now,
                                cpu_cap: cap,
                            },
                        );
                        self.record_event(
                            at_ms,
                            GovernanceKind::ProBalanceEscalate,
                            obs.pid,
                            obs.name,
                            desc,
                            true,
                        );
                    }
                    continue;
                }

                if obs.pid <= 4
                    || obs.pid == me
                    || is_foreground
                    || xlst_skips
                    || is_probalance_exempt(obs.name, obs.services)
                    || ctx.system_cpu < self.probalance.cpu_threshold
                    || obs.cpu <= self.probalance.process_cpu_threshold
                {
                    self.probalance_state.streaks.remove(&key);
                    continue;
                }

                let streak = self.probalance_state.streaks.entry(key).or_insert(0);
                *streak = streak.saturating_add(1);
                if *streak < self.probalance.consecutive_samples {
                    continue;
                }
                if is_process_critical_safe(obs.pid, obs.create_time) {
                    self.probalance_state.streaks.remove(&key);
                    continue;
                }
                self.dry_probalance.insert(
                    key,
                    RestrainedEntry {
                        step: 1,
                        step_at: now,
                        cpu_cap: None,
                    },
                );
                self.record_event(
                    at_ms,
                    GovernanceKind::ProBalanceRestrain,
                    obs.pid,
                    obs.name,
                    format!("Step 1: BelowNormal (CPU {:.1}%)", obs.cpu),
                    true,
                );
                continue;
            }

            // Live ProBalance: check already-restrained processes for rollback or escalation!
            if let Some(entry) = self.probalance_state.restrained.get(&key).copied() {
                if is_foreground
                    || xlst_skips
                    || obs.cpu < self.probalance.recovery_cpu_threshold
                    || ctx.system_cpu < system_recovery
                {
                    self.probalance_state.restrained.remove(&key);
                    self.probalance_state.streaks.remove(&key);
                    if let Some(mut orig) = self.originals.remove(&key) {
                        if entry.step >= 2 && orig.efficiency.is_none() {
                            orig.efficiency = Some(false);
                        }
                        let restore_rule = ProcessRule::from_original_state(&orig);
                        let _ = execute(&restore_rule, obs.pid, obs.create_time);
                    }
                    let detail = match entry.cpu_cap {
                        Some(cap) => format!(
                            "Rolled back Step {} restraint (lifted {cap:.1}% cap)",
                            entry.step
                        ),
                        None => format!("Rolled back Step {} restraint", entry.step),
                    };
                    self.record_event(
                        at_ms,
                        GovernanceKind::ProBalanceRestore,
                        obs.pid,
                        obs.name,
                        detail,
                        false,
                    );
                } else if obs.cpu > self.probalance.process_cpu_threshold
                    && ctx.system_cpu >= self.probalance.cpu_threshold
                    && now.saturating_duration_since(entry.step_at) >= step_cooldown
                    && let Some((next_step, cap, desc)) =
                        self.next_probalance_step(entry.step, obs.cpu)
                {
                    let esc_rule = match next_step {
                        2 => ProcessRule {
                            enabled: true,
                            efficiency: Some(true),
                            ..ProcessRule::default()
                        },
                        3 => ProcessRule {
                            enabled: true,
                            cpu_cap: cap,
                            ..ProcessRule::default()
                        },
                        _ => unreachable!(),
                    };
                    if execute(&esc_rule, obs.pid, obs.create_time).is_ok() {
                        self.probalance_state.restrained.insert(
                            key,
                            RestrainedEntry {
                                step: next_step,
                                step_at: now,
                                cpu_cap: cap,
                            },
                        );
                        self.probalance_state.stats.escalated_total = self
                            .probalance_state
                            .stats
                            .escalated_total
                            .saturating_add(1);
                        self.record_event(
                            at_ms,
                            GovernanceKind::ProBalanceEscalate,
                            obs.pid,
                            obs.name,
                            desc,
                            false,
                        );
                    }
                }
                continue;
            }

            // Candidate check for new Step 1 restraint.
            if obs.pid <= 4
                || obs.pid == me
                || is_foreground
                || xlst_skips
                || is_probalance_exempt(obs.name, obs.services)
                || ctx.system_cpu < self.probalance.cpu_threshold
                || obs.cpu <= self.probalance.process_cpu_threshold
            {
                self.probalance_state.streaks.remove(&key);
                continue;
            }

            let streak = self.probalance_state.streaks.entry(key).or_insert(0);
            *streak = streak.saturating_add(1);
            if *streak < self.probalance.consecutive_samples {
                continue;
            }

            if is_process_critical_safe(obs.pid, obs.create_time) {
                self.probalance_state.streaks.remove(&key);
                continue;
            }

            let orig = self
                .originals
                .get(&key)
                .cloned()
                .or_else(|| capture(obs.pid, obs.create_time));
            // Never raise Idle processes, re-restrain BelowNormal, or touch Realtime processes.
            if let Some(ref state) = orig
                && matches!(
                    state.priority,
                    Some(Priority::Idle | Priority::BelowNormal | Priority::Realtime)
                )
            {
                self.probalance_state.streaks.remove(&key);
                continue;
            }

            if let Some(state) = orig {
                self.originals.entry(key).or_insert(state);
            }
            let restrain_rule = ProcessRule {
                enabled: true,
                priority: Some(Priority::BelowNormal),
                ..ProcessRule::default()
            };
            if execute(&restrain_rule, obs.pid, obs.create_time).is_ok() {
                self.probalance_state.restrained.insert(
                    key,
                    RestrainedEntry {
                        step: 1,
                        step_at: now,
                        cpu_cap: None,
                    },
                );
                self.probalance_state.stats.restrained_total = self
                    .probalance_state
                    .stats
                    .restrained_total
                    .saturating_add(1);
                self.record_event(
                    at_ms,
                    GovernanceKind::ProBalanceRestrain,
                    obs.pid,
                    obs.name,
                    format!("Step 1: BelowNormal (CPU {:.1}%)", obs.cpu),
                    false,
                );
            }
        }

        self.probalance_state.stats.restrained_active =
            self.probalance_state.restrained.len() as u32;
    }

    fn next_probalance_step(
        &self,
        current_step: u8,
        observed_cpu: f32,
    ) -> Option<(u8, Option<f32>, String)> {
        if current_step == 1 {
            if self.probalance.eco_qos_step {
                return Some((2, None, format!("Step 2: EcoQoS (CPU {observed_cpu:.1}%)")));
            }
            if self.probalance.cpu_cap_step {
                let cap = ((observed_cpu * 0.5).clamp(10.0, 50.0) * 10.0).round() / 10.0;
                return Some((
                    3,
                    Some(cap),
                    format!("Step 3: Job CPU cap {cap:.1}% (from {observed_cpu:.1}%)"),
                ));
            }
        } else if current_step == 2 && self.probalance.cpu_cap_step {
            let cap = ((observed_cpu * 0.5).clamp(10.0, 50.0) * 10.0).round() / 10.0;
            return Some((
                3,
                Some(cap),
                format!("Step 3: Job CPU cap {cap:.1}% (from {observed_cpu:.1}%)"),
            ));
        }
        None
    }

    fn evaluate_memory_guard<'a>(
        &mut self,
        obs_list: &[ProcessObservation<'a>],
        ctx: EvalContext<'_>,
        now: Instant,
        at_ms: i64,
        trimmer: &mut impl FnMut(u32, ProcessBirthMs) -> Result<u64, ActionError>,
    ) {
        if !self.memory_guard.enabled {
            self.memory_guard_state.high_since = None;
            self.memory_guard_state.yield_logged = false;
            return;
        }

        if ctx.xlst.is_some_and(XlstStatus::yields_memory_guard) {
            self.memory_guard_state.high_since = None;
            if ctx.system_memory_percent >= self.memory_guard.high_percent
                && !self.memory_guard_state.yield_logged
            {
                self.memory_guard_state.yield_logged = true;
                self.record_event(
                    at_ms,
                    GovernanceKind::YieldedToXlst,
                    0,
                    "XLST.exe",
                    "MemoryGuard yielded to XLST-ACE Auto Memory Cleaner".into(),
                    self.dry_run,
                );
            }
            return;
        }
        self.memory_guard_state.yield_logged = false;

        if ctx.system_memory_percent < self.memory_guard.high_percent {
            self.memory_guard_state.high_since = None;
            return;
        }

        let since = *self.memory_guard_state.high_since.get_or_insert(now);
        if now.saturating_duration_since(since)
            < Duration::from_secs(u64::from(self.memory_guard.sustain_secs))
        {
            return;
        }

        // Rearm sustain timer for the next window.
        self.memory_guard_state.high_since = Some(now);

        let me = std::process::id();
        let min_bytes = self.memory_guard.min_working_set_mb.saturating_mul(MIB);
        let cooldown = Duration::from_secs(self.memory_guard.cooldown_secs);

        let mut candidates: Vec<&ProcessObservation<'a>> = obs_list
            .iter()
            .filter(|obs| {
                if obs.pid <= 4
                    || obs.pid == me
                    || ctx.foreground_pid == Some(obs.pid)
                    || obs.private_ws < min_bytes
                    || is_probalance_exempt(obs.name, obs.services)
                {
                    return false;
                }
                if let Some(xlst) = ctx.xlst.filter(|x| x.running)
                    && (xlst.bound_pids.contains_key(&obs.pid)
                        || xlst.gamemode_active_pid == Some(obs.pid)
                        || xlst.gamemode_active_target.as_deref().is_some_and(|t| {
                            crate::xlst::target_matches_process(t, obs.name, obs.path)
                        }))
                {
                    return false;
                }
                let in_cooldown = self
                    .memory_guard_state
                    .cooldowns
                    .get(&(obs.pid, obs.create_time))
                    .is_some_and(|last| now.saturating_duration_since(*last) < cooldown);
                !in_cooldown && !is_process_critical_safe(obs.pid, obs.create_time)
            })
            .collect();

        candidates.sort_by(|a, b| b.private_ws.cmp(&a.private_ws));
        candidates.truncate(self.memory_guard.max_processes as usize);
        if candidates.is_empty() {
            return;
        }

        if self.dry_run {
            for cand in candidates {
                self.memory_guard_state
                    .cooldowns
                    .insert((cand.pid, cand.create_time), now);
                self.record_event(
                    at_ms,
                    GovernanceKind::MemoryGuardTrim,
                    cand.pid,
                    cand.name,
                    format!(
                        "Dry-run trim candidate ({} MiB private WS)",
                        cand.private_ws / MIB
                    ),
                    true,
                );
            }
            return;
        }

        let mut trimmed_any = false;
        for cand in candidates {
            if let Ok(reclaimed) = trimmer(cand.pid, cand.create_time) {
                trimmed_any = true;
                self.memory_guard_state
                    .cooldowns
                    .insert((cand.pid, cand.create_time), now);
                self.memory_guard_state.stats.trimmed_processes = self
                    .memory_guard_state
                    .stats
                    .trimmed_processes
                    .saturating_add(1);
                self.memory_guard_state.stats.reclaimed_bytes = self
                    .memory_guard_state
                    .stats
                    .reclaimed_bytes
                    .saturating_add(reclaimed);
                self.record_event(
                    at_ms,
                    GovernanceKind::MemoryGuardTrim,
                    cand.pid,
                    cand.name,
                    format!("Reclaimed {:.1} MiB", reclaimed as f64 / MIB as f64),
                    false,
                );
            }
        }
        if trimmed_any {
            self.memory_guard_state.stats.sweeps =
                self.memory_guard_state.stats.sweeps.saturating_add(1);
        }
    }

    pub fn stats(&self) -> HashMap<String, RuleStats> {
        self.stats.clone()
    }

    /// A different executor (service started/stopped/restarted) starts a fresh
    /// accounting period and retries processes denied under the old rights,
    /// without re-firing `LaunchAction`s for already-live processes.
    pub fn reset_executor(&mut self) {
        self.stats.clear();
        self.recheck = true;
    }
}

fn is_probalance_exempt(name: &str, services: &[String]) -> bool {
    if actions::essential_image(name) || actions::is_xlst_ecosystem_image(name) {
        return true;
    }
    let lower = name.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "audiodg.exe" | "ntoskrnl.exe" | "system" | "registry" | "memcompression" | "argusx.exe"
    ) {
        return true;
    }
    services.iter().any(|svc| {
        matches!(
            svc.to_ascii_lowercase().as_str(),
            "audiosrv" | "audioendpointbuilder" | "mmcss"
        )
    })
}

fn is_process_critical_safe(pid: u32, create_time: ProcessBirthMs) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
        let Ok(policy) = actions::InstancePolicy::from_birth(create_time) else {
            return false;
        };
        let Ok(handle) = actions::open_with_policy(pid, policy, PROCESS_QUERY_LIMITED_INFORMATION)
        else {
            return false;
        };
        actions::criticality(&handle).unwrap_or(true)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        false
    }
}

/// Returns the PID owning the current desktop foreground window (`GetForegroundWindow`).
pub fn foreground_pid() -> Option<u32> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        (pid != 0).then_some(pid)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Starts a rule's program; never called inside the privileged `LocalSystem` service.
pub fn launch(rule: &ProcessRule) -> Result<(), std::io::Error> {
    let Some(action) = rule.launch.as_ref().filter(|launch| !launch.is_empty()) else {
        return Ok(());
    };
    launch_action(action)
}

/// Starts one configured program or command line.
pub fn launch_action(action: &LaunchAction) -> Result<(), std::io::Error> {
    if !action.program.trim().is_empty() {
        let mut command = std::process::Command::new(action.program.trim());
        for argument in split_arguments(&action.arguments) {
            command.arg(argument);
        }
        command.spawn()?;
    } else if !action.command.trim().is_empty() {
        std::process::Command::new("cmd.exe")
            .arg("/C")
            .arg(&action.command)
            .spawn()?;
    }
    Ok(())
}

/// Splits a command line into arguments, honouring double quotes.
pub fn split_arguments(arguments: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in arguments.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

/// Applies all scheduling and Job Object attributes of `rule` to `(pid, create_time)`.
pub fn apply_rule(
    rule: &ProcessRule,
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        let mut first = None;
        let mut note = |result: Result<(), ActionError>| {
            if let Err(error) = result
                && first.is_none()
            {
                first = Some(error);
            }
        };
        // Efficiency mode first: turning it on also lowers the priority, which an
        // explicit priority in the same rule then overrides.
        if let Some(on) = rule.efficiency {
            note(actions::set_efficiency_mode(pid, create_time, on));
        }
        if let Some(priority) = rule.priority {
            note(actions::set_priority(pid, create_time, priority).map(|_| ()));
        }
        if let Some(mask) = rule.affinity.filter(|mask| *mask != 0) {
            note(scheduling::set_affinity(pid, create_time, mask));
        }
        if let Some(cpu_sets) = &rule.cpu_sets {
            note(scheduling::set_cpu_sets(pid, create_time, cpu_sets));
        }
        if let Some(priority) = rule.io_priority {
            note(scheduling::set_io_priority(pid, create_time, priority));
        }
        if let Some(priority) = rule.memory_priority {
            note(scheduling::set_memory_priority(pid, create_time, priority));
        }
        if let Some(enabled) = rule.priority_boost {
            note(scheduling::set_priority_boost(pid, create_time, enabled));
        }
        if let Some(ideal) = rule.ideal {
            note(scheduling::set_ideal(pid, create_time, ideal));
        }
        if rule.restore_job_quota
            || rule.cpu_cap.is_some()
            || rule.memory_cap_mb.is_some()
            || rule.scheduling_class.is_some()
        {
            note(
                jobs::set_job_quota(
                    pid,
                    create_time,
                    JobQuota {
                        cpu_cap_percent: rule.cpu_cap,
                        memory_cap_mb: rule.memory_cap_mb,
                        scheduling_class: rule.scheduling_class,
                    },
                )
                .map(|_| ()),
            );
        }
        if rule.has_thread_rules() {
            note(apply_threads(rule, pid, create_time));
        }
        match first {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (rule, pid, create_time);
        Err(ActionError::UnsupportedPlatform)
    }
}

/// Applies `rule.threads` resiliently: an exited or denied thread never aborts
/// governance of the remaining threads in the process.
#[cfg(windows)]
pub fn apply_threads(
    rule: &ProcessRule,
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<(), ActionError> {
    let threads = scheduling::threads(pid, create_time)?;
    let mut first_error: Option<ActionError> = None;
    let mut applied_any = false;
    let mut matched_any = false;

    for thread in threads {
        for thread_rule in rule.threads.iter().filter(|tr| !tr.is_empty()) {
            if !thread_rule.matches(thread.description.as_deref(), thread.module.as_deref()) {
                continue;
            }
            matched_any = true;
            let mut record = |res: Result<(), ActionError>| match res {
                Ok(()) => applied_any = true,
                Err(ActionError::NotFound) => {}
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            };
            if let Some(priority) = thread_rule.priority {
                record(scheduling::set_thread_priority(
                    pid,
                    create_time,
                    thread.tid,
                    priority,
                ));
            }
            if let Some(boost) = thread_rule.boost {
                record(scheduling::set_thread_priority_boost(
                    pid,
                    create_time,
                    thread.tid,
                    boost,
                ));
            }
            if let Some(ideal) = thread_rule.ideal {
                record(scheduling::set_thread_ideal(
                    pid,
                    create_time,
                    thread.tid,
                    ideal,
                ));
            }
            if let Some(cpu_sets) = &thread_rule.cpu_sets {
                record(scheduling::set_thread_cpu_sets(
                    pid,
                    create_time,
                    thread.tid,
                    cpu_sets,
                ));
            }
        }
    }

    if !matched_any || applied_any {
        Ok(())
    } else if let Some(err) = first_error {
        Err(err)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basic_rule(name: &str, priority: Priority) -> ProcessRule {
        ProcessRule {
            id: "r".into(),
            name: name.into(),
            enabled: true,
            priority: Some(priority),
            ..ProcessRule::default()
        }
    }

    #[test]
    fn utf8_wildcard_match_handles_cjk_accents_and_case_folding() {
        assert!(wildcard_match("chrome.exe", "chrome.exe"));
        assert!(wildcard_match("CHROME.EXE", "chrome.exe"));
        assert!(wildcard_match("*.exe", "chrome.exe"));
        assert!(wildcard_match("chr?me.exe", "chrome.exe"));
        assert!(wildcard_match("渲染?线程", "渲染主线程"));
        assert!(!wildcard_match("渲染?线程", "渲染主副线程"));
        assert!(wildcard_match("ÉDIT?UR.EXE", "éditeur.exe"));
        assert!(wildcard_match("原神*.exe", "原神Client.exe"));
        assert!(!wildcard_match("chr?me", "chrome.exe"));
    }

    #[test]
    fn unicode_case_variants_match_stored_rules_once_per_process() {
        for (saved, running) in [
            ("EDITOR.EXE", "editor.exe"),
            ("РЕДАКТОР.EXE", "Редактор.exe"),
            ("ÉDITEUR.EXE", "éditeur.exe"),
            ("ΟΣ-1.EXE", "ος-1.exe"),
        ] {
            let mut engine = RuleEngine::default();
            engine.set_rules(vec![ProcessRule {
                id: "rule".into(),
                name: saved.into(),
                enabled: true,
                efficiency: Some(true),
                ..ProcessRule::default()
            }]);
            let mut applied = Vec::new();
            for _ in 0..2 {
                engine.apply_with(
                    [
                        (1, ProcessBirthMs::from_raw(1), saved),
                        (2, ProcessBirthMs::from_raw(2), running),
                        (3, ProcessBirthMs::from_raw(3), "unrelated.exe"),
                    ],
                    |_, pid, _| {
                        applied.push(pid);
                        Ok(())
                    },
                );
            }
            assert_eq!(applied, [1, 2], "{saved} / {running}");
            assert_eq!(engine.stats()["rule"].applied, 2);
        }
    }

    #[test]
    fn shared_svchost_matches_any_hosted_service() {
        let mut rule = basic_rule("", Priority::High);
        rule.service = Some("*audio*".into());
        let services = vec![
            "Dhcp".to_string(),
            "AudioSrv".to_string(),
            "EventLog".to_string(),
        ];
        assert!(rule.matches("svchost.exe", &services));
        assert!(!rule.matches("svchost.exe", &[String::from("Dhcp")]));
    }

    #[test]
    fn launch_action_deduplicates_multi_process_bursts_and_never_refires_on_recheck() {
        let mut rule = basic_rule("chrome.exe", Priority::BelowNormal);
        rule.id = "chrome-rule".into();
        rule.launch = Some(LaunchAction {
            command: "helper.exe".into(),
            ..Default::default()
        });

        let mut engine = RuleEngine::default();
        engine.set_rules(vec![rule.clone()]);

        let t0 = Instant::now();
        let empty: [String; 0] = [];
        let procs: Vec<_> = (0..20u32)
            .map(|i| ProcessObservation {
                pid: 1000 + i,
                create_time: ProcessBirthMs::from_raw(50),
                name: "chrome.exe",
                path: None,
                services: &empty,
                threads: 4,
                cpu: 1.0,
                private_ws: 100 * MIB,
            })
            .collect();

        let mut launches = 0u32;
        let mut scheduled = 0u32;
        engine.evaluate(
            procs.iter().copied(),
            EvalContext {
                now: Some(t0),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| {
                scheduled += 1;
                Ok(())
            },
            |_| {
                launches += 1;
                Ok(())
            },
        );
        assert_eq!(scheduled, 20);
        assert_eq!(launches, 1, "20-process burst must launch only once");

        rule.priority = Some(Priority::Idle);
        engine.set_rules(vec![rule.clone()]);
        engine.reset_executor();
        engine.evaluate(
            procs.iter().copied(),
            EvalContext {
                now: Some(t0 + Duration::from_secs(10)),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| Ok(()),
            |_| {
                launches += 1;
                Ok(())
            },
        );
        assert_eq!(
            launches, 1,
            "recheck must never re-fire LaunchAction on already-running processes"
        );

        engine.evaluate(
            std::iter::empty(),
            EvalContext {
                now: Some(t0 + Duration::from_secs(11)),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| Ok(()),
            |_| Ok(()),
        );
        engine.evaluate(
            [ProcessObservation {
                pid: 2000,
                create_time: ProcessBirthMs::from_raw(99),
                name: "chrome.exe",
                path: None,
                services: &empty,
                threads: 4,
                cpu: 1.0,
                private_ws: 100 * MIB,
            }],
            EvalContext {
                now: Some(t0 + Duration::from_secs(12)),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| Ok(()),
            |_| {
                launches += 1;
                Ok(())
            },
        );
        assert_eq!(launches, 2);
    }

    #[test]
    fn state_snapshot_restores_on_gamemode_exit_and_rechecks_late_threads() {
        let empty: [String; 0] = [];
        let obs = |threads: u32| ProcessObservation {
            pid: 500,
            create_time: ProcessBirthMs::from_raw(123),
            name: "game.exe",
            path: None,
            services: &empty,
            threads,
            cpu: 40.0,
            private_ws: 512 * MIB,
        };

        let gm_rule = ProcessRule {
            id: "gm".into(),
            name: "game.exe".into(),
            enabled: true,
            priority: Some(Priority::High),
            affinity: Some(0x0F),
            threads: vec![ThreadRule {
                description: "Render*".into(),
                priority: Some(2),
                ..Default::default()
            }],
            ..ProcessRule::default()
        };

        let mut engine = RuleEngine::default();
        engine.set_rules(vec![gm_rule]);

        let mut history: Vec<(Option<Priority>, Option<u64>, usize)> = Vec::new();
        engine.evaluate(
            [obs(4)],
            EvalContext::default(),
            |_, _| {
                Some(OriginalProcessState {
                    priority: Some(Priority::Normal),
                    efficiency: Some(false),
                    affinity: Some(0xFF),
                    cpu_sets: Some(Vec::new()),
                    job_quota: JobQuota::default(),
                })
            },
            |r, _, _| {
                history.push((r.priority, r.affinity, r.threads.len()));
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(history, vec![(Some(Priority::High), Some(0x0F), 1)]);

        history.clear();
        engine.evaluate(
            [obs(12)],
            EvalContext::default(),
            |_, _| unreachable!("already captured"),
            |r, _, _| {
                history.push((r.priority, r.affinity, r.threads.len()));
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(history, vec![(None, None, 1)]);

        history.clear();
        engine.set_rules(Vec::new());
        engine.evaluate(
            [obs(12)],
            EvalContext::default(),
            |_, _| None,
            |r, _, _| {
                history.push((r.priority, r.affinity, r.threads.len()));
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(history, vec![(Some(Priority::Normal), Some(0xFF), 0)]);
    }

    #[test]
    fn probalance_3_step_escalation_and_full_rollback_lifts_job_cpu_cap() {
        let empty: [String; 0] = [];
        let mut engine = RuleEngine::default();
        engine.set_probalance(ProBalanceConfig {
            enabled: true,
            cpu_threshold: 80.0,
            process_cpu_threshold: 25.0,
            recovery_cpu_threshold: 15.0,
            consecutive_samples: 2,
            step_cooldown_secs: 5,
            eco_qos_step: true,
            cpu_cap_step: true,
        });

        let t0 = Instant::now();
        let sample = |hog_cpu: f32, fg_cpu: f32| {
            vec![
                ProcessObservation {
                    pid: 700,
                    create_time: ProcessBirthMs::from_raw(10),
                    name: "compiler.exe",
                    path: None,
                    services: &empty,
                    threads: 8,
                    cpu: hog_cpu,
                    private_ws: 200 * MIB,
                },
                ProcessObservation {
                    pid: 701,
                    create_time: ProcessBirthMs::from_raw(10),
                    name: "game.exe",
                    path: None,
                    services: &empty,
                    threads: 8,
                    cpu: fg_cpu,
                    private_ws: 500 * MIB,
                },
            ]
        };

        let mut applied_rules: Vec<ProcessRule> = Vec::new();

        // Sample 1 (t=0s): streak = 1 -> no action yet.
        engine.evaluate(
            sample(40.0, 50.0),
            EvalContext {
                system_cpu: 90.0,
                foreground_pid: Some(701),
                now: Some(t0),
                ..Default::default()
            },
            |_, _| {
                Some(OriginalProcessState {
                    priority: Some(Priority::Normal),
                    efficiency: Some(false),
                    ..Default::default()
                })
            },
            |r, _, _| {
                applied_rules.push(r.clone());
                Ok(())
            },
            |_| Ok(()),
        );
        assert!(applied_rules.is_empty());

        // Sample 2 (t=1s): streak = 2 -> Step 1 (`BelowNormal`).
        engine.evaluate(
            sample(40.0, 50.0),
            EvalContext {
                system_cpu: 90.0,
                foreground_pid: Some(701),
                now: Some(t0 + Duration::from_secs(1)),
                ..Default::default()
            },
            |_, _| {
                Some(OriginalProcessState {
                    priority: Some(Priority::Normal),
                    efficiency: Some(false),
                    ..Default::default()
                })
            },
            |r, _, _| {
                applied_rules.push(r.clone());
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied_rules.len(), 1);
        assert_eq!(applied_rules[0].priority, Some(Priority::BelowNormal));

        // Sample 3 (t=6s, +5s >= step_cooldown_secs): escalates to Step 2 (`EcoQoS`)!
        applied_rules.clear();
        engine.evaluate(
            sample(40.0, 50.0),
            EvalContext {
                system_cpu: 90.0,
                foreground_pid: Some(701),
                now: Some(t0 + Duration::from_secs(6)),
                ..Default::default()
            },
            |_, _| None,
            |r, _, _| {
                applied_rules.push(r.clone());
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied_rules.len(), 1);
        assert_eq!(applied_rules[0].efficiency, Some(true));

        // Sample 4 (t=11s, +5s >= step_cooldown_secs): escalates to Step 3 (`Job CPU Cap = 20.0%`)!
        applied_rules.clear();
        engine.evaluate(
            sample(40.0, 50.0),
            EvalContext {
                system_cpu: 90.0,
                foreground_pid: Some(701),
                now: Some(t0 + Duration::from_secs(11)),
                ..Default::default()
            },
            |_, _| None,
            |r, _, _| {
                applied_rules.push(r.clone());
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied_rules.len(), 1);
        assert_eq!(applied_rules[0].cpu_cap, Some(20.0));
        assert_eq!(engine.probalance_stats().escalated_total, 2);

        // Sample 5 (t=13s): system CPU recovers (40% < 65%) -> rolls back ALL steps including lifting Job CPU cap!
        applied_rules.clear();
        engine.evaluate(
            sample(20.0, 20.0),
            EvalContext {
                system_cpu: 40.0,
                foreground_pid: Some(701),
                now: Some(t0 + Duration::from_secs(13)),
                ..Default::default()
            },
            |_, _| None,
            |r, _, _| {
                applied_rules.push(r.clone());
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied_rules.len(), 1);
        assert_eq!(applied_rules[0].priority, Some(Priority::Normal));
        assert_eq!(applied_rules[0].efficiency, Some(false));
        assert_eq!(applied_rules[0].cpu_cap, None);
        assert!(applied_rules[0].restore_job_quota);
        assert_eq!(engine.probalance_stats().restrained_active, 0);
    }

    #[test]
    fn conditional_when_rule_requires_sustained_thresholds_before_applying() {
        let empty: [String; 0] = [];
        let mut engine = RuleEngine::default();
        engine.set_rules(vec![ProcessRule {
            id: "cond".into(),
            name: "indexer.exe".into(),
            enabled: true,
            efficiency: Some(true),
            cpu_cap: Some(30.0),
            when: Some(RuleCondition {
                cpu_above: Some(50.0),
                memory_above_mb: Some(256),
                for_secs: 10,
            }),
            ..ProcessRule::default()
        }]);

        let t0 = Instant::now();
        let obs = |cpu: f32, mb: u64| ProcessObservation {
            pid: 888,
            create_time: ProcessBirthMs::from_raw(42),
            name: "indexer.exe",
            path: None,
            services: &empty,
            threads: 4,
            cpu,
            private_ws: mb * MIB,
        };

        let mut applied = 0u32;
        // t=0s: satisfied (CPU 60%, 300MB) -> starts timer, not yet 10s.
        engine.evaluate(
            [obs(60.0, 300)],
            EvalContext {
                now: Some(t0),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| {
                applied += 1;
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied, 0);

        // t=5s: CPU dips to 20% -> resets sustain timer!
        engine.evaluate(
            [obs(20.0, 300)],
            EvalContext {
                now: Some(t0 + Duration::from_secs(5)),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| {
                applied += 1;
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied, 0);

        // t=6s: back above threshold -> fresh timer start.
        engine.evaluate(
            [obs(65.0, 300)],
            EvalContext {
                now: Some(t0 + Duration::from_secs(6)),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| {
                applied += 1;
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied, 0);

        // t=16s (+10s continuous): applies rule!
        engine.evaluate(
            [obs(65.0, 300)],
            EvalContext {
                now: Some(t0 + Duration::from_secs(16)),
                ..Default::default()
            },
            |_, _| None,
            |_, _, _| {
                applied += 1;
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(applied, 1);
    }

    #[test]
    fn dry_run_never_mutates_processes_and_logs_governance_events() {
        let empty: [String; 0] = [];
        let mut engine = RuleEngine::default();
        engine.set_dry_run(true);
        engine.set_rules(vec![basic_rule("worker.exe", Priority::Idle)]);
        engine.set_memory_guard(MemoryGuardConfig {
            enabled: true,
            high_percent: 85.0,
            sustain_secs: 5,
            min_working_set_mb: 200,
            cooldown_secs: 60,
            max_processes: 2,
        });

        let t0 = Instant::now();
        let procs = [
            ProcessObservation {
                pid: 901,
                create_time: ProcessBirthMs::from_raw(1),
                name: "worker.exe",
                path: None,
                services: &empty,
                threads: 2,
                cpu: 10.0,
                private_ws: 100 * MIB,
            },
            ProcessObservation {
                pid: 902,
                create_time: ProcessBirthMs::from_raw(1),
                name: "bloated.exe",
                path: None,
                services: &empty,
                threads: 4,
                cpu: 2.0,
                private_ws: 500 * MIB,
            },
        ];

        let mutations = std::cell::Cell::new(0u32);
        for step_s in [0u64, 6u64] {
            engine.evaluate_with_trim(
                procs,
                EvalContext {
                    system_memory_percent: 92.0,
                    now: Some(t0 + Duration::from_secs(step_s)),
                    timestamp_ms: Some(1_000 + step_s as i64 * 1000),
                    ..Default::default()
                },
                |_, _| None,
                |_, _, _| {
                    mutations.set(mutations.get() + 1);
                    Ok(())
                },
                |_| {
                    mutations.set(mutations.get() + 1);
                    Ok(())
                },
                |_, _| {
                    mutations.set(mutations.get() + 1);
                    Ok(123_456)
                },
            );
        }

        assert_eq!(
            mutations.get(),
            0,
            "dry_run must perform zero real mutations"
        );
        let events = engine.events();
        assert!(events.iter().all(|e| e.dry_run));
        assert!(
            events
                .iter()
                .any(|e| e.kind == GovernanceKind::RuleApplied && e.pid == 901)
        );
        assert!(
            events
                .iter()
                .any(|e| e.kind == GovernanceKind::MemoryGuardTrim && e.pid == 902)
        );
        assert_eq!(engine.events_in_range(Some(5_000), Some(8_000)).len(), 1);
    }

    #[test]
    fn yields_cpu_placement_and_memory_guard_to_running_xlst_ace() {
        let empty: [String; 0] = [];
        let mut engine = RuleEngine::default();
        engine.set_rules(vec![ProcessRule {
            id: "cs2".into(),
            name: "cs2.exe".into(),
            enabled: true,
            priority: Some(Priority::High),
            affinity: Some(0xFF),
            cpu_sets: Some(vec![0, 1, 2, 3]),
            ..ProcessRule::default()
        }]);
        engine.set_memory_guard(MemoryGuardConfig {
            enabled: true,
            high_percent: 80.0,
            sustain_secs: 1,
            min_working_set_mb: 100,
            cooldown_secs: 60,
            max_processes: 3,
        });

        let mut xlst = XlstStatus {
            installed: true,
            running: true,
            auto_cleanup_enabled: true,
            ..Default::default()
        };
        xlst.bound_pids.insert(4242, "Falcon · 8 cores".into());

        let mut executed: Vec<ProcessRule> = Vec::new();
        let mut trims = 0u32;
        let t0 = Instant::now();
        for step_s in [0u64, 2u64] {
            engine.evaluate_with_trim(
                [ProcessObservation {
                    pid: 4242,
                    create_time: ProcessBirthMs::from_raw(7),
                    name: "cs2.exe",
                    path: None,
                    services: &empty,
                    threads: 16,
                    cpu: 55.0,
                    private_ws: 2048 * MIB,
                }],
                EvalContext {
                    system_memory_percent: 95.0,
                    now: Some(t0 + Duration::from_secs(step_s)),
                    xlst: Some(&xlst),
                    ..Default::default()
                },
                |_, _| None,
                |r, _, _| {
                    executed.push(r.clone());
                    Ok(())
                },
                |_| Ok(()),
                |_, _| {
                    trims += 1;
                    Ok(100 * MIB)
                },
            );
        }

        // Priority High still applies, while affinity & CPU sets were stripped for XLST-ACE!
        assert_eq!(executed.len(), 1);
        assert_eq!(executed[0].priority, Some(Priority::High));
        assert_eq!(executed[0].affinity, None);
        assert_eq!(executed[0].cpu_sets, None);
        // MemoryGuard yielded to XLST-ACE AutoCleanupEnabled!
        assert_eq!(trims, 0);
        assert!(
            engine
                .events()
                .iter()
                .any(|e| e.kind == GovernanceKind::YieldedToXlst && e.pid == 4242)
        );
    }
}
