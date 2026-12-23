//! Pure VRAM / GPU memory calculations, UMA iGPU detection, health readings,
//! and per-adapter process filtering.

use argus_core::ProcessRow;
use argus_core::gpu_process::GpuEngineUsage;

/// 1 MiB threshold for listing a process by GPU memory residency alone.
pub const MIB_BYTES: u64 = 1024 * 1024;
/// Minimum process VRAM for the safe release action.
pub const RELEASE_MIN_BYTES: u64 = 32 * 1024 * 1024;
/// Default pressure alert threshold in percent (0 disables alerts).
pub const DEFAULT_ALERT_PERCENT: u32 = 85;
/// Maximum BIOS dedicated carve-out (512 MiB) still treated as UMA when the
/// shared system pool is at least 4x larger.
pub const UMA_CARVEOUT_MAX: u64 = 512 * 1024 * 1024;

/// Known high-VRAM programs (overlays, browsers, recorders).
const LEAKERS: [&str; 18] = [
    "discord",
    "chrome",
    "msedge",
    "firefox",
    "opera",
    "brave",
    "vivaldi",
    "obs64",
    "obs32",
    "streamlabs",
    "steam",
    "steamwebhelper",
    "epicgameslauncher",
    "battle.net",
    "zoom",
    "teams",
    "slack",
    "nvcontainer",
];

/// Critical system processes that must never expose a kill action.
const PROTECTED: [&str; 11] = [
    "system",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "services",
    "lsass",
    "winlogon",
    "dwm",
    "fontdrvhost",
    "sihost",
];

/// Computed adapter memory summary for either a discrete GPU or a unified/UMA iGPU.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VramSummary {
    pub unified: bool,
    pub used: u64,
    pub total: u64,
    pub dedicated_used: u64,
    pub shared_used: u64,
    pub available: u64,
    pub ratio: f64,
    pub percent: f64,
    pub health: u8,
}

/// Detects Unified Memory Architecture (UMA) integrated GPUs whose dedicated
/// segment is either 0 bytes or a small BIOS carve-out (<= 512 MiB) backed by
/// a shared pool at least 4x larger.
pub fn is_unified_memory(dedicated_total: u64, shared_total: u64) -> bool {
    dedicated_total == 0
        || (dedicated_total <= UMA_CARVEOUT_MAX
            && shared_total >= dedicated_total.saturating_mul(4))
}

/// Computes the effective VRAM usage, budget, clamped percentage, and health
/// reading for an adapter.
pub fn compute_vram_summary(
    dedicated_total: u64,
    shared_total: u64,
    dedicated_used: u64,
    shared_used: u64,
) -> VramSummary {
    let unified = is_unified_memory(dedicated_total, shared_total);
    let (used, total) = if unified {
        (
            dedicated_used.saturating_add(shared_used),
            dedicated_total.saturating_add(shared_total),
        )
    } else {
        (dedicated_used, dedicated_total)
    };
    let available = total.saturating_sub(used);
    let ratio = if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64).clamp(0.0, 1.0)
    };
    let percent = (ratio * 100.0).clamp(0.0, 100.0);
    let health = health_reading(ratio, available, total);
    VramSummary {
        unified,
        used,
        total,
        dedicated_used,
        shared_used,
        available,
        ratio,
        percent,
        health,
    }
}

/// Health level: `0` excellent, `1` high, `2` saturated.
pub fn health_reading(ratio: f64, available: u64, total: u64) -> u8 {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if ratio >= 0.85 {
        return 2;
    }
    if ratio >= 0.70 {
        return 1;
    }
    let reserved = if total == 0 {
        1.0
    } else {
        available as f64 / total as f64
    };
    if reserved < 0.15 {
        return 1;
    }
    0
}

/// Adapter memory split into process-held and unattributed parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VramBreakdown {
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub process_dedicated: u64,
    pub process_shared: u64,
    pub unattributed_dedicated: u64,
    pub unattributed_shared: u64,
}

/// Splits the adapter budget into process-held and unattributed memory.
/// Process sums are clamped to the driver-reported usage.
pub fn compute_breakdown(
    dedicated_total: u64,
    shared_total: u64,
    dedicated_used: u64,
    shared_used: u64,
    process_dedicated: u64,
    process_shared: u64,
) -> VramBreakdown {
    let unified = is_unified_memory(dedicated_total, shared_total);
    let (used, total) = if unified {
        (
            dedicated_used.saturating_add(shared_used),
            dedicated_total.saturating_add(shared_total),
        )
    } else {
        (dedicated_used, dedicated_total)
    };
    let pd = process_dedicated.min(dedicated_used);
    let ps = process_shared.min(shared_used);
    VramBreakdown {
        total,
        used,
        free: total.saturating_sub(used),
        process_dedicated: pd,
        process_shared: ps,
        unattributed_dedicated: dedicated_used.saturating_sub(pd),
        unattributed_shared: shared_used.saturating_sub(ps),
    }
}

/// Sums process dedicated and shared VRAM on one adapter.
pub fn sum_process_vram<'a>(
    processes: impl IntoIterator<Item = &'a ProcessRow>,
    adapter: &str,
) -> (u64, u64) {
    let mut dedicated = 0_u64;
    let mut shared = 0_u64;
    for process in processes {
        if let Some(device) = process
            .gpu_devices
            .iter()
            .find(|device| device.id.as_ref() == adapter)
        {
            dedicated = dedicated.saturating_add(device.dedicated.unwrap_or(0));
            shared = shared.saturating_add(device.shared.unwrap_or(0));
        }
    }
    (dedicated, shared)
}

/// A process whose working set may be trimmed by the safe release action.
pub fn is_release_candidate(total: u64, protected: bool, identity_ready: bool) -> bool {
    identity_ready && !protected && total >= RELEASE_MIN_BYTES
}

/// Whether `percent` has reached the configured alert threshold.
pub fn alert_triggered(percent: f64, threshold: u32) -> bool {
    threshold > 0 && percent.is_finite() && percent >= f64::from(threshold)
}

/// Whether a fired alert has dropped enough to fire again later.
pub fn alert_cleared(percent: f64, threshold: u32) -> bool {
    threshold == 0
        || (percent.is_finite() && percent < (f64::from(threshold) - 5.0).max(0.0))
}

/// Lowercased executable stem without `.exe`.
pub fn base_process_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

pub fn is_leaker(base_name: &str) -> bool {
    LEAKERS
        .iter()
        .any(|leaker| base_name == *leaker || base_name.starts_with(&format!("{leaker}.")))
}

/// Returns `true` when ending the process should be blocked on the VRAM page:
/// ArgusX itself, kernel/system PIDs, critical Windows subsystems, or `explorer.exe`.
pub fn is_protected_process(
    pid: u32,
    create_time: i64,
    base_name: &str,
    own_pid: u32,
    desktop_shell: Option<(u32, i64)>,
) -> bool {
    pid <= 4
        || pid == own_pid
        || base_name == "explorer"
        || desktop_shell
            .is_some_and(|(shell_pid, shell_ct)| pid == shell_pid && create_time == shell_ct)
        || PROTECTED.contains(&base_name)
        || base_name.starts_with("nvcontainer")
}

/// Adapter LUID associated with an engine entry (`luid` when explicit, else prefix before `:`).
pub fn engine_adapter_id(engine: &GpuEngineUsage) -> &str {
    engine
        .luid
        .as_deref()
        .unwrap_or_else(|| engine.id.split(':').next().unwrap_or(""))
}

/// Matched per-process VRAM & GPU utilization row for a specific adapter.
#[derive(Clone, Debug)]
pub struct VramProcessEntry<'a> {
    pub process: &'a ProcessRow,
    pub base_name: String,
    pub dedicated: u64,
    pub shared: u64,
    pub total: u64,
    pub util: f32,
    pub engine: String,
}

/// Extracts a process's VRAM/GPU row on `adapter` if it uses `>= 1 MiB` VRAM or
/// `>= 5%` GPU on that adapter (even when `gpu_devices` has no entry for `adapter`)
/// and matches `query_lower`.
pub fn match_process_for_adapter<'a>(
    process: &'a ProcessRow,
    adapter: &str,
    query_lower: &str,
) -> Option<VramProcessEntry<'a>> {
    let (dedicated, shared) = process
        .gpu_devices
        .iter()
        .find(|device| device.id.as_ref() == adapter)
        .map_or((0_u64, 0_u64), |device| {
            (device.dedicated.unwrap_or(0), device.shared.unwrap_or(0))
        });
    let total = dedicated.saturating_add(shared);

    let (util, engine) = process
        .gpu_engines
        .iter()
        .filter(|engine| engine_adapter_id(engine) == adapter && engine.util.is_finite())
        .map(|engine| (engine.util.clamp(0.0, 100.0), engine.name.to_string()))
        .fold((0.0_f32, String::new()), |best, next| {
            if next.0 > best.0 { next } else { best }
        });

    if total < MIB_BYTES && util < 5.0 {
        return None;
    }

    if !query_lower.is_empty() {
        let pid_text = process.pid.to_string();
        let matched = process.name.to_lowercase().contains(query_lower)
            || pid_text.contains(query_lower)
            || process
                .description
                .as_deref()
                .is_some_and(|desc| desc.to_lowercase().contains(query_lower))
            || process
                .path
                .as_deref()
                .is_some_and(|path| path.to_lowercase().contains(query_lower));
        if !matched {
            return None;
        }
    }

    Some(VramProcessEntry {
        process,
        base_name: base_process_name(&process.name),
        dedicated,
        shared,
        total,
        util,
        engine,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::gpu_process::ProcessGpuDevice;
    use std::sync::Arc;

    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;

    #[test]
    fn uma_igpu_carveout_and_zero_dedicated_never_trigger_false_exhaustion() {
        // 128 MiB BIOS carve-out + 16 GiB shared pool with 120 MiB dedicated used + 1.5 GiB shared used:
        // Previously showed 120 / 128 = 93.8% red saturated alarm; now uses unified budget!
        let uma_carveout = compute_vram_summary(128 * MIB, 16 * GIB, 120 * MIB, 1536 * MIB);
        assert!(uma_carveout.unified);
        assert_eq!(uma_carveout.total, 128 * MIB + 16 * GIB);
        assert_eq!(uma_carveout.used, 120 * MIB + 1536 * MIB);
        assert_eq!(uma_carveout.health, 0);
        assert!(uma_carveout.percent < 15.0);

        // 512 MiB BIOS carve-out + 8 GiB shared pool (shared == 16x dedicated >= 4x).
        let uma_512 = compute_vram_summary(512 * MIB, 8 * GIB, 500 * MIB, 512 * MIB);
        assert!(uma_512.unified);
        assert_eq!(uma_512.total, 512 * MIB + 8 * GIB);
        assert_eq!(uma_512.used, 1012 * MIB);
        assert_eq!(uma_512.health, 0);

        // 0 MiB dedicated + 8 GiB shared pool.
        let uma_zero = compute_vram_summary(0, 8 * GIB, 0, GIB);
        assert!(uma_zero.unified);
        assert_eq!(uma_zero.total, 8 * GIB);
        assert_eq!(uma_zero.used, GIB);
        assert_eq!(uma_zero.health, 0);
    }

    #[test]
    fn discrete_gpu_uses_dedicated_budget_and_clamps_overflow_percentages() {
        // 8 GiB discrete GPU with 16 GiB shared system RAM: NOT unified!
        let discrete_ok = compute_vram_summary(8 * GIB, 16 * GIB, 3 * GIB, 512 * MIB);
        assert!(!discrete_ok.unified);
        assert_eq!(discrete_ok.total, 8 * GIB);
        assert_eq!(discrete_ok.used, 3 * GIB);
        assert_eq!(discrete_ok.health, 0);

        // High (75%) and Saturated (90%) thresholds on discrete GPU.
        let discrete_high = compute_vram_summary(8 * GIB, 16 * GIB, 6 * GIB, 0);
        assert_eq!(discrete_high.health, 1);

        let discrete_sat = compute_vram_summary(8 * GIB, 16 * GIB, 7500 * MIB, 0);
        assert_eq!(discrete_sat.health, 2);

        // Driver transient reporting used > total clamps ratio to 1.0 and percent to 100.0.
        let clamped = compute_vram_summary(4 * GIB, 8 * GIB, 5 * GIB, 0);
        assert_eq!(clamped.ratio, 1.0);
        assert_eq!(clamped.percent, 100.0);
        assert_eq!(clamped.available, 0);
        assert_eq!(clamped.health, 2);
    }

    #[test]
    fn breakdown_splits_process_and_unattributed_memory() {
        let discrete = compute_breakdown(
            8 * GIB,
            16 * GIB,
            4 * GIB,
            1 * GIB,
            2 * GIB,
            512 * MIB,
        );
        assert_eq!(discrete.total, 8 * GIB);
        assert_eq!(discrete.used, 4 * GIB);
        assert_eq!(discrete.free, 4 * GIB);
        assert_eq!(discrete.process_dedicated, 2 * GIB);
        assert_eq!(discrete.process_shared, 512 * MIB);
        assert_eq!(discrete.unattributed_dedicated, 2 * GIB);
        assert_eq!(discrete.unattributed_shared, 512 * MIB);

        let uma = compute_breakdown(128 * MIB, 16 * GIB, 64 * MIB, 1 * GIB, 32 * MIB, 512 * MIB);
        assert_eq!(uma.used, 64 * MIB + 1 * GIB);
        assert_eq!(uma.free, 16 * GIB + 128 * MIB - (1 * GIB + 64 * MIB));
        assert_eq!(uma.unattributed_shared, 512 * MIB);

        // Process sums beyond reported usage clamp to zero unattributed.
        let clamped = compute_breakdown(4 * GIB, 0, 1 * GIB, 0, 2 * GIB, 0);
        assert_eq!(clamped.process_dedicated, 1 * GIB);
        assert_eq!(clamped.unattributed_dedicated, 0);
    }

    #[test]
    fn release_candidates_and_alerts_respect_guards() {
        assert!(is_release_candidate(RELEASE_MIN_BYTES, false, true));
        assert!(!is_release_candidate(RELEASE_MIN_BYTES - 1, false, true));
        assert!(!is_release_candidate(2 * GIB, true, true));
        assert!(!is_release_candidate(2 * GIB, false, false));

        assert!(alert_triggered(85.0, 85));
        assert!(!alert_triggered(84.9, 85));
        assert!(!alert_triggered(100.0, 0));
        assert!(!alert_cleared(82.0, 85));
        assert!(alert_cleared(79.9, 85));
        assert!(alert_cleared(99.0, 0));
    }

    #[test]
    fn process_filter_includes_busy_gpu_engines_without_device_memory_entry() {
        let row = ProcessRow {
            pid: 4242,
            name: Arc::from("ComputeWorker.exe"),
            gpu_devices: Vec::new(),
            gpu_engines: vec![GpuEngineUsage {
                id: Arc::from("0x1234:0"),
                luid: Some(Arc::from("0x1234")),
                name: Arc::from("Compute 0"),
                util: 12.5,
            }],
            ..ProcessRow::default()
        };
        let matched = match_process_for_adapter(&row, "0x1234", "").expect("engine-only match");
        assert_eq!(matched.dedicated, 0);
        assert_eq!(matched.shared, 0);
        assert_eq!(matched.util, 12.5);
        assert_eq!(matched.engine, "Compute 0");

        // Search query filters by PID or name/path.
        assert!(match_process_for_adapter(&row, "0x1234", "4242").is_some());
        assert!(match_process_for_adapter(&row, "0x1234", "computeworker").is_some());
        assert!(match_process_for_adapter(&row, "0x1234", "nonexistent").is_none());

        // Memory-only match (>= 1 MiB) with 0% engine util.
        let mem_row = ProcessRow {
            pid: 5000,
            name: Arc::from("Game.exe"),
            gpu_devices: vec![ProcessGpuDevice {
                id: Arc::from("0x1234"),
                dedicated: Some(2 * MIB),
                shared: Some(512 * 1024),
            }],
            ..ProcessRow::default()
        };
        let mem_matched = match_process_for_adapter(&mem_row, "0x1234", "").expect("mem match");
        assert_eq!(mem_matched.total, 2 * MIB + 512 * 1024);

        // Protected process check blocks self, system, and explorer.exe.
        assert!(is_protected_process(4242, 100, "computeworker", 4242, None));
        assert!(is_protected_process(1200, 100, "explorer", 9999, None));
        assert!(is_protected_process(800, 100, "dwm", 9999, None));
        assert!(!is_protected_process(
            5000,
            100,
            "game",
            9999,
            Some((1200, 100))
        ));
    }
}
