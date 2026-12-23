//! The Shell may stop pumping messages. Keep one latest tray state on a
//! dedicated worker so neither sampling nor the interface waits for Explorer.
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub(super) struct Update {
    pub title: String,
    pub badge: bool,
    pub generation: u64,
    pub closed: bool,
    /// What the icon shows (`tray_icon`).
    pub look: crate::settings::TrayIcon,
    /// Whether the icon shows (`tray_visible`).
    pub visible: bool,
    /// The latest CPU load in percent, for a live icon.
    pub load: Option<u8>,
    /// The recent loads, oldest first, ending with `load`: the columns of the
    /// live icon that shows them.
    pub recent: [Option<u8>; super::tray_icon::RECENT],
    /// The taskbar is light (`SystemUsesLightTheme`).
    pub light: bool,
    /// The system tooltip shows on hover.
    pub tip: bool,
    /// The latest notification from the icon; the icon shows each one once.
    pub notification: Option<Notification>,
}

/// A Windows notification from the tray icon (`NIF_INFO`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Notification {
    /// Counts up from 1: a notification the icon has shown is not shown again
    /// when the state is written for something else.
    pub number: u64,
    pub title: String,
    pub text: String,
}

struct State {
    update: Update,
    revision: u64,
    /// True once `write` accepted `revision` without a newer change queued.
    synced: bool,
    done: bool,
}

pub(super) struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Worker {
    pub fn spawn(
        initial: Update,
        mut write: impl FnMut(Update) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new((
            Mutex::new(State {
                update: initial,
                revision: 1,
                synced: false,
                done: false,
            }),
            Condvar::new(),
        ));
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("argus-tray".into())
            .spawn(move || {
                let mut applied = 0;
                loop {
                    let mut state = worker.0.lock().unwrap();
                    while !state.update.closed && state.revision == applied {
                        state = worker.1.wait(state).unwrap();
                    }
                    applied = state.revision;
                    let update = state.update.clone();
                    let closed = update.closed;
                    drop(state);
                    let ok = write(update);
                    if closed {
                        break;
                    }
                    let mut state = worker.0.lock().unwrap();
                    if state.revision == applied {
                        state.synced = ok;
                    }
                }
                drop(write);
                worker.0.lock().unwrap().done = true;
                worker.1.notify_all();
            })?;
        Ok(Self { shared })
    }

    pub fn title(&self, title: &str) {
        self.update(|state, synced| {
            // An unchanged reading still retries an Explorer endpoint that had failed.
            if state.title == title && synced {
                return false;
            }
            if state.title != title {
                state.title = title.to_owned();
            }
            true
        });
    }

    /// A new sample: the tooltip and the load a live icon shows. Skips waking
    /// the worker and calling `Shell_NotifyIconW` when the shell has already
    /// accepted an identical tooltip and visual icon state.
    pub fn reading(&self, title: &str, load: u8) {
        let mut state = self.shared.0.lock().unwrap();
        if state.update.closed {
            return;
        }
        let before_load = state.update.load;
        let before_recent = state.update.recent;

        let title_changed = state.update.title != title;
        if title_changed {
            state.update.title = title.to_owned();
        }
        state.update.load = Some(load);
        state.update.recent.rotate_left(1);
        *state.update.recent.last_mut().unwrap() = Some(load);

        let icon_changed = match state.update.look {
            crate::settings::TrayIcon::Logo => false,
            crate::settings::TrayIcon::Load => state.update.recent != before_recent,
            crate::settings::TrayIcon::Share | crate::settings::TrayIcon::Number => {
                state.update.load != before_load
            }
        };
        if title_changed || icon_changed || !state.synced {
            state.synced = false;
            state.revision = state.revision.wrapping_add(1);
            self.shared.1.notify_one();
        }
    }

    /// The icon's look and whether the system tooltip shows.
    pub fn style(&self, look: crate::settings::TrayIcon, tip: bool) {
        self.update(|state, _| {
            if state.look == look && state.tip == tip {
                return false;
            }
            state.look = look;
            state.tip = tip;
            true
        });
    }

    /// Whether the icon shows at all.
    pub fn visible(&self, visible: bool) {
        self.update(|state, _| {
            if state.visible == visible {
                return false;
            }
            state.visible = visible;
            true
        });
    }

    /// The taskbar's theme, which a live icon's glyph follows.
    pub fn taskbar(&self, light: bool) {
        self.update(|state, _| {
            if state.light == light {
                return false;
            }
            state.light = light;
            true
        });
    }

    /// Shows a Windows notification from the icon, once.
    pub fn notify(&self, title: &str, text: &str) {
        self.update(|state, _| {
            let number = state.notification.as_ref().map_or(0, |n| n.number) + 1;
            state.notification = Some(Notification {
                number,
                title: title.to_owned(),
                text: text.to_owned(),
            });
            true
        });
    }

    pub fn badge(&self, badge: bool) {
        self.update(|state, _| {
            if state.badge == badge {
                return false;
            }
            state.badge = badge;
            true
        });
    }

    pub fn recreate(&self) {
        self.update(|state, _| {
            state.generation = state.generation.wrapping_add(1);
            true
        });
    }

    fn update(&self, update: impl FnOnce(&mut Update, bool) -> bool) {
        let mut state = self.shared.0.lock().unwrap();
        if state.update.closed {
            return;
        }
        let synced = state.synced;
        if !update(&mut state.update, synced) {
            return;
        }
        state.synced = false;
        state.revision = state.revision.wrapping_add(1);
        self.shared.1.notify_one();
    }

    pub fn shutdown(&self, budget: Duration) {
        let until = Instant::now() + budget;
        let mut state = self.shared.0.lock().unwrap();
        state.update.closed = true;
        self.shared.1.notify_all();
        while !state.done && Instant::now() < until {
            state = self
                .shared
                .1
                .wait_timeout(state, until.saturating_duration_since(Instant::now()))
                .unwrap()
                .0;
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown(Duration::ZERO);
    }
}

#[cfg(test)]
mod tests {
    use super::{Update, Worker};
    use crate::settings::TrayIcon;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    fn initial() -> Update {
        Update {
            title: "initial".into(),
            ..Update::default()
        }
    }

    #[test]
    fn a_hung_shell_does_not_block_updates_and_only_the_latest_state_is_sent() {
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (seen, results) = mpsc::channel();
        let mut first = true;
        let worker = Worker::spawn(initial(), move |update| {
            if first {
                first = false;
                entered.send(()).unwrap();
                let _ = gate.recv_timeout(Duration::from_secs(3));
            }
            seen.send(update).unwrap();
            true
        })
        .unwrap();
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        let started = Instant::now();
        for i in 0..20_000 {
            worker.title(&i.to_string());
        }
        for load in 0..=100 {
            worker.reading("19999", load);
        }
        worker.style(TrayIcon::Number, true);
        worker.taskbar(true);
        worker.badge(true);
        worker.notify("first", "text");
        worker.notify("second", "text");
        worker.recreate();
        assert!(started.elapsed() < Duration::from_millis(200));
        release.send(()).unwrap();
        assert_eq!(
            results.recv_timeout(Duration::from_secs(2)).unwrap().title,
            "initial"
        );
        let last = results.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(last.title, "19999");
        assert!(last.badge && last.generation == 1);
        assert_eq!(last.load, Some(100));
        // Readings sent while the shell was busy still reach the columns.
        assert_eq!(last.recent, [95, 96, 97, 98, 99, 100].map(Some));
        assert!(last.look == TrayIcon::Number && last.tip && last.light);
        // Only the latest notification is left to show.
        let notification = last.notification.expect("a notification");
        assert_eq!(
            (notification.number, notification.title.as_str()),
            (2, "second")
        );
        worker.shutdown(Duration::from_secs(1));
        assert!(results.recv_timeout(Duration::from_secs(2)).unwrap().closed);
    }

    #[test]
    fn shutdown_has_a_deadline_while_the_shell_is_unresponsive() {
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut first = true;
        let worker = Worker::spawn(initial(), move |_| {
            if first {
                first = false;
                entered.send(()).unwrap();
                let _ = gate.recv_timeout(Duration::from_secs(3));
            }
            true
        })
        .unwrap();
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        let started = Instant::now();
        worker.shutdown(Duration::from_millis(20));
        assert!(started.elapsed() < Duration::from_millis(200));
        release.send(()).unwrap();
        worker.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn a_still_icon_does_not_repaint_without_a_new_sample() {
        let (seen, frames) = mpsc::channel();
        let worker = Worker::spawn(
            Update {
                look: TrayIcon::Load,
                load: Some(100),
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update.load);
                }
                true
            },
        )
        .unwrap();
        frames.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(frames.recv_timeout(Duration::from_millis(200)).is_err());
        worker.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn unchanged_background_readings_skip_shell_writes_unless_retrying_a_failure() {
        let (seen, writes) = mpsc::channel();
        let accept = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shell_ok = accept.clone();
        let worker = Worker::spawn(
            Update {
                title: "ArgusX\nCPU 2% · Mem 45%".into(),
                look: TrayIcon::Logo,
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update.title.clone());
                }
                shell_ok.load(std::sync::atomic::Ordering::Relaxed)
            },
        )
        .unwrap();
        // Initial write fails (`accept == false`), so an unchanged reading retries.
        assert_eq!(
            writes.recv_timeout(Duration::from_secs(2)).unwrap(),
            "ArgusX\nCPU 2% · Mem 45%"
        );
        accept.store(true, std::sync::atomic::Ordering::Relaxed);
        worker.reading("ArgusX\nCPU 2% · Mem 45%", 2);
        assert_eq!(
            writes.recv_timeout(Duration::from_secs(2)).unwrap(),
            "ArgusX\nCPU 2% · Mem 45%"
        );
        // Give the worker loop a moment to record `synced = true`, then verify
        // identical Logo readings (even with varying CPU) do not wake it.
        std::thread::sleep(Duration::from_millis(20));
        for cpu in [2, 5, 12] {
            worker.reading("ArgusX\nCPU 2% · Mem 45%", cpu);
        }
        worker.title("ArgusX\nCPU 2% · Mem 45%");
        assert!(writes.recv_timeout(Duration::from_millis(120)).is_err());
        // Changing the tooltip wakes it immediately.
        worker.reading("ArgusX\nCPU 3% · Mem 45%", 3);
        assert_eq!(
            writes.recv_timeout(Duration::from_secs(2)).unwrap(),
            "ArgusX\nCPU 3% · Mem 45%"
        );
        worker.shutdown(Duration::from_secs(1));
    }
}
