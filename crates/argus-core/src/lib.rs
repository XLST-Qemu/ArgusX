//! Argus core: system data collection and process control for Windows.
//!
//! This crate is deliberately UI-agnostic. Everything here can later move into
//! a privileged service process and be driven over IPC without changes to the
//! data model.

pub mod actions;
pub mod app_windows;
mod bounded_worker;
pub mod block;
pub mod collector;
pub mod connections;
pub mod core_isolation;
#[cfg(windows)]
mod cpu;
#[cfg(windows)]
pub mod debugger;
pub mod details;
pub mod diagnostics;
#[cfg(windows)]
pub mod disk_process;
pub mod dpc;
pub mod dpc_tweaks;
#[cfg(windows)]
pub mod dump;
pub mod filelock;
pub mod gpu_process;
pub mod handles;
pub mod hardware;
pub mod history;
pub mod i18n;
pub mod identity;
pub mod inspect;
pub mod jobs;
pub mod leaks;
pub mod memory;
pub mod meta;
#[cfg(windows)]
pub mod net_process;
#[cfg(windows)]
mod nt;
#[cfg(windows)]
mod package;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod pdh;
pub mod power;
#[cfg(windows)]
pub mod privilege;
pub mod process;
pub mod rules;
pub mod scheduling;
mod serde_intern;
pub mod services;
pub mod sessions;
pub mod signatures;
#[cfg(windows)]
pub mod standby;
pub mod startup;
pub mod system;
pub mod theme;
pub mod units;
#[cfg(windows)]
mod util;
pub mod watch;
mod webview;
pub mod work_units;
pub mod xlst;

#[cfg(windows)]
pub use collector::Collector;
pub use collector::{
    CollectorWith, GpuSource, HardwareSource, ProcessSource, Snapshot, SnapshotBuilder,
    SystemSource,
};
pub use identity::{BirthTime, NtBirthTicks, ProcessBirthMs, UnixBirthMs};
pub use meta::MetaStore;
pub use process::{ExtraCounters, ProcessExtra, ProcessRow};
pub use signatures::{Signature, SignatureStore};
pub use system::SystemStats;
pub use webview::{WebViewInfo, WebViewRole};
pub use work_units::{SubprocessInfo, SubprocessRole, WorkUnit};
