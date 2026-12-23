//! Placeholder for memory timing sampling in the public source tree.
//!
//! The hardware reader crate is kept private for now; reports stay unavailable.

use argus_core::hardware::memory_timing::MemoryTimingReport;

pub struct MemoryTimingMonitor;

impl MemoryTimingMonitor {
    pub fn new() -> Self {
        Self
    }

    pub fn snapshot(&self) -> MemoryTimingReport {
        MemoryTimingReport::default()
    }
}

impl Default for MemoryTimingMonitor {
    fn default() -> Self {
        Self::new()
    }
}

/// Reads memory timing data through the running privileged service.
pub fn memory_timing() -> MemoryTimingReport {
    MemoryTimingReport::default()
}

/// Reads memory timing data in an already-elevated host process.
pub fn memory_timing_local() -> MemoryTimingReport {
    MemoryTimingReport::default()
}
