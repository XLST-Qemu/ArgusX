//! Host-side workers. Sampling only hands off small process identities and
//! reads completed network frames; it never waits for a service round trip.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use argus_core::actions::{self, ActionError};
use argus_core::core_isolation::{CoreIsolation, CoreIsolationConfig, CorePlacement};
use argus_core::process::ProcessRow;
use argus_core::rules::{
    self, EvalContext, GovernanceEvent, MemoryGuardConfig, MemoryGuardStats, OriginalProcessState,
    ProBalanceConfig, ProBalanceStats, ProcessObservation, ProcessRule, RuleEngine, RuleStats,
};
use argus_core::xlst::XlstStatus;
use argus_core::{ProcessBirthMs, Snapshot};
use windows::Win32::Foundation::ERROR_MORE_DATA;
use windows::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows::core::PCWSTR;

use crate::NetworkFrame;
use crate::poller::HostSnapshotPoller;
use crate::protocol::{ApplyRuleOp, SchedulingStateOp, TrimWorkingSetOp};
use crate::util::Handle;

const TIMEOUT: Duration = Duration::from_secs(2);
const SERVICE_MAP_TTL: Duration = Duration::from_secs(2);

/// Lightweight enumeration of active Windows services by hosting PID using ONLY
/// `EnumServicesStatusExW` (zero `OpenServiceW` / `QueryServiceConfigW` RPCs).
/// Maps each PID to ALL hosted service names so shared `svchost.exe` processes
/// match every hosted service rule accurately.
pub(crate) fn enum_running_service_pids() -> HashMap<u32, Vec<String>> {
    let Ok(scm) =
        (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) })
    else {
        return HashMap::new();
    };
    struct ScmGuard(windows::Win32::System::Services::SC_HANDLE);
    impl Drop for ScmGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
    let scm = ScmGuard(scm);
    let mut buf: Vec<u64> = vec![0u64; 32 * 1024];
    let mut map: HashMap<u32, Vec<String>> = HashMap::new();
    let mut resume = 0u32;
    loop {
        let (mut needed, mut count) = (0u32, 0u32);
        let bytes =
            unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8) };
        let status = unsafe {
            EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(bytes),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        let entries = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        for entry in entries {
            let pid = entry.ServiceStatusProcess.dwProcessId;
            if pid == 0 || entry.lpServiceName.is_null() {
                continue;
            }
            if let Ok(name) = unsafe { entry.lpServiceName.to_string() } {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    map.entry(pid).or_default().push(trimmed.to_owned());
                }
            }
        }
        match status {
            Ok(()) => break,
            Err(err) if err.code() == ERROR_MORE_DATA.to_hresult() => {
                let words = (needed as usize + 4096).div_ceil(8);
                if words > buf.len() {
                    buf.resize(words, 0);
                }
            }
            Err(_) => break,
        }
    }
    map
}

trait Executor: Send + 'static {
    fn refresh(&mut self) -> u64;
    fn capture_original(
        &mut self,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Option<OriginalProcessState> {
        argus_core::scheduling::capture_original_state(pid, created)
    }
    fn apply(
        &mut self,
        rule: &ProcessRule,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Result<(), ActionError>;
    fn trim_working_set(&mut self, pid: u32, created: ProcessBirthMs) -> Result<u64, ActionError> {
        actions::trim_working_set(pid, created)
    }
}

struct ServiceExecutor {
    elevated: bool,
    pipe: &'static str,
    route: Result<Option<(u32, Arc<Handle>)>, u32>,
    /// A service process that speaks another protocol. It refuses rules
    /// without running them, so they run here while it keeps running.
    outdated: Option<u32>,
}

impl Executor for ServiceExecutor {
    fn refresh(&mut self) -> u64 {
        self.route = if self.elevated {
            Ok(None)
        } else {
            crate::verified::global().pinned()
        };
        if matches!(&self.route, Ok(Some((pid, _))) if self.outdated == Some(*pid) || crate::verified::global().outdated(*pid))
        {
            self.route = Ok(None);
        }
        match &self.route {
            Ok(None) => 0,
            Err(_) => 1,
            Ok(Some((pid, _))) => u64::from(*pid) + 2,
        }
    }

    fn capture_original(
        &mut self,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Option<OriginalProcessState> {
        if let Some(local) = argus_core::scheduling::capture_original_state(pid, created) {
            return Some(local);
        }
        let Ok(Some((server, handle))) = &self.route else {
            return None;
        };
        crate::pipe::call_pinned(
            self.pipe,
            handle,
            *server,
            SchedulingStateOp {
                pid,
                create_time: created,
            },
            TIMEOUT,
        )
        .ok()
        .and_then(Result::ok)
        .map(|state| state.to_original_state())
    }

    fn apply(
        &mut self,
        rule: &ProcessRule,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Result<(), ActionError> {
        let server = self
            .route
            .as_ref()
            .map_err(|&e| ActionError::Os(argus_core::diagnostics::code(e)))?;
        let Some((server, handle)) = server.as_ref() else {
            return rules::apply_rule(rule, pid, created);
        };
        let server = *server;
        match crate::pipe::call_pinned(
            self.pipe,
            handle,
            server,
            ApplyRuleOp {
                pid,
                create_time: created,
                rule: rule.clone(),
            },
            TIMEOUT,
        ) {
            Ok(result) => result,
            Err(crate::util::INCOMPATIBLE) => {
                self.outdated = Some(server);
                crate::verified::global().mark_outdated(server, handle);
                self.route = Ok(None);
                rules::apply_rule(rule, pid, created)
            }
            Err(e) => {
                if crate::verified::should_invalidate(e) {
                    crate::verified::global().invalidate_pid(server);
                }
                self.route = Err(e);
                Err(ActionError::Os(argus_core::diagnostics::code(e)))
            }
        }
    }

    fn trim_working_set(&mut self, pid: u32, created: ProcessBirthMs) -> Result<u64, ActionError> {
        let server = self
            .route
            .as_ref()
            .map_err(|&e| ActionError::Os(argus_core::diagnostics::code(e)))?;
        let Some((server, handle)) = server.as_ref() else {
            return actions::trim_working_set(pid, created);
        };
        let server = *server;
        match crate::pipe::call_pinned(
            self.pipe,
            handle,
            server,
            TrimWorkingSetOp {
                pid,
                create_time: created,
            },
            TIMEOUT,
        ) {
            Ok(result) => result,
            Err(crate::util::INCOMPATIBLE) => {
                self.outdated = Some(server);
                crate::verified::global().mark_outdated(server, handle);
                self.route = Ok(None);
                actions::trim_working_set(pid, created)
            }
            Err(e) => {
                if crate::verified::should_invalidate(e) {
                    crate::verified::global().invalidate_pid(server);
                }
                self.route = Err(e);
                Err(ActionError::Os(argus_core::diagnostics::code(e)))
            }
        }
    }
}

#[derive(Clone)]
struct Target {
    pid: u32,
    created: ProcessBirthMs,
    name: Arc<str>,
    path: Option<Arc<str>>,
    threads: u32,
    cpu: f32,
    private_ws: u64,
}

#[derive(Clone, Default)]
struct PendingSample {
    targets: Vec<Target>,
    system_cpu: f32,
    system_memory_percent: f32,
    timestamp_ms: Option<i64>,
}

/// Routes core-isolation placement through the same executor as rules so a
/// standard user still reaches the privileged service.
struct ExecutorPlacement<'a, E>(&'a mut E);

impl<E: Executor> CorePlacement for ExecutorPlacement<'_, E> {
    fn capture(&mut self, pid: u32, created: ProcessBirthMs) -> Option<OriginalProcessState> {
        self.0.capture_original(pid, created)
    }

    fn apply(
        &mut self,
        rule: &ProcessRule,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Result<(), ActionError> {
        self.0.apply(rule, pid, created)
    }
}

#[derive(Default)]
struct RuleControl {
    rules: Arc<Vec<ProcessRule>>,
    probalance: ProBalanceConfig,
    memory_guard: MemoryGuardConfig,
    core_isolation: CoreIsolationConfig,
    dry_run: bool,
    version: u64,
    clear_events_seq: u64,
    pending: Option<PendingSample>,
    stats: HashMap<String, RuleStats>,
    probalance_stats: ProBalanceStats,
    memory_guard_stats: MemoryGuardStats,
    events: Vec<GovernanceEvent>,
    xlst: XlstStatus,
    stop: bool,
}

type RuleShared = Arc<(Mutex<RuleControl>, Condvar, AtomicBool)>;

pub struct RuleRunner {
    shared: RuleShared,
    thread: Option<JoinHandle<()>>,
}

impl RuleRunner {
    pub fn inactive() -> Self {
        Self {
            shared: RuleShared::default(),
            thread: None,
        }
    }

    pub fn spawn(elevated: bool) -> Self {
        Self::with_executor(ServiceExecutor {
            elevated,
            pipe: crate::PIPE_NAME,
            route: Ok(None),
            outdated: None,
        })
    }

    fn with_executor(mut executor: impl Executor) -> Self {
        let shared: RuleShared = Arc::default();
        let state = shared.clone();
        let thread = std::thread::Builder::new()
            .name("argus-rules".into())
            .spawn(move || {
                let mut engine = RuleEngine::default();
                let mut isolation = CoreIsolation::default();
                let mut targets: Vec<Target> = Vec::new();
                let mut system_cpu = 0.0f32;
                let mut system_memory_percent = 0.0f32;
                let mut timestamp_ms: Option<i64> = None;
                let mut version = u64::MAX;
                let mut cleared_seq = 0u64;
                let mut previous_executor = None;
                let mut service_pids: HashMap<u32, Vec<String>> = HashMap::new();
                let mut services_read: Option<Instant> = None;
                let mut cached_mask = 0u64;
                let mut reserved_sets: HashSet<u32> = HashSet::new();
                let mut xlst_rows: Vec<ProcessRow> = Vec::new();
                let empty_services: [String; 0] = [];
                loop {
                    let (
                        rules,
                        probalance,
                        memory_guard,
                        core_isolation,
                        dry_run,
                        current,
                        clear_seq,
                    ) = {
                        let mut control = state.0.lock().unwrap();
                        while !control.stop
                            && control.pending.is_none()
                            && control.version == version
                            && control.clear_events_seq == cleared_seq
                        {
                            control = state.1.wait(control).unwrap();
                        }
                        if control.stop {
                            return;
                        }
                        if let Some(pending) = control.pending.take() {
                            targets = pending.targets;
                            system_cpu = pending.system_cpu;
                            system_memory_percent = pending.system_memory_percent;
                            timestamp_ms = pending.timestamp_ms;
                        }
                        (
                            control.rules.clone(),
                            control.probalance,
                            control.memory_guard,
                            control.core_isolation,
                            control.dry_run,
                            control.version,
                            control.clear_events_seq,
                        )
                    };
                    if clear_seq != cleared_seq {
                        engine.clear_events();
                        cleared_seq = clear_seq;
                    }
                    if current != version {
                        engine.set_rules((*rules).clone());
                        engine.set_probalance(probalance);
                        engine.set_memory_guard(memory_guard);
                        engine.set_dry_run(dry_run);
                        engine.reset_executor();
                        version = current;
                    }
                    if engine.has_work() || isolation.has_work() {
                        let identity = executor.refresh();
                        if previous_executor != Some(identity) {
                            engine.reset_executor();
                            previous_executor = Some(identity);
                        }
                    }
                    if engine.needs_services()
                        && services_read.is_none_or(|t| t.elapsed() >= SERVICE_MAP_TTL)
                    {
                        service_pids = enum_running_service_pids();
                        services_read = Some(Instant::now());
                    }

                    // Build lightweight ProcessRows for XLST-ACE anti-conflict detection.
                    xlst_rows.clear();
                    xlst_rows.extend(targets.iter().map(|t| ProcessRow {
                        pid: t.pid,
                        create_time: t.created,
                        name: t.name.clone(),
                        path: t.path.clone(),
                        ..ProcessRow::default()
                    }));
                    let xlst = argus_core::xlst::inspect_xlst(&xlst_rows);
                    if xlst.reserved_mask != cached_mask {
                        cached_mask = xlst.reserved_mask;
                        reserved_sets.clear();
                        if cached_mask != 0 {
                            let topo = argus_core::scheduling::topology();
                            for entry in &topo.sets {
                                if entry.group == 0
                                    && entry.logical < 64
                                    && (cached_mask & (1u64 << entry.logical)) != 0
                                {
                                    reserved_sets.insert(entry.id);
                                }
                            }
                        }
                    }

                    let ctx = EvalContext {
                        system_cpu,
                        system_memory_percent,
                        foreground_pid: rules::foreground_pid(),
                        now: Some(Instant::now()),
                        timestamp_ms,
                        xlst: Some(&xlst),
                        reserved_cpu_sets: Some(&reserved_sets),
                    };
                    let aborted = std::cell::Cell::new(false);
                    let executor_cell = std::cell::RefCell::new(&mut executor);
                    {
                        let check_stale = || {
                            let control = state.0.lock().unwrap();
                            control.stop || control.version != current
                        };
                        let mut capture_cb = |pid, created| {
                            if check_stale() {
                                aborted.set(true);
                                return None;
                            }
                            executor_cell.borrow_mut().capture_original(pid, created)
                        };
                        let mut execute_cb = |rule: &ProcessRule, pid, created| {
                            if check_stale() {
                                aborted.set(true);
                                return Err(ActionError::NotFound);
                            }
                            executor_cell.borrow_mut().apply(rule, pid, created)
                        };
                        let mut trim_cb = |pid, created| {
                            if check_stale() {
                                aborted.set(true);
                                return Err(ActionError::NotFound);
                            }
                            executor_cell.borrow_mut().trim_working_set(pid, created)
                        };
                        engine.evaluate_with_trim(
                            targets.iter().map(|p| ProcessObservation {
                                pid: p.pid,
                                create_time: p.created,
                                name: p.name.as_ref(),
                                path: p.path.as_deref(),
                                services: service_pids
                                    .get(&p.pid)
                                    .map_or(&empty_services[..], Vec::as_slice),
                                threads: p.threads,
                                cpu: p.cpu,
                                private_ws: p.private_ws,
                            }),
                            ctx,
                            &mut capture_cb,
                            &mut execute_cb,
                            rules::launch,
                            &mut trim_cb,
                        );
                    }
                    if !aborted.get() {
                        let config = if dry_run || xlst.yields_probalance_globally() {
                            CoreIsolationConfig::default()
                        } else {
                            core_isolation
                        };
                        if config.isolation_mask != 0 || isolation.has_work() {
                            let mut placement = ExecutorPlacement(&mut executor);
                            isolation.apply(
                                targets.iter().map(|p| {
                                    (
                                        p.pid,
                                        p.created,
                                        p.name.to_string(),
                                        service_pids.get(&p.pid).cloned().unwrap_or_default(),
                                    )
                                }),
                                &rules,
                                config,
                                argus_core::core_isolation::group0_all_mask(),
                                std::process::id(),
                                &mut placement,
                            );
                        }
                    }
                    let mut control = state.0.lock().unwrap();
                    if control.version == current && !aborted.get() {
                        control.stats = engine.stats();
                        control.probalance_stats = engine.probalance_stats();
                        control.memory_guard_stats = engine.memory_guard_stats();
                        control.xlst = xlst;
                        if control.clear_events_seq == cleared_seq {
                            control.events = engine.events();
                        }
                        // Once pending restorations finish after rules/ProBalance/MemoryGuard/core
                        // isolation are disabled, park fast-path observation until re-enabled.
                        let still_active = engine.has_work() || isolation.has_work();
                        state.2.store(still_active, Ordering::Release);
                    }
                }
            })
            .expect("spawn rule worker");
        Self {
            shared,
            thread: Some(thread),
        }
    }

    pub fn set_rules(&self, rules: Vec<ProcessRule>) {
        let mut control = self.shared.0.lock().unwrap();
        let probalance = control.probalance;
        let memory_guard = control.memory_guard;
        let dry_run = control.dry_run;
        self.apply_config(&mut control, rules, probalance, memory_guard, dry_run);
    }

    pub fn set_probalance(&self, probalance: ProBalanceConfig) {
        let mut control = self.shared.0.lock().unwrap();
        let rules = (*control.rules).clone();
        let memory_guard = control.memory_guard;
        let dry_run = control.dry_run;
        self.apply_config(&mut control, rules, probalance, memory_guard, dry_run);
    }

    pub fn set_governor(&self, rules: Vec<ProcessRule>, probalance: ProBalanceConfig) {
        let mut control = self.shared.0.lock().unwrap();
        let memory_guard = control.memory_guard;
        let dry_run = control.dry_run;
        self.apply_config(&mut control, rules, probalance, memory_guard, dry_run);
    }

    pub fn set_governor_full(
        &self,
        rules: Vec<ProcessRule>,
        probalance: ProBalanceConfig,
        memory_guard: MemoryGuardConfig,
        dry_run: bool,
    ) {
        let mut control = self.shared.0.lock().unwrap();
        self.apply_config(&mut control, rules, probalance, memory_guard, dry_run);
    }

    /// Sets the isolation-zone cores used by rules with a foreground/background
    /// core rule. Unchanged values do not wake the worker.
    pub fn set_core_isolation(&self, config: CoreIsolationConfig) {
        let mut control = self.shared.0.lock().unwrap();
        if control.core_isolation == config {
            return;
        }
        control.core_isolation = config;
        control.version += 1;
        self.shared.2.store(true, Ordering::Release);
        self.shared.1.notify_one();
    }

    fn apply_config(
        &self,
        control: &mut RuleControl,
        rules: Vec<ProcessRule>,
        mut probalance: ProBalanceConfig,
        mut memory_guard: MemoryGuardConfig,
        dry_run: bool,
    ) {
        probalance.normalize();
        memory_guard.normalize();
        // Always wake at least one sample after a config change so governed or
        // restrained processes can restore their OriginalProcessState even when
        // all rules and ProBalance were turned off.
        self.shared.2.store(true, Ordering::Release);
        control.rules = Arc::new(rules);
        control.probalance = probalance;
        control.memory_guard = memory_guard;
        control.dry_run = dry_run;
        control.version += 1;
        control.stats.clear();
        self.shared.1.notify_one();
    }

    pub fn stats(&self) -> HashMap<String, RuleStats> {
        self.shared.0.lock().unwrap().stats.clone()
    }

    pub fn probalance_stats(&self) -> ProBalanceStats {
        self.shared.0.lock().unwrap().probalance_stats
    }

    pub fn memory_guard_stats(&self) -> MemoryGuardStats {
        self.shared.0.lock().unwrap().memory_guard_stats
    }

    pub fn xlst_status(&self) -> XlstStatus {
        let cached = self.shared.0.lock().unwrap().xlst.clone();
        if cached.installed || cached.running || !cached.ifeo_perf_exes.is_empty() {
            cached
        } else {
            argus_core::xlst::inspect_xlst(&[])
        }
    }

    pub fn events(&self) -> Vec<GovernanceEvent> {
        self.shared.0.lock().unwrap().events.clone()
    }

    pub fn events_in_range(&self, from: Option<i64>, to: Option<i64>) -> Vec<GovernanceEvent> {
        self.shared
            .0
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|ev| from.is_none_or(|lo| ev.at >= lo) && to.is_none_or(|hi| ev.at <= hi))
            .cloned()
            .collect()
    }

    pub fn clear_events(&self) {
        let mut control = self.shared.0.lock().unwrap();
        control.events.clear();
        control.clear_events_seq = control.clear_events_seq.wrapping_add(1);
        self.shared.1.notify_one();
    }

    pub fn observe(&self, processes: &[ProcessRow]) {
        self.observe_snapshot(processes, 0.0);
    }

    pub fn observe_snapshot(&self, processes: &[ProcessRow], system_cpu: f32) {
        if self.thread.is_none() || !self.shared.2.load(Ordering::Acquire) {
            return;
        }
        self.submit_sample(PendingSample {
            targets: processes
                .iter()
                .filter(|p| p.create_time.is_known())
                .map(|p| Target {
                    pid: p.pid,
                    created: p.create_time,
                    name: p.name.clone(),
                    path: p.path.clone(),
                    threads: p.threads,
                    cpu: p.cpu,
                    private_ws: p.private_ws,
                })
                .collect(),
            system_cpu,
            system_memory_percent: 0.0,
            timestamp_ms: None,
        });
    }

    pub fn observe_full_snapshot(&self, snapshot: &Snapshot) {
        if self.thread.is_none() || !self.shared.2.load(Ordering::Acquire) {
            return;
        }
        let mem_percent = if snapshot.system.mem_total > 0 {
            (snapshot.system.mem_used as f64 / snapshot.system.mem_total as f64 * 100.0) as f32
        } else {
            0.0
        };
        self.submit_sample(PendingSample {
            targets: snapshot
                .processes
                .iter()
                .filter(|p| p.create_time.is_known())
                .map(|p| Target {
                    pid: p.pid,
                    created: p.create_time,
                    name: p.name.clone(),
                    path: p.path.clone(),
                    threads: p.threads,
                    cpu: p.cpu,
                    private_ws: p.private_ws,
                })
                .collect(),
            system_cpu: snapshot.system.cpu,
            system_memory_percent: mem_percent,
            timestamp_ms: Some(snapshot.timestamp),
        });
    }

    #[cfg(test)]
    fn submit(&self, targets: Vec<Target>) {
        self.submit_sample(PendingSample {
            targets,
            ..Default::default()
        });
    }

    fn submit_sample(&self, sample: PendingSample) {
        let mut control = self.shared.0.lock().unwrap();
        // A slow service cannot accumulate a queue of obsolete samples.
        control.pending = Some(sample);
        self.shared.1.notify_one();
    }
}

impl Drop for RuleRunner {
    fn drop(&mut self) {
        {
            let mut control = self.shared.0.lock().unwrap();
            control.stop = true;
            self.shared.1.notify_one();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
struct Rates {
    previous: Option<Arc<NetworkFrame>>,
    identities: HashMap<u32, ProcessBirthMs>,
    values: HashMap<u32, (ProcessBirthMs, u64, u64)>,
    old_scratch: HashMap<u32, (u64, u64, u64)>,
    current_scratch: HashMap<u32, ProcessBirthMs>,
}

impl Rates {
    fn apply(&mut self, frame: Arc<NetworkFrame>, processes: &mut [ProcessRow]) {
        let same_epoch = self
            .previous
            .as_ref()
            .filter(|p| p.epoch == frame.epoch && p.elapsed_us <= frame.elapsed_us);
        let advance = same_epoch.is_none_or(|p| {
            argus_core::net_process::rate_window_ready(Duration::from_micros(
                frame.elapsed_us - p.elapsed_us,
            ))
        });
        if same_epoch.is_none() {
            self.values.clear();
        }
        if let Some(previous) = same_epoch
            && advance
        {
            self.old_scratch.clear();
            let old_reserve = previous.counters.len() + 32;
            if self.old_scratch.capacity() > old_reserve * 2 {
                self.old_scratch.shrink_to(old_reserve);
            }
            self.old_scratch.extend(
                previous
                    .counters
                    .iter()
                    .map(|&(pid, generation, _, sent, received)| {
                        (pid, (generation, sent, received))
                    }),
            );
            self.current_scratch.clear();
            let proc_reserve = processes.len() + 32;
            if self.current_scratch.capacity() > proc_reserve * 2 {
                self.current_scratch.shrink_to(proc_reserve);
            }
            self.current_scratch
                .extend(processes.iter().map(|p| (p.pid, p.create_time)));
            let elapsed = frame.elapsed_us - previous.elapsed_us;
            let prev_vals = self.values.len();
            self.values.clear();
            let val_reserve = prev_vals + 32;
            if self.values.capacity() > val_reserve * 2 {
                self.values.shrink_to(val_reserve);
            }
            for &(pid, generation, first_us, sent, received) in &frame.counters {
                let Some(&created) = self
                    .current_scratch
                    .get(&pid)
                    .filter(|&&c| self.identities.get(&pid) == Some(&c))
                else {
                    continue;
                };
                let baseline = match self.old_scratch.get(&pid) {
                    Some(&(g, s, r)) if g == generation => Some((s, r)),
                    _ if first_us > previous.elapsed_us => Some((0, 0)),
                    _ => None,
                };
                let Some((s, r)) = baseline else {
                    continue;
                };
                let (Some(sent), Some(received)) = (sent.checked_sub(s), received.checked_sub(r))
                else {
                    continue;
                };
                let rate = |bytes: u64| {
                    ((u128::from(bytes) * 1_000_000) / u128::from(elapsed)).min(u64::MAX as u128)
                        as u64
                };
                self.values
                    .insert(pid, (created, rate(sent), rate(received)));
            }
        }
        for p in processes.iter_mut() {
            p.net_sent = 0;
            p.net_received = 0;
            if let Some(&(created, sent, received)) = self.values.get(&p.pid)
                && created == p.create_time
            {
                p.net_sent = sent;
                p.net_received = received;
            }
        }
        if advance {
            self.identities.clear();
            let proc_reserve = processes.len() + 32;
            if self.identities.capacity() > proc_reserve * 2 {
                self.identities.shrink_to(proc_reserve);
            }
            self.identities
                .extend(processes.iter().map(|p| (p.pid, p.create_time)));
            self.previous = Some(frame);
        }
    }
}

pub struct NetworkClient {
    poller: HostSnapshotPoller<Option<Arc<NetworkFrame>>>,
    rates: Rates,
}

impl NetworkClient {
    pub fn spawn() -> Self {
        let mut diagnostics = crate::diagnostics::Probe::default();
        Self::with_reader(move || {
            let (pid, frame) = crate::util::stage(
                "network snapshot request",
                crate::verified::global().call_with_pid(
                    crate::PIPE_NAME,
                    crate::protocol::NetworkSnapshotOp,
                    TIMEOUT,
                ),
            )
            .ok()??;
            if frame.is_none() {
                diagnostics.collect(pid);
            }
            frame
        })
    }

    fn with_reader(mut read: impl FnMut() -> Option<NetworkFrame> + Send + 'static) -> Self {
        Self {
            poller: HostSnapshotPoller::spawn_triggered("argus-network-client", move || {
                read().map(Arc::new)
            }),
            rates: Rates::default(),
        }
    }

    /// Called only by the sampler; this never performs IPC or waits for it.
    pub fn enrich(&mut self, snapshot: &mut Snapshot, interval: Duration) {
        if snapshot.process_network {
            self.rates = Rates::default();
            return;
        }
        self.poller.trigger();
        let frame = self
            .poller
            .poll_latest()
            .filter(|cached| cached.received.elapsed() <= interval * 2 + TIMEOUT)
            .and_then(|cached| cached.value.clone());
        if let Some(frame) = frame {
            self.rates.apply(frame, &mut snapshot.processes);
            snapshot.process_network = true;
        } else {
            self.rates = Rates::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::actions::Priority;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc;

    fn rule(id: &str) -> ProcessRule {
        ProcessRule {
            id: id.into(),
            name: "example.exe".into(),
            enabled: true,
            priority: Some(Priority::Idle),
            ..ProcessRule::default()
        }
    }

    fn target(pid: u32) -> Target {
        Target {
            pid,
            created: ProcessBirthMs::from_raw(10),
            name: "EXAMPLE.EXE".into(),
            path: None,
            threads: 1,
            cpu: 0.0,
            private_ws: 0,
        }
    }

    #[test]
    fn running_service_pid_enumeration_collects_shared_svchost_services_without_zero_pids() {
        let map = enum_running_service_pids();
        assert!(!map.contains_key(&0));
        for names in map.values() {
            assert!(!names.is_empty());
            assert!(names.iter().all(|n| !n.is_empty()));
        }
    }

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "worker did not finish");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn rules_run_here_while_the_service_is_outdated() {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        let name = crate::pipe::tests::name();
        // Answers the rule's request (dropped) and the Ping after it; a third
        // request would find no listener and fail.
        let server = crate::pipe::tests::dropping_server(&name, crate::PROTOCOL - 1, 2);
        let service = std::process::id();
        let handle = Arc::new(Handle(
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, service) }.unwrap(),
        ));
        let mut executor = ServiceExecutor {
            elevated: false,
            pipe: Box::leak(name.into_boxed_str()),
            route: Ok(Some((service, handle))),
            outdated: None,
        };
        // No action: applying it here changes nothing, and succeeds.
        let rule = ProcessRule {
            priority: None,
            ..rule("noop")
        };
        executor
            .apply(&rule, service, ProcessBirthMs::KERNEL_BOOT)
            .unwrap();
        assert_eq!(server.join().unwrap(), ["ApplyRule", "Ping"]);
        assert!(executor.route.as_ref().unwrap().is_none());
        assert_eq!(executor.outdated, Some(service));
        executor
            .apply(&rule, service, ProcessBirthMs::KERNEL_BOOT)
            .unwrap();
    }

    struct FakeExecutor {
        backend: Arc<AtomicU64>,
        calls: mpsc::Sender<(String, u32)>,
        gate: Option<mpsc::Receiver<()>>,
    }
    impl Executor for FakeExecutor {
        fn refresh(&mut self) -> u64 {
            self.backend.load(Ordering::Relaxed)
        }
        fn apply(
            &mut self,
            rule: &ProcessRule,
            pid: u32,
            _: ProcessBirthMs,
        ) -> Result<(), ActionError> {
            self.calls.send((rule.id.clone(), pid)).unwrap();
            if let Some(gate) = self.gate.take() {
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            if self.backend.load(Ordering::Relaxed) == 0 {
                Err(ActionError::AccessDenied)
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn slow_rule_never_locks_settings_and_obsolete_samples_are_replaced() {
        let (tx, calls) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let runner = Arc::new(RuleRunner::with_executor(FakeExecutor {
            backend: Arc::new(AtomicU64::new(1)),
            calls: tx,
            gate: Some(gate),
        }));
        runner.set_rules(vec![rule("old")]);
        runner.submit(vec![target(101), target(102)]);
        assert_eq!(
            calls.recv_timeout(Duration::from_secs(5)).unwrap(),
            ("old".into(), 101)
        );
        let (done, changed) = mpsc::channel();
        let setter = {
            let runner = runner.clone();
            std::thread::spawn(move || {
                runner.submit(vec![target(203)]);
                runner.submit(vec![target(204)]);
                runner.set_rules(vec![rule("new")]);
                assert!(runner.stats().is_empty());
                done.send(()).unwrap();
            })
        };
        let responsive = changed.recv_timeout(Duration::from_secs(2)).is_ok();
        release.send(()).unwrap();
        assert!(responsive, "settings waited for an in-flight service call");
        setter.join().unwrap();
        assert_eq!(
            calls.recv_timeout(Duration::from_secs(5)).unwrap(),
            ("new".into(), 204)
        );
        wait_for(|| runner.stats().get("new").is_some_and(|s| s.applied == 1));
        assert!(calls.try_recv().is_err());
        assert!(!runner.stats().contains_key("old"));
    }

    #[test]
    fn rules_run_once_and_retry_when_the_service_backend_changes() {
        let (tx, calls) = mpsc::channel();
        let backend = Arc::new(AtomicU64::new(0));
        let runner = RuleRunner::with_executor(FakeExecutor {
            backend: backend.clone(),
            calls: tx,
            gate: None,
        });
        runner.set_rules(vec![rule("one")]);
        runner.submit(vec![target(101)]);
        calls.recv_timeout(Duration::from_secs(5)).unwrap();
        wait_for(|| runner.stats().get("one").is_some_and(|s| s.denied == 1));
        runner.submit(vec![target(101)]);
        // A backend change rechecks the same live instance, replacing the old
        // permission-denied count instead of counting it twice.
        backend.store(2, Ordering::Relaxed);
        runner.submit(vec![target(101)]);
        calls.recv_timeout(Duration::from_secs(5)).unwrap();
        wait_for(|| {
            runner
                .stats()
                .get("one")
                .is_some_and(|s| s.applied == 1 && s.denied == 0)
        });
        runner.submit(vec![target(101)]);
        assert!(calls.recv_timeout(Duration::from_millis(50)).is_err());
    }

    fn process(pid: u32, created: i64) -> ProcessRow {
        ProcessRow {
            pid,
            create_time: ProcessBirthMs::from_raw(created),
            name: "example.exe".into(),
            gpu_dedicated: Some(0),
            gpu_shared: Some(0),
            threads: 1,
            handles: 1,
            session_id: 1,
            base_priority: 8,
            ..Default::default()
        }
    }

    fn frame(epoch: &str, seconds: u64, bytes: u64) -> Arc<NetworkFrame> {
        Arc::new(NetworkFrame {
            epoch: epoch.into(),
            elapsed_us: seconds * 1_000_000,
            counters: vec![(42, 1, 1, bytes, bytes * 2)],
        })
    }

    #[test]
    fn rates_use_source_time_and_prime_after_restarts_or_pid_reuse() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        rates.apply(frame("a", 1, 5000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("a", 2, 6000), &mut processes);
        assert_eq!(
            (processes[0].net_sent, processes[0].net_received),
            (1000, 2000)
        );
        // A fast UI refresh must neither count the same bytes twice nor flash 0.
        rates.apply(frame("a", 2, 6000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
        // Hidden windows sample every five seconds.
        rates.apply(frame("a", 7, 11000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
        processes[0].create_time = ProcessBirthMs::from_raw(20);
        rates.apply(frame("a", 7, 11000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("a", 8, 90000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("a", 9, 91000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
        rates.apply(frame("b", 1, 900000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(frame("b", 2, 901000), &mut processes);
        assert_eq!(processes[0].net_sent, 1000);
    }

    #[test]
    fn half_second_samples_compute_distinct_rates_and_clear_when_idle() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        for tick in 0..10 {
            rates.apply(
                Arc::new(NetworkFrame {
                    epoch: "half-second".into(),
                    elapsed_us: 1_000_000 + tick * 500_000,
                    counters: vec![(42, 1, 1, tick * tick * 250, tick * tick * 500)],
                }),
                &mut processes,
            );
            if tick >= 1 {
                assert_eq!(
                    (processes[0].net_sent, processes[0].net_received),
                    ((2 * tick - 1) * 500, (2 * tick - 1) * 1000),
                    "tick {tick}"
                );
            }
        }
        for tick in 10..14 {
            rates.apply(
                Arc::new(NetworkFrame {
                    epoch: "half-second".into(),
                    elapsed_us: 1_000_000 + tick * 500_000,
                    counters: vec![(42, 1, 1, 20250, 40500)],
                }),
                &mut processes,
            );
            assert_eq!((processes[0].net_sent, processes[0].net_received), (0, 0));
        }
    }

    #[test]
    fn fast_network_frames_tolerate_clock_jitter_and_clear_on_new_epoch() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        let sample = |epoch: &str, us, bytes| {
            Arc::new(NetworkFrame {
                epoch: epoch.into(),
                elapsed_us: us,
                counters: vec![(42, 1, 0, bytes, bytes * 2)],
            })
        };
        rates.apply(sample("a", 1_000_000, 0), &mut processes);
        rates.apply(sample("a", 1_500_000, 500_000), &mut processes);
        rates.apply(sample("a", 1_999_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 1_000_000);
        rates.apply(sample("a", 1_999_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 1_000_000);
        rates.apply(sample("a", 2_200_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 1_000_000);
        rates.apply(sample("a", 2_500_000, 999_000), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
        rates.apply(sample("b", 10, 0), &mut processes);
        assert_eq!(processes[0].net_sent, 0);
    }

    #[test]
    fn newly_active_process_counters_start_from_zero() {
        let mut rates = Rates::default();
        let mut processes = vec![process(42, 10)];
        rates.apply(
            Arc::new(NetworkFrame {
                epoch: "a".into(),
                elapsed_us: 1_000_000,
                counters: vec![],
            }),
            &mut processes,
        );
        rates.apply(
            Arc::new(NetworkFrame {
                epoch: "a".into(),
                elapsed_us: 2_000_000,
                counters: vec![(42, 1, 2_000_000, 1000, 2000)],
            }),
            &mut processes,
        );
        assert_eq!(
            (processes[0].net_sent, processes[0].net_received),
            (1000, 2000)
        );
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            seq: 1,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: vec![process(42, 10)],
            sessions: Vec::new(),
            leaks: Vec::new(),
            process_network: false,
        }
    }

    #[test]
    fn network_reads_do_not_block_sampling_and_stale_frames_are_hidden() {
        let (started, entered) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut gate = Some(gate);
        let available = Arc::new(AtomicBool::new(true));
        let flag = available.clone();
        let mut client = NetworkClient::with_reader(move || {
            if let Some(gate) = gate.take() {
                started.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            flag.load(Ordering::Relaxed)
                .then(|| (*frame("a", 1, 5000)).clone())
        });
        client.enrich(&mut snapshot(), Duration::from_secs(1));
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let start = Instant::now();
        for _ in 0..100 {
            client.enrich(&mut snapshot(), Duration::from_secs(1));
        }
        release.send(()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
        wait_for(|| {
            client
                .poller
                .cache()
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|c| c.value.is_some())
        });
        let mut s = snapshot();
        client.enrich(&mut s, Duration::from_secs(1));
        assert!(s.process_network);
        available.store(false, Ordering::Relaxed);
        client.enrich(&mut snapshot(), Duration::from_secs(1));
        wait_for(|| {
            client
                .poller
                .cache()
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|c| c.value.is_none())
        });
        // A concurrent cache write may make try_lock retain the previous frame
        // for one sample. Wait for the sampler to observe the completed read.
        wait_for(|| {
            let mut s = snapshot();
            client.enrich(&mut s, Duration::from_secs(1));
            !s.process_network
        });
        // A wedged server also expires without waiting for its I/O timeout.
        let stale = crate::poller::CachedSnapshot {
            value: Some(frame("a", 1, 50)),
            received: Instant::now() - Duration::from_secs(20),
        };
        *client.poller.last_mut() = Some(stale.clone());
        let cache = client.poller.cache().clone();
        let mut guard = cache.lock().unwrap();
        *guard = Some(stale);
        let mut s = snapshot();
        client.enrich(&mut s, Duration::from_secs(5));
        assert!(!s.process_network);
        drop(guard);
    }
}
