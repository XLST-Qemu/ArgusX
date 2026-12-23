//! Bounded background drivers for the blocking Windows queries that the
//! hardware tracker uses. A provider that stalls keeps the sampler on time
//! with its previous readings until it answers or the readings expire.
#![cfg(windows)]

use std::sync::Arc;
use std::time::Instant;

use crate::bounded_worker::{BoundedWorker, SampleOutcome};

use super::CpuInfo;
use super::disk::{DiskStats, DiskTracker};
use super::sensors::{SensorSample, Sensors};

pub(crate) struct BackgroundDisks {
    worker: Option<BoundedWorker<(), Vec<DiskStats>>>,
    last: Vec<DiskStats>,
}

impl BackgroundDisks {
    pub fn new() -> Self {
        let mut worker = BoundedWorker::spawn(
            "argus-disks",
            "disks",
            || Some(DiskTracker::new()),
            |tracker, ()| SampleOutcome::keep(Some(tracker.sample())),
        );
        // Disk discovery can block on a sleeping USB device; let startup pass
        // and deliver the inventory once the worker has it.
        if let Some(worker) = &mut worker {
            worker.defer_init();
        }
        Self {
            worker,
            last: Vec::new(),
        }
    }

    pub fn sample(&mut self) -> Vec<DiskStats> {
        let Some(worker) = &mut self.worker else {
            return Vec::new();
        };
        let started = Instant::now();
        worker.start_poll(());
        if let Some(reading) = worker.finish_poll(started, || ()) {
            self.last = reading.value.clone();
        }
        self.last.clone()
    }
}

pub(crate) struct BackgroundSensors {
    worker: Option<BoundedWorker<(), SensorSample>>,
    last: SensorSample,
}

impl BackgroundSensors {
    pub fn new(cpu: Arc<CpuInfo>) -> Self {
        Self {
            worker: Self::spawn(cpu),
            last: SensorSample::default(),
        }
    }

    fn spawn(cpu: Arc<CpuInfo>) -> Option<BoundedWorker<(), SensorSample>> {
        BoundedWorker::spawn(
            "argus-cpu-sensors",
            "cpu-sensors",
            || Some(Sensors::new(cpu)),
            |sensors, ()| SampleOutcome::keep(Some(sensors.sample())),
        )
    }

    /// The logical processor set changed: rebuild the counters on a fresh
    /// worker. The old one exits on its own after any in-flight read.
    pub fn restart(&mut self, cpu: Arc<CpuInfo>) {
        self.worker = Self::spawn(cpu);
        self.last = SensorSample::default();
    }

    pub fn sample(&mut self) -> SensorSample {
        let Some(worker) = &mut self.worker else {
            return SensorSample::default();
        };
        let started = Instant::now();
        worker.start_poll(());
        if let Some(reading) = worker.finish_poll(started, || ()) {
            self.last = reading.value.clone();
        }
        self.last.clone()
    }
}
