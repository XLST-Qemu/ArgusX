//! Interactive Process Scheduling and Process Threads dialogs (`scheduling` and `threads`).

use super::dialogs::{Modal, ModalKind};
use super::*;
use crate::app_command::{AppCommand, AppReply, PendingCommand, RequestMeta};
use argus_app::settings::AffinityMask;
use argus_core::actions::{IoPriority, MemoryPriority};
use argus_core::jobs::JobQuota;
use argus_core::scheduling::{
    IdealProcessor, LEGAL_THREAD_PRIORITIES, SchedulingChange, ThreadAction,
};
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::component::{Disableable, checkbox::Checkbox, dialog::Dialog};
use widgets::{ButtonExt, Field, Tone};

const AFFINITY_FORM: &str = "schedulingAffinity";
const CPU_SETS_FORM: &str = "schedulingCpuSets";
const IDEAL_FORM: &str = "schedulingIdeal";
const JOB_CPU_CAP_FORM: &str = "schedulingJobCpuCap";
const JOB_MEM_CAP_FORM: &str = "schedulingJobMemCap";
const THREAD_SEARCH_FORM: &str = "schedulingThreadSearch";
const THREAD_CPU_SETS_FORM: &str = "threadCpuSets";
const THREAD_IDEAL_FORM: &str = "threadIdeal";
const MAX_RENDERED_MEMORY_REGIONS: usize = 400;

/// Settable user-mode I/O priorities (`Critical` is kernel-only and never offered for writes).
const SETTABLE_IO_PRIORITIES: [(IoPriority, &str); 4] = [
    (IoPriority::VeryLow, "veryLow"),
    (IoPriority::Low, "low"),
    (IoPriority::Normal, "normal"),
    (IoPriority::High, "high"),
];

/// All 5 Windows user-mode memory priorities (`1..=5`).
const MEMORY_PRIORITIES: [(MemoryPriority, &str); 5] = [
    (MemoryPriority::VeryLow, "veryLow"),
    (MemoryPriority::Low, "low"),
    (MemoryPriority::Medium, "medium"),
    (MemoryPriority::BelowNormal, "belowNormal"),
    (MemoryPriority::Normal, "normal"),
];

/// The 7 legal Win32 relative thread priority levels (`THREAD_PRIORITY_*`).
/// Job Object `SchedulingClass` choices, longest to shortest quantum. The
/// label suffix is shared by the rule editor and this dialog.
pub(crate) const TIME_SLICES: [(u8, &str); 10] = [
    (9, "longest"),
    (8, "veryLong"),
    (7, "mediumLong"),
    (6, "slightlyLong"),
    (5, "standard"),
    (4, "slightlyShort"),
    (3, "mediumShort"),
    (2, "shorter"),
    (1, "veryShort"),
    (0, "shortest"),
];

const THREAD_PRIORITY_LEVELS: [(i32, &str); 7] = [
    (-15, "idle"),
    (-2, "lowest"),
    (-1, "belowNormal"),
    (0, "normal"),
    (1, "aboveNormal"),
    (2, "highest"),
    (15, "timeCritical"),
];

/// Critical Windows subsystem processes whose individual threads must not be suspended or terminated.
const CRITICAL_SYSTEM_PROCESSES: [&str; 6] = [
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum PresetKind {
    Affinity,
    CpuSets,
    Ideal,
}

impl PresetKind {
    const fn tag(self) -> &'static str {
        match self {
            Self::Affinity => "affinity",
            Self::CpuSets => "cpu-sets",
            Self::Ideal => "ideal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PresetValue {
    Affinity(u64),
    CpuSets(Vec<u32>),
    Ideal(IdealProcessor),
}

fn ids(value: &Value) -> Vec<u32> {
    values(value)
        .iter()
        .filter_map(Value::as_u64)
        .filter_map(|id| u32::try_from(id).ok())
        .collect()
}

fn topology_ids(topology: &Value, key: &str) -> Vec<u32> {
    ids(&topology[key])
}

fn all_cpu_sets(topology: &Value) -> Vec<u32> {
    values(&topology["groups"])
        .iter()
        .flat_map(|group| ids(&group["cpuSets"]))
        .collect()
}

fn join_ids(value: &Value) -> String {
    ids(value)
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn show_cpu_sets(value: &Value) -> String {
    if value.is_array() {
        if ids(value).is_empty() {
            label("governor.scheduling.cpuSets.all")
        } else {
            join_ids(value)
        }
    } else {
        label("governor.common.unavailable")
    }
}

/// Computes `(checked, enabled)` for a CPU set checkbox without falsely checking all cores
/// when `cpu_sets_value` is `Null` (unavailable / failed to query).
fn cpu_set_checkbox_state(cpu_sets_value: &Value, cpu: u32, dialog_ready: bool) -> (bool, bool) {
    if !dialog_ready || !cpu_sets_value.is_array() {
        return (false, false);
    }
    let selected = ids(cpu_sets_value);
    let every = selected.is_empty();
    (every || selected.contains(&cpu), true)
}

fn show_ideal(value: &Value) -> String {
    value.as_u64().map_or_else(
        || label("governor.common.unavailable"),
        |id| tr!("governor.scheduling.ideal.cpuSet", id = id),
    )
}

fn show_process(modal: &Modal) -> String {
    tr!(
        "governor.dialog.process",
        name = text(&modal.args, "name"),
        pid = modal.args["pid"].to_string()
    )
}

/// Group 0 bitmask for the requested CPU set IDs.
fn affinity_mask(topology: &Value, wanted: &[u32]) -> Option<u64> {
    let group = values(&topology["groups"]).first()?;
    let wanted = wanted.iter().copied().collect::<HashSet<_>>();
    let mask = ids(&group["cpuSets"])
        .into_iter()
        .take(64)
        .enumerate()
        .filter(|(_, id)| wanted.contains(id))
        .fold(0u64, |mask, (index, _)| mask | (1u64 << index));
    (mask != 0).then_some(mask)
}

/// Group 0 CPU set IDs corresponding to a 64-bit affinity mask.
fn cpu_sets_from_mask(topology: &Value, mask: u64) -> Vec<u32> {
    let Some(group) = values(&topology["groups"]).first() else {
        return Vec::new();
    };
    ids(&group["cpuSets"])
        .into_iter()
        .take(64)
        .enumerate()
        .filter(|(bit, _)| (mask & (1u64 << bit)) != 0)
        .map(|(_, id)| id)
        .collect()
}

fn preset_changes(
    topology: &Value,
    saved_masks: &[AffinityMask],
    kind: PresetKind,
) -> Vec<(String, PresetValue)> {
    let mut changes = Vec::new();
    match kind {
        PresetKind::Affinity => {
            let all = values(&topology["groups"])
                .first()
                .map(|group| ids(&group["cpuSets"]))
                .unwrap_or_default();
            for (name, key) in [
                ("all", "governor.topology.all"),
                ("pCores", "governor.topology.pCores"),
                ("eCores", "governor.topology.eCores"),
                ("lpECores", "governor.topology.lpECores"),
                ("withoutSmt", "governor.topology.withoutSmt"),
            ] {
                if key == "governor.topology.withoutSmt" && !boolean(topology, "smt") {
                    continue;
                }
                let wanted = if name == "all" {
                    all.clone()
                } else {
                    topology_ids(topology, name)
                };
                if let Some(mask) = affinity_mask(topology, &wanted) {
                    changes.push((label(key), PresetValue::Affinity(mask)));
                }
            }
            for (position, cluster) in values(&topology["clusters"]).iter().enumerate() {
                let cpu_sets = ids(&cluster["cpuSets"]);
                let index = cluster["index"].as_u64().unwrap_or(position as u64);
                if let Some(mask) = affinity_mask(topology, &cpu_sets) {
                    changes.push((
                        tr!("governor.topology.cluster", index = index),
                        PresetValue::Affinity(mask),
                    ));
                }
            }
            for (idx, preset) in saved_masks.iter().enumerate() {
                let mask = if preset.mask != 0 {
                    Some(preset.mask)
                } else {
                    affinity_mask(topology, &preset.cpu_sets)
                };
                if let Some(mask) = mask {
                    let name = if preset.name.trim().is_empty() {
                        tr!("governor.masks.custom", index = idx + 1)
                    } else {
                        preset.name.clone()
                    };
                    changes.push((name, PresetValue::Affinity(mask)));
                }
            }
        }
        PresetKind::CpuSets => {
            if !all_cpu_sets(topology).is_empty() {
                changes.push((label("governor.topology.all"), PresetValue::CpuSets(vec![])));
            }
            for (name, key) in [
                ("pCores", "governor.topology.pCores"),
                ("eCores", "governor.topology.eCores"),
                ("lpECores", "governor.topology.lpECores"),
                ("withoutSmt", "governor.topology.withoutSmt"),
            ] {
                if key == "governor.topology.withoutSmt" && !boolean(topology, "smt") {
                    continue;
                }
                let cpu_sets = topology_ids(topology, name);
                if !cpu_sets.is_empty() {
                    changes.push((label(key), PresetValue::CpuSets(cpu_sets)));
                }
            }
            for (position, cluster) in values(&topology["clusters"]).iter().enumerate() {
                let cpu_sets = ids(&cluster["cpuSets"]);
                if !cpu_sets.is_empty() {
                    let index = cluster["index"].as_u64().unwrap_or(position as u64);
                    changes.push((
                        tr!("governor.topology.cluster", index = index),
                        PresetValue::CpuSets(cpu_sets),
                    ));
                }
            }
            for (idx, preset) in saved_masks.iter().enumerate() {
                let sets = if !preset.cpu_sets.is_empty() {
                    preset.cpu_sets.clone()
                } else if preset.mask != 0 {
                    cpu_sets_from_mask(topology, preset.mask)
                } else {
                    Vec::new()
                };
                if !sets.is_empty() {
                    let name = if preset.name.trim().is_empty() {
                        tr!("governor.masks.custom", index = idx + 1)
                    } else {
                        preset.name.clone()
                    };
                    changes.push((name, PresetValue::CpuSets(sets)));
                }
            }
        }
        PresetKind::Ideal => {
            changes.push((
                label("governor.scheduling.ideal.any"),
                PresetValue::Ideal(IdealProcessor::Any),
            ));
            for (name, key, ideal) in [
                ("pCores", "governor.topology.pCores", IdealProcessor::PCore),
                ("eCores", "governor.topology.eCores", IdealProcessor::ECore),
                (
                    "lpECores",
                    "governor.topology.lpECores",
                    IdealProcessor::LpECore,
                ),
            ] {
                if !topology_ids(topology, name).is_empty() {
                    changes.push((label(key), PresetValue::Ideal(ideal)));
                }
            }
        }
    }
    changes
}

fn parse_mask(value: &str) -> Option<u64> {
    let value = value.trim();
    let value = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    if value.is_empty() || value.len() > 16 {
        return None;
    }
    u64::from_str_radix(value, 16)
        .ok()
        .filter(|mask| *mask != 0)
}

fn parse_cpu_sets(value: &str) -> Option<Vec<u32>> {
    let mut result = value
        .split(|character: char| character == ',' || character.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    result.sort_unstable();
    result.dedup();
    Some(result)
}

fn thread_state(thread: &Value) -> String {
    if boolean(thread, "suspended") {
        return label("governor.threads.state.suspended");
    }
    let key = match text(thread, "state") {
        "initialized" => "governor.threads.state.initialized",
        "ready" => "governor.threads.state.ready",
        "running" => "governor.threads.state.running",
        "standby" => "governor.threads.state.standby",
        "waiting" => "governor.threads.state.waiting",
        "terminated" => "governor.threads.state.terminated",
        "transition" => "governor.threads.state.transition",
        "deferredReady" => "governor.threads.state.deferredReady",
        _ => "governor.threads.state.unknown",
    };
    label(key)
}

fn thread_module_or_address(thread: &Value) -> String {
    let module = text(thread, "module");
    if !module.is_empty() {
        module.to_owned()
    } else {
        thread["address"]
            .as_u64()
            .filter(|&addr| addr != 0)
            .map(|addr| format!("0x{addr:X}"))
            .unwrap_or_else(|| label("governor.common.unavailable"))
    }
}

fn filter_and_sort_threads(
    threads: &[Value],
    query: &str,
    sort_key: &str,
    desc: bool,
) -> Vec<Value> {
    let needle = query.trim().to_ascii_lowercase();
    let mut out: Vec<Value> = threads
        .iter()
        .filter(|thread| {
            if needle.is_empty() {
                return true;
            }
            let tid_str = thread["tid"].as_u64().unwrap_or(0).to_string();
            let module = text(thread, "module").to_ascii_lowercase();
            let description = text(thread, "description").to_ascii_lowercase();
            let addr = thread["address"]
                .as_u64()
                .map(|a| format!("0x{a:x}"))
                .unwrap_or_default();
            tid_str.contains(&needle)
                || module.contains(&needle)
                || description.contains(&needle)
                || addr.contains(&needle)
        })
        .cloned()
        .collect();

    out.sort_by(|a, b| {
        let tid_a = a["tid"].as_u64().unwrap_or(0);
        let tid_b = b["tid"].as_u64().unwrap_or(0);
        let cmp = match sort_key {
            "tid" => tid_a.cmp(&tid_b),
            "module" => {
                let ma = text(a, "module").to_ascii_lowercase();
                let mb = text(b, "module").to_ascii_lowercase();
                ma.cmp(&mb)
                    .then_with(|| a["address"].as_u64().cmp(&b["address"].as_u64()))
            }
            "description" => text(a, "description")
                .to_ascii_lowercase()
                .cmp(&text(b, "description").to_ascii_lowercase()),
            "state" => thread_state(a).cmp(&thread_state(b)),
            "priority" => a["priority"]
                .as_i64()
                .unwrap_or(0)
                .cmp(&b["priority"].as_i64().unwrap_or(0))
                .then_with(|| {
                    a["dynamicPriority"]
                        .as_i64()
                        .unwrap_or(0)
                        .cmp(&b["dynamicPriority"].as_i64().unwrap_or(0))
                }),
            _ => a["contextSwitches"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&b["contextSwitches"].as_u64().unwrap_or(0)),
        };
        let ordered = if desc { cmp.reverse() } else { cmp };
        ordered.then_with(|| tid_a.cmp(&tid_b))
    });
    out
}

fn is_protected_thread_target(args: &Value) -> bool {
    if args.get("controllable").and_then(Value::as_bool) == Some(false) {
        return true;
    }
    let pid = args["pid"].as_u64().unwrap_or(0) as u32;
    if pid <= 4 || pid == std::process::id() {
        return true;
    }
    let image = text(args, "imageName");
    let check_name = if image.is_empty() {
        text(args, "name")
    } else {
        image
    };
    CRITICAL_SYSTEM_PROCESSES
        .iter()
        .any(|crit| check_name.eq_ignore_ascii_case(crit))
}

fn format_memory_protection(protect: u32) -> String {
    if protect == 0 {
        return "--".into();
    }
    let base = match protect & 0xFF {
        0x01 => "NA",
        0x02 => "R",
        0x04 => "RW",
        0x08 => "WC",
        0x10 => "X",
        0x20 => "RX",
        0x40 => "RWX",
        0x80 => "WCX",
        _ => "",
    };
    let mut out = if base.is_empty() {
        format!("0x{protect:X}")
    } else {
        base.to_owned()
    };
    if (protect & 0x100) != 0 {
        out.push_str("+G");
    }
    if (protect & 0x200) != 0 {
        out.push_str("+NC");
    }
    if (protect & 0x400) != 0 {
        out.push_str("+WCB");
    }
    out
}

fn memory_region_kind_label(kind: &str) -> String {
    match kind {
        "image" => label("governor.inspector.memoryMap.kind.image"),
        "mapped" => label("governor.inspector.memoryMap.kind.mapped"),
        "shareable" => label("governor.inspector.memoryMap.kind.shareable"),
        _ => label("governor.inspector.memoryMap.kind.private"),
    }
}

fn wait_object_kind_label(kind: &str) -> String {
    let key = match kind {
        "criticalSection" => "governor.inspector.waitChain.object.criticalSection",
        "sendMessage" => "governor.inspector.waitChain.object.sendMessage",
        "mutex" => "governor.inspector.waitChain.object.mutex",
        "alpc" => "governor.inspector.waitChain.object.alpc",
        "com" => "governor.inspector.waitChain.object.com",
        "threadWait" => "governor.inspector.waitChain.object.threadWait",
        "processWait" => "governor.inspector.waitChain.object.processWait",
        "comActivation" => "governor.inspector.waitChain.object.comActivation",
        "socketIo" => "governor.inspector.waitChain.object.socketIo",
        "smbIo" => "governor.inspector.waitChain.object.smbIo",
        _ => "governor.inspector.waitChain.object.unknown",
    };
    label(key)
}

fn format_wait_chain_row(chain: &Value, target_pid: u32) -> String {
    let links = values(&chain["links"]);
    let mut parts = Vec::with_capacity(links.len());
    for (idx, link) in links.iter().enumerate() {
        match text(link, "kind") {
            "thread" => {
                let pid = link["pid"].as_u64().unwrap_or(0) as u32;
                let tid = link["tid"].as_u64().unwrap_or(0) as u32;
                let proc_name = text(link, "name");
                if idx == 0 && pid == target_pid {
                    parts.push(tr!("governor.inspector.waitChain.threadHead", tid = tid));
                } else if !proc_name.is_empty() {
                    parts.push(format!("{proc_name} ({pid}:{tid})"));
                } else {
                    parts.push(format!("PID {pid}:{tid}"));
                }
            }
            "object" => {
                let kind_label = wait_object_kind_label(text(link, "objectType"));
                let obj_name = text(link, "name");
                if !obj_name.is_empty() {
                    parts.push(format!("[{kind_label}: {obj_name}]"));
                } else {
                    parts.push(format!("[{kind_label}]"));
                }
            }
            _ => {}
        }
    }
    parts.join(" → ")
}

fn filter_and_sort_modules(
    modules: &[Value],
    query: &str,
    sort_key: &str,
    desc: bool,
) -> Vec<Value> {
    let needle = query.trim().to_ascii_lowercase();
    let mut out: Vec<Value> = modules
        .iter()
        .filter(|m| {
            if needle.is_empty() {
                return true;
            }
            let base_hex = format!("0x{:x}", m["base"].as_u64().unwrap_or(0));
            text(m, "name").to_ascii_lowercase().contains(&needle)
                || text(m, "path").to_ascii_lowercase().contains(&needle)
                || text(m, "publisher").to_ascii_lowercase().contains(&needle)
                || text(m, "version").to_ascii_lowercase().contains(&needle)
                || base_hex.contains(&needle)
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        let base_a = a["base"].as_u64().unwrap_or(0);
        let base_b = b["base"].as_u64().unwrap_or(0);
        let cmp = match sort_key {
            "base" => base_a.cmp(&base_b),
            "size" => a["size"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&b["size"].as_u64().unwrap_or(0)),
            "version" => text(a, "version")
                .to_ascii_lowercase()
                .cmp(&text(b, "version").to_ascii_lowercase()),
            "publisher" => text(a, "publisher")
                .to_ascii_lowercase()
                .cmp(&text(b, "publisher").to_ascii_lowercase()),
            "path" => text(a, "path")
                .to_ascii_lowercase()
                .cmp(&text(b, "path").to_ascii_lowercase()),
            _ => text(a, "name")
                .to_ascii_lowercase()
                .cmp(&text(b, "name").to_ascii_lowercase()),
        };
        let ordered = if desc { cmp.reverse() } else { cmp };
        ordered.then_with(|| base_a.cmp(&base_b))
    });
    out
}

fn filter_handles(handles: &[Value], query: &str) -> Vec<Value> {
    let needle = query.trim().to_ascii_lowercase();
    handles
        .iter()
        .filter(|h| {
            if needle.is_empty() {
                return true;
            }
            let raw = format!("0x{:x}", h["handle"].as_u64().unwrap_or(0));
            let access = format!("0x{:x}", h["access"].as_u64().unwrap_or(0));
            raw.contains(&needle)
                || access.contains(&needle)
                || text(h, "objectType").to_ascii_lowercase().contains(&needle)
                || text(h, "name").to_ascii_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
}

fn filter_files(files: &[Value], query: &str) -> Vec<Value> {
    let needle = query.trim().to_ascii_lowercase();
    files
        .iter()
        .filter(|f| {
            if needle.is_empty() {
                return true;
            }
            let raw = format!("0x{:x}", f["handle"].as_u64().unwrap_or(0));
            let access = format!("0x{:x}", f["access"].as_u64().unwrap_or(0));
            raw.contains(&needle)
                || access.contains(&needle)
                || text(f, "path").to_ascii_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
}

fn filter_and_sort_memory_regions(
    regions: &[Value],
    query: &str,
    sort_key: &str,
    desc: bool,
) -> Vec<Value> {
    let needle = query.trim().to_ascii_lowercase();
    let mut out: Vec<Value> = regions
        .iter()
        .filter(|r| {
            if needle.is_empty() {
                return true;
            }
            let base_hex = format!("0x{:x}", r["base"].as_u64().unwrap_or(0));
            let prot = format_memory_protection(r["protection"].as_u64().unwrap_or(0) as u32)
                .to_ascii_lowercase();
            let kind = memory_region_kind_label(text(r, "kind")).to_lowercase();
            base_hex.contains(&needle)
                || prot.contains(&needle)
                || kind.contains(&needle)
                || text(r, "kind").to_ascii_lowercase().contains(&needle)
                || text(r, "mappedFile").to_ascii_lowercase().contains(&needle)
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        let base_a = a["base"].as_u64().unwrap_or(0);
        let base_b = b["base"].as_u64().unwrap_or(0);
        let cmp = match sort_key {
            "kind" => text(a, "kind").cmp(text(b, "kind")),
            "committed" => a["committed"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&b["committed"].as_u64().unwrap_or(0)),
            "reserved" => a["reserved"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&b["reserved"].as_u64().unwrap_or(0)),
            "protection" => a["protection"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&b["protection"].as_u64().unwrap_or(0))
                .then_with(|| boolean(a, "executable").cmp(&boolean(b, "executable"))),
            "mappedFile" => text(a, "mappedFile")
                .to_ascii_lowercase()
                .cmp(&text(b, "mappedFile").to_ascii_lowercase()),
            _ => base_a.cmp(&base_b),
        };
        let ordered = if desc { cmp.reverse() } else { cmp };
        ordered.then_with(|| base_a.cmp(&base_b))
    });
    out
}

impl Desktop {
    fn active_saved_masks(&self) -> Vec<AffinityMask> {
        if let Some(gov) = self.data.get("governor").filter(|v| v.is_object()) {
            let active = number(gov, "activeProfile").max(0.) as usize;
            if let Some(profile) = values(&gov["profiles"]).get(active)
                && let Ok(masks) =
                    serde_json::from_value::<Vec<AffinityMask>>(profile["masks"].clone())
            {
                return masks;
            }
        }
        self.host.settings().get().governor.masks().to_vec()
    }

    /// Initializes drafts and starts the on-demand reads for `Scheduling` or `Threads` modals.
    pub(in crate::frontend) fn init_scheduling_dialog(
        &mut self,
        kind: ModalKind,
        args: &mut Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pid = args["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = args["createTime"].as_i64().unwrap_or(0);
        match kind {
            ModalKind::Scheduling => {
                let mask = args["state"]["affinity"]
                    .as_u64()
                    .filter(|&m| m != 0)
                    .map(|mask| format!("0x{mask:X}"))
                    .unwrap_or_default();
                let cpu_sets = join_ids(&args["state"]["cpuSets"]);
                let ideal = args["state"]["ideal"]
                    .as_u64()
                    .map(|id| id.to_string())
                    .unwrap_or_default();
                let job_cpu = args["state"]["jobQuota"]["cpuCapPercent"]
                    .as_f64()
                    .map(|p| format!("{p:.1}"))
                    .unwrap_or_default();
                let job_mem = args["state"]["jobQuota"]["memoryCapMb"]
                    .as_u64()
                    .map(|m| m.to_string())
                    .unwrap_or_default();
                self.form(AFFINITY_FORM, &mask, window, cx);
                self.form(CPU_SETS_FORM, &cpu_sets, window, cx);
                self.form(IDEAL_FORM, &ideal, window, cx);
                self.form(JOB_CPU_CAP_FORM, &job_cpu, window, cx);
                self.form(JOB_MEM_CAP_FORM, &job_mem, window, cx);
                if !self.data.contains_key("governor") {
                    self.request(
                        AppCommand::GovernorState,
                        Some("governor"),
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                }
                if self.options.fixture.is_none() && pid > 0 {
                    self.request(
                        AppCommand::SchedulingState { pid, create_time },
                        None,
                        RequestMeta {
                            create_time: Some(create_time),
                            target_name: Some(text(args, "name").to_owned()),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }
            }
            ModalKind::Threads => {
                let initial_tab = {
                    let t = text(args, "tab");
                    if matches!(
                        t,
                        "threads" | "modules" | "memoryMap" | "waitChain" | "handles" | "files"
                    ) {
                        t.to_owned()
                    } else {
                        "threads".to_owned()
                    }
                };
                args["tab"] = json!(initial_tab.clone());
                if args.get("sortKey").is_none() {
                    args["sortKey"] = json!("switches");
                }
                if args.get("sortDesc").is_none() {
                    args["sortDesc"] = json!(true);
                }
                if args.get("modSortKey").is_none() {
                    args["modSortKey"] = json!("name");
                }
                if args.get("modSortDesc").is_none() {
                    args["modSortDesc"] = json!(false);
                }
                if args.get("memSortKey").is_none() {
                    args["memSortKey"] = json!("committed");
                }
                if args.get("memSortDesc").is_none() {
                    args["memSortDesc"] = json!(true);
                }
                if args.get("query").is_none() {
                    args["query"] = json!("");
                }
                let query = text(args, "query").to_owned();
                let ideal = args["selectedThread"]["ideal"]
                    .as_u64()
                    .map(|id| id.to_string())
                    .unwrap_or_default();
                self.form(THREAD_SEARCH_FORM, &query, window, cx);
                self.form(THREAD_IDEAL_FORM, &ideal, window, cx);
                self.form(THREAD_CPU_SETS_FORM, "", window, cx);
                if let Some(input) = self.overlay.forms.get(THREAD_SEARCH_FORM).cloned() {
                    self.overlay.input_subscriptions.push(cx.subscribe_in(
                        &input,
                        window,
                        |this, input, event, window, cx| {
                            if matches!(event, InputEvent::Change)
                                && let Some(modal) = this
                                    .overlay
                                    .modal
                                    .as_mut()
                                    .filter(|m| m.kind == ModalKind::Threads)
                            {
                                modal.args["query"] = json!(input.read(cx).value().to_string());
                                window.refresh();
                                cx.notify();
                            }
                        },
                    ));
                }
                if self.options.fixture.is_none() && pid > 0 {
                    let target_name = text(args, "name").to_owned();
                    Self::mark_inspector_pending(args, &initial_tab, pid);
                    self.dispatch_inspector_rpc(
                        pid,
                        create_time,
                        target_name,
                        &initial_tab,
                        window,
                        cx,
                    );
                }
            }
            _ => return,
        }
        if !self.data.contains_key("cpuTopology") {
            self.request(
                AppCommand::CpuTopology,
                Some("cpuTopology"),
                RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    /// Routes command completions for `SchedulingState`, `SetScheduling`,
    /// `ProcessThreads`, `ThreadCpuSets`, and `ThreadAction`.
    pub(in crate::frontend) fn scheduling_command_completed(
        &mut self,
        pending: &PendingCommand,
        meta: &RequestMeta,
        reply: &AppReply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let PendingCommand::Pid { command, pid } = pending else {
            return false;
        };
        let pid = *pid;
        match *command {
            "scheduling_state" => {
                let AppReply::SchedulingState(state) = reply else {
                    return true;
                };
                let state_val = serde_json::to_value(state).unwrap_or(Value::Null);
                let matched = self.overlay.modal.as_mut().is_some_and(|modal| {
                    if modal.kind == ModalKind::Scheduling
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                    {
                        modal.args["state"] = state_val.clone();
                        modal.error = None;
                        true
                    } else {
                        false
                    }
                });
                if matched {
                    let mask = state
                        .affinity
                        .filter(|&m| m != 0)
                        .map(|m| format!("0x{m:X}"))
                        .unwrap_or_default();
                    let cpu_sets = state
                        .cpu_sets
                        .as_ref()
                        .map(|s| s.iter().map(u32::to_string).collect::<Vec<_>>().join(", "))
                        .unwrap_or_default();
                    let ideal = state.ideal.map(|id| id.to_string()).unwrap_or_default();
                    let job_cpu = state
                        .job_quota
                        .cpu_cap_percent
                        .map(|p| format!("{p:.1}"))
                        .unwrap_or_default();
                    let job_mem = state
                        .job_quota
                        .memory_cap_mb
                        .map(|m| m.to_string())
                        .unwrap_or_default();
                    for (form_key, val) in [
                        (AFFINITY_FORM, mask),
                        (CPU_SETS_FORM, cpu_sets),
                        (IDEAL_FORM, ideal),
                        (JOB_CPU_CAP_FORM, job_cpu),
                        (JOB_MEM_CAP_FORM, job_mem),
                    ] {
                        if let Some(input) = self.overlay.forms.get(form_key).cloned()
                            && !input.read(cx).focus_handle(cx).is_focused(window)
                        {
                            input.update(cx, |s, cx| s.set_value(val, window, cx));
                        }
                    }
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "set_scheduling" => {
                let target = self
                    .overlay
                    .modal
                    .as_ref()
                    .filter(|modal| {
                        modal.kind == ModalKind::Scheduling
                            && modal.args["pid"].as_u64() == Some(u64::from(pid))
                    })
                    .map(|modal| {
                        (
                            modal.args["createTime"].as_i64().unwrap_or(0),
                            text(&modal.args, "name").to_owned(),
                        )
                    });
                if let Some((create_time, name)) = target {
                    self.request(
                        AppCommand::SchedulingState { pid, create_time },
                        None,
                        RequestMeta {
                            create_time: Some(create_time),
                            target_name: Some(name),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }
                true
            }
            "process_threads" => {
                let AppReply::ProcessThreads(threads) = reply else {
                    return true;
                };
                let threads_val = serde_json::to_value(threads).unwrap_or_else(|_| json!([]));
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                }) {
                    let selected_gone = modal.args["selectedTid"]
                        .as_u64()
                        .is_some_and(|tid| !threads.iter().any(|t| u64::from(t.tid) == tid));
                    modal.args["threads"] = threads_val;
                    modal.args["threadsPending"] = json!(false);
                    if selected_gone {
                        modal.args["threadCpuSets"] = Value::Null;
                        modal.args["cpuSetsLoaded"] = json!(false);
                        modal.args["cpuSetsPending"] = json!(false);
                    }
                    modal.error = None;
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "process_modules" => {
                let AppReply::ProcessModules(modules) = reply else {
                    return true;
                };
                let modules_val = serde_json::to_value(modules).unwrap_or_else(|_| json!([]));
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                }) {
                    modal.args["modules"] = modules_val;
                    modal.args["modulesPending"] = json!(false);
                    modal.error = None;
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "process_memory_map" => {
                let AppReply::ProcessMemoryMap(report) = reply else {
                    return true;
                };
                let report_val = serde_json::to_value(report).unwrap_or(Value::Null);
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                }) {
                    modal.args["memoryMap"] = report_val;
                    modal.args["memoryMapPending"] = json!(false);
                    modal.error = None;
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "process_handles" => {
                let AppReply::ProcessHandles(report) = reply else {
                    return true;
                };
                let report_val = serde_json::to_value(report).unwrap_or(Value::Null);
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                }) {
                    modal.args["handles"] = report_val;
                    modal.args["handlesPending"] = json!(false);
                    modal.error = None;
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "process_files" => {
                let AppReply::ProcessFiles(report) = reply else {
                    return true;
                };
                let report_val = serde_json::to_value(report).unwrap_or(Value::Null);
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                }) {
                    modal.args["files"] = report_val;
                    modal.args["filesPending"] = json!(false);
                    modal.error = None;
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "wait_chains" => {
                let AppReply::WaitChains(report) = reply else {
                    return true;
                };
                let report_val = serde_json::to_value(report).unwrap_or(Value::Null);
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta
                            .create_time
                            .is_none_or(|ct| modal.args["createTime"].as_i64() == Some(ct))
                }) {
                    modal.args["waitChain"] = report_val;
                    modal.args["waitChainPending"] = json!(false);
                    modal.error = None;
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "thread_cpu_sets" => {
                let AppReply::ThreadCpuSets(sets) = reply else {
                    return true;
                };
                let sets_val = json!(sets);
                let draft = sets
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                let matches = self.overlay.modal.as_ref().is_some_and(|modal| {
                    modal.kind == ModalKind::Threads
                        && meta.dialog_id.is_none_or(|d| d == modal.id)
                        && meta
                            .query_seq
                            .is_none_or(|q| modal.args["cpuSetsQuery"].as_u64() == Some(q))
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta.tid.is_none_or(|t| {
                            modal.args["selectedTid"].as_u64() == Some(u64::from(t))
                        })
                });
                if matches {
                    if let Some(modal) = &mut self.overlay.modal {
                        modal.args["threadCpuSets"] = sets_val;
                        modal.args["cpuSetsLoaded"] = json!(true);
                        modal.args["cpuSetsPending"] = json!(false);
                        modal.error = None;
                    }
                    if let Some(input) = self.overlay.forms.get(THREAD_CPU_SETS_FORM).cloned() {
                        input.update(cx, |state, cx| {
                            state.set_value(draft, window, cx);
                        });
                    }
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "thread_action" => {
                let refresh = self
                    .overlay
                    .modal
                    .as_mut()
                    .filter(|modal| {
                        modal.kind == ModalKind::Threads
                            && modal.args["pid"].as_u64() == Some(u64::from(pid))
                    })
                    .map(|modal| {
                        let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
                        let name = text(&modal.args, "name").to_owned();
                        let cpu_sets_refresh = if meta.thread_action_kind == Some("cpuSets")
                            && meta.tid.is_some_and(|tid| {
                                modal.args["selectedTid"].as_u64() == Some(u64::from(tid))
                            }) {
                            let query = modal.args["cpuSetsQuery"].as_u64().unwrap_or(0) + 1;
                            modal.args["cpuSetsLoaded"] = json!(false);
                            modal.args["cpuSetsPending"] = json!(true);
                            modal.args["cpuSetsQuery"] = json!(query);
                            Some((modal.id, meta.tid.unwrap(), query))
                        } else {
                            None
                        };
                        (create_time, name, cpu_sets_refresh)
                    });
                if let Some((create_time, name, cpu_sets_refresh)) = refresh {
                    self.request(
                        AppCommand::ProcessThreads { pid, create_time },
                        None,
                        RequestMeta {
                            create_time: Some(create_time),
                            target_name: Some(name),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    if let Some((dialog_id, tid, query_seq)) = cpu_sets_refresh {
                        self.request(
                            AppCommand::ThreadCpuSets {
                                pid,
                                create_time,
                                tid,
                            },
                            None,
                            RequestMeta {
                                dialog_id: Some(dialog_id),
                                query_seq: Some(query_seq),
                                create_time: Some(create_time),
                                tid: Some(tid),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// Routes failures for scheduling/thread dialog commands onto the open dialog rather than a global toast.
    pub(in crate::frontend) fn scheduling_command_failed(
        &mut self,
        pending: &PendingCommand,
        meta: &RequestMeta,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let PendingCommand::Pid { command, pid } = pending else {
            return false;
        };
        let pid = *pid;
        match *command {
            "thread_cpu_sets" => {
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Threads
                        && meta.dialog_id.is_none_or(|d| d == modal.id)
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                        && meta.tid.is_none_or(|t| {
                            modal.args["selectedTid"].as_u64() == Some(u64::from(t))
                        })
                }) {
                    // Mark unavailable (`threadCpuSets = Null`) so checkboxes stay unchecked & disabled.
                    modal.args["threadCpuSets"] = Value::Null;
                    modal.args["cpuSetsLoaded"] = json!(false);
                    modal.args["cpuSetsPending"] = json!(false);
                    window.refresh();
                    cx.notify();
                }
                true
            }
            "scheduling_state" | "set_scheduling" => {
                if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
                    modal.kind == ModalKind::Scheduling
                        && modal.args["pid"].as_u64() == Some(u64::from(pid))
                }) {
                    modal.error = Some(message.to_owned());
                    window.refresh();
                    cx.notify();
                    return true;
                }
                false
            }
            "process_threads" | "thread_action" | "process_modules" | "process_memory_map"
            | "process_handles" | "process_files" | "wait_chains" => {
                // `Confirm` dialog may still be fading out on top when `Terminate` runs; check both `modal` and `below`.
                if let Some(modal) = self
                    .overlay
                    .modal
                    .iter_mut()
                    .chain(self.overlay.below.iter_mut())
                    .find(|modal| {
                        modal.kind == ModalKind::Threads
                            && modal.args["pid"].as_u64() == Some(u64::from(pid))
                    })
                {
                    match *command {
                        "process_threads" => modal.args["threadsPending"] = json!(false),
                        "process_modules" => modal.args["modulesPending"] = json!(false),
                        "process_memory_map" => modal.args["memoryMapPending"] = json!(false),
                        "process_handles" => modal.args["handlesPending"] = json!(false),
                        "process_files" => modal.args["filesPending"] = json!(false),
                        "wait_chains" => modal.args["waitChainPending"] = json!(false),
                        _ => {}
                    }
                    modal.error = Some(message.to_owned());
                    window.refresh();
                    cx.notify();
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Renders `ModalKind::Scheduling` or `ModalKind::Threads`.
    pub(in crate::frontend) fn scheduling_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        match modal.kind {
            ModalKind::Scheduling => self.process_scheduling_dialog(dialog, modal, window, cx),
            ModalKind::Threads => self.process_threads_dialog(dialog, modal, window, cx),
            _ => dialog,
        }
    }

    /// Handles Enter inside `Scheduling` / `Threads` modals.
    pub(in crate::frontend) fn confirm_scheduling_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(modal) = self.overlay.modal.as_ref() else {
            return false;
        };
        if !matches!(modal.kind, ModalKind::Scheduling | ModalKind::Threads) {
            return false;
        }
        let id = modal.id;
        if self
            .overlay
            .forms
            .get(THREAD_SEARCH_FORM)
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
        {
            return true;
        }
        let focused = [
            AFFINITY_FORM,
            CPU_SETS_FORM,
            IDEAL_FORM,
            JOB_CPU_CAP_FORM,
            JOB_MEM_CAP_FORM,
            THREAD_CPU_SETS_FORM,
            THREAD_IDEAL_FORM,
        ]
        .into_iter()
        .find(|key| {
            self.overlay
                .forms
                .get(*key)
                .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
        });
        if let Some(key) = focused {
            if matches!(key, JOB_CPU_CAP_FORM | JOB_MEM_CAP_FORM) {
                self.apply_job_quota(id, false, window, cx);
            } else {
                self.apply_scheduling_text(id, key, window, cx);
            }
        } else {
            self.close_overlay(window, cx);
        }
        true
    }

    fn scheduling_footer(&self, id: u64, cx: &mut Context<Self>) -> Div {
        self.dialog_footer().child(
            self.btn(
                format!("scheduling-{id}-close"),
                label("governor.dialog.close"),
                None,
                Tone::Accent,
            )
            .min_w(px(96.))
            .track_focus(&self.focus_for(&format!("modal-{id}-primary"), cx))
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx);
            })),
        )
    }

    fn scheduling_section(&self, title: String, current: String, controls: Div) -> Div {
        let p = self.nav.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(13.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(title),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(current),
                    ),
            )
            .child(controls)
    }

    fn scheduling_presets(
        &mut self,
        modal_id: u64,
        tid: Option<u32>,
        kind: PresetKind,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let saved_masks = self.active_saved_masks();
        let changes = preset_changes(&topology, &saved_masks, kind);
        let p = self.nav.palette;
        let mut row = div().flex().flex_wrap().gap(px(6.));
        if changes.is_empty() {
            row = row.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("governor.topology.noPresets")),
            );
        }
        row.children(
            changes
                .into_iter()
                .enumerate()
                .map(|(index, (name, preset))| {
                    self.btn_small(
                        format!("scheduling-{modal_id}-{}-{index}", kind.tag()),
                        name,
                        None,
                        Tone::Ghost,
                    )
                    .inert_dimmed(!enabled)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(tid) = tid {
                            let action = match &preset {
                                PresetValue::CpuSets(sets) => ThreadAction::CpuSets {
                                    cpu_sets: sets.clone(),
                                },
                                PresetValue::Ideal(ideal) => ThreadAction::Ideal { ideal: *ideal },
                                PresetValue::Affinity(_) => return,
                            };
                            this.apply_thread_action(modal_id, tid, action, window, cx);
                        } else {
                            let change = match &preset {
                                PresetValue::Affinity(mask) => {
                                    SchedulingChange::Affinity { mask: *mask }
                                }
                                PresetValue::CpuSets(sets) => SchedulingChange::CpuSets {
                                    cpu_sets: sets.clone(),
                                },
                                PresetValue::Ideal(ideal) => {
                                    SchedulingChange::Ideal { ideal: *ideal }
                                }
                            };
                            this.apply_process_change(modal_id, change, window, cx);
                        }
                    }))
                }),
        )
    }

    fn scheduling_input(
        &self,
        modal_id: u64,
        key: &'static str,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let placeholder = match key {
            AFFINITY_FORM => label("governor.scheduling.affinity.placeholder"),
            CPU_SETS_FORM | THREAD_CPU_SETS_FORM => {
                label("governor.scheduling.cpuSets.placeholder")
            }
            _ => label("governor.scheduling.ideal.placeholder"),
        };
        let mut row = div().flex().items_center().gap(px(8.));
        if let Some(input) = self.overlay.forms.get(key) {
            row = row.child(div().flex_1().min_w_0().child(self.text_field(
                input,
                Input::new(input).font_family(theme::MONO_FONT),
                Field::Boxed,
                placeholder.into(),
                enabled,
                window,
                cx,
            )));
        }
        row.child(
            self.btn_small(
                format!("scheduling-{modal_id}-{key}-apply"),
                label("governor.dialog.apply"),
                None,
                Tone::Plain,
            )
            .inert_dimmed(!enabled || !self.overlay.forms.contains_key(key))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.apply_scheduling_text(modal_id, key, window, cx);
            })),
        )
    }

    /// Per-processor checkbox grid grouped by cache cluster.
    /// Properly keeps checkboxes unchecked and disabled when affinity or CPU sets are unavailable.
    fn cpu_pool(
        &mut self,
        modal_id: u64,
        kind: PresetKind,
        tid: Option<u32>,
        state: &Value,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let p = self.nav.palette;
        let group_cpus = values(&topology["groups"])
            .first()
            .map(|group| ids(&group["cpuSets"]))
            .unwrap_or_default();
        let affinity_opt = state["affinity"].as_u64().filter(|&m| m != 0);
        let mask = affinity_opt.unwrap_or(0);
        let cpu_sets_val = state["cpuSets"].clone();
        let selected = ids(&cpu_sets_val);
        let all = all_cpu_sets(&topology);

        let mut grid = div().flex().flex_col().gap(px(6.));
        for (position, cluster) in values(&topology["clusters"]).iter().enumerate() {
            let cpus = ids(&cluster["cpuSets"]);
            if cpus.is_empty() {
                continue;
            }
            let index = cluster["index"].as_u64().unwrap_or(position as u64);
            let mut row = div().flex().flex_wrap().items_center().gap(px(10.)).child(
                div()
                    .flex_shrink_0()
                    .w(px(84.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!("governor.topology.cluster", index = index)),
            );
            for cpu in cpus {
                let bit = group_cpus.iter().position(|item| *item == cpu);
                let usable = match kind {
                    PresetKind::Affinity => bit.is_some_and(|bit| bit < 64),
                    _ => true,
                };
                if !usable {
                    continue;
                }
                let (checked, box_enabled) = match kind {
                    PresetKind::Affinity => {
                        let avail = enabled && affinity_opt.is_some();
                        let on = avail && bit.is_some_and(|b| b < 64 && (mask & (1u64 << b)) != 0);
                        (on, avail)
                    }
                    _ => cpu_set_checkbox_state(&cpu_sets_val, cpu, enabled),
                };
                let every = cpu_sets_val.is_array() && selected.is_empty();
                let selected_now = selected.clone();
                let all_now = all.clone();
                let group_cpus_now = group_cpus.clone();
                row = row.child(
                    Checkbox::new(format!("scheduling-{modal_id}-{}-pool-{cpu}", kind.tag()))
                        .text_size(theme::font(12.))
                        .label(SharedString::from(cpu.to_string()))
                        .checked(checked)
                        .disabled(!box_enabled)
                        .on_click(cx.listener(move |this, on, window, cx| match kind {
                            PresetKind::Affinity => {
                                let Some(bit) = group_cpus_now.iter().position(|item| *item == cpu)
                                else {
                                    return;
                                };
                                let next = if *on {
                                    mask | (1u64 << bit)
                                } else {
                                    mask & !(1u64 << bit)
                                };
                                if next == 0 {
                                    return;
                                }
                                this.apply_process_change(
                                    modal_id,
                                    SchedulingChange::Affinity { mask: next },
                                    window,
                                    cx,
                                );
                            }
                            _ => {
                                let mut next = if every {
                                    all_now.clone()
                                } else {
                                    selected_now.clone()
                                };
                                if *on {
                                    if !next.contains(&cpu) {
                                        next.push(cpu);
                                    }
                                } else {
                                    next.retain(|item| *item != cpu);
                                }
                                next.sort_unstable();
                                let payload = if next.is_empty() || next.len() == all_now.len() {
                                    Vec::new()
                                } else {
                                    next
                                };
                                if let Some(tid) = tid {
                                    this.apply_thread_action(
                                        modal_id,
                                        tid,
                                        ThreadAction::CpuSets { cpu_sets: payload },
                                        window,
                                        cx,
                                    );
                                } else {
                                    this.apply_process_change(
                                        modal_id,
                                        SchedulingChange::CpuSets { cpu_sets: payload },
                                        window,
                                        cx,
                                    );
                                }
                            }
                        })),
                );
            }
            grid = grid.child(row);
        }
        grid
    }

    fn process_scheduling_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let state = modal.args["state"].clone();
        let loaded = state.is_object();
        let affinity_ready = loaded && state["affinity"].as_u64().is_some_and(|m| m != 0);
        let cpu_sets_ready = loaded && state["cpuSets"].is_array();
        let affinity = state["affinity"]
            .as_u64()
            .filter(|&m| m != 0)
            .map(|mask| format!("0x{mask:016X}"))
            .unwrap_or_else(|| label("governor.common.unavailable"));
        let affinity_controls = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.scheduling_presets(id, None, PresetKind::Affinity, affinity_ready, cx))
            .child(self.cpu_pool(id, PresetKind::Affinity, None, &state, affinity_ready, cx))
            .child(self.scheduling_input(id, AFFINITY_FORM, affinity_ready, window, cx));
        let cpu_set_controls = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.scheduling_presets(id, None, PresetKind::CpuSets, cpu_sets_ready, cx))
            .child(self.cpu_pool(id, PresetKind::CpuSets, None, &state, cpu_sets_ready, cx))
            .child(self.scheduling_input(id, CPU_SETS_FORM, cpu_sets_ready, window, cx));
        let ideal_controls = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.scheduling_presets(id, None, PresetKind::Ideal, loaded, cx))
            .child(self.scheduling_input(id, IDEAL_FORM, loaded, window, cx));

        let io_current_str = state["ioPriority"].as_str();
        let io_selected = io_current_str.and_then(|current| {
            SETTABLE_IO_PRIORITIES
                .iter()
                .position(|(_, name)| *name == current)
        });
        let io = self.select(
            format!("scheduling-{id}-io"),
            label("governor.scheduling.ioPriority.label"),
            SETTABLE_IO_PRIORITIES
                .iter()
                .map(|(_, name)| label(&format!("governor.scheduling.ioPriority.{name}")))
                .collect(),
            io_selected,
            !loaded,
            move |this, index, window, cx| {
                this.apply_process_change(
                    id,
                    SchedulingChange::IoPriority {
                        priority: SETTABLE_IO_PRIORITIES[index].0,
                    },
                    window,
                    cx,
                );
            },
            cx,
        );

        let memory_current_str = state["memoryPriority"].as_str();
        let memory_selected = memory_current_str.and_then(|current| {
            MEMORY_PRIORITIES
                .iter()
                .position(|(_, name)| *name == current)
        });
        let memory = self.select(
            format!("scheduling-{id}-memory"),
            label("governor.scheduling.memoryPriority.label"),
            MEMORY_PRIORITIES
                .iter()
                .map(|(_, name)| label(&format!("governor.scheduling.memoryPriority.{name}")))
                .collect(),
            memory_selected,
            !loaded,
            move |this, index, window, cx| {
                this.apply_process_change(
                    id,
                    SchedulingChange::MemoryPriority {
                        priority: MEMORY_PRIORITIES[index].0,
                    },
                    window,
                    cx,
                );
            },
            cx,
        );

        let priorities_readout = {
            let mut parts = Vec::new();
            if let Some(io_s) = io_current_str {
                parts.push(label(&format!("governor.scheduling.ioPriority.{io_s}")));
            }
            if let Some(mem_s) = memory_current_str {
                parts.push(label(&format!(
                    "governor.scheduling.memoryPriority.{mem_s}"
                )));
            }
            parts.join(" · ")
        };

        let priorities = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label("governor.scheduling.ioPriority.label"))
                    .child(io),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label("governor.scheduling.memoryPriority.label"))
                    .child(memory),
            );

        let boost = self.toggle(
            format!("scheduling-{id}-boost"),
            label("governor.scheduling.priorityBoost.label"),
            boolean(&state, "priorityBoost"),
            !loaded || !state["priorityBoost"].is_boolean(),
            move |this, enabled, window, cx| {
                this.apply_process_change(
                    id,
                    SchedulingChange::PriorityBoost { enabled },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );

        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
        let xlst_bound_summary = self.data.get("governor").and_then(|gov| {
            let xlst = &gov["xlst"];
            if !boolean(xlst, "running") {
                return None;
            }
            xlst["boundPids"]
                .get(pid.to_string())
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });

        let job_quota_val = &state["jobQuota"];
        let cur_cpu_cap = job_quota_val["cpuCapPercent"].as_f64();
        let cur_mem_cap = job_quota_val["memoryCapMb"].as_u64();
        let cur_scheduling_class = job_quota_val["schedulingClass"]
            .as_u64()
            .filter(|class| *class <= 9)
            .map(|class| class as u8);
        let time_slice_index = cur_scheduling_class
            .and_then(|class| TIME_SLICES.iter().position(|(value, _)| *value == class))
            .map_or(0, |index| index + 1);
        let job_readout = {
            let mut parts = Vec::new();
            if let Some(cpu) = cur_cpu_cap {
                parts.push(tr!(
                    "governor.scheduling.jobQuota.cpuReadout",
                    value = format!("{cpu:.1}")
                ));
            }
            if let Some(mb) = cur_mem_cap {
                parts.push(tr!("governor.scheduling.jobQuota.memReadout", value = mb));
            }
            if let Some(class) = cur_scheduling_class {
                let key = TIME_SLICES
                    .iter()
                    .find(|(value, _)| *value == class)
                    .map_or("standard", |(_, key)| *key);
                parts.push(label(&format!("governor.scheduling.timeSlice.{key}")));
            }
            if parts.is_empty() {
                label("governor.scheduling.jobQuota.none")
            } else {
                parts.join(" · ")
            }
        };
        let quota_editable = loaded
            && modal
                .args
                .get("controllable")
                .and_then(Value::as_bool)
                .unwrap_or(true)
            && !argus_core::actions::is_xlst_ecosystem_image(text(&modal.args, "imageName"));
        let time_slice = self.select(
            format!("scheduling-{id}-time-slice"),
            label("governor.scheduling.timeSlice.label"),
            std::iter::once(label("governor.rules.unset"))
                .chain(
                    TIME_SLICES
                        .iter()
                        .map(|(_, key)| label(&format!("governor.scheduling.timeSlice.{key}"))),
                )
                .collect(),
            Some(time_slice_index),
            !quota_editable,
            move |this, index, window, cx| {
                let scheduling_class = if index == 0 {
                    None
                } else {
                    Some(TIME_SLICES[index - 1].0)
                };
                this.apply_process_change(
                    id,
                    SchedulingChange::JobQuota {
                        quota: JobQuota {
                            cpu_cap_percent: cur_cpu_cap.map(|value| value as f32),
                            memory_cap_mb: cur_mem_cap,
                            scheduling_class,
                        },
                    },
                    window,
                    cx,
                );
            },
            cx,
        );
        let mut job_inputs_row = div().flex().flex_wrap().items_end().gap(px(10.));
        if let Some(cpu_in) = self.overlay.forms.get(JOB_CPU_CAP_FORM) {
            job_inputs_row = job_inputs_row.child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("governor.scheduling.jobQuota.cpuCap")),
                    )
                    .child(self.text_field(
                        cpu_in,
                        Input::new(cpu_in).font_family(theme::MONO_FONT),
                        Field::Boxed,
                        label("governor.scheduling.jobQuota.cpuPlaceholder").into(),
                        quota_editable,
                        window,
                        cx,
                    )),
            );
        }
        if let Some(mem_in) = self.overlay.forms.get(JOB_MEM_CAP_FORM) {
            job_inputs_row = job_inputs_row.child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("governor.scheduling.jobQuota.memoryCap")),
                    )
                    .child(self.text_field(
                        mem_in,
                        Input::new(mem_in).font_family(theme::MONO_FONT),
                        Field::Boxed,
                        label("governor.scheduling.jobQuota.memoryPlaceholder").into(),
                        quota_editable,
                        window,
                        cx,
                    )),
            );
        }
        job_inputs_row = job_inputs_row
            .child(
                self.btn_small(
                    format!("scheduling-{id}-job-apply"),
                    label("governor.dialog.apply"),
                    None,
                    Tone::Plain,
                )
                .inert_dimmed(!quota_editable)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_job_quota(id, false, window, cx);
                })),
            )
            .child(
                self.btn_small(
                    format!("scheduling-{id}-job-clear"),
                    label("governor.scheduling.jobQuota.clear"),
                    None,
                    Tone::Ghost,
                )
                .inert_dimmed(
                    !quota_editable
                        || (cur_cpu_cap.is_none()
                            && cur_mem_cap.is_none()
                            && cur_scheduling_class.is_none()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_job_quota(id, true, window, cx);
                })),
            );
        let job_controls = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .w(px(220.))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("governor.scheduling.timeSlice.label")),
                    )
                    .child(time_slice),
            )
            .child(job_inputs_row)
            .child(
                div()
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(label("governor.scheduling.jobQuota.hint")),
            )
            .child(
                div()
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(label("governor.scheduling.timeSlice.hint")),
            );

        let mut body = div()
            .px(px(24.))
            .pt(px(22.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(self.dialog_title(modal.title.clone()))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(show_process(modal)),
                    ),
            )
            .when_some(xlst_bound_summary, |b, summary| {
                b.child(
                    div()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(p.accent.opacity(0.45))
                        .bg(p.accent.opacity(0.08))
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .child(icon("BoltIcon", p.accent).size(px(16.)).mt(px(1.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(theme::font(12.5))
                                        .font_weight(theme::LABEL_WEIGHT)
                                        .text_color(p.ink)
                                        .child(label("governor.scheduling.xlstBoundTitle")),
                                )
                                .child(
                                    div().text_size(theme::font(12.)).text_color(p.muted).child(
                                        tr!("governor.scheduling.xlstBoundBody", summary = summary),
                                    ),
                                ),
                        ),
                )
            });
        if !loaded {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(self.spinner(14., p.accent))
                    .child(label("governor.common.loading")),
            );
        }
        body = body.when_some(modal.error.clone(), |body, error| {
            body.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.danger)
                    .child(error),
            )
        });
        let body = body
            .child(self.scheduling_section(
                label("governor.scheduling.affinity.label"),
                affinity,
                affinity_controls,
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.cpuSets.label"),
                show_cpu_sets(&state["cpuSets"]),
                cpu_set_controls,
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.priorities"),
                priorities_readout,
                priorities,
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.priorityBoost.label"),
                if state["priorityBoost"].is_boolean() {
                    label(if boolean(&state, "priorityBoost") {
                        "governor.common.enabled"
                    } else {
                        "governor.common.disabled"
                    })
                } else {
                    label("governor.common.unavailable")
                },
                div().child(boost),
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.ideal.label"),
                show_ideal(&state["ideal"]),
                ideal_controls,
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.jobQuota.label"),
                job_readout,
                job_controls,
            ));
        dialog
            .child(self.dialog_body(id).child(body))
            .footer(self.measure(id, 1).child(self.scheduling_footer(id, cx)))
    }

    fn mark_inspector_pending(args: &mut Value, tab: &str, pid: u32) {
        match tab {
            "modules" => args["modulesPending"] = json!(true),
            "memoryMap" => args["memoryMapPending"] = json!(true),
            "handles" => args["handlesPending"] = json!(true),
            "files" => args["filesPending"] = json!(true),
            "waitChain" if pid != std::process::id() => args["waitChainPending"] = json!(true),
            "threads" => args["threadsPending"] = json!(true),
            _ => {}
        }
    }

    fn dispatch_inspector_rpc(
        &mut self,
        pid: u32,
        create_time: i64,
        name: String,
        tab: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let meta = RequestMeta {
            create_time: Some(create_time),
            target_name: Some(name),
            ..Default::default()
        };
        let cmd = match tab {
            "modules" => AppCommand::ProcessModules { pid, create_time },
            "memoryMap" => AppCommand::ProcessMemoryMap { pid, create_time },
            "handles" => AppCommand::ProcessHandles { pid, create_time },
            "files" => AppCommand::ProcessFiles { pid, create_time },
            "waitChain" => {
                if pid == std::process::id() {
                    return;
                }
                AppCommand::WaitChains { pid, create_time }
            }
            _ => AppCommand::ProcessThreads { pid, create_time },
        };
        self.request(cmd, None, meta, window, cx);
    }

    fn switch_inspector_tab(
        &mut self,
        id: u64,
        next_tab: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rpc_needed = if let Some(modal) = self
            .overlay
            .modal
            .as_mut()
            .filter(|m| m.id == id && m.kind == ModalKind::Threads)
        {
            modal.args["tab"] = json!(next_tab);
            modal.error = None;
            let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
            let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
            let name = text(&modal.args, "name").to_owned();
            let already = match next_tab {
                "modules" => {
                    modal.args["modules"].is_array() || boolean(&modal.args, "modulesPending")
                }
                "memoryMap" => {
                    modal.args["memoryMap"].is_object() || boolean(&modal.args, "memoryMapPending")
                }
                "handles" => {
                    modal.args["handles"].is_object() || boolean(&modal.args, "handlesPending")
                }
                "files" => modal.args["files"].is_object() || boolean(&modal.args, "filesPending"),
                "waitChain" => {
                    pid == std::process::id()
                        || modal.args["waitChain"].is_object()
                        || boolean(&modal.args, "waitChainPending")
                }
                _ => modal.args["threads"].is_array() || boolean(&modal.args, "threadsPending"),
            };
            if !already && self.options.fixture.is_none() && pid > 0 {
                Self::mark_inspector_pending(&mut modal.args, next_tab, pid);
                Some((pid, create_time, name))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((pid, create_time, name)) = rpc_needed {
            self.dispatch_inspector_rpc(pid, create_time, name, next_tab, window, cx);
        }
        window.refresh();
        cx.notify();
    }

    fn process_threads_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let active_tab = {
            let t = text(&modal.args, "tab");
            if matches!(
                t,
                "threads" | "modules" | "memoryMap" | "waitChain" | "handles" | "files"
            ) {
                t.to_owned()
            } else {
                "threads".to_owned()
            }
        };
        let query = text(&modal.args, "query").to_owned();
        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;

        let tab_defs: [(&'static str, &'static str, &'static str); 6] = [
            ("threads", "governor.inspector.tab.threads", "TreeIcon"),
            ("modules", "governor.inspector.tab.modules", "LayersIcon"),
            (
                "memoryMap",
                "governor.inspector.tab.memoryMap",
                "MemoryIcon",
            ),
            ("waitChain", "governor.inspector.tab.waitChain", "PulseIcon"),
            ("handles", "governor.inspector.tab.handles", "HandleLeakIcon"),
            ("files", "governor.inspector.tab.files", "FolderIcon"),
        ];
        let mut tab_bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .p(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (tab_key, label_key, glyph) in tab_defs {
            let selected = active_tab == tab_key;
            tab_bar = tab_bar.child(
                self.btn_small(
                    format!("inspector-{id}-tab-{tab_key}"),
                    label(label_key),
                    Some(glyph),
                    if selected { Tone::Accent } else { Tone::Ghost },
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.switch_inspector_tab(id, tab_key, window, cx);
                })),
            );
        }

        let search_placeholder = match active_tab.as_str() {
            "modules" => label("governor.inspector.modules.searchPlaceholder"),
            "memoryMap" => label("governor.inspector.memoryMap.searchPlaceholder"),
            "waitChain" => label("governor.inspector.waitChain.searchPlaceholder"),
            "handles" => label("governor.inspector.handles.searchPlaceholder"),
            "files" => label("governor.inspector.files.searchPlaceholder"),
            _ => label("governor.threads.searchPlaceholder"),
        };

        // Search input + Refresh button
        let mut toolbar = div().flex().items_center().gap(px(8.));
        if let Some(search_input) = self.overlay.forms.get(THREAD_SEARCH_FORM) {
            toolbar = toolbar.child(div().flex_1().min_w_0().child(self.text_field(
                search_input,
                Input::new(search_input),
                Field::Boxed,
                search_placeholder.into(),
                true,
                window,
                cx,
            )));
        }
        toolbar = toolbar.child(
            self.btn_small(
                format!("scheduling-{id}-threads-refresh"),
                label("governor.threads.refresh"),
                Some("RefreshIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.refresh_scheduling_threads(id, window, cx);
            })),
        );

        let is_loading = match active_tab.as_str() {
            "modules" => !modal.args["modules"].is_array() && modal.error.is_none(),
            "memoryMap" => !modal.args["memoryMap"].is_object() && modal.error.is_none(),
            "handles" => !modal.args["handles"].is_object() && modal.error.is_none(),
            "files" => !modal.args["files"].is_object() && modal.error.is_none(),
            "waitChain" => {
                pid != std::process::id()
                    && !modal.args["waitChain"].is_object()
                    && modal.error.is_none()
            }
            _ => !modal.args["threads"].is_array() && modal.error.is_none(),
        };

        let tab_content = match active_tab.as_str() {
            "modules" => self.inspector_modules_tab(modal, &query, cx),
            "memoryMap" => self.inspector_memory_map_tab(modal, &query, cx),
            "waitChain" => self.inspector_wait_chain_tab(modal, &query),
            "handles" => self.inspector_handles_tab(modal, &query, cx),
            "files" => self.inspector_files_tab(modal, &query, cx),
            _ => self.inspector_threads_tab(modal, &query, window, cx),
        };

        let mut body = div()
            .px(px(24.))
            .pt(px(22.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(self.dialog_title(modal.title.clone()))
                            .child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.muted)
                                    .child(show_process(modal)),
                            ),
                    )
                    .child(tab_bar),
            )
            .child(toolbar);

        if is_loading {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(self.spinner(14., p.accent))
                    .child(label("governor.common.loading")),
            );
        }
        body = body.when_some(modal.error.clone(), |body, error| {
            body.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.danger)
                    .child(error),
            )
        });
        let body = body.child(tab_content);
        dialog
            .child(self.dialog_body(id).child(body))
            .footer(self.measure(id, 1).child(self.scheduling_footer(id, cx)))
    }

    fn inspector_threads_tab(
        &mut self,
        modal: &Modal,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = modal.id;
        let loaded = modal.args["threads"].is_array();
        let all_threads = values(&modal.args["threads"]).to_vec();
        let sort_key = {
            let k = text(&modal.args, "sortKey");
            if k.is_empty() { "switches" } else { k }.to_owned()
        };
        let sort_desc = modal
            .args
            .get("sortDesc")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let protected = is_protected_thread_target(&modal.args);

        let visible_threads = filter_and_sort_threads(&all_threads, query, &sort_key, sort_desc);

        let selected_tid = modal.args["selectedTid"]
            .as_u64()
            .and_then(|tid| u32::try_from(tid).ok());
        let selected = selected_tid.and_then(|tid| {
            all_threads
                .iter()
                .find(|thread| thread["tid"].as_u64() == Some(u64::from(tid)))
                .cloned()
        });

        let columns: [(&'static str, &'static str, f32, bool); 6] = [
            ("tid", "governor.threads.columns.tid", 66., false),
            ("module", "governor.threads.columns.module", 150., false),
            (
                "description",
                "governor.threads.columns.description",
                148.,
                false,
            ),
            ("state", "governor.threads.columns.state", 88., false),
            ("priority", "governor.threads.columns.priority", 66., true),
            ("switches", "governor.threads.columns.switches", 104., true),
        ];
        let mut header_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .rounded_t(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (col_key, label_key, width, default_desc) in columns {
            let is_sorted = sort_key == col_key;
            let arrow = if is_sorted {
                if sort_desc { " ↓" } else { " ↑" }
            } else {
                ""
            };
            let title = format!("{}{arrow}", label(label_key));
            let cell = div()
                .id(format!("scheduling-{id}-col-{col_key}"))
                .when(col_key == "description", |d| d.flex_1().min_w(px(width)))
                .when(col_key != "description", |d| d.w(px(width)).flex_shrink_0())
                .cursor_pointer()
                .truncate()
                .text_size(theme::font(11.5))
                .font_weight(theme::LABEL_WEIGHT)
                .text_color(if is_sorted { p.ink } else { p.muted })
                .hover(|s| s.text_color(p.ink))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(m) = this
                        .overlay
                        .modal
                        .as_mut()
                        .filter(|m| m.id == id && m.kind == ModalKind::Threads)
                    {
                        let current = text(&m.args, "sortKey");
                        let cur_desc = m
                            .args
                            .get("sortDesc")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        if current == col_key || (current.is_empty() && col_key == "switches") {
                            m.args["sortKey"] = json!(col_key);
                            m.args["sortDesc"] = json!(!cur_desc);
                        } else {
                            m.args["sortKey"] = json!(col_key);
                            m.args["sortDesc"] = json!(default_desc);
                        }
                        window.refresh();
                        cx.notify();
                    }
                }))
                .child(title);
            header_row = header_row.child(cell);
        }

        let scroll = scrollbar::fresh_handle("scheduling-threads", id);
        let mut list = div()
            .id(format!("scheduling-{id}-thread-list"))
            .relative()
            .max_h(px(260.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for thread in &visible_threads {
            let Some(tid) = thread["tid"]
                .as_u64()
                .and_then(|tid| u32::try_from(tid).ok())
            else {
                continue;
            };
            let active = selected_tid == Some(tid);
            let module_display = thread_module_or_address(thread);
            let description_raw = text(thread, "description");
            let description = if !description_raw.is_empty() {
                description_raw.to_owned()
            } else {
                label("governor.threads.noDescription")
            };
            let priority = thread["priority"].as_i64().unwrap_or(0);
            let switches = thread["contextSwitches"].as_u64().unwrap_or(0);
            let suspended = boolean(thread, "suspended");
            let action_label = if suspended {
                label("governor.threads.resume")
            } else {
                label("governor.threads.suspend")
            };

            let mut row = div()
                .id(format!("scheduling-{id}-thread-{tid}"))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(if active {
                    p.accent.opacity(0.08)
                } else {
                    p.control_face
                })
                .hover(|style| style.bg(p.hover))
                .px(px(10.))
                .py(px(7.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(66.))
                                .flex_shrink_0()
                                .font_family(theme::MONO_FONT)
                                .text_size(theme::font(12.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.ink)
                                .child(tid.to_string()),
                        )
                        .child(
                            div()
                                .w(px(150.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(theme::font(12.))
                                .text_color(p.ink)
                                .child(module_display),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(148.))
                                .truncate()
                                .text_size(theme::font(12.))
                                .text_color(if description_raw.is_empty() {
                                    p.faint
                                } else {
                                    p.muted
                                })
                                .child(description),
                        )
                        .child(div().w(px(88.)).flex_shrink_0().child(self.state_pill(
                            thread_state(thread),
                            if suspended { "warn" } else { "ok" },
                        )))
                        .child(
                            div()
                                .w(px(66.))
                                .flex_shrink_0()
                                .font_family(theme::MONO_FONT)
                                .text_size(theme::font(12.))
                                .text_color(p.ink)
                                .child(priority.to_string()),
                        )
                        .child(
                            div()
                                .w(px(104.))
                                .flex_shrink_0()
                                .font_family(theme::MONO_FONT)
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(theme::count(switches as f64)),
                        ),
                );

            if !protected {
                row = row.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            self.btn_small(
                                format!("scheduling-{id}-thread-{tid}-suspend"),
                                action_label,
                                None,
                                Tone::Plain,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.apply_thread_action(
                                        id,
                                        tid,
                                        if suspended {
                                            ThreadAction::Resume
                                        } else {
                                            ThreadAction::Suspend
                                        },
                                        window,
                                        cx,
                                    );
                                },
                            )),
                        )
                        .child(
                            self.btn_small(
                                format!("scheduling-{id}-thread-{tid}-end"),
                                label("governor.threads.terminate.action"),
                                None,
                                Tone::Danger,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.confirm_thread_termination(id, tid, window, cx);
                                },
                            )),
                        ),
                );
            }

            let row = row.on_click(cx.listener(move |this, _, window, cx| {
                this.select_scheduling_thread(id, tid, window, cx);
            }));
            list = list.child(row);
        }

        if loaded && visible_threads.is_empty() {
            list = list.child(
                div()
                    .py(px(18.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if all_threads.is_empty() {
                        "governor.threads.empty"
                    } else {
                        "governor.threads.noMatch"
                    })),
            );
        }

        let table_card = div()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .overflow_hidden()
            .child(header_row)
            .child(div().relative().child(list).child(scrollbar::scrollbar(
                format!("scheduling-{id}-thread-scrollbar"),
                &scroll,
                p.dark,
            )));

        let details = if let Some(thread) = selected {
            self.thread_details(modal, &thread, window, cx)
        } else {
            div()
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .p(px(12.))
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label(if selected_tid.is_some() {
                    "governor.threads.gone"
                } else {
                    "governor.threads.select"
                }))
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(table_card)
            .child(details)
            .into_any_element()
    }

    fn inspector_modules_tab(
        &self,
        modal: &Modal,
        query: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = modal.id;
        let loaded = modal.args["modules"].is_array();
        let all_modules = values(&modal.args["modules"]).to_vec();
        let sort_key = {
            let k = text(&modal.args, "modSortKey");
            if k.is_empty() { "name" } else { k }.to_owned()
        };
        let sort_desc = modal
            .args
            .get("modSortDesc")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let visible = filter_and_sort_modules(&all_modules, query, &sort_key, sort_desc);

        let columns: [(&'static str, &'static str, f32, bool); 6] = [
            ("name", "governor.inspector.modules.col.name", 136., false),
            ("base", "governor.inspector.modules.col.base", 122., false),
            ("size", "governor.inspector.modules.col.size", 78., true),
            (
                "version",
                "governor.inspector.modules.col.version",
                94.,
                false,
            ),
            (
                "publisher",
                "governor.inspector.modules.col.publisher",
                114.,
                false,
            ),
            ("path", "governor.inspector.modules.col.path", 140., false),
        ];
        let mut header_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .rounded_t(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (col_key, label_key, width, default_desc) in columns {
            let is_sorted = sort_key == col_key;
            let arrow = if is_sorted {
                if sort_desc { " ↓" } else { " ↑" }
            } else {
                ""
            };
            let title = format!("{}{arrow}", label(label_key));
            let cell = div()
                .id(format!("inspector-{id}-mod-col-{col_key}"))
                .when(col_key == "path", |d| d.flex_1().min_w(px(width)))
                .when(col_key != "path", |d| d.w(px(width)).flex_shrink_0())
                .cursor_pointer()
                .truncate()
                .text_size(theme::font(11.5))
                .font_weight(theme::LABEL_WEIGHT)
                .text_color(if is_sorted { p.ink } else { p.muted })
                .hover(|s| s.text_color(p.ink))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(m) = this
                        .overlay
                        .modal
                        .as_mut()
                        .filter(|m| m.id == id && m.kind == ModalKind::Threads)
                    {
                        let current = text(&m.args, "modSortKey");
                        let cur_desc = m
                            .args
                            .get("modSortDesc")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        if current == col_key || (current.is_empty() && col_key == "name") {
                            m.args["modSortKey"] = json!(col_key);
                            m.args["modSortDesc"] = json!(!cur_desc);
                        } else {
                            m.args["modSortKey"] = json!(col_key);
                            m.args["modSortDesc"] = json!(default_desc);
                        }
                        window.refresh();
                        cx.notify();
                    }
                }))
                .child(title);
            header_row = header_row.child(cell);
        }

        let scroll = scrollbar::fresh_handle("inspector-modules", id);
        let mut list = div()
            .id(format!("inspector-{id}-modules-list"))
            .relative()
            .max_h(px(390.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for (idx, m) in visible.iter().enumerate() {
            let name = text(m, "name").to_owned();
            let base = format!("0x{:016X}", m["base"].as_u64().unwrap_or(0));
            let size = theme::bytes(m["size"].as_u64().unwrap_or(0) as f64, false);
            let version = {
                let v = text(m, "version");
                if v.is_empty() {
                    "--".to_owned()
                } else {
                    v.to_owned()
                }
            };
            let publisher = {
                let pub_s = text(m, "publisher");
                if pub_s.is_empty() {
                    "--".to_owned()
                } else {
                    pub_s.to_owned()
                }
            };
            let path = text(m, "path").to_owned();
            let reveal_path = path.clone();
            let has_path = !reveal_path.is_empty();

            let row = div()
                .id(format!("inspector-{id}-module-{idx}"))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(p.control_face)
                .when(has_path, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(p.hover))
                        .tooltip(|window, cx| {
                            widgets::tooltip(
                                label("governor.inspector.modules.revealHint"),
                                window,
                                cx,
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !reveal_path.is_empty() {
                                this.request(
                                    AppCommand::RevealInExplorer {
                                        path: reveal_path.clone(),
                                    },
                                    None,
                                    RequestMeta::default(),
                                    window,
                                    cx,
                                );
                            }
                        }))
                })
                .px(px(10.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(136.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(12.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(name),
                )
                .child(
                    div()
                        .w(px(122.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(base),
                )
                .child(
                    div()
                        .w(px(78.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(12.))
                        .text_color(p.ink)
                        .child(size),
                )
                .child(
                    div()
                        .w(px(94.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(version),
                )
                .child(
                    div()
                        .w(px(114.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(publisher),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140.))
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(path),
                );
            list = list.child(row);
        }

        if loaded && visible.is_empty() {
            list = list.child(
                div()
                    .py(px(18.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if all_modules.is_empty() {
                        "governor.inspector.modules.empty"
                    } else {
                        "governor.inspector.modules.noMatch"
                    })),
            );
        }

        let summary = loaded.then(|| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(theme::font(11.5))
                .text_color(p.muted)
                .child(tr!(
                    "governor.inspector.modules.count",
                    shown = visible.len(),
                    total = all_modules.len()
                ))
                .child(label("governor.inspector.modules.revealHint"))
                .into_any_element()
        });

        let table_card = div()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .overflow_hidden()
            .child(header_row)
            .child(div().relative().child(list).child(scrollbar::scrollbar(
                format!("inspector-{id}-modules-scrollbar"),
                &scroll,
                p.dark,
            )));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(summary)
            .child(table_card)
            .into_any_element()
    }

    fn inspector_handles_tab(
        &self,
        modal: &Modal,
        query: &str,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = modal.id;
        let report = &modal.args["handles"];
        let loaded = report.is_object();
        let all = values(&report["handles"]).to_vec();
        let incomplete = boolean(report, "incomplete");
        let visible = filter_handles(&all, query);

        let columns: [(&'static str, f32); 4] = [
            ("governor.inspector.handles.col.handle", 96.),
            ("governor.inspector.handles.col.type", 132.),
            ("governor.inspector.handles.col.name", 0.),
            ("governor.inspector.handles.col.access", 92.),
        ];
        let mut header_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .rounded_t(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (label_key, width) in columns {
            header_row = header_row.child(
                div()
                    .when(width == 0., |d| d.flex_1().min_w(px(140.)))
                    .when(width != 0., |d| d.w(px(width)).flex_shrink_0())
                    .truncate()
                    .text_size(theme::font(11.5))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.muted)
                    .child(label(label_key)),
            );
        }

        let scroll = scrollbar::fresh_handle("inspector-handles", id);
        let mut list = div()
            .id(format!("inspector-{id}-handles-list"))
            .relative()
            .max_h(px(390.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for (idx, h) in visible.iter().enumerate() {
            let raw = format!("0x{:X}", h["handle"].as_u64().unwrap_or(0));
            let object_type = {
                let t = text(h, "objectType");
                if t.is_empty() { "--".to_owned() } else { t.to_owned() }
            };
            let name = text(h, "name").to_owned();
            let has_name = !name.is_empty();
            let access = format!("0x{:X}", h["access"].as_u64().unwrap_or(0));
            let row = div()
                .id(format!("inspector-{id}-handle-{idx}"))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(p.control_face)
                .px(px(10.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(96.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(raw),
                )
                .child(
                    div()
                        .w(px(132.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(12.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(object_type),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140.))
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(if has_name { p.muted } else { p.faint })
                        .child(if has_name { name } else { "--".to_owned() }),
                )
                .child(
                    div()
                        .w(px(92.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(access),
                );
            list = list.child(row);
        }

        if loaded && visible.is_empty() {
            list = list.child(
                div()
                    .py(px(18.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if all.is_empty() {
                        "governor.inspector.handles.empty"
                    } else {
                        "governor.inspector.handles.noMatch"
                    })),
            );
        }

        let mut summary = loaded.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(theme::font(11.5))
                .text_color(p.muted)
                .child(tr!(
                    "governor.inspector.handles.count",
                    shown = visible.len(),
                    total = all.len()
                ))
                .into_any_element()
        });
        if loaded && incomplete {
            summary = Some(
                div()
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(label("governor.inspector.handles.incomplete"))
                    .into_any_element(),
            );
        }

        let table_card = div()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .overflow_hidden()
            .child(header_row)
            .child(div().relative().child(list).child(scrollbar::scrollbar(
                format!("inspector-{id}-handles-scrollbar"),
                &scroll,
                p.dark,
            )));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(summary)
            .child(table_card)
            .into_any_element()
    }

    fn inspector_files_tab(
        &self,
        modal: &Modal,
        query: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = modal.id;
        let report = &modal.args["files"];
        let loaded = report.is_object();
        let all = values(&report["files"]).to_vec();
        let incomplete = boolean(report, "incomplete");
        let visible = filter_files(&all, query);

        let columns: [(&'static str, f32); 3] = [
            ("governor.inspector.files.col.handle", 96.),
            ("governor.inspector.files.col.path", 0.),
            ("governor.inspector.files.col.access", 92.),
        ];
        let mut header_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .rounded_t(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (label_key, width) in columns {
            header_row = header_row.child(
                div()
                    .when(width == 0., |d| d.flex_1().min_w(px(180.)))
                    .when(width != 0., |d| d.w(px(width)).flex_shrink_0())
                    .truncate()
                    .text_size(theme::font(11.5))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.muted)
                    .child(label(label_key)),
            );
        }

        let scroll = scrollbar::fresh_handle("inspector-files", id);
        let mut list = div()
            .id(format!("inspector-{id}-files-list"))
            .relative()
            .max_h(px(390.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for (idx, f) in visible.iter().enumerate() {
            let raw = format!("0x{:X}", f["handle"].as_u64().unwrap_or(0));
            let path = text(f, "path").to_owned();
            let reveal_path = path.clone();
            let has_path = !path.is_empty();
            let access = f["access"]
                .as_u64()
                .map(|a| format!("0x{a:X}"))
                .unwrap_or_else(|| "--".to_owned());
            let row = div()
                .id(format!("inspector-{id}-file-{idx}"))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(p.control_face)
                .when(has_path, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(p.hover))
                        .tooltip(|window, cx| {
                            widgets::tooltip(
                                label("governor.inspector.files.revealHint"),
                                window,
                                cx,
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !reveal_path.is_empty() {
                                this.request(
                                    AppCommand::RevealInExplorer {
                                        path: reveal_path.clone(),
                                    },
                                    None,
                                    RequestMeta::default(),
                                    window,
                                    cx,
                                );
                            }
                        }))
                })
                .px(px(10.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(96.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(raw),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(if has_path { p.ink } else { p.faint })
                        .child(if has_path { path } else { "--".to_owned() }),
                )
                .child(
                    div()
                        .w(px(92.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(access),
                );
            list = list.child(row);
        }

        if loaded && visible.is_empty() {
            list = list.child(
                div()
                    .py(px(18.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if all.is_empty() {
                        "governor.inspector.files.empty"
                    } else {
                        "governor.inspector.files.noMatch"
                    })),
            );
        }

        let mut summary = loaded.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(theme::font(11.5))
                .text_color(p.muted)
                .child(tr!(
                    "governor.inspector.files.count",
                    shown = visible.len(),
                    total = all.len()
                ))
                .into_any_element()
        });
        if loaded && incomplete {
            summary = Some(
                div()
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(label("governor.inspector.files.incomplete"))
                    .into_any_element(),
            );
        }

        let table_card = div()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .overflow_hidden()
            .child(header_row)
            .child(div().relative().child(list).child(scrollbar::scrollbar(
                format!("inspector-{id}-files-scrollbar"),
                &scroll,
                p.dark,
            )));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(summary)
            .child(table_card)
            .into_any_element()
    }

    fn inspector_memory_map_tab(
        &self,
        modal: &Modal,
        query: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = modal.id;
        let report = &modal.args["memoryMap"];
        let loaded = report.is_object();
        let all_regions = values(&report["regions"]).to_vec();
        let sort_key = {
            let k = text(&modal.args, "memSortKey");
            if k.is_empty() { "committed" } else { k }.to_owned()
        };
        let sort_desc = modal
            .args
            .get("memSortDesc")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let visible = filter_and_sort_memory_regions(&all_regions, query, &sort_key, sort_desc);
        let total_matching = visible.len();

        let metric_box = |title: String, val: u64| -> AnyElement {
            div()
                .flex_1()
                .min_w(px(124.))
                .p(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(title),
                )
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(13.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(theme::bytes(val as f64, false)),
                )
                .into_any_element()
        };

        let summary_bar = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(metric_box(
                label("governor.inspector.memoryMap.privateCommitted"),
                report["privateCommitted"].as_u64().unwrap_or(0),
            ))
            .child(metric_box(
                label("governor.inspector.memoryMap.imageCommitted"),
                report["imageCommitted"].as_u64().unwrap_or(0),
            ))
            .child(metric_box(
                label("governor.inspector.memoryMap.mappedCommitted"),
                report["mappedCommitted"].as_u64().unwrap_or(0),
            ))
            .child(metric_box(
                label("governor.inspector.memoryMap.shareableCommitted"),
                report["shareableCommitted"].as_u64().unwrap_or(0),
            ))
            .child(metric_box(
                label("governor.inspector.memoryMap.totalReserved"),
                report["totalReserved"].as_u64().unwrap_or(0),
            ));

        let columns: [(&'static str, &'static str, f32, bool); 6] = [
            ("base", "governor.inspector.memoryMap.col.base", 124., false),
            ("kind", "governor.inspector.memoryMap.col.kind", 82., false),
            (
                "committed",
                "governor.inspector.memoryMap.col.committed",
                84.,
                true,
            ),
            (
                "reserved",
                "governor.inspector.memoryMap.col.reserved",
                84.,
                true,
            ),
            (
                "protection",
                "governor.inspector.memoryMap.col.protection",
                126.,
                true,
            ),
            (
                "mappedFile",
                "governor.inspector.memoryMap.col.mappedFile",
                140.,
                false,
            ),
        ];
        let mut header_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .rounded_t(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (col_key, label_key, width, default_desc) in columns {
            let is_sorted = sort_key == col_key;
            let arrow = if is_sorted {
                if sort_desc { " ↓" } else { " ↑" }
            } else {
                ""
            };
            let title = format!("{}{arrow}", label(label_key));
            let cell = div()
                .id(format!("inspector-{id}-mem-col-{col_key}"))
                .when(col_key == "mappedFile", |d| d.flex_1().min_w(px(width)))
                .when(col_key != "mappedFile", |d| d.w(px(width)).flex_shrink_0())
                .cursor_pointer()
                .truncate()
                .text_size(theme::font(11.5))
                .font_weight(theme::LABEL_WEIGHT)
                .text_color(if is_sorted { p.ink } else { p.muted })
                .hover(|s| s.text_color(p.ink))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(m) = this
                        .overlay
                        .modal
                        .as_mut()
                        .filter(|m| m.id == id && m.kind == ModalKind::Threads)
                    {
                        let current = text(&m.args, "memSortKey");
                        let cur_desc = m
                            .args
                            .get("memSortDesc")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        if current == col_key || (current.is_empty() && col_key == "committed") {
                            m.args["memSortKey"] = json!(col_key);
                            m.args["memSortDesc"] = json!(!cur_desc);
                        } else {
                            m.args["memSortKey"] = json!(col_key);
                            m.args["memSortDesc"] = json!(default_desc);
                        }
                        window.refresh();
                        cx.notify();
                    }
                }))
                .child(title);
            header_row = header_row.child(cell);
        }

        let scroll = scrollbar::fresh_handle("inspector-memmap", id);
        let mut list = div()
            .id(format!("inspector-{id}-memmap-list"))
            .relative()
            .max_h(px(330.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for (idx, reg) in visible.iter().take(MAX_RENDERED_MEMORY_REGIONS).enumerate() {
            let base = format!("0x{:016X}", reg["base"].as_u64().unwrap_or(0));
            let kind_str = memory_region_kind_label(text(reg, "kind"));
            let committed = theme::bytes(reg["committed"].as_u64().unwrap_or(0) as f64, false);
            let reserved = theme::bytes(reg["reserved"].as_u64().unwrap_or(0) as f64, false);
            let prot = format_memory_protection(reg["protection"].as_u64().unwrap_or(0) as u32);
            let executable = boolean(reg, "executable");
            let mapped = {
                let f = text(reg, "mappedFile");
                if f.is_empty() {
                    "--".to_owned()
                } else {
                    f.to_owned()
                }
            };

            let prot_cell = div()
                .w(px(126.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.ink)
                        .child(prot),
                )
                .when(executable, |d| {
                    d.child(
                        self.state_pill(label("governor.inspector.memoryMap.executable"), "warn"),
                    )
                });

            let row = div()
                .id(format!("inspector-{id}-memreg-{idx}"))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(p.control_face)
                .hover(|s| s.bg(p.hover))
                .px(px(10.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(124.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(base),
                )
                .child(
                    div()
                        .w(px(82.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(12.))
                        .text_color(p.ink)
                        .child(kind_str),
                )
                .child(
                    div()
                        .w(px(84.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(12.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(committed),
                )
                .child(
                    div()
                        .w(px(84.))
                        .flex_shrink_0()
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(reserved),
                )
                .child(prot_cell)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140.))
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(mapped),
                );
            list = list.child(row);
        }

        if loaded && visible.is_empty() {
            list = list.child(
                div()
                    .py(px(18.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if all_regions.is_empty() {
                        "governor.inspector.memoryMap.empty"
                    } else {
                        "governor.inspector.memoryMap.noMatch"
                    })),
            );
        } else if total_matching > MAX_RENDERED_MEMORY_REGIONS {
            list = list.child(
                div()
                    .py(px(8.))
                    .px(px(10.))
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(tr!(
                        "governor.inspector.memoryMap.truncated",
                        shown = MAX_RENDERED_MEMORY_REGIONS,
                        total = total_matching
                    )),
            );
        }

        let incomplete_banner = (loaded && boolean(report, "incomplete")).then(|| {
            div()
                .text_size(theme::font(11.5))
                .text_color(p.muted)
                .child(label("governor.inspector.memoryMap.incomplete"))
                .into_any_element()
        });

        let table_card = div()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .overflow_hidden()
            .child(header_row)
            .child(div().relative().child(list).child(scrollbar::scrollbar(
                format!("inspector-{id}-memmap-scrollbar"),
                &scroll,
                p.dark,
            )));

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(summary_bar)
            .children(incomplete_banner)
            .child(table_card)
            .into_any_element()
    }

    fn inspector_wait_chain_tab(&self, modal: &Modal, query: &str) -> AnyElement {
        let p = self.nav.palette;
        let id = modal.id;
        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;

        if pid == std::process::id() {
            return div()
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .p(px(14.))
                .text_size(theme::font(12.5))
                .text_color(p.muted)
                .child(label("governor.inspector.waitChain.selfRefused"))
                .into_any_element();
        }

        let report = &modal.args["waitChain"];
        let loaded = report.is_object();
        let hung_windows = values(&report["hungWindows"]).to_vec();
        let all_chains = values(&report["chains"]).to_vec();
        let any_deadlock = all_chains.iter().any(|c| boolean(c, "cycle"));
        let total_threads = report["totalThreads"].as_u64().unwrap_or(0);
        let analyzed_threads = report["analyzedThreads"].as_u64().unwrap_or(0);
        let skipped_threads = report["skippedThreads"].as_u64().unwrap_or(0);
        let busy = boolean(report, "busy");

        let needle = query.trim().to_ascii_lowercase();
        let visible_chains: Vec<(bool, String)> = all_chains
            .iter()
            .map(|c| (boolean(c, "cycle"), format_wait_chain_row(c, pid)))
            .filter(|(_, formatted)| {
                needle.is_empty() || formatted.to_lowercase().contains(&needle)
            })
            .collect();

        let summary_bar =
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.ink)
                        .child(tr!(
                            "governor.inspector.waitChain.summary",
                            total = total_threads,
                            analyzed = analyzed_threads,
                            skipped = skipped_threads
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .when(any_deadlock, |d| {
                            d.child(self.state_pill(
                                label("governor.inspector.waitChain.deadlockDetected"),
                                "danger",
                            ))
                        })
                        .when(busy, |d| {
                            d.child(self.state_pill(
                                label("governor.inspector.waitChain.busyBadge"),
                                "warn",
                            ))
                        })
                        .when(
                            loaded && !any_deadlock && hung_windows.is_empty() && !busy,
                            |d| {
                                d.child(self.state_pill(
                                    label("governor.inspector.waitChain.normalBadge"),
                                    "ok",
                                ))
                            },
                        ),
                );

        let hung_banner = (!hung_windows.is_empty()).then(|| {
            let mut items = div().flex().flex_col().gap(px(3.));
            for hw in &hung_windows {
                let tid = hw["tid"].as_u64().unwrap_or(0);
                let win_title = {
                    let t = text(hw, "title");
                    if t.is_empty() {
                        label("governor.inspector.waitChain.untitledWindow")
                    } else {
                        t.to_owned()
                    }
                };
                items = items.child(div().text_size(theme::font(12.)).text_color(p.ink).child(
                    tr!(
                        "governor.inspector.waitChain.hungWindowItem",
                        tid = tid,
                        title = win_title
                    ),
                ));
            }
            div()
                .p(px(12.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.danger.opacity(0.55))
                .bg(p.danger.opacity(0.08))
                .flex()
                .items_start()
                .gap(px(10.))
                .child(icon("WarningIcon", p.danger).size(px(16.)).mt(px(1.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(theme::font(12.5))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.danger)
                                .child(label("governor.inspector.waitChain.hungBannerTitle")),
                        )
                        .child(items),
                )
                .into_any_element()
        });

        let scroll = scrollbar::fresh_handle("inspector-waitchain", id);
        let mut list = div()
            .id(format!("inspector-{id}-waitchain-list"))
            .relative()
            .max_h(px(330.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for (idx, (cycle, chain_str)) in visible_chains.iter().enumerate() {
            let row = div()
                .id(format!("inspector-{id}-chain-{idx}"))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(if *cycle {
                    p.danger.opacity(0.06)
                } else {
                    p.control_face
                })
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .when(*cycle, |d| {
                    d.child(self.state_pill(
                        label("governor.inspector.waitChain.deadlockBadge"),
                        "danger",
                    ))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(12.))
                        .text_color(p.ink)
                        .child(chain_str.clone()),
                );
            list = list.child(row);
        }

        if loaded && visible_chains.is_empty() {
            list = list.child(
                div()
                    .py(px(20.))
                    .px(px(12.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if busy {
                        "governor.inspector.waitChain.busyNotice"
                    } else if all_chains.is_empty() {
                        "governor.inspector.waitChain.healthy"
                    } else {
                        "governor.inspector.waitChain.noMatch"
                    })),
            );
        }

        let table_card = div()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .overflow_hidden()
            .child(div().relative().child(list).child(scrollbar::scrollbar(
                format!("inspector-{id}-waitchain-scrollbar"),
                &scroll,
                p.dark,
            )));

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(summary_bar)
            .children(hung_banner)
            .child(table_card)
            .into_any_element()
    }

    fn thread_details(
        &mut self,
        modal: &Modal,
        thread: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.nav.palette;
        let id = modal.id;
        let tid = thread["tid"].as_u64().unwrap_or(0) as u32;
        let priority = thread["priority"].as_i64().unwrap_or(0) as i32;
        let dynamic = thread["dynamicPriority"]
            .as_i64()
            .unwrap_or_else(|| i64::from(priority));
        let base = thread["basePriority"].as_i64().unwrap_or(0);

        debug_assert_eq!(THREAD_PRIORITY_LEVELS.len(), LEGAL_THREAD_PRIORITIES.len());
        let priority_index = THREAD_PRIORITY_LEVELS
            .iter()
            .position(|(level, _)| *level == priority);
        let priority_select = self.select(
            format!("scheduling-{id}-thread-{tid}-priority"),
            label("governor.threads.priority"),
            THREAD_PRIORITY_LEVELS
                .iter()
                .map(|(_, key)| label(&format!("governor.threads.priorityLevels.{key}")))
                .collect(),
            priority_index,
            false,
            move |this, index, window, cx| {
                this.apply_thread_action(
                    id,
                    tid,
                    ThreadAction::Priority {
                        priority: THREAD_PRIORITY_LEVELS[index].0,
                    },
                    window,
                    cx,
                );
            },
            cx,
        );

        let boost = self.toggle(
            format!("scheduling-{id}-thread-{tid}-boost"),
            label("governor.threads.boost"),
            boolean(thread, "boost"),
            !thread["boost"].is_boolean(),
            move |this, enabled, window, cx| {
                this.apply_thread_action(id, tid, ThreadAction::Boost { enabled }, window, cx);
            },
            window,
            cx,
        );

        let priority_controls = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(
                div()
                    .min_w(px(210.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label("governor.threads.priority"))
                    .child(priority_select),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label("governor.threads.boost"))
                    .child(boost),
            );

        let ideal_controls = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.scheduling_presets(id, Some(tid), PresetKind::Ideal, true, cx))
            .child(self.scheduling_input(id, THREAD_IDEAL_FORM, true, window, cx));

        let cpu_sets_pending = boolean(&modal.args, "cpuSetsPending");
        let cpu_sets_loaded =
            boolean(&modal.args, "cpuSetsLoaded") && modal.args["threadCpuSets"].is_array();
        let thread_cpu_state = json!({
            "cpuSets": modal.args["threadCpuSets"].clone(),
            "affinity": Value::Null,
        });
        let cpu_set_controls = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.scheduling_presets(id, Some(tid), PresetKind::CpuSets, cpu_sets_loaded, cx))
            .child(self.cpu_pool(
                id,
                PresetKind::CpuSets,
                Some(tid),
                &thread_cpu_state,
                cpu_sets_loaded,
                cx,
            ))
            .child(self.scheduling_input(id, THREAD_CPU_SETS_FORM, cpu_sets_loaded, window, cx));
        let current_cpu_sets = if cpu_sets_pending {
            label("governor.common.loading")
        } else {
            show_cpu_sets(&modal.args["threadCpuSets"])
        };

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!(
                        "governor.threads.selected",
                        tid = tid,
                        dynamic = dynamic,
                        base = base
                    )),
            )
            .child(self.scheduling_section(
                label("governor.threads.controls"),
                String::new(),
                priority_controls,
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.ideal.label"),
                show_ideal(&thread["ideal"]),
                ideal_controls,
            ))
            .child(self.scheduling_section(
                label("governor.scheduling.cpuSets.label"),
                current_cpu_sets,
                cpu_set_controls,
            ))
    }

    fn refresh_scheduling_threads(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let target = if let Some(modal) = self
            .overlay
            .modal
            .as_mut()
            .filter(|modal| modal.id == id && modal.kind == ModalKind::Threads)
        {
            modal.error = None;
            let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
            let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
            let name = text(&modal.args, "name").to_owned();
            let tab = {
                let t = text(&modal.args, "tab");
                if matches!(
                    t,
                    "threads" | "modules" | "memoryMap" | "waitChain" | "handles" | "files"
                ) {
                    t.to_owned()
                } else {
                    "threads".to_owned()
                }
            };
            if self.options.fixture.is_none() && pid > 0 {
                Self::mark_inspector_pending(&mut modal.args, &tab, pid);
                Some((pid, create_time, name, tab))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((pid, create_time, name, tab)) = target {
            self.dispatch_inspector_rpc(pid, create_time, name, &tab, window, cx);
        }
        window.refresh();
        cx.notify();
    }

    fn select_scheduling_thread(
        &mut self,
        id: u64,
        tid: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.id == id && modal.kind == ModalKind::Threads)
        else {
            return;
        };
        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
        let ideal = values(&modal.args["threads"])
            .iter()
            .find(|thread| thread["tid"].as_u64() == Some(u64::from(tid)))
            .and_then(|thread| thread["ideal"].as_u64())
            .map(|id| id.to_string())
            .unwrap_or_default();
        let query = modal.args["cpuSetsQuery"].as_u64().unwrap_or(0) + 1;
        if let Some(modal) = &mut self.overlay.modal {
            modal.args["selectedTid"] = json!(tid);
            modal.args["threadCpuSets"] = Value::Null;
            modal.args["cpuSetsLoaded"] = json!(false);
            modal.args["cpuSetsPending"] = json!(self.options.fixture.is_none());
            modal.args["cpuSetsQuery"] = json!(query);
            modal.error = None;
        }
        if let Some(input) = self.overlay.forms.get(THREAD_IDEAL_FORM).cloned() {
            input.update(cx, |state, cx| {
                state.set_value(ideal, window, cx);
            });
        }
        if let Some(input) = self.overlay.forms.get(THREAD_CPU_SETS_FORM).cloned() {
            input.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
        }
        if self.options.fixture.is_none() && pid > 0 {
            self.request(
                AppCommand::ThreadCpuSets {
                    pid,
                    create_time,
                    tid,
                },
                None,
                RequestMeta {
                    dialog_id: Some(id),
                    query_seq: Some(query),
                    create_time: Some(create_time),
                    tid: Some(tid),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
        window.refresh();
        cx.notify();
    }

    fn confirm_thread_termination(
        &mut self,
        id: u64,
        tid: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.id == id && modal.kind == ModalKind::Threads)
        else {
            return;
        };
        if is_protected_thread_target(&modal.args) {
            return;
        }
        let name = text(&modal.args, "name").to_owned();
        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
        let body = tr!(
            "governor.threads.terminate.body",
            name = &name,
            pid = pid,
            tid = tid
        );
        self.ask(
            label("governor.threads.terminate.title"),
            body,
            label("governor.threads.terminate.confirm"),
            true,
            move |this, window, cx| {
                this.request(
                    AppCommand::ThreadAction {
                        pid,
                        create_time,
                        tid,
                        action: ThreadAction::Terminate,
                    },
                    None,
                    RequestMeta {
                        target_name: Some(name.clone()),
                        create_time: Some(create_time),
                        tid: Some(tid),
                        thread_action_kind: Some("terminate"),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn apply_process_change(
        &mut self,
        id: u64,
        change: SchedulingChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.id == id && modal.kind == ModalKind::Scheduling)
        else {
            return;
        };
        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
        let name = text(&modal.args, "name").to_owned();
        if let Some(modal) = &mut self.overlay.modal {
            modal.error = None;
        }
        if self.options.fixture.is_none() && pid > 0 {
            self.request(
                AppCommand::SetScheduling {
                    pid,
                    create_time,
                    change,
                },
                None,
                RequestMeta {
                    target_name: Some(name),
                    create_time: Some(create_time),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
        window.refresh();
    }

    fn apply_thread_action(
        &mut self,
        id: u64,
        tid: u32,
        action: ThreadAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.id == id && modal.kind == ModalKind::Threads)
        else {
            return;
        };
        let pid = modal.args["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = modal.args["createTime"].as_i64().unwrap_or(0);
        let name = text(&modal.args, "name").to_owned();
        let action_kind = match &action {
            ThreadAction::Suspend => "suspend",
            ThreadAction::Resume => "resume",
            ThreadAction::Terminate => "terminate",
            ThreadAction::Priority { .. } => "priority",
            ThreadAction::Boost { .. } => "boost",
            ThreadAction::Ideal { .. } => "ideal",
            ThreadAction::CpuSets { .. } => "cpuSets",
        };
        if let Some(modal) = &mut self.overlay.modal {
            modal.error = None;
        }
        if self.options.fixture.is_none() && pid > 0 {
            self.request(
                AppCommand::ThreadAction {
                    pid,
                    create_time,
                    tid,
                    action,
                },
                None,
                RequestMeta {
                    target_name: Some(name),
                    create_time: Some(create_time),
                    tid: Some(tid),
                    thread_action_kind: Some(action_kind),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
        window.refresh();
    }

    fn scheduling_error(&mut self, id: u64, message: Option<String>, window: &mut Window) {
        if let Some(modal) = self.overlay.modal.as_mut().filter(|modal| modal.id == id) {
            modal.error = message;
        }
        window.refresh();
    }

    fn known_cpu_set(&self, id: u32) -> Option<bool> {
        let topology = self.data.get("cpuTopology")?;
        topology.is_object().then_some(())?;
        Some(all_cpu_sets(topology).contains(&id))
    }

    fn apply_scheduling_text(
        &mut self,
        id: u64,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.overlay.modal.as_ref().filter(|modal| modal.id == id) else {
            return;
        };
        if modal.kind == ModalKind::Scheduling && !modal.args["state"].is_object() {
            return;
        }
        let tid = if modal.kind == ModalKind::Threads {
            let Some(tid) = modal.args["selectedTid"]
                .as_u64()
                .and_then(|tid| u32::try_from(tid).ok())
            else {
                return;
            };
            Some(tid)
        } else {
            None
        };
        if key == THREAD_CPU_SETS_FORM
            && (!boolean(&modal.args, "cpuSetsLoaded") || !modal.args["threadCpuSets"].is_array())
        {
            return;
        }
        let Some(value) = self
            .overlay
            .forms
            .get(key)
            .map(|input| input.read(cx).value().to_string())
        else {
            return;
        };
        match key {
            AFFINITY_FORM => {
                let Some(mask) = parse_mask(&value) else {
                    self.scheduling_error(
                        id,
                        Some(label("governor.scheduling.affinity.invalid")),
                        window,
                    );
                    return;
                };
                self.apply_process_change(id, SchedulingChange::Affinity { mask }, window, cx);
            }
            CPU_SETS_FORM | THREAD_CPU_SETS_FORM => {
                let Some(cpu_sets) = parse_cpu_sets(&value) else {
                    self.scheduling_error(
                        id,
                        Some(label("governor.scheduling.cpuSets.invalid")),
                        window,
                    );
                    return;
                };
                for cpu_set in &cpu_sets {
                    match self.known_cpu_set(*cpu_set) {
                        Some(true) => {}
                        Some(false) => {
                            self.scheduling_error(
                                id,
                                Some(tr!("governor.scheduling.cpuSets.unknown", id = *cpu_set)),
                                window,
                            );
                            return;
                        }
                        None => {
                            self.scheduling_error(
                                id,
                                Some(label("governor.topology.unavailable")),
                                window,
                            );
                            return;
                        }
                    }
                }
                if let Some(tid) = tid {
                    self.apply_thread_action(
                        id,
                        tid,
                        ThreadAction::CpuSets { cpu_sets },
                        window,
                        cx,
                    );
                } else {
                    self.apply_process_change(
                        id,
                        SchedulingChange::CpuSets { cpu_sets },
                        window,
                        cx,
                    );
                }
            }
            IDEAL_FORM | THREAD_IDEAL_FORM => {
                let Some(cpu) = value.trim().parse::<u32>().ok() else {
                    self.scheduling_error(
                        id,
                        Some(label("governor.scheduling.ideal.invalid")),
                        window,
                    );
                    return;
                };
                match self.known_cpu_set(cpu) {
                    Some(true) => {}
                    Some(false) => {
                        self.scheduling_error(
                            id,
                            Some(tr!("governor.scheduling.ideal.unknown", id = cpu)),
                            window,
                        );
                        return;
                    }
                    None => {
                        self.scheduling_error(
                            id,
                            Some(label("governor.topology.unavailable")),
                            window,
                        );
                        return;
                    }
                }
                let ideal = IdealProcessor::Custom(cpu);
                if let Some(tid) = tid {
                    self.apply_thread_action(id, tid, ThreadAction::Ideal { ideal }, window, cx);
                } else {
                    self.apply_process_change(id, SchedulingChange::Ideal { ideal }, window, cx);
                }
            }
            _ => {}
        }
    }

    fn apply_job_quota(
        &mut self,
        id: u64,
        clear: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.id == id && m.kind == ModalKind::Scheduling)
        else {
            return;
        };
        if !modal.args["state"].is_object() {
            return;
        }
        if clear {
            for form_key in [JOB_CPU_CAP_FORM, JOB_MEM_CAP_FORM] {
                if let Some(input) = self.overlay.forms.get(form_key).cloned() {
                    input.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }
            self.apply_process_change(
                id,
                SchedulingChange::JobQuota {
                    quota: JobQuota::default(),
                },
                window,
                cx,
            );
            return;
        }

        let cpu_raw = self
            .overlay
            .forms
            .get(JOB_CPU_CAP_FORM)
            .map(|f| f.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let mem_raw = self
            .overlay
            .forms
            .get(JOB_MEM_CAP_FORM)
            .map(|f| f.read(cx).value().trim().to_string())
            .unwrap_or_default();

        let cpu_cap_percent = if cpu_raw.is_empty() {
            None
        } else {
            let Ok(v) = cpu_raw.parse::<f32>() else {
                self.scheduling_error(
                    id,
                    Some(label("governor.scheduling.jobQuota.invalidCpu")),
                    window,
                );
                return;
            };
            if !v.is_finite() || !(0.1..=100.0).contains(&v) {
                self.scheduling_error(
                    id,
                    Some(label("governor.scheduling.jobQuota.invalidCpu")),
                    window,
                );
                return;
            }
            Some((v * 10.0).round() / 10.0)
        };

        let memory_cap_mb = if mem_raw.is_empty() {
            None
        } else {
            let Ok(v) = mem_raw.parse::<u64>() else {
                self.scheduling_error(
                    id,
                    Some(label("governor.scheduling.jobQuota.invalidMemory")),
                    window,
                );
                return;
            };
            if v == 0 || v > 16 * 1024 * 1024 {
                self.scheduling_error(
                    id,
                    Some(label("governor.scheduling.jobQuota.invalidMemory")),
                    window,
                );
                return;
            }
            Some(v)
        };
        let scheduling_class = modal.args["state"]["jobQuota"]["schedulingClass"]
            .as_u64()
            .filter(|class| *class <= 9)
            .map(|class| class as u8);

        self.apply_process_change(
            id,
            SchedulingChange::JobQuota {
                quota: JobQuota {
                    cpu_cap_percent,
                    memory_cap_mb,
                    scheduling_class,
                },
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{
        AffinityMask, IdealProcessor, PresetKind, PresetValue, Value, cpu_set_checkbox_state,
        filter_and_sort_memory_regions, filter_and_sort_modules, filter_and_sort_threads,
        format_memory_protection, format_wait_chain_row, json, preset_changes,
    };

    #[test]
    fn unavailable_cpu_sets_never_check_all_cores() {
        assert_eq!(
            cpu_set_checkbox_state(&Value::Null, 0, true),
            (false, false)
        );
        assert_eq!(cpu_set_checkbox_state(&json!([]), 0, false), (false, false));
        assert_eq!(cpu_set_checkbox_state(&json!([]), 0, true), (true, true));
        assert_eq!(
            cpu_set_checkbox_state(&json!([2, 4]), 0, true),
            (false, true)
        );
        assert_eq!(
            cpu_set_checkbox_state(&json!([2, 4]), 2, true),
            (true, true)
        );
    }

    #[test]
    fn filter_and_sort_threads_orders_by_context_switches_and_filters() {
        crate::catalog::register();
        let threads = vec![
            json!({
                "tid": 100,
                "module": "ntdll.dll",
                "description": "Worker pool",
                "state": "waiting",
                "priority": 0,
                "contextSwitches": 50
            }),
            json!({
                "tid": 200,
                "module": "engine.dll",
                "description": "RenderMain",
                "state": "running",
                "priority": 2,
                "contextSwitches": 9500
            }),
            json!({
                "tid": 300,
                "module": "audio.dll",
                "description": "AudioMixer",
                "state": "ready",
                "priority": 15,
                "contextSwitches": 1200
            }),
        ];
        let by_switches = filter_and_sort_threads(&threads, "", "switches", true);
        let tids: Vec<u64> = by_switches
            .iter()
            .map(|t| t["tid"].as_u64().unwrap())
            .collect();
        assert_eq!(tids, vec![200, 300, 100]);

        let filtered = filter_and_sort_threads(&threads, "render", "tid", false);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0]["tid"], json!(200));
    }

    #[test]
    fn preset_changes_include_lp_e_cores_and_saved_masks() {
        crate::catalog::register();
        crate::catalog::set_locale(argus_core::i18n::Locale::EnUs);
        let topology = json!({
            "smt": true,
            "groups": [{"index": 0, "cpuSets": [10, 11, 12, 13]}],
            "pCores": [10, 11],
            "eCores": [12],
            "lpECores": [13],
            "withoutSmt": [10, 12, 13],
            "clusters": [{"index": 0, "cpuSets": [10, 11, 12, 13]}]
        });
        let saved = vec![AffinityMask {
            id: "m1".into(),
            name: "Gaming Cores".into(),
            mask: 0x3,
            cpu_sets: vec![10, 11],
        }];
        let affinity_presets = preset_changes(&topology, &saved, PresetKind::Affinity);
        assert!(affinity_presets.iter().any(|(n, _)| n.contains("LP")));
        assert!(
            affinity_presets
                .iter()
                .any(|(n, v)| { n == "Gaming Cores" && *v == PresetValue::Affinity(0x3) })
        );
        let ideal_presets = preset_changes(&topology, &saved, PresetKind::Ideal);
        assert!(
            ideal_presets
                .iter()
                .any(|(_, v)| *v == PresetValue::Ideal(IdealProcessor::LpECore))
        );
    }

    #[test]
    fn inspector_helpers_format_protections_wait_chains_and_sort_tables() {
        crate::catalog::register();
        crate::catalog::set_locale(argus_core::i18n::Locale::EnUs);
        assert_eq!(format_memory_protection(0x04), "RW");
        assert_eq!(format_memory_protection(0x20), "RX");
        assert_eq!(format_memory_protection(0x104), "RW+G");

        let chain = json!({
            "cycle": true,
            "links": [
                {"kind": "thread", "pid": 1000, "tid": 1004, "status": "blocked", "waitTime": 10, "contextSwitches": 5},
                {"kind": "object", "objectType": "mutex", "status": "owned", "name": "Global\\TestLock", "alertable": false},
                {"kind": "thread", "pid": 2000, "tid": 2008, "name": "holder.exe", "status": "running", "waitTime": 0, "contextSwitches": 9}
            ]
        });
        let formatted = format_wait_chain_row(&chain, 1000);
        assert!(formatted.contains("1004"), "{formatted}");
        assert!(formatted.contains("Global\\TestLock"), "{formatted}");
        assert!(formatted.contains("holder.exe (2000:2008)"), "{formatted}");

        let mods = vec![
            json!({"name": "b.dll", "base": 0x2000u64, "size": 1024u64, "path": "C:\\b.dll"}),
            json!({"name": "a.dll", "base": 0x1000u64, "size": 4096u64, "path": "C:\\a.dll"}),
        ];
        let sorted_mods = filter_and_sort_modules(&mods, "", "size", true);
        assert_eq!(sorted_mods[0]["name"], json!("a.dll"));

        let regs = vec![
            json!({"base": 0x1000u64, "kind": "private", "committed": 4096u64, "reserved": 65536u64, "protection": 0x04u64, "executable": false}),
            json!({"base": 0x9000u64, "kind": "image", "committed": 32768u64, "reserved": 32768u64, "protection": 0x20u64, "executable": true, "mappedFile": "C:\\app.exe"}),
        ];
        let sorted_regs = filter_and_sort_memory_regions(&regs, "rx", "committed", true);
        assert_eq!(sorted_regs.len(), 1);
        assert_eq!(sorted_regs[0]["base"], json!(0x9000u64));
    }
}
