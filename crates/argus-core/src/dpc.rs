//! DPC, interrupt and timer-DPC latency from a private ETW session.
//!
//! The kernel's PerfInfo events (DPC, ISR, TimerDPC, ThreadedDPC) are published
//! by the system trace provider, which needs `SeSystemProfilePrivilege`: an
//! elevated GUI or `ArgusXPrivileged` (`LocalSystem`) enables that privilege
//! before opening the session. Modules are enumerated with
//! `SystemModuleInformation` so a routine address can be attributed to a
//! driver, and the list is refreshed while monitoring (removing unloaded
//! drivers and preserving `image_load` for modules loaded during the session).

use std::collections::{HashMap, VecDeque};
#[cfg(windows)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
#[cfg(windows)]
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
#[cfg(windows)]
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_SUCCESS, GetLastError,
};
#[cfg(windows)]
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_HEADER_FLAG_PROCESSOR_INDEX,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG_DPC, EVENT_TRACE_FLAG_INTERRUPT,
    EVENT_TRACE_INDEPENDENT_SESSION_MODE, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE, OpenTraceW,
    PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, QueryAllTracesW, StartTraceW,
    TraceSetInformation, TraceSystemTraceEnableFlagsInfo, WNODE_FLAG_TRACED_GUID,
};
#[cfg(windows)]
use windows::Win32::System::Performance::QueryPerformanceFrequency;
#[cfg(windows)]
use windows::core::{GUID, PCWSTR, PWSTR};

#[cfg(windows)]
use crate::util::{AlignedBuf, from_wide, wide};

/// Prefix shared by every DPC ETW session ArgusX opens so orphaned sessions can
/// be swept cleanly at service startup and shutdown.
pub const SESSION_PREFIX: &str = "ArgusX DPC";

/// Session name owned by `ArgusXPrivileged` when monitoring DPC latency on behalf of clients.
pub const SERVICE_SESSION_NAME: &str = if cfg!(debug_assertions) {
    "ArgusX DPC Service (dev)"
} else {
    "ArgusX DPC Service"
};

#[cfg(windows)]
const SYSTEM_TRACE_PROVIDER: GUID = GUID::from_u128(0x9e814aad_3204_11d2_9a82_006008a86939);
#[cfg(windows)]
const PERF_INFO_PROVIDER: GUID = GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc);
#[cfg(windows)]
const DPC_KEYWORDS: u64 = EVENT_TRACE_FLAG_DPC.0 as u64 | EVENT_TRACE_FLAG_INTERRUPT.0 as u64;
#[cfg(windows)]
const SYSTEM_MODULE_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(11);
#[cfg(windows)]
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
#[cfg(windows)]
const INVALID_TRACE: u64 = u64::MAX;

/// Event opcodes in the PerfInfo task.
const ISR: u8 = 67;
/// The kernel also emits ISR records with this legacy opcode.
const ISR_LEGACY: u8 = 50;
const THREADED_DPC: u8 = 66;
const DPC: u8 = 68;
const TIMER_DPC: u8 = 69;

pub const CATEGORIES: usize = 4;
/// Categories in the order the page draws them.
pub const CATEGORY_NAMES: [&str; CATEGORIES] = ["Interrupt", "DPC", "TimerDPC", "ThreadedDPC"];
#[cfg(windows)]
const MODULE_REFRESH: Duration = Duration::from_secs(5);
const LOG_LIMIT: usize = 500;
/// Cap per-routine rows serialized in a snapshot so IPC frames stay well below `MAX_REPLY`.
const MAX_SNAPSHOT_STATS: usize = 2000;
/// One history sample a second, the span of the page's 15-minute range.
pub const HISTORY_SAMPLES: usize = 900;
/// Durations beyond a minute are not a DPC any more; they are a broken event.
pub const MAX_MICROS: f64 = 60_000_000.0;
/// Maximum unmatched records sampled into `providers` during the first 5s diagnostic window.
#[cfg(windows)]
const MAX_PROVIDER_SAMPLES: u64 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DpcThresholds {
    /// Microseconds.
    pub warning: f64,
    pub critical: f64,
    pub timer_warning: f64,
    pub timer_critical: f64,
    pub interrupt_warning: f64,
    pub interrupt_critical: f64,
    /// Timer-expiry to thread-wake scheduling latency thresholds.
    pub wake_warning: f64,
    pub wake_critical: f64,
}

impl Default for DpcThresholds {
    fn default() -> Self {
        Self {
            warning: 500.0,
            critical: 1000.0,
            timer_warning: 300.0,
            timer_critical: 600.0,
            interrupt_warning: 500.0,
            interrupt_critical: 1000.0,
            wake_warning: 500.0,
            wake_critical: 1000.0,
        }
    }
}

impl DpcThresholds {
    pub fn is_valid(&self) -> bool {
        let ok = |w: f64, c: f64| {
            w.is_finite()
                && c.is_finite()
                && w >= 1.0
                && c >= w
                && w <= 1_000_000.0
                && c <= 1_000_000.0
        };
        ok(self.warning, self.critical)
            && ok(self.timer_warning, self.timer_critical)
            && ok(self.interrupt_warning, self.interrupt_critical)
            && ok(self.wake_warning, self.wake_critical)
    }

    pub fn normalize(&mut self) {
        let def = Self::default();
        let fix = |w: &mut f64, c: &mut f64, dw: f64, dc: f64| {
            if !w.is_finite() {
                *w = dw;
            }
            if !c.is_finite() {
                *c = dc;
            }
            *w = w.clamp(1.0, 1_000_000.0);
            *c = c.clamp(1.0, 1_000_000.0).max(*w);
        };
        fix(
            &mut self.warning,
            &mut self.critical,
            def.warning,
            def.critical,
        );
        fix(
            &mut self.timer_warning,
            &mut self.timer_critical,
            def.timer_warning,
            def.timer_critical,
        );
        fix(
            &mut self.interrupt_warning,
            &mut self.interrupt_critical,
            def.interrupt_warning,
            def.interrupt_critical,
        );
        fix(
            &mut self.wake_warning,
            &mut self.wake_critical,
            def.wake_warning,
            def.wake_critical,
        );
    }

    fn warning(self, kind: u8) -> f64 {
        match kind {
            ISR => self.interrupt_warning,
            TIMER_DPC => self.timer_warning,
            _ => self.warning,
        }
    }

    fn critical(self, kind: u8) -> f64 {
        match kind {
            ISR => self.interrupt_critical,
            TIMER_DPC => self.timer_critical,
            _ => self.critical,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcLive {
    pub kind: String,
    /// Largest duration since the previous poll, microseconds.
    pub current: f64,
    /// Largest duration since monitoring started, microseconds.
    pub max: f64,
    /// The driver that produced `max`.
    pub driver: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcStat {
    pub driver: String,
    pub event_type: String,
    pub offset: u64,
    pub current: f64,
    pub average: f64,
    pub max: f64,
    /// Hexadecimal, so the UI does not round a 64-bit address through JSON.
    pub routine: String,
    pub base: String,
    pub version: String,
    pub warnings: u32,
    pub criticals: u32,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcEvent {
    /// Wall-clock time the event reached the consumer, Unix milliseconds.
    pub at: u64,
    pub driver: String,
    pub event_type: String,
    pub offset: u64,
    pub duration: f64,
    pub routine: String,
    pub base: String,
    pub version: String,
    pub cpu: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcModule {
    pub name: String,
    pub base: String,
    pub size: u32,
    pub version: String,
    pub image_load: bool,
}

/// Scheduling latency measured with a high-resolution waitable timer:
/// time from a 1 ms timer expiring to this thread being woken. Unlike the ETW
/// durations, this includes ISR/DPC blocking and scheduler delay, so it is
/// sensitive to system stutter and high-priority work hogging the CPU.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DpcWakeStats {
    /// Latest sample, microseconds.
    pub current: f64,
    /// Smallest sample since the monitor started, microseconds.
    pub min: f64,
    pub average: f64,
    pub max: f64,
    pub samples: u64,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DpcSnapshot {
    pub live: Vec<DpcLive>,
    pub stats: Vec<DpcStat>,
    pub events: Vec<DpcEvent>,
    pub total_events: u64,
    /// The page shows its initialising overlay until the first events settle.
    pub warmup: bool,
    pub modules_revision: u64,
    /// One sample a second, oldest first, in `CATEGORY_NAMES` order.
    pub history: Vec<[f64; CATEGORIES]>,
    /// Whether kernel threaded DPCs (`HKLM\...\Kernel\ThreadDpcEnable`) are enabled.
    #[serde(default = "default_thread_dpc_enabled")]
    pub thread_dpc_enabled: bool,
    /// Timer-expiry to wake scheduling latency.
    #[serde(default)]
    pub wake: DpcWakeStats,
    /// One sample a second of peak wake latency, oldest first, microseconds.
    #[serde(default)]
    pub wake_history: Vec<f64>,
}

fn default_thread_dpc_enabled() -> bool {
    true
}

/// Reads `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Kernel\ThreadDpcEnable`
/// (`REG_DWORD`); returns `val != 0` and defaults to `true` when the value is absent.
pub fn thread_dpc_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{
            HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW,
        };
        use windows::core::w;

        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Kernel"),
                w!("ThreadDpcEnable"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast()),
                Some(&mut size),
            )
        };
        if status == ERROR_SUCCESS && size == size_of::<u32>() as u32 {
            value != 0
        } else {
            true
        }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

impl Default for DpcSnapshot {
    fn default() -> Self {
        Self::empty()
    }
}

impl DpcSnapshot {
    pub fn empty() -> Self {
        Self {
            live: Vec::new(),
            stats: Vec::new(),
            events: Vec::new(),
            total_events: 0,
            warmup: false,
            modules_revision: 0,
            history: Vec::new(),
            thread_dpc_enabled: thread_dpc_enabled(),
            wake: DpcWakeStats::default(),
            wake_history: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartError {
    /// The host is not elevated; kernel sessions need `SeSystemProfilePrivilege`.
    NotElevated,
    /// ETW refused the session.
    Failed,
}

fn hex(value: u64) -> String {
    format!("{value:016X}")
}

fn event_name(kind: u8) -> &'static str {
    match kind {
        ISR => "Interrupt",
        TIMER_DPC => "TimerDPC",
        THREADED_DPC => "ThreadedDPC",
        _ => "DPC",
    }
}

fn category(kind: u8) -> usize {
    match kind {
        ISR => 0,
        TIMER_DPC => 2,
        THREADED_DPC => 3,
        _ => 1,
    }
}

#[derive(Debug, Default)]
struct DurationStats {
    current: f64,
    max: f64,
    sum: f64,
    count: u64,
}

#[derive(Debug, Default)]
struct CategoryLive {
    interval_max: f64,
    all_time_max: f64,
    max_driver: String,
}

#[derive(Debug)]
struct StatEntry {
    module: Arc<Module>,
    offset: u64,
    routine: u64,
    kind: u8,
    duration: DurationStats,
    warnings: u32,
    criticals: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Module {
    pub name: String,
    pub base: u64,
    pub size: u32,
    pub version: String,
    pub image_load: bool,
}

struct Inner {
    modules: Vec<Arc<Module>>,
    /// Routine address to module; cleared whenever the module list changes.
    routine_cache: HashMap<u64, Option<Arc<Module>>>,
    stats: HashMap<(u64, u8, u64), StatEntry>,
    live: [CategoryLive; CATEGORIES],
    thresholds: DpcThresholds,
    events: VecDeque<DpcEvent>,
    total_events: u64,
    unattributed: u64,
    history: VecDeque<[f64; CATEGORIES]>,
    bucket: [f64; CATEGORIES],
    modules_revision: u64,
}

impl Inner {
    fn sample_history(&mut self) {
        if self.history.len() == HISTORY_SAMPLES {
            self.history.pop_front();
        }
        self.history
            .push_back(std::mem::replace(&mut self.bucket, [0.; CATEGORIES]));
    }

    fn module_for(&mut self, routine: u64) -> Option<Arc<Module>> {
        if let Some(known) = self.routine_cache.get(&routine) {
            return known.clone();
        }
        let found = self
            .modules
            .iter()
            .rev()
            .find(|module| {
                routine >= module.base
                    && routine < module.base.saturating_add(u64::from(module.size))
            })
            .cloned();
        self.routine_cache.insert(routine, found.clone());
        found
    }

    fn record(&mut self, kind: u8, routine: u64, micros: f64, cpu: u32) {
        if !micros.is_finite() || micros < 0.0 || micros > MAX_MICROS {
            return;
        }
        self.total_events = self.total_events.saturating_add(1);
        let category = category(kind);
        let bucket = &mut self.bucket[category];
        *bucket = bucket.max(micros);
        let Some(module) = self.module_for(routine) else {
            self.unattributed = self.unattributed.saturating_add(1);
            return;
        };
        if routine < module.base {
            return;
        }
        let offset = routine - module.base;
        let thresholds = self.thresholds;
        let warning = thresholds.warning(kind);
        let critical = thresholds.critical(kind);
        {
            let entry = self
                .stats
                .entry((module.base, kind, offset))
                .or_insert_with(|| StatEntry {
                    module: module.clone(),
                    offset,
                    routine,
                    kind,
                    duration: DurationStats::default(),
                    warnings: 0,
                    criticals: 0,
                });
            entry.duration.current = micros;
            entry.duration.max = entry.duration.max.max(micros);
            entry.duration.sum += micros;
            entry.duration.count = entry.duration.count.saturating_add(1);
            if micros >= warning {
                entry.warnings = entry.warnings.saturating_add(1);
            }
            if micros >= critical {
                entry.criticals = entry.criticals.saturating_add(1);
            }
        }
        let live = &mut self.live[category];
        live.interval_max = live.interval_max.max(micros);
        if micros > live.all_time_max {
            live.all_time_max = micros;
            live.max_driver.clone_from(&module.name);
        }
        if micros >= critical {
            if self.events.len() == LOG_LIMIT {
                self.events.pop_front();
            }
            self.events.push_back(DpcEvent {
                at: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_millis() as u64),
                driver: module.name.clone(),
                event_type: event_name(kind).to_owned(),
                offset,
                duration: micros,
                routine: hex(routine),
                base: hex(module.base),
                version: module.version.clone(),
                cpu,
            });
        }
    }
}

/// Synchronizes `existing` modules against a freshly enumerated `fresh` list:
/// removes unloaded drivers (`base` absent from `fresh`), updates replaced
/// drivers at a reused `base`, and preserves `image_load` & `version` for
/// drivers that remain loaded. Returns `true` if anything changed.
pub(crate) fn sync_modules(
    existing: &mut HashMap<u64, Arc<Module>>,
    fresh: Vec<RawModule>,
    mut load_version: impl FnMut(&str) -> String,
) -> bool {
    let mut seen_bases = std::collections::HashSet::with_capacity(fresh.len());
    let mut changed = false;

    for raw in fresh {
        if raw.base == 0 {
            continue;
        }
        seen_bases.insert(raw.base);
        match existing.get(&raw.base) {
            Some(current) if current.name == raw.name && current.size == raw.size => {
                // Unchanged module: preserve its `version` and `image_load` flag!
            }
            _ => {
                let version = load_version(&raw.path);
                existing.insert(
                    raw.base,
                    Arc::new(Module {
                        name: raw.name,
                        base: raw.base,
                        size: raw.size,
                        version,
                        image_load: true,
                    }),
                );
                changed = true;
            }
        }
    }

    let before = existing.len();
    existing.retain(|base, _| seen_bases.contains(base));
    if existing.len() != before {
        changed = true;
    }
    changed
}

pub(crate) struct RawModule {
    pub name: String,
    pub path: String,
    pub base: u64,
    pub size: u32,
}

#[allow(dead_code)]
#[derive(Debug)]
struct WakeTracker {
    available: bool,
    current: f64,
    min: Option<f64>,
    max: f64,
    sum: f64,
    count: u64,
    bucket: f64,
    last_tick: Option<Instant>,
    history: VecDeque<f64>,
}

impl Default for WakeTracker {
    fn default() -> Self {
        Self {
            available: false,
            current: 0.0,
            min: None,
            max: 0.0,
            sum: 0.0,
            count: 0,
            bucket: 0.0,
            last_tick: None,
            history: VecDeque::with_capacity(HISTORY_SAMPLES),
        }
    }
}

impl WakeTracker {
    fn record(&mut self, micros: f64) {
        if !micros.is_finite() || micros < 0.0 || micros > MAX_MICROS {
            return;
        }
        self.current = self.current.max(micros);
        self.min = Some(self.min.map_or(micros, |min| min.min(micros)));
        self.max = self.max.max(micros);
        self.sum += micros;
        self.count = self.count.saturating_add(1);
        self.bucket = self.bucket.max(micros);
        let now = Instant::now();
        let tick = *self.last_tick.get_or_insert(now);
        if now.duration_since(tick) >= Duration::from_secs(1) {
            if self.history.len() == HISTORY_SAMPLES {
                self.history.pop_front();
            }
            self.history
                .push_back(std::mem::replace(&mut self.bucket, 0.0));
            self.last_tick = Some(now);
        }
    }

    fn snapshot(&mut self) -> (DpcWakeStats, Vec<f64>) {
        let stats = DpcWakeStats {
            current: std::mem::take(&mut self.current),
            min: self.min.unwrap_or(0.0),
            average: if self.count == 0 {
                0.0
            } else {
                self.sum / self.count as f64
            },
            max: self.max,
            samples: self.count,
            available: self.available,
        };
        (stats, self.history.iter().copied().collect())
    }
}

struct Shared {
    wake: Mutex<WakeTracker>,
    frequency: i64,
    raw: AtomicU64,
    observed: AtomicU64,
    matched: AtomicU64,
    alive: AtomicBool,
    /// Enabled only during the first 5 seconds while `matched == 0` so the
    /// hot path touches zero provider mutexes once events flow.
    sample_providers: AtomicBool,
    provider_samples: AtomicU64,
    shutdown_lock: Mutex<bool>,
    shutdown_cv: Condvar,
    #[cfg(windows)]
    providers: Mutex<HashMap<GUID, ProviderSample>>,
    #[cfg(windows)]
    modules_map: Mutex<HashMap<u64, Arc<Module>>>,
    inner: Mutex<Inner>,
}

#[cfg(windows)]
impl Shared {
    /// Sleeps up to `duration` unless `stop_workers()` signals early shutdown.
    fn wait_or_stop(&self, duration: Duration) -> bool {
        let guard = self.shutdown_lock.lock().unwrap_or_else(|e| e.into_inner());
        if *guard || !self.alive.load(Ordering::Acquire) {
            return false;
        }
        let (guard, _) = self
            .shutdown_cv
            .wait_timeout_while(guard, duration, |stopped| !*stopped)
            .unwrap_or_else(|e| e.into_inner());
        !*guard && self.alive.load(Ordering::Acquire)
    }

    fn stop_workers(&self) {
        self.alive.store(false, Ordering::Release);
        self.sample_providers.store(false, Ordering::Release);
        if let Ok(mut stopped) = self.shutdown_lock.lock() {
            *stopped = true;
        }
        self.shutdown_cv.notify_all();
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
struct ProviderSample {
    count: u64,
    opcode: u8,
    length: u16,
}

#[cfg(windows)]
fn is_kernel_provider(provider: &GUID) -> bool {
    *provider == SYSTEM_TRACE_PROVIDER
        || *provider == PERF_INFO_PROVIDER
        || (provider.data1 == 0
            && provider.data2 == 0
            && provider.data3 == 0
            && provider.data4 == [0; 8])
}

fn event_kind(code: u8) -> Option<u8> {
    match code {
        ISR | ISR_LEGACY => Some(ISR),
        DPC | TIMER_DPC | THREADED_DPC => Some(code),
        _ => None,
    }
}

#[cfg(windows)]
fn provider_summary(shared: &Shared) -> String {
    let Ok(providers) = shared.providers.lock() else {
        return "unavailable".into();
    };
    let mut entries: Vec<(GUID, ProviderSample)> = providers
        .iter()
        .map(|(guid, sample)| (*guid, *sample))
        .collect();
    entries.sort_by_key(|(_, sample)| std::cmp::Reverse(sample.count));
    entries
        .iter()
        .take(6)
        .map(|(guid, sample)| {
            format!(
                "{guid:?}x{}(op={},len={})",
                sample.count, sample.opcode, sample.length
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Extracts the logical processor index from an ETW `EVENT_RECORD`, supporting
/// >64-core multi-group machines via `EVENT_HEADER_FLAG_PROCESSOR_INDEX`.
#[cfg(windows)]
pub(crate) fn event_cpu(record: &EVENT_RECORD) -> u32 {
    if (u32::from(record.EventHeader.Flags) & EVENT_HEADER_FLAG_PROCESSOR_INDEX) != 0 {
        u32::from(unsafe { record.BufferContext.Anonymous.ProcessorIndex })
    } else {
        u32::from(unsafe { record.BufferContext.Anonymous.Anonymous.ProcessorNumber })
    }
}

/// Patches resolved PE `file_version` strings into `modules_map` and `inner`
/// without overwriting unloaded/replaced modules, updating existing `StatEntry`
/// module references and bumping `modules_revision` when any version changes.
fn apply_module_versions(
    inner: &mut Inner,
    modules_map: &mut HashMap<u64, Arc<Module>>,
    resolved: Vec<(u64, String, u32, String)>,
) -> bool {
    let mut changed = false;
    for (base, name, size, version) in resolved {
        if version.is_empty() {
            continue;
        }
        let Some(existing) = modules_map.get(&base) else {
            continue;
        };
        if existing.name != name || existing.size != size || existing.version == version {
            continue;
        }
        let updated = Arc::new(Module {
            name: existing.name.clone(),
            base: existing.base,
            size: existing.size,
            version,
            image_load: existing.image_load,
        });
        modules_map.insert(base, Arc::clone(&updated));
        for entry in inner.stats.values_mut() {
            if entry.module.base == base && entry.module.name == name {
                entry.module = Arc::clone(&updated);
            }
        }
        changed = true;
    }
    if changed {
        inner.modules = modules_map.values().cloned().collect();
        inner.routine_cache.clear();
        inner.modules_revision = inner.modules_revision.wrapping_add(1);
    }
    changed
}

#[cfg(windows)]
fn spawn_version_lookup(shared: Arc<Shared>, pending: Vec<RawModule>) -> Option<JoinHandle<()>> {
    if pending.is_empty() {
        return None;
    }
    std::thread::Builder::new()
        .name("argus-dpc-versions".into())
        .spawn(move || {
            let mut resolved = Vec::with_capacity(pending.len());
            for raw in pending {
                if !shared.alive.load(Ordering::Acquire) {
                    return;
                }
                let version = crate::meta::version_info(&raw.path)
                    .file_version
                    .unwrap_or_default();
                if !version.is_empty() {
                    resolved.push((raw.base, raw.name, raw.size, version));
                }
            }
            if !shared.alive.load(Ordering::Acquire) || resolved.is_empty() {
                return;
            }
            let Ok(mut modules_map) = shared.modules_map.lock() else {
                return;
            };
            let Ok(mut inner) = shared.inner.lock() else {
                return;
            };
            apply_module_versions(&mut inner, &mut modules_map, resolved);
        })
        .ok()
}

#[cfg(windows)]
fn spawn_wake_worker(shared: Arc<Shared>) -> Option<JoinHandle<()>> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
        TIMER_ALL_ACCESS, WaitForSingleObject,
    };

    let timer = unsafe {
        CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    }
    .ok()?;
    let raw = timer.0 as usize;
    std::thread::Builder::new()
        .name("argus-dpc-wake".into())
        .spawn(move || {
            let timer = HANDLE(raw as *mut std::ffi::c_void);
            const PERIOD_US: f64 = 1_000.0;
            while shared.alive.load(Ordering::Acquire) {
                let armed = Instant::now();
                let due: i64 = -10_000; // 1 ms relative, in 100 ns units
                if unsafe { SetWaitableTimer(timer, &due, 0, None, None, false.into()) }.is_err() {
                    break;
                }
                let wait = unsafe { WaitForSingleObject(timer, INFINITE) };
                if wait != WAIT_OBJECT_0 || !shared.alive.load(Ordering::Acquire) {
                    break;
                }
                let elapsed = armed.elapsed().as_secs_f64() * 1_000_000.0;
                let micros = (elapsed - PERIOD_US).clamp(0.0, MAX_MICROS);
                if let Ok(mut wake) = shared.wake.lock() {
                    wake.record(micros);
                }
            }
            unsafe {
                let _ = CloseHandle(timer);
            }
        })
        .ok()
}

/// A running kernel logger and its aggregation.
pub struct DpcMonitor {
    #[cfg(windows)]
    session: CONTROLTRACE_HANDLE,
    #[cfg(windows)]
    trace: PROCESSTRACE_HANDLE,
    #[cfg(windows)]
    consumer: Option<JoinHandle<()>>,
    #[cfg(windows)]
    history_worker: Option<JoinHandle<()>>,
    #[cfg(windows)]
    version_worker: Option<JoinHandle<()>>,
    #[cfg(windows)]
    wake_worker: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
    #[cfg(windows)]
    next_modules: Instant,
}

impl DpcMonitor {
    /// Starts a real-time session with the system trace provider enabled;
    /// enables `SeSystemProfilePrivilege` first so both elevated `argusx.exe`
    /// and `ArgusXPrivileged` (`LocalSystem`) succeed reliably.
    pub fn start(session_name: &str) -> Result<Self, StartError> {
        #[cfg(windows)]
        {
            if !crate::privilege::is_elevated() {
                return Err(StartError::NotElevated);
            }
            crate::privilege::enable_system_profile_privilege();

            let mut frequency = 0i64;
            if unsafe { QueryPerformanceFrequency(&mut frequency) }.is_err() || frequency <= 0 {
                return Err(StartError::Failed);
            }
            let (modules, pending_versions) = initial_modules_fast();
            let mut properties = Properties::new(session_name);
            let name = wide(session_name);
            let mut session = CONTROLTRACE_HANDLE::default();
            let mut status =
                unsafe { StartTraceW(&mut session, PCWSTR(name.as_ptr()), properties.as_mut()) };
            if status == ERROR_ALREADY_EXISTS {
                stop_session(session_name);
                properties = Properties::new(session_name);
                status = unsafe {
                    StartTraceW(&mut session, PCWSTR(name.as_ptr()), properties.as_mut())
                };
            }
            if status != ERROR_SUCCESS {
                let elevated = crate::privilege::is_elevated();
                crate::diagnostics::warn(
                    "DPC ETW StartTraceW",
                    format!(
                        "{}; elevated={elevated}",
                        crate::diagnostics::code(status.0)
                    ),
                );
                return Err(if status == ERROR_ACCESS_DENIED && !elevated {
                    StartError::NotElevated
                } else {
                    StartError::Failed
                });
            }

            let flags: u64 = DPC_KEYWORDS;
            let registered = unsafe {
                TraceSetInformation(
                    session,
                    TraceSystemTraceEnableFlagsInfo,
                    (&flags as *const u64).cast(),
                    size_of::<u64>() as u32,
                )
            };
            if registered != ERROR_SUCCESS {
                crate::diagnostics::warn(
                    "DPC ETW TraceSetInformation",
                    format!(
                        "{}; keywords={DPC_KEYWORDS:#x}",
                        crate::diagnostics::code(registered.0)
                    ),
                );
                stop_session(session_name);
                return Err(
                    if registered == ERROR_ACCESS_DENIED && !crate::privilege::is_elevated() {
                        StartError::NotElevated
                    } else {
                        StartError::Failed
                    },
                );
            }

            let shared = Arc::new(Shared {
                wake: Mutex::new(WakeTracker::default()),
                frequency,
                raw: AtomicU64::new(0),
                observed: AtomicU64::new(0),
                matched: AtomicU64::new(0),
                alive: AtomicBool::new(true),
                sample_providers: AtomicBool::new(true),
                provider_samples: AtomicU64::new(0),
                shutdown_lock: Mutex::new(false),
                shutdown_cv: Condvar::new(),
                providers: Mutex::new(HashMap::new()),
                modules_map: Mutex::new(modules.clone()),
                inner: Mutex::new(Inner {
                    modules: modules.values().cloned().collect(),
                    routine_cache: HashMap::new(),
                    stats: HashMap::new(),
                    live: Default::default(),
                    thresholds: DpcThresholds::default(),
                    events: VecDeque::new(),
                    total_events: 0,
                    unattributed: 0,
                    history: VecDeque::with_capacity(HISTORY_SAMPLES),
                    bucket: [0.; CATEGORIES],
                    modules_revision: 0,
                }),
            });

            let mut logger = name.clone();
            let mut logfile = EVENT_TRACE_LOGFILEW {
                LoggerName: PWSTR(logger.as_mut_ptr()),
                Context: Arc::as_ptr(&shared) as *mut c_void,
                ..Default::default()
            };
            logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
                | PROCESS_TRACE_MODE_EVENT_RECORD
                | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
            logfile.Anonymous2.EventRecordCallback = Some(on_event);
            let trace = unsafe { OpenTraceW(&mut logfile) };
            if trace.Value == INVALID_TRACE {
                let error = unsafe { GetLastError() };
                crate::diagnostics::warn("DPC ETW OpenTraceW", crate::diagnostics::code(error.0));
                stop_session(session_name);
                return Err(StartError::Failed);
            }

            let handle = trace.Value;
            let consumer = match std::thread::Builder::new()
                .name("argus-dpc-etw".into())
                .spawn(move || unsafe {
                    let result = ProcessTrace(&[PROCESSTRACE_HANDLE { Value: handle }], None, None);
                    if result != ERROR_SUCCESS && result != ERROR_CANCELLED {
                        crate::diagnostics::warn(
                            "DPC ETW ProcessTrace",
                            crate::diagnostics::code(result.0),
                        );
                    }
                }) {
                Ok(thread) => thread,
                Err(error) => {
                    crate::diagnostics::warn(
                        "DPC ETW worker creation",
                        crate::diagnostics::io(&error),
                    );
                    unsafe {
                        let _ = CloseTrace(trace);
                    }
                    stop_session(session_name);
                    return Err(StartError::Failed);
                }
            };
            log::info!("DPC ETW session ready");

            // History ticker + 5-second startup health report on one joined worker,
            // woken immediately via `Condvar` when `DpcMonitor` is dropped.
            let ticker = Arc::clone(&shared);
            let history_worker = std::thread::Builder::new()
                .name("argus-dpc-history".into())
                .spawn(move || {
                    let mut ticks = 0u32;
                    while ticker.wait_or_stop(Duration::from_secs(1)) {
                        if let Ok(mut inner) = ticker.inner.lock() {
                            inner.sample_history();
                        }
                        ticks = ticks.saturating_add(1);
                        if ticks == 5 {
                            ticker.sample_providers.store(false, Ordering::Release);
                            log_five_second_report(&ticker);
                        }
                    }
                })
                .inspect_err(|error| {
                    crate::diagnostics::warn(
                        "DPC ETW history worker",
                        crate::diagnostics::io(error),
                    );
                })
                .ok();

            let version_worker = spawn_version_lookup(Arc::clone(&shared), pending_versions);
            let wake_worker = spawn_wake_worker(Arc::clone(&shared));
            if wake_worker.is_some()
                && let Ok(mut wake) = shared.wake.lock()
            {
                wake.available = true;
            }

            Ok(Self {
                session,
                trace,
                consumer: Some(consumer),
                history_worker,
                version_worker,
                wake_worker,
                shared,
                next_modules: Instant::now() + MODULE_REFRESH,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = session_name;
            Err(StartError::NotElevated)
        }
    }

    pub fn set_thresholds(&self, mut thresholds: DpcThresholds) {
        thresholds.normalize();
        if let Ok(mut inner) = self.shared.inner.lock() {
            inner.thresholds = thresholds;
        }
    }

    /// Drops pending threshold log entries.
    pub fn clear_events(&self) {
        if let Ok(mut inner) = self.shared.inner.lock() {
            inner.events.clear();
        }
    }

    /// Takes the interval's live figures, updates modules if due, and drains the threshold log.
    pub fn poll(&mut self) -> DpcSnapshot {
        #[cfg(windows)]
        self.refresh_modules_if_due();

        let Ok(mut inner) = self.shared.inner.lock() else {
            return DpcSnapshot::empty();
        };
        let live: [DpcLive; CATEGORIES] = std::array::from_fn(|index| {
            let live = &mut inner.live[index];
            let current = live.interval_max;
            live.interval_max = 0.0;
            DpcLive {
                kind: CATEGORY_NAMES[index].to_owned(),
                current,
                max: live.all_time_max,
                driver: live.max_driver.clone(),
            }
        });
        let mut stats: Vec<DpcStat> = inner
            .stats
            .values()
            .map(|entry| DpcStat {
                driver: entry.module.name.clone(),
                event_type: event_name(entry.kind).to_owned(),
                offset: entry.offset,
                current: entry.duration.current,
                average: if entry.duration.count == 0 {
                    0.0
                } else {
                    entry.duration.sum / entry.duration.count as f64
                },
                max: entry.duration.max,
                routine: hex(entry.routine),
                base: hex(entry.module.base),
                version: entry.module.version.clone(),
                warnings: entry.warnings,
                criticals: entry.criticals,
                total: entry.duration.count,
            })
            .collect();
        stats.sort_by(|a, b| {
            a.driver
                .to_lowercase()
                .cmp(&b.driver.to_lowercase())
                .then(a.event_type.cmp(&b.event_type))
                .then(a.offset.cmp(&b.offset))
        });
        if stats.len() > MAX_SNAPSHOT_STATS {
            stats.truncate(MAX_SNAPSHOT_STATS);
        }
        let events: Vec<DpcEvent> = inner.events.drain(..).collect();
        let history: Vec<[f64; CATEGORIES]> = inner.history.iter().copied().collect();
        let total_events = inner.total_events;
        let modules_revision = inner.modules_revision;
        drop(inner);
        let (wake, wake_history) = self
            .shared
            .wake
            .lock()
            .map(|mut tracker| tracker.snapshot())
            .unwrap_or_default();
        DpcSnapshot {
            live: live.to_vec(),
            stats,
            events,
            total_events,
            warmup: false,
            modules_revision,
            history,
            thread_dpc_enabled: thread_dpc_enabled(),
            wake,
            wake_history,
        }
    }

    /// The loaded modules, sorted by name.
    pub fn modules(&mut self) -> Vec<DpcModule> {
        #[cfg(windows)]
        self.refresh_modules_if_due();

        let Ok(inner) = self.shared.inner.lock() else {
            return Vec::new();
        };
        let mut modules: Vec<DpcModule> = inner
            .modules
            .iter()
            .map(|module| DpcModule {
                name: module.name.clone(),
                base: hex(module.base),
                size: module.size,
                version: module.version.clone(),
                image_load: module.image_load,
            })
            .collect();
        modules.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.base.cmp(&b.base))
        });
        modules
    }

    #[cfg(windows)]
    fn refresh_modules_if_due(&mut self) {
        let now = Instant::now();
        if now >= self.next_modules {
            self.next_modules = now + MODULE_REFRESH;
            self.refresh_modules();
        }
    }

    #[cfg(windows)]
    fn refresh_modules(&mut self) {
        let Some(fresh) = raw_modules() else {
            return;
        };
        let mut new_raw = Vec::new();
        let (changed, modules) = {
            let Ok(mut modules_map) = self.shared.modules_map.lock() else {
                return;
            };
            for item in &fresh {
                if item.base != 0
                    && !modules_map
                        .get(&item.base)
                        .is_some_and(|cur| cur.name == item.name && cur.size == item.size)
                {
                    new_raw.push(RawModule {
                        name: item.name.clone(),
                        path: item.path.clone(),
                        base: item.base,
                        size: item.size,
                    });
                }
            }
            let changed = sync_modules(&mut modules_map, fresh, |_| String::new());
            let list = changed.then(|| modules_map.values().cloned().collect::<Vec<_>>());
            (changed, list)
        };
        if !changed {
            return;
        }
        if let (Some(modules), Ok(mut inner)) = (modules, self.shared.inner.lock()) {
            inner.modules = modules;
            inner.routine_cache.clear();
            inner.modules_revision = inner.modules_revision.wrapping_add(1);
        }
        if self
            .version_worker
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
            && let Some(done) = self.version_worker.take()
        {
            let _ = done.join();
        }
        if self.version_worker.is_none() && !new_raw.is_empty() {
            self.version_worker = spawn_version_lookup(Arc::clone(&self.shared), new_raw);
        }
    }

    pub fn is_active(&self) -> bool {
        #[cfg(windows)]
        {
            self.consumer
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

#[cfg(windows)]
fn log_five_second_report(report: &Shared) {
    let raw = report.raw.load(Ordering::Relaxed);
    let observed = report.observed.load(Ordering::Relaxed);
    let matched = report.matched.load(Ordering::Relaxed);
    if matched != 0 {
        let (counted, unattributed) = report
            .inner
            .lock()
            .map(|inner| (inner.total_events, inner.unattributed))
            .unwrap_or((0, 0));
        log::info!(
            "DPC ETW collecting: records={raw}; system={observed}; matched={matched}; counted={counted}; unattributed={unattributed}"
        );
        return;
    }
    if raw == 0 {
        crate::diagnostics::warn(
            "DPC ETW no records",
            "the session delivered nothing; provider=system; flags=DPC|INTERRUPT",
        );
    } else {
        crate::diagnostics::warn(
            "DPC ETW events rejected",
            format!(
                "records={raw}; system_provider={observed}; matched=0; providers={}",
                provider_summary(report)
            ),
        );
    }
}

impl Drop for DpcMonitor {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            self.shared.stop_workers();
            let raw = self.shared.raw.load(Ordering::Relaxed);
            let observed = self.shared.observed.load(Ordering::Relaxed);
            let matched = self.shared.matched.load(Ordering::Relaxed);
            let (counted, unattributed) = self
                .shared
                .inner
                .lock()
                .map(|inner| (inner.total_events, inner.unattributed))
                .unwrap_or((0, 0));
            log::info!(
                "DPC ETW closed: records={raw}; system={observed}; matched={matched}; \
                 counted={counted}; unattributed={unattributed}"
            );
            let mut properties = Properties::new("");
            unsafe {
                let _ = ControlTraceW(
                    self.session,
                    PCWSTR::null(),
                    properties.as_mut(),
                    EVENT_TRACE_CONTROL_STOP,
                );
                let _ = CloseTrace(self.trace);
            }
            if let Some(version_worker) = self.version_worker.take() {
                let _ = version_worker.join();
            }
            if let Some(history_worker) = self.history_worker.take() {
                let _ = history_worker.join();
            }
            if let Some(wake_worker) = self.wake_worker.take() {
                let _ = wake_worker.join();
            }
            if let Some(consumer) = self.consumer.take() {
                let _ = consumer.join();
            }
        }
    }
}

/// Stops the session by name, whichever process started it.
pub fn stop_session(session_name: &str) {
    #[cfg(windows)]
    {
        let mut properties = Properties::new(session_name);
        let name = wide(session_name);
        unsafe {
            let _ = ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                PCWSTR(name.as_ptr()),
                properties.as_mut(),
                EVENT_TRACE_CONTROL_STOP,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = session_name;
    }
}

/// Stops any orphaned ETW sessions whose logger name starts with [`SESSION_PREFIX`]
/// (`"ArgusX DPC"`). Called at `argus-service` startup and shutdown.
pub fn cleanup_orphaned_sessions() {
    #[cfg(windows)]
    {
        const MAX_SESSIONS: usize = 64;
        const NAME_CHARS: usize = 1024;
        let stride = size_of::<EVENT_TRACE_PROPERTIES>() + NAME_CHARS * 2 * 2;
        let mut buffers: Vec<AlignedBuf> = (0..MAX_SESSIONS)
            .map(|_| {
                let mut buf = AlignedBuf::with_capacity(stride);
                let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
                props.Wnode.BufferSize = stride as u32;
                props.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
                props.LogFileNameOffset =
                    (size_of::<EVENT_TRACE_PROPERTIES>() + NAME_CHARS * 2) as u32;
                buf
            })
            .collect();
        let mut ptrs: Vec<*mut EVENT_TRACE_PROPERTIES> = buffers
            .iter_mut()
            .map(|buf| buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>())
            .collect();
        let mut count = 0u32;
        let status = unsafe { QueryAllTracesW(&mut ptrs, &mut count) };
        if status == ERROR_SUCCESS {
            for buf in buffers.iter().take((count as usize).min(MAX_SESSIONS)) {
                let props = unsafe { &*(buf.as_ptr() as *const EVENT_TRACE_PROPERTIES) };
                let offset = props.LoggerNameOffset as usize;
                if offset >= size_of::<EVENT_TRACE_PROPERTIES>()
                    && offset + 2 <= stride
                    && offset % 2 == 0
                {
                    let chars = (stride - offset) / 2;
                    let slice = unsafe {
                        std::slice::from_raw_parts(buf.as_ptr().add(offset).cast(), chars)
                    };
                    let name = from_wide(slice);
                    if name.starts_with(SESSION_PREFIX) {
                        stop_session(&name);
                    }
                }
            }
        }
        // Belt-and-suspenders direct stop for the service's canonical DPC session name.
        stop_session(SERVICE_SESSION_NAME);
    }
}

#[cfg(windows)]
struct Properties(AlignedBuf);

#[cfg(windows)]
impl Properties {
    fn new(session_name: &str) -> Self {
        let name_room = (session_name.encode_utf16().count() + 1).max(1024) * 2;
        let size = size_of::<EVENT_TRACE_PROPERTIES>() + name_room;
        let mut buf = AlignedBuf::with_capacity(size);
        let properties = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
        properties.Wnode.BufferSize = size as u32;
        properties.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        properties.Wnode.ClientContext = 1;
        properties.LogFileMode = EVENT_TRACE_INDEPENDENT_SESSION_MODE
            | EVENT_TRACE_REAL_TIME_MODE
            | EVENT_TRACE_SYSTEM_LOGGER_MODE;
        properties.FlushTimer = 1;
        properties.BufferSize = 64;
        properties.MinimumBuffers = 8;
        properties.MaximumBuffers = 64;
        properties.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        Self(buf)
    }

    fn as_mut(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.0.as_mut_ptr().cast()
    }
}

#[cfg(windows)]
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let record = unsafe { &*record };
    if record.UserContext.is_null() || record.UserData.is_null() {
        return;
    }
    let shared = unsafe { &*(record.UserContext as *const Shared) };
    let header = &record.EventHeader;
    if shared.raw.fetch_add(1, Ordering::Relaxed) == 0 {
        log::info!(
            "DPC ETW first record: provider={:?}; opcode={}; id={}; property={}; length={}",
            header.ProviderId,
            header.EventDescriptor.Opcode,
            header.EventDescriptor.Id,
            header.EventProperty,
            record.UserDataLength
        );
    }

    // Lock-free hot path: only sample provider GUIDs if zero kernel DPC/ISR events
    // have matched yet during the first 5 seconds, bounded by an atomic counter.
    if shared.sample_providers.load(Ordering::Relaxed)
        && shared.matched.load(Ordering::Relaxed) == 0
        && shared.provider_samples.fetch_add(1, Ordering::Relaxed) < MAX_PROVIDER_SAMPLES
        && let Ok(mut providers) = shared.providers.try_lock()
    {
        if let Some(sample) = providers.get_mut(&header.ProviderId) {
            sample.count = sample.count.saturating_add(1);
        } else if providers.len() < 8 {
            providers.insert(
                header.ProviderId,
                ProviderSample {
                    count: 1,
                    opcode: header.EventDescriptor.Opcode,
                    length: record.UserDataLength,
                },
            );
        }
    }

    if !is_kernel_provider(&header.ProviderId) {
        return;
    }
    shared.observed.fetch_add(1, Ordering::Relaxed);

    let descriptor = &header.EventDescriptor;
    let kind = [descriptor.Opcode, descriptor.Id as u8]
        .into_iter()
        .find_map(event_kind);
    let Some(kind) = kind else {
        return;
    };

    let length = record.UserDataLength as usize;
    if length < 16 {
        return;
    }
    let data = unsafe { std::slice::from_raw_parts(record.UserData as *const u8, length) };
    let initial = i64::from_le_bytes(data[0..8].try_into().unwrap());
    let routine = u64::from_le_bytes(data[8..16].try_into().unwrap());
    let elapsed = header.TimeStamp.saturating_sub(initial);
    if elapsed <= 0 {
        return;
    }
    let micros = (elapsed as i128 * 1_000_000 / shared.frequency.max(1) as i128) as f64;
    if shared.matched.fetch_add(1, Ordering::Relaxed) == 0 {
        shared.sample_providers.store(false, Ordering::Release);
        log::info!(
            "DPC ETW first kernel event: opcode={kind}; length={length}; elapsed={elapsed}; \
             provider={:?}",
            header.ProviderId
        );
    }
    let cpu = event_cpu(record);
    if let Ok(mut inner) = shared.inner.lock() {
        inner.record(kind, routine, micros, cpu);
    }
}

#[cfg(windows)]
fn initial_modules_fast() -> (HashMap<u64, Arc<Module>>, Vec<RawModule>) {
    let Some(raw) = raw_modules() else {
        return (HashMap::new(), Vec::new());
    };
    let mut out = HashMap::with_capacity(raw.len());
    let mut pending = Vec::with_capacity(raw.len());
    for module in raw {
        if module.base == 0 {
            continue;
        }
        out.insert(
            module.base,
            Arc::new(Module {
                name: module.name.clone(),
                base: module.base,
                size: module.size,
                version: String::new(),
                image_load: false,
            }),
        );
        pending.push(module);
    }
    (out, pending)
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct RtlProcessModuleInformation {
    section: *mut c_void,
    mapped_base: *mut c_void,
    image_base: *mut c_void,
    image_size: u32,
    flags: u32,
    load_order_index: u16,
    init_order_index: u16,
    load_count: u16,
    offset_to_file_name: u16,
    full_path_name: [u8; 256],
}

#[cfg(all(windows, target_pointer_width = "64"))]
const _: () = assert!(size_of::<RtlProcessModuleInformation>() == 296);

#[cfg(windows)]
fn raw_modules() -> Option<Vec<RawModule>> {
    let mut capacity = 256 * 1024;
    let mut buf = AlignedBuf::with_capacity(capacity);
    for _ in 0..8 {
        let mut returned = 0u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_MODULE_INFORMATION,
                buf.as_mut_ptr(),
                capacity as u32,
                &mut returned,
            )
        };
        if status.0 == STATUS_INFO_LENGTH_MISMATCH {
            capacity = capacity.max(returned as usize).saturating_mul(2);
            buf = AlignedBuf::with_capacity(capacity);
            continue;
        }
        if status.is_err() {
            crate::diagnostics::warn(
                "DPC module enumeration",
                crate::diagnostics::code(status.0 as u32),
            );
            return None;
        }
        let available = (returned as usize).min(buf.len());
        let header = size_of::<usize>();
        if available < header {
            return None;
        }
        let count = unsafe { *buf.as_ptr().cast::<usize>() };
        let entries = (available - header) / size_of::<RtlProcessModuleInformation>();
        let count = count.min(entries);
        let modules = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr()
                    .add(header)
                    .cast::<RtlProcessModuleInformation>(),
                count,
            )
        };
        return Some(
            modules
                .iter()
                .filter_map(|module| {
                    let bytes = &module.full_path_name;
                    let end = bytes
                        .iter()
                        .position(|byte| *byte == 0)
                        .unwrap_or(bytes.len());
                    let raw_path = String::from_utf8_lossy(&bytes[..end]).to_string();
                    let path = resolve_path(&raw_path);
                    let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
                    (!name.is_empty()).then_some(RawModule {
                        name,
                        path,
                        base: module.image_base as usize as u64,
                        size: module.image_size,
                    })
                })
                .collect(),
        );
    }
    None
}

#[cfg(windows)]
fn resolve_path(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\SystemRoot\") {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        format!("{root}\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\??\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(name: &str, base: u64, size: u32, image_load: bool) -> Arc<Module> {
        Arc::new(Module {
            name: name.into(),
            base,
            size,
            version: "1.0.0.0".into(),
            image_load,
        })
    }

    fn inner() -> Inner {
        Inner {
            modules: vec![
                module("alpha.sys", 0x1000, 0x1000, false),
                module("beta.sys", 0x4000, 0x2000, false),
            ],
            routine_cache: HashMap::new(),
            stats: HashMap::new(),
            live: Default::default(),
            thresholds: DpcThresholds::default(),
            events: VecDeque::new(),
            total_events: 0,
            unattributed: 0,
            history: VecDeque::new(),
            bucket: [0.; CATEGORIES],
            modules_revision: 0,
        }
    }

    #[test]
    fn module_refresh_removes_unloaded_drivers_invalidates_cache_and_preserves_image_load() {
        let mut modules: HashMap<u64, Arc<Module>> = [
            (0x1000, module("alpha.sys", 0x1000, 0x1000, false)),
            (0x4000, module("beta.sys", 0x4000, 0x2000, false)),
        ]
        .into_iter()
        .collect();

        let mut inner = inner();
        assert_eq!(inner.module_for(0x4100).unwrap().name, "beta.sys");
        assert!(inner.routine_cache.contains_key(&0x4100));

        // Cycle 1: beta.sys (0x4000) unloads, gamma.sys (0x8000) loads dynamically.
        let changed = sync_modules(
            &mut modules,
            vec![
                RawModule {
                    name: "alpha.sys".into(),
                    path: r"C:\Windows\System32\drivers\alpha.sys".into(),
                    base: 0x1000,
                    size: 0x1000,
                },
                RawModule {
                    name: "gamma.sys".into(),
                    path: r"C:\Windows\System32\drivers\gamma.sys".into(),
                    base: 0x8000,
                    size: 0x1000,
                },
            ],
            |_| "2.0.0.0".into(),
        );
        assert!(changed);
        assert!(!modules.contains_key(&0x4000), "unloaded beta.sys removed");
        assert!(
            !modules[&0x1000].image_load,
            "boot module keeps image_load=false"
        );
        assert!(
            modules[&0x8000].image_load,
            "runtime module gets image_load=true"
        );

        inner.modules = modules.values().cloned().collect();
        inner.routine_cache.clear();
        inner.modules_revision += 1;
        assert!(inner.module_for(0x4100).is_none(), "stale cache cleared");
        assert_eq!(inner.module_for(0x8100).unwrap().name, "gamma.sys");

        // Cycle 2: no module changes -> changed == false and gamma.sys keeps image_load=true!
        let changed_again = sync_modules(
            &mut modules,
            vec![
                RawModule {
                    name: "alpha.sys".into(),
                    path: r"C:\Windows\System32\drivers\alpha.sys".into(),
                    base: 0x1000,
                    size: 0x1000,
                },
                RawModule {
                    name: "gamma.sys".into(),
                    path: r"C:\Windows\System32\drivers\gamma.sys".into(),
                    base: 0x8000,
                    size: 0x1000,
                },
            ],
            |_| unreachable!("unchanged modules must not re-read version info"),
        );
        assert!(!changed_again);
        assert!(modules[&0x8000].image_load);
    }

    #[cfg(windows)]
    #[test]
    fn event_cpu_reads_processor_index_on_multi_group_records() {
        let mut record = EVENT_RECORD::default();
        record.BufferContext.Anonymous.Anonymous.ProcessorNumber = 7;
        assert_eq!(event_cpu(&record), 7);

        record.EventHeader.Flags = EVENT_HEADER_FLAG_PROCESSOR_INDEX as u16;
        record.BufferContext.Anonymous.ProcessorIndex = 96;
        assert_eq!(event_cpu(&record), 96);
    }

    #[test]
    fn events_group_by_module_and_thresholds_classify_warnings_and_criticals() {
        let mut inner = inner();
        inner.record(DPC, 0x1100, 600.0, 3);
        inner.record(DPC, 0x1100, 900.0, 4);
        inner.record(TIMER_DPC, 0x1108, 350.0, 1);
        inner.record(ISR, 0x4100, 1500.0, 7);

        let dpc_entry = inner.stats.get(&(0x1000, DPC, 0x100)).unwrap();
        assert_eq!((dpc_entry.warnings, dpc_entry.criticals), (2, 0));
        let timer_entry = inner.stats.get(&(0x1000, TIMER_DPC, 0x108)).unwrap();
        assert_eq!((timer_entry.warnings, timer_entry.criticals), (1, 0));
        let isr_entry = inner.stats.get(&(0x4000, ISR, 0x100)).unwrap();
        assert_eq!((isr_entry.warnings, isr_entry.criticals), (1, 1));
        assert_eq!(inner.events.len(), 1);
        assert_eq!(inner.events[0].driver, "beta.sys");
        assert_eq!(inner.events[0].cpu, 7);

        let mut bad = DpcThresholds {
            warning: f64::NAN,
            critical: 100.0,
            ..DpcThresholds::default()
        };
        assert!(!bad.is_valid());
        bad.normalize();
        assert!(bad.is_valid());
        assert_eq!(bad.warning, 500.0);
        assert_eq!(bad.critical, 500.0);
    }

    #[test]
    fn records_from_very_first_event_without_warmup_drop_and_patches_async_versions() {
        let fast_alpha = Arc::new(Module {
            name: "alpha.sys".into(),
            base: 0x1000,
            size: 0x1000,
            version: String::new(),
            image_load: false,
        });
        let mut modules_map: HashMap<u64, Arc<Module>> =
            [(0x1000, Arc::clone(&fast_alpha))].into_iter().collect();
        let mut inner = Inner {
            modules: vec![fast_alpha],
            routine_cache: HashMap::new(),
            stats: HashMap::new(),
            live: Default::default(),
            thresholds: DpcThresholds::default(),
            events: VecDeque::new(),
            total_events: 0,
            unattributed: 0,
            history: VecDeque::new(),
            bucket: [0.; CATEGORIES],
            modules_revision: 0,
        };

        // Very first event is recorded immediately (zero warmup drop!).
        inner.record(DPC, 0x1080, 42.5, 0);
        assert_eq!(inner.total_events, 1);
        assert_eq!(inner.live[category(DPC)].interval_max, 42.5);
        assert_eq!(inner.live[category(DPC)].max_driver, "alpha.sys");
        assert_eq!(inner.stats[&(0x1000, DPC, 0x80)].module.version, "");

        // Background version resolution patches both `modules` and already-recorded `stats`.
        let patched = apply_module_versions(
            &mut inner,
            &mut modules_map,
            vec![(0x1000, "alpha.sys".into(), 0x1000, "10.0.26100.1".into())],
        );
        assert!(patched);
        assert_eq!(inner.modules_revision, 1);
        assert_eq!(
            inner.stats[&(0x1000, DPC, 0x80)].module.version,
            "10.0.26100.1"
        );
        assert_eq!(inner.module_for(0x1080).unwrap().version, "10.0.26100.1");
    }
}
