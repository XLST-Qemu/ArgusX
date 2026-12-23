//! Serializable memory timing, SPD, PMIC and sensor report returned by the
//! privileged service for the memory timing page.

use serde::{Deserialize, Serialize};

pub const STATUS_READY: &str = "ready";
pub const STATUS_PARTIAL: &str = "partial";
pub const STATUS_UNAVAILABLE: &str = "unavailable";
pub const STATUS_SERVICE_OUTDATED: &str = "serviceOutdated";
pub const STATUS_SERVICE_UNAVAILABLE: &str = "serviceUnavailable";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryTimingReport {
    /// One of the `STATUS_*` values.
    pub status: String,
    /// Technical diagnostic text, not normally shown to the user.
    pub error: Option<String>,
    pub system: MemorySystemInfo,
    pub dimms: Vec<MemoryDimm>,
    pub clocks: MemoryClocks,
    pub timings: Option<MemoryTimings>,
    pub settings: Option<MemorySettings>,
    pub sensors: MemorySensors,
    pub pmics: Vec<MemoryPmic>,
}

impl Default for MemoryTimingReport {
    fn default() -> Self {
        Self {
            status: STATUS_UNAVAILABLE.into(),
            error: None,
            system: MemorySystemInfo::default(),
            dimms: Vec::new(),
            clocks: MemoryClocks::default(),
            timings: None,
            settings: None,
            sensors: MemorySensors::default(),
            pmics: Vec::new(),
        }
    }
}

impl MemoryTimingReport {
    pub fn ready(&self) -> bool {
        matches!(self.status.as_str(), STATUS_READY | STATUS_PARTIAL)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySystemInfo {
    pub cpu_name: String,
    pub cpu_vendor: String,
    pub board_manufacturer: String,
    pub board_product: String,
    pub bios_version: String,
    pub microcode: String,
    pub cores: u32,
    pub threads: u32,
    pub memory_slots: u32,
    pub total_memory_mb: u64,
    pub platform: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryDimm {
    pub slot: u32,
    pub smbus_address: u32,
    pub capacity_mb: u64,
    pub module_vendor: String,
    pub part_number: String,
    pub serial: String,
    pub revision: String,
    pub manufactured: String,
    pub dram_vendor: String,
    pub dram_stepping: String,
    pub die_density: String,
    pub die_count: u32,
    pub package: String,
    pub ranks: u32,
    pub logical_ranks: u32,
    pub device_width_bits: u32,
    pub bus_width_bits: u32,
    pub sub_channels: u32,
    pub module_type: String,
    pub height: String,
    pub thickness: String,
    pub temp_range: String,
    pub heat_spreader: bool,
    pub spd_revision: String,
    pub spd_device: String,
    pub spd_device_vendor: String,
    pub spd_device_revision: String,
    pub pmic_manufacturer: String,
    pub pmic_type: String,
    pub pmic_revision: String,
    pub thermal_sensor: String,
    pub jedec_speed_mts: u32,
    pub jedec_cas: Vec<u32>,
    pub jedec_taa_ns: f32,
    pub jedec_trcd_ns: f32,
    pub jedec_trp_ns: f32,
    pub jedec_tras_ns: f32,
    pub jedec_trc_ns: f32,
    pub voltages: String,
    pub hub_present: bool,
    pub hub_vendor: String,
    pub hub_revision: String,
    pub hub_temp_milli_c: Option<i32>,
    pub hub_high_limit_milli_c: Option<i32>,
    pub hub_crit_limit_milli_c: Option<i32>,
    pub hub_status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryClocks {
    pub mclk_mhz: f32,
    pub fclk_mhz: f32,
    pub uclk_mhz: f32,
    pub lclk_mhz: f32,
    pub bclk_mhz: f32,
    pub frequency_mts: f32,
    pub ratio: u32,
    /// `"sync"`, `"div2"`, or `"ratio"`.
    pub uclk_mode: String,
    pub total_capacity_mb: u64,
    pub module_count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryTimings {
    pub channels: Vec<String>,
    pub clocks_ok: bool,
    pub cl: u32,
    pub rcdwr: u32,
    pub rcdrd: u32,
    pub rp: u32,
    pub ras: u32,
    pub rc: u32,
    pub rrd_s: u32,
    pub rrd_l: u32,
    pub faw: u32,
    pub wtr_s: u32,
    pub wtr_l: u32,
    pub wr: u32,
    pub cwl: u32,
    pub rtp: u32,
    pub rdwr: u32,
    pub wrrd: u32,
    pub rdrdscl: u32,
    pub rdrdsd: u32,
    pub rdrddd: u32,
    pub wrwrscl: u32,
    pub wrwrsd: u32,
    pub wrwrdd: u32,
    pub tmod: u32,
    pub mrrd: u32,
    pub mrd: u32,
    pub modpda: u32,
    pub mrdpda: u32,
    pub rfc: u32,
    pub rfc2: u32,
    pub rfcsb: u32,
    pub refi: u32,
    pub phyrdl: u32,
    pub phywrl: u32,
    pub phywrd: u32,
    pub xs: u32,
    pub dllk: u32,
    pub csh: u32,
    pub cacsh: u32,
    pub pd: u32,
    pub xp: u32,
    pub ccdl_wr2: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySettings {
    pub gear_down: bool,
    pub power_down: bool,
    pub power_down_mode: u32,
    pub aggressive_power_down: bool,
    /// `"normal"`, `"fgr"`, `"mixed"`, `"pbOnly"`, or `"unknown"`.
    pub refresh_mode: String,
    pub dimm_ecc: bool,
    pub burst_ctrl: u32,
    pub burst_length: u32,
    pub cmd2t: u32,
    pub bank_group_enable: bool,
    pub bgs: u32,
    pub nitro_rx: u32,
    pub nitro_tx: u32,
    pub nitro_ctrl: u32,
    pub nitro_rx_mode: u32,
    pub nitro_tx_mode: u32,
    pub nitro_ctrl_mode: u32,
    pub rd_pre_raw: u32,
    pub rd_post_raw: u32,
    pub wr_pre_raw: u32,
    pub wr_post_raw: u32,
    pub wck_ratio_mode: u32,
    pub uclk_gt_fclk: bool,
    pub pstate_used: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySensors {
    pub tctl_c: Option<f32>,
    pub ccd_c: [Option<f32>; 2],
    pub die_avg_c: Option<f32>,
    pub package_w: Option<f32>,
    pub ppt_w: Option<f32>,
    pub vdd_v: Option<f32>,
    pub soc_v: Option<f32>,
    pub vddp_v: Option<f32>,
    pub vddg_ccd_v: Option<f32>,
    pub vddg_iod_v: Option<f32>,
    pub cpu_vdd_current_a: Option<f32>,
    pub cpu_soc_current_a: Option<f32>,
    pub dram_read_gbs: Option<f32>,
    pub dram_write_gbs: Option<f32>,
    pub boost_limit_mhz: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryPmic {
    pub address: u32,
    pub present: bool,
    pub vendor: String,
    pub revision: String,
    pub mode: String,
    pub pmic_temp: String,
    pub vdd_target_mv: i32,
    pub vddq_target_mv: i32,
    pub vpp_target_mv: i32,
    pub vout18_target_mv: i32,
    pub vout10_target_mv: i32,
    pub vdd_mv: i32,
    pub vddq_mv: i32,
    pub vpp_mv: i32,
    pub vin_mv: i32,
    pub vout18_mv: i32,
    pub vout10_mv: i32,
    pub vdd_w: f64,
    pub vddq_w: f64,
    pub vpp_w: f64,
    pub total_w: f64,
    pub vdd_current_a: f64,
    pub vddq_current_a: f64,
    pub vpp_current_a: f64,
    pub outputs_on: bool,
    pub enabled_rails: String,
    pub switching_frequency: String,
    pub current_limit: String,
    pub high_temp_warning: bool,
    pub over_voltage: bool,
    pub under_voltage: bool,
    pub high_current: bool,
    pub current_limit_hit: bool,
    pub power_not_good: bool,
    pub other_faults: bool,
}
