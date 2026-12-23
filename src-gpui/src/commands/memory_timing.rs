use argus_core::hardware::memory_timing::{MemoryTimingReport, STATUS_SERVICE_UNAVAILABLE};

use crate::native_runtime::Host;

/// Reads the memory timing report from the privileged service; when the host
/// itself is elevated and the service is unavailable, samples locally.
pub fn memory_timing(host: &Host) -> MemoryTimingReport {
    let report = argus_service::memory_timing();
    if report.status == STATUS_SERVICE_UNAVAILABLE && host.app().elevated {
        argus_service::memory_timing_local()
    } else {
        report
    }
}
