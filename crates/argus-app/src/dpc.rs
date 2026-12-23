//! Application-side DPC/ISR latency session coordinator.
//!
//! Routes DPC monitoring to a local [`DpcMonitor`] when the GUI runs elevated,
//! or through [`PrivilegeRouter`] to `ArgusXPrivileged` when running as a
//! standard user.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use argus_core::actions::ActionError;
use argus_core::dpc::{
    DpcModule, DpcMonitor, DpcSnapshot, DpcThresholds, SESSION_PREFIX, StartError,
};
use serde::{Deserialize, Serialize};

use crate::ports::{PrivilegeRouter, PrivilegedOperation, PrivilegedReply, PrivilegedRoute};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DpcSessionState {
    Running,
    Starting,
    Stopped,
    NotElevated,
    ServiceOutdated,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcPoll {
    pub state: DpcSessionState,
    #[serde(flatten)]
    pub snapshot: DpcSnapshot,
}

impl DpcPoll {
    pub fn empty(state: DpcSessionState) -> Self {
        Self {
            state,
            snapshot: DpcSnapshot::empty(),
        }
    }
}

struct LocalSlot {
    monitor: Option<DpcMonitor>,
    state: DpcSessionState,
}

pub struct DpcSession {
    session_name: String,
    elevated: bool,
    window_active: AtomicBool,
    user_paused: AtomicBool,
    slot: Mutex<LocalSlot>,
}

impl DpcSession {
    pub fn new(identifier: &str, elevated: bool) -> Self {
        Self {
            session_name: format!("{SESSION_PREFIX} ({identifier})"),
            elevated,
            window_active: AtomicBool::new(true),
            user_paused: AtomicBool::new(false),
            slot: Mutex::new(LocalSlot {
                monitor: None,
                state: DpcSessionState::Stopped,
            }),
        }
    }

    pub fn is_user_paused(&self) -> bool {
        self.user_paused.load(Ordering::Acquire)
    }

    pub fn start(
        &self,
        router: &dyn PrivilegeRouter,
        thresholds: DpcThresholds,
        background: bool,
    ) -> DpcSessionState {
        self.user_paused.store(false, Ordering::Release);
        let keep_alive = background || self.window_active.load(Ordering::Acquire);
        self.ensure_running(router, thresholds, keep_alive)
    }

    fn ensure_running(
        &self,
        router: &dyn PrivilegeRouter,
        mut thresholds: DpcThresholds,
        keep_alive: bool,
    ) -> DpcSessionState {
        thresholds.normalize();
        if self.elevated {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(monitor) = slot.monitor.as_ref()
                && monitor.is_active()
            {
                monitor.set_thresholds(thresholds);
                slot.state = DpcSessionState::Running;
                return DpcSessionState::Running;
            }
            slot.monitor = None;
            match DpcMonitor::start(&self.session_name) {
                Ok(monitor) => {
                    monitor.set_thresholds(thresholds);
                    slot.monitor = Some(monitor);
                    slot.state = DpcSessionState::Running;
                    DpcSessionState::Running
                }
                Err(StartError::NotElevated) => {
                    slot.state = DpcSessionState::NotElevated;
                    DpcSessionState::NotElevated
                }
                Err(StartError::Failed) => {
                    slot.state = DpcSessionState::Unavailable;
                    DpcSessionState::Unavailable
                }
            }
        } else {
            match router.route(&PrivilegedOperation::DpcStart {
                thresholds,
                background: keep_alive,
            }) {
                Ok(PrivilegedRoute::Replied(reply)) => match *reply {
                    PrivilegedReply::Done => DpcSessionState::Running,
                    PrivilegedReply::Error(ActionError::AccessDenied) => {
                        DpcSessionState::NotElevated
                    }
                    _ => DpcSessionState::Unavailable,
                },
                Ok(PrivilegedRoute::Absent) => DpcSessionState::NotElevated,
                Ok(PrivilegedRoute::Outdated) => DpcSessionState::ServiceOutdated,
                Err(_) => DpcSessionState::Unavailable,
            }
        }
    }

    /// Suspends the ETW trace (e.g. when hidden/minimized with `dpc_background == false`)
    /// without marking the session as manually paused by the user.
    pub fn suspend(&self, router: &dyn PrivilegeRouter) {
        if self.elevated {
            let existing = {
                let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
                slot.state = DpcSessionState::Stopped;
                slot.monitor.take()
            };
            drop(existing);
        } else {
            let _ = router.route(&PrivilegedOperation::DpcStop);
        }
    }

    pub fn stop(&self, router: &dyn PrivilegeRouter) {
        self.user_paused.store(true, Ordering::Release);
        self.suspend(router);
    }

    /// Updates main-window active/visible state: suspends ETW when hidden/minimized
    /// and `background == false`, and resumes ETW immediately when visible again
    /// (unless manually paused by the user).
    pub fn set_window_active(
        &self,
        router: &dyn PrivilegeRouter,
        thresholds: DpcThresholds,
        background: bool,
        active: bool,
    ) -> Option<DpcSessionState> {
        self.window_active.store(active, Ordering::Release);
        if active {
            if self.user_paused.load(Ordering::Acquire) {
                None
            } else {
                Some(self.ensure_running(router, thresholds, true))
            }
        } else {
            if !background {
                self.suspend(router);
            }
            None
        }
    }

    /// Applies a change to the `dpc_background` setting.
    pub fn sync_background(
        &self,
        router: &dyn PrivilegeRouter,
        thresholds: DpcThresholds,
        background: bool,
    ) {
        if background {
            self.user_paused.store(false, Ordering::Release);
            let _ = self.ensure_running(router, thresholds, true);
        } else if !self.window_active.load(Ordering::Acquire) {
            self.suspend(router);
        } else if !self.user_paused.load(Ordering::Acquire) && !self.elevated {
            let _ = self.ensure_running(router, thresholds, true);
        }
    }

    pub fn set_thresholds(&self, router: &dyn PrivilegeRouter, mut thresholds: DpcThresholds) {
        thresholds.normalize();
        if self.elevated {
            let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(monitor) = slot.monitor.as_ref() {
                monitor.set_thresholds(thresholds);
            }
        } else {
            let _ = router.route(&PrivilegedOperation::DpcSetThresholds { thresholds });
        }
    }

    pub fn clear_events(&self, router: &dyn PrivilegeRouter) {
        if self.elevated {
            let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(monitor) = slot.monitor.as_ref() {
                monitor.clear_events();
            }
        } else {
            let _ = router.route(&PrivilegedOperation::DpcClearEvents);
        }
    }

    pub fn poll(
        &self,
        router: &dyn PrivilegeRouter,
        mut thresholds: DpcThresholds,
        background: bool,
    ) -> DpcPoll {
        thresholds.normalize();
        if self.elevated {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if slot.monitor.is_none() {
                if slot.state != DpcSessionState::Stopped && slot.state != DpcSessionState::Running
                {
                    return DpcPoll::empty(slot.state);
                }
                match DpcMonitor::start(&self.session_name) {
                    Ok(monitor) => {
                        monitor.set_thresholds(thresholds);
                        slot.monitor = Some(monitor);
                        slot.state = DpcSessionState::Running;
                    }
                    Err(StartError::NotElevated) => {
                        slot.state = DpcSessionState::NotElevated;
                        return DpcPoll::empty(DpcSessionState::NotElevated);
                    }
                    Err(StartError::Failed) => {
                        slot.state = DpcSessionState::Unavailable;
                        return DpcPoll::empty(DpcSessionState::Unavailable);
                    }
                }
            }
            if !slot.monitor.as_ref().is_some_and(DpcMonitor::is_active) {
                slot.monitor = None;
                slot.state = DpcSessionState::Unavailable;
                return DpcPoll::empty(DpcSessionState::Unavailable);
            }
            let Some(monitor) = slot.monitor.as_mut() else {
                return DpcPoll::empty(DpcSessionState::Unavailable);
            };
            monitor.set_thresholds(thresholds);
            DpcPoll {
                state: DpcSessionState::Running,
                snapshot: monitor.poll(),
            }
        } else {
            match router.route(&PrivilegedOperation::DpcPoll) {
                Ok(PrivilegedRoute::Replied(reply)) => match *reply {
                    PrivilegedReply::DpcSnapshot(snapshot) => DpcPoll {
                        state: DpcSessionState::Running,
                        snapshot: *snapshot,
                    },
                    // Service monitor not yet started (or auto-stopped on idle): start on demand.
                    PrivilegedReply::Error(ActionError::NotFound) => {
                        let keep_alive = background || self.window_active.load(Ordering::Acquire);
                        let started = self.ensure_running(router, thresholds, keep_alive);
                        if started != DpcSessionState::Running {
                            return DpcPoll::empty(started);
                        }
                        match router.route(&PrivilegedOperation::DpcPoll) {
                            Ok(PrivilegedRoute::Replied(next)) => match *next {
                                PrivilegedReply::DpcSnapshot(snapshot) => DpcPoll {
                                    state: DpcSessionState::Running,
                                    snapshot: *snapshot,
                                },
                                _ => DpcPoll::empty(DpcSessionState::Starting),
                            },
                            _ => DpcPoll::empty(DpcSessionState::Unavailable),
                        }
                    }
                    PrivilegedReply::Error(ActionError::AccessDenied) => {
                        DpcPoll::empty(DpcSessionState::NotElevated)
                    }
                    _ => DpcPoll::empty(DpcSessionState::Unavailable),
                },
                Ok(PrivilegedRoute::Absent) => DpcPoll::empty(DpcSessionState::NotElevated),
                Ok(PrivilegedRoute::Outdated) => DpcPoll::empty(DpcSessionState::ServiceOutdated),
                Err(_) => DpcPoll::empty(DpcSessionState::Unavailable),
            }
        }
    }

    pub fn modules(&self, router: &dyn PrivilegeRouter) -> Vec<DpcModule> {
        if self.elevated {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            slot.monitor
                .as_mut()
                .map(DpcMonitor::modules)
                .unwrap_or_default()
        } else {
            match router.route(&PrivilegedOperation::DpcModules) {
                Ok(PrivilegedRoute::Replied(reply)) => match *reply {
                    PrivilegedReply::DpcModules(modules) => modules,
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        }
    }
}
