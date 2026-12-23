//! Service-owned DPC/ISR kernel ETW latency monitor singleton.
//!
//! Managed inside `ArgusXPrivileged` so standard-user GUI clients get full
//! kernel DPC/ISR latency monitoring without elevating the GUI. When background
//! mode is off, an idle watchdog stops the ETW session if no client polls for
//! 60 seconds.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use argus_core::actions::ActionError;
use argus_core::dpc::{
    DpcModule, DpcMonitor, DpcSnapshot, DpcThresholds, SERVICE_SESSION_NAME, StartError,
};

pub const IDLE_AUTO_STOP: Duration = Duration::from_secs(60);
const WATCHDOG_TICK: Duration = Duration::from_secs(5);

struct State {
    monitor: Option<DpcMonitor>,
    thresholds: DpcThresholds,
    background: bool,
    last_poll: Instant,
    stop: bool,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub(crate) struct ServiceDpcMonitor {
    shared: Shared,
    watchdog: Option<JoinHandle<()>>,
    enabled: bool,
}

impl ServiceDpcMonitor {
    pub fn spawn() -> Self {
        let shared = Arc::new((
            Mutex::new(State {
                monitor: None,
                thresholds: DpcThresholds::default(),
                background: false,
                last_poll: Instant::now(),
                stop: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let watchdog = std::thread::Builder::new()
            .name("argus-service-dpc-idle".into())
            .spawn(move || {
                loop {
                    let mut guard = worker_shared.0.lock().unwrap_or_else(|e| e.into_inner());
                    while !guard.stop && (guard.monitor.is_none() || guard.background) {
                        guard = worker_shared
                            .1
                            .wait(guard)
                            .unwrap_or_else(|e| e.into_inner());
                    }
                    if guard.stop {
                        return;
                    }
                    let (mut guard, _) = worker_shared
                        .1
                        .wait_timeout(guard, WATCHDOG_TICK)
                        .unwrap_or_else(|e| e.into_inner());
                    if guard.stop {
                        return;
                    }
                    if guard.monitor.is_some()
                        && !guard.background
                        && guard.last_poll.elapsed() >= IDLE_AUTO_STOP
                    {
                        // Drop outside the lock so ETW teardown never stalls IPC workers.
                        let stale = guard.monitor.take();
                        drop(guard);
                        drop(stale);
                    }
                }
            })
            .ok();
        Self {
            shared,
            watchdog,
            enabled: true,
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            shared: Arc::new((
                Mutex::new(State {
                    monitor: None,
                    thresholds: DpcThresholds::default(),
                    background: false,
                    last_poll: Instant::now(),
                    stop: false,
                }),
                Condvar::new(),
            )),
            watchdog: None,
            enabled: false,
        }
    }

    pub fn start(
        &self,
        mut thresholds: DpcThresholds,
        background: bool,
    ) -> Result<(), ActionError> {
        thresholds.normalize();
        if !self.enabled {
            return Err(ActionError::Os("DPC service monitor disabled".into()));
        }
        let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.thresholds = thresholds;
        guard.background = background;
        guard.last_poll = Instant::now();
        if let Some(monitor) = guard.monitor.as_ref()
            && monitor.is_active()
        {
            monitor.set_thresholds(thresholds);
            self.shared.1.notify_all();
            return Ok(());
        }
        guard.monitor = None;
        drop(guard);

        let monitor = DpcMonitor::start(SERVICE_SESSION_NAME).map_err(|err| match err {
            StartError::NotElevated => ActionError::AccessDenied,
            StartError::Failed => ActionError::Os("DPC ETW session failed to start".into()),
        })?;
        monitor.set_thresholds(thresholds);

        let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        if guard.stop {
            drop(guard);
            drop(monitor);
            return Err(ActionError::NotFound);
        }
        guard.last_poll = Instant::now();
        guard.monitor = Some(monitor);
        self.shared.1.notify_all();
        Ok(())
    }

    pub fn stop(&self) {
        let existing = {
            let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.background = false;
            guard.monitor.take()
        };
        self.shared.1.notify_all();
        drop(existing);
    }

    pub fn set_thresholds(&self, mut thresholds: DpcThresholds) {
        thresholds.normalize();
        let guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(monitor) = guard.monitor.as_ref() {
            monitor.set_thresholds(thresholds);
        }
        drop(guard);
        let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.thresholds = thresholds;
    }

    pub fn clear_events(&self) {
        let guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(monitor) = guard.monitor.as_ref() {
            monitor.clear_events();
        }
    }

    pub fn poll(&self) -> Result<DpcSnapshot, ActionError> {
        let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_poll = Instant::now();
        let Some(monitor) = guard.monitor.as_mut() else {
            return Err(ActionError::NotFound);
        };
        if !monitor.is_active() {
            let dead = guard.monitor.take();
            drop(guard);
            drop(dead);
            return Err(ActionError::Os("DPC ETW consumer stopped".into()));
        }
        Ok(monitor.poll())
    }

    pub fn modules(&self) -> Result<Vec<DpcModule>, ActionError> {
        let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_poll = Instant::now();
        let Some(monitor) = guard.monitor.as_mut() else {
            return Err(ActionError::NotFound);
        };
        Ok(monitor.modules())
    }
}

impl Drop for ServiceDpcMonitor {
    fn drop(&mut self) {
        let existing = {
            let mut guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.stop = true;
            guard.monitor.take()
        };
        self.shared.1.notify_all();
        drop(existing);
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
    }
}
