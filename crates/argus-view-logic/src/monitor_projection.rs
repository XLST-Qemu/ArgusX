//! Stable device-key helpers for the performance page's device rail.

use std::collections::HashMap;

use serde_json::Value;

pub fn disk_key(info: &argus_core::hardware::DiskInfo) -> String {
    format!("disk:{}|{}|{}", info.bus, info.model, info.size)
}

pub fn nic_key(info: &argus_core::hardware::NicInfo) -> String {
    format!("nic:{}|{}", info.description, info.name)
}

pub fn gpu_key(info: &argus_core::hardware::GpuInfo) -> String {
    format!("gpu:{}", info.name)
}

pub fn npu_key(npu: &argus_core::hardware::NpuStats) -> String {
    format!("npu:{}", npu.name)
}

pub fn battery_key(bat: &argus_core::hardware::BatteryInfo) -> String {
    format!("bat:{}|{}", bat.name, bat.serial)
}

fn field<'a>(info: &'a Value, name: &str) -> &'a str {
    info[name].as_str().unwrap_or_default()
}

/// What a hidden device is remembered by. Not its place in the list, its
/// drive number or its adapter LUID: those change when it is plugged in
/// again, when another device comes before it or when Windows restarts.
pub fn stable_key(kind: &str, info: &Value) -> String {
    match kind {
        "disk" => format!(
            "disk:{}|{}|{}",
            field(info, "bus"),
            field(info, "model"),
            info["size"].as_u64().unwrap_or(0)
        ),
        // The connection name tells two ports of one adapter model apart.
        "network" => format!("nic:{}|{}", field(info, "description"), field(info, "name")),
        "gpu" => format!("gpu:{}", field(info, "name")),
        "npu" => format!("npu:{}", field(info, "name")),
        "battery" => format!("bat:{}|{}", field(info, "name"), field(info, "serial")),
        other => other.to_owned(),
    }
}

/// Devices alike in everything `stable_key` reads (two drives of one model)
/// are told apart by their order: "…", "…#1", "…#2".
pub fn distinct(keys: Vec<String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    keys.into_iter()
        .map(|key| {
            let count = seen.entry(key.clone()).or_insert(0);
            *count += 1;
            if *count == 1 {
                key
            } else {
                format!("{key}#{}", *count - 1)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_device_is_remembered_by_what_survives_replugging_and_restarts() {
        let disk = |index: u64| {
            json!({"index": index, "model": "Portable SSD", "size": 1000, "bus": "usb",
                "removable": true, "volumes": ["E:"]})
        };
        assert_eq!(stable_key("disk", &disk(2)), stable_key("disk", &disk(5)));
        assert_eq!(stable_key("disk", &disk(2)), "disk:usb|Portable SSD|1000");
        let nic = |luid: &str, name: &str| json!({"id": luid, "name": name, "description": "Tunnel Adapter"});
        assert_eq!(
            stable_key("network", &nic("1688849860263936", "Tunnel")),
            stable_key("network", &nic("1688849877041152", "Tunnel"))
        );
        assert_ne!(
            stable_key("network", &nic("1", "Ethernet")),
            stable_key("network", &nic("2", "Ethernet 2"))
        );
        let gpu = |luid: &str| json!({"id": luid, "name": "Graphics Adapter"});
        assert_eq!(
            stable_key("gpu", &gpu("71234")),
            stable_key("gpu", &gpu("98765"))
        );
        let npu = |luid: &str| json!({"id": luid, "name": "Neural Adapter", "util": null});
        assert_eq!(
            stable_key("npu", &npu("71234")),
            stable_key("npu", &npu("98765"))
        );
        assert_eq!(stable_key("npu", &npu("71234")), "npu:Neural Adapter");
        assert_eq!(stable_key("cpu", &json!(null)), "cpu");
        assert_eq!(stable_key("memory", &json!(null)), "memory");
    }

    #[test]
    fn devices_alike_are_told_apart_by_their_order() {
        let keys = distinct(vec!["a".into(), "b".into(), "a".into(), "a".into()]);
        assert_eq!(keys, ["a", "b", "a#1", "a#2"]);
    }
}
