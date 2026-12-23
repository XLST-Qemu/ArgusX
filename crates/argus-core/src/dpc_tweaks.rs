//! Reversible system tweaks that lower DPC and interrupt latency.
//!
//! Each tweak is idempotent and can be reverted from the DPC page. Registry
//! tweaks remove their values on revert (Windows falls back to its defaults);
//! boot configuration tweaks restore Windows defaults through `bcdedit`.

use serde::{Deserialize, Serialize};

use crate::actions::ActionError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DpcTweak {
    Mmcss,
    Network,
    TimerCore,
    TimerTsc,
    TimerPci,
    Mitigations,
}

impl DpcTweak {
    pub const ALL: [Self; 6] = [
        Self::Mmcss,
        Self::TimerCore,
        Self::TimerTsc,
        Self::TimerPci,
        Self::Network,
        Self::Mitigations,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Mmcss => "mmcss",
            Self::Network => "network",
            Self::TimerCore => "timerCore",
            Self::TimerTsc => "timerTsc",
            Self::TimerPci => "timerPci",
            Self::Mitigations => "mitigations",
        }
    }

    /// Changes that only take effect after a restart (or adapter restart).
    pub fn requires_reboot(self) -> bool {
        !matches!(self, Self::Mmcss)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DpcTweakTargets {
    pub mmcss: bool,
    pub network: bool,
    pub timer_core: bool,
    pub timer_tsc: bool,
    pub timer_pci: bool,
    pub mitigations: bool,
}

impl DpcTweakTargets {
    pub const fn none() -> Self {
        Self {
            mmcss: false,
            network: false,
            timer_core: false,
            timer_tsc: false,
            timer_pci: false,
            mitigations: false,
        }
    }

    pub const fn gentle() -> Self {
        Self {
            mmcss: true,
            ..Self::none()
        }
    }

    pub const fn balanced() -> Self {
        Self {
            mmcss: true,
            timer_core: true,
            timer_tsc: true,
            timer_pci: true,
            network: false,
            mitigations: false,
        }
    }

    pub const fn deep() -> Self {
        Self {
            mmcss: true,
            network: true,
            timer_core: true,
            timer_tsc: true,
            timer_pci: true,
            mitigations: true,
        }
    }

    pub fn any(&self) -> bool {
        self.count() > 0
    }

    pub fn count(&self) -> usize {
        [
            self.mmcss,
            self.network,
            self.timer_core,
            self.timer_tsc,
            self.timer_pci,
            self.mitigations,
        ]
        .into_iter()
        .filter(|enabled| *enabled)
        .count()
    }

    pub fn get(&self, tweak: DpcTweak) -> bool {
        match tweak {
            DpcTweak::Mmcss => self.mmcss,
            DpcTweak::Network => self.network,
            DpcTweak::TimerCore => self.timer_core,
            DpcTweak::TimerTsc => self.timer_tsc,
            DpcTweak::TimerPci => self.timer_pci,
            DpcTweak::Mitigations => self.mitigations,
        }
    }

    pub fn set(&mut self, tweak: DpcTweak, enabled: bool) {
        match tweak {
            DpcTweak::Mmcss => self.mmcss = enabled,
            DpcTweak::Network => self.network = enabled,
            DpcTweak::TimerCore => self.timer_core = enabled,
            DpcTweak::TimerTsc => self.timer_tsc = enabled,
            DpcTweak::TimerPci => self.timer_pci = enabled,
            DpcTweak::Mitigations => self.mitigations = enabled,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DpcTweakPreset {
    Gentle,
    #[default]
    Balanced,
    Deep,
    Custom,
}

impl DpcTweakPreset {
    pub fn targets(self, custom: DpcTweakTargets) -> DpcTweakTargets {
        match self {
            Self::Gentle => DpcTweakTargets::gentle(),
            Self::Balanced => DpcTweakTargets::balanced(),
            Self::Deep => DpcTweakTargets::deep(),
            Self::Custom => custom,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gentle => "gentle",
            Self::Balanced => "balanced",
            Self::Deep => "deep",
            Self::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcTweakState {
    pub tweak: DpcTweak,
    pub applied: bool,
    pub available: bool,
    pub requires_reboot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DpcTweakFailure {
    pub tweak: DpcTweak,
    pub error: ActionError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DpcTweakReport {
    /// Tweaks that changed state in this call (applied or reverted).
    pub changed: Vec<DpcTweak>,
    /// Tweaks that were already in the requested state.
    pub unchanged: Vec<DpcTweak>,
    pub failed: Vec<DpcTweakFailure>,
    pub admin_required: bool,
    /// At least one changed tweak needs a restart before it takes effect.
    pub needs_reboot: bool,
}

/// Reads what each tweak currently looks like on this machine.
pub fn dpc_tweak_states() -> Vec<DpcTweakState> {
    #[cfg(windows)]
    {
        windows_impl::states()
    }
    #[cfg(not(windows))]
    {
        DpcTweak::ALL
            .into_iter()
            .map(|tweak| DpcTweakState {
                tweak,
                applied: false,
                available: false,
                requires_reboot: tweak.requires_reboot(),
            })
            .collect()
    }
}

/// Applies the selected tweaks, recording partial failures instead of aborting.
pub fn apply_dpc_tweaks(targets: DpcTweakTargets) -> DpcTweakReport {
    #[cfg(windows)]
    {
        windows_impl::apply(targets)
    }
    #[cfg(not(windows))]
    {
        unsupported(targets)
    }
}

/// Reverts every known tweak back to Windows defaults.
pub fn revert_dpc_tweaks() -> DpcTweakReport {
    #[cfg(windows)]
    {
        windows_impl::revert()
    }
    #[cfg(not(windows))]
    {
        unsupported(DpcTweakTargets::deep())
    }
}

#[cfg(not(windows))]
fn unsupported(targets: DpcTweakTargets) -> DpcTweakReport {
    let mut report = DpcTweakReport::default();
    for tweak in DpcTweak::ALL {
        if targets.get(tweak) {
            report.failed.push(DpcTweakFailure {
                tweak,
                error: ActionError::UnsupportedPlatform,
            });
        }
    }
    report
}

#[cfg(windows)]
mod windows_impl {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Output};

    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND,
        ERROR_SUCCESS,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE,
        REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
        RegSetValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::{DpcTweak, DpcTweakFailure, DpcTweakReport, DpcTweakState, DpcTweakTargets};
    use crate::actions::ActionError;
    use crate::util::{from_wide, wide};

    const MMCSS_PATH: &str =
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const NETWORK_CLASS_PATH: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn map_error(status: windows::Win32::Foundation::WIN32_ERROR) -> ActionError {
        if status == ERROR_ACCESS_DENIED {
            ActionError::AccessDenied
        } else if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            ActionError::NotFound
        } else {
            ActionError::Os(format!("registry error {}", status.0))
        }
    }

    fn open_key(path: &str, access: REG_SAM_FLAGS) -> Result<RegKey, ActionError> {
        let wpath = wide(path);
        let mut key = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wpath.as_ptr()),
                None,
                access,
                &mut key,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(RegKey(key))
        } else {
            Err(map_error(status))
        }
    }

    fn create_key(path: &str) -> Result<RegKey, ActionError> {
        let wpath = wide(path);
        let mut key = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wpath.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                REG_SAM_FLAGS(KEY_QUERY_VALUE.0 | KEY_SET_VALUE.0),
                None,
                &mut key,
                None,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(RegKey(key))
        } else {
            Err(map_error(status))
        }
    }

    fn read_dword(path: &str, name: &str) -> Option<u32> {
        let wpath = wide(path);
        let wname = wide(name);
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wpath.as_ptr()),
                PCWSTR(wname.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast::<c_void>()),
                Some(&mut size),
            )
        };
        (status == ERROR_SUCCESS).then_some(value)
    }

    fn read_string(path: &str, name: &str) -> Option<String> {
        let wpath = wide(path);
        let wname = wide(name);
        let mut size = 0u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wpath.as_ptr()),
                PCWSTR(wname.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut size),
            )
        };
        if status != ERROR_SUCCESS || size == 0 {
            return None;
        }
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wpath.as_ptr()),
                PCWSTR(wname.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast::<c_void>()),
                Some(&mut size),
            )
        };
        (status == ERROR_SUCCESS).then(|| from_wide(&buffer))
    }

    fn write_dword(path: &str, name: &str, value: u32) -> Result<(), ActionError> {
        let key = create_key(path)?;
        let wname = wide(name);
        let bytes = value.to_ne_bytes();
        let status =
            unsafe { RegSetValueExW(key.0, PCWSTR(wname.as_ptr()), None, REG_DWORD, Some(&bytes)) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(map_error(status))
        }
    }

    fn write_string(path: &str, name: &str, value: &str) -> Result<(), ActionError> {
        let key = create_key(path)?;
        let wname = wide(name);
        let wvalue = wide(value);
        let bytes =
            unsafe { std::slice::from_raw_parts(wvalue.as_ptr().cast::<u8>(), wvalue.len() * 2) };
        let status =
            unsafe { RegSetValueExW(key.0, PCWSTR(wname.as_ptr()), None, REG_SZ, Some(bytes)) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(map_error(status))
        }
    }

    /// Removes a value; returns whether it existed.
    fn delete_value(path: &str, name: &str) -> Result<bool, ActionError> {
        let wpath = wide(path);
        let mut key = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wpath.as_ptr()),
                None,
                REG_SAM_FLAGS(KEY_QUERY_VALUE.0 | KEY_SET_VALUE.0),
                &mut key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(false);
        }
        if status != ERROR_SUCCESS {
            return Err(map_error(status));
        }
        let key = RegKey(key);
        let wname = wide(name);
        let status = unsafe { RegDeleteValueW(key.0, PCWSTR(wname.as_ptr())) };
        if status == ERROR_SUCCESS {
            Ok(true)
        } else if status == ERROR_FILE_NOT_FOUND {
            Ok(false)
        } else {
            Err(map_error(status))
        }
    }

    fn mmcss_applied() -> bool {
        read_dword(MMCSS_PATH, "SystemResponsiveness") == Some(0)
            && read_dword(MMCSS_PATH, "NetworkThrottlingIndex") == Some(u32::MAX)
    }

    fn mmcss_apply() -> Result<bool, ActionError> {
        if mmcss_applied() {
            return Ok(false);
        }
        write_dword(MMCSS_PATH, "SystemResponsiveness", 0)?;
        write_dword(MMCSS_PATH, "NetworkThrottlingIndex", u32::MAX)?;
        Ok(true)
    }

    fn mmcss_revert() -> Result<bool, ActionError> {
        let first = delete_value(MMCSS_PATH, "SystemResponsiveness")?;
        let second = delete_value(MMCSS_PATH, "NetworkThrottlingIndex")?;
        Ok(first || second)
    }

    fn network_instances() -> Result<Vec<String>, ActionError> {
        let class = open_key(
            NETWORK_CLASS_PATH,
            REG_SAM_FLAGS(KEY_ENUMERATE_SUB_KEYS.0 | KEY_QUERY_VALUE.0),
        )?;
        let mut paths = Vec::new();
        let mut index = 0u32;
        loop {
            let mut buffer = [0u16; 256];
            let mut len = buffer.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    class.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status != ERROR_SUCCESS {
                return Err(map_error(status));
            }
            index += 1;
            let name = from_wide(&buffer[..len as usize]);
            let path = format!("{NETWORK_CLASS_PATH}\\{name}");
            if read_string(&path, "DriverDesc").is_some()
                && read_string(&path, "NetCfgInstanceId").is_some()
            {
                paths.push(path);
            }
        }
        Ok(paths)
    }

    fn network_moderation_disabled(path: &str) -> bool {
        read_string(path, "*InterruptModeration").is_some_and(|value| value.trim() == "0")
    }

    fn network_state() -> (bool, bool) {
        match network_instances() {
            Ok(paths) if !paths.is_empty() => (
                paths.iter().all(|path| network_moderation_disabled(path)),
                true,
            ),
            _ => (false, false),
        }
    }

    fn network_apply() -> Result<bool, ActionError> {
        let paths = network_instances()?;
        if paths.is_empty() {
            return Err(ActionError::NotFound);
        }
        if paths.iter().all(|path| network_moderation_disabled(path)) {
            return Ok(false);
        }
        for path in &paths {
            write_string(path, "*InterruptModeration", "0")?;
        }
        Ok(true)
    }

    fn network_revert() -> Result<bool, ActionError> {
        let paths = network_instances()?;
        let mut changed = false;
        for path in &paths {
            if delete_value(path, "*InterruptModeration")? {
                changed = true;
            }
        }
        Ok(changed)
    }

    fn bcdedit_path() -> std::path::PathBuf {
        std::env::var_os("SystemRoot")
            .map(|root| {
                std::path::PathBuf::from(root)
                    .join("System32")
                    .join("bcdedit.exe")
            })
            .filter(|path| path.exists())
            .unwrap_or_else(|| std::path::PathBuf::from("bcdedit.exe"))
    }

    fn run_bcdedit(args: &[&str]) -> Result<Output, ActionError> {
        Command::new(bcdedit_path())
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|error| ActionError::Os(format!("bcdedit: {error}")))
    }

    fn bcd_error(action: &str, output: &Output) -> ActionError {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let detail = if stderr.is_empty() { stdout } else { stderr };
        ActionError::Os(format!("bcdedit {action} failed: {detail}"))
    }

    /// Current boot entry values, keyed by lower-cased bcdedit entry name.
    fn bcd_snapshot() -> Result<HashMap<String, String>, ActionError> {
        let output = run_bcdedit(&["/enum", "{current}"])?;
        if !output.status.success() {
            return Err(bcd_error("/enum", &output));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut values = HashMap::new();
        for line in stdout.lines() {
            let trimmed = line.trim();
            let Some(split) = trimmed.find(char::is_whitespace) else {
                continue;
            };
            let key = trimmed[..split].to_ascii_lowercase();
            let value = trimmed[split..].trim().to_ascii_lowercase();
            if !value.is_empty() {
                values.insert(key, value);
            }
        }
        Ok(values)
    }

    fn bcd_set(name: &str, value: &str) -> Result<(), ActionError> {
        let output = run_bcdedit(&["/set", name, value])?;
        if output.status.success() {
            Ok(())
        } else {
            Err(bcd_error(&format!("/set {name}"), &output))
        }
    }

    fn bcd_delete(name: &str) -> Result<(), ActionError> {
        let output = run_bcdedit(&["/deletevalue", name])?;
        if output.status.success() {
            Ok(())
        } else {
            Err(bcd_error(&format!("/deletevalue {name}"), &output))
        }
    }

    fn bcd_normalized(value: &str) -> String {
        value
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_')
            .collect()
    }

    fn bcd_truthy(value: Option<&String>) -> bool {
        value.is_some_and(|value| {
            let value = bcd_normalized(value);
            !value.is_empty() && !matches!(value.as_str(), "no" | "0" | "false" | "off")
        })
    }

    fn timer_core_applied(values: &HashMap<String, String>) -> bool {
        bcd_truthy(values.get("disabledynamictick"))
            && !values.contains_key("useplatformclock")
            && !values.contains_key("useplatformtick")
    }

    fn timer_core_apply() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        let mut changed = false;
        if !bcd_truthy(values.get("disabledynamictick")) {
            bcd_set("disabledynamictick", "yes")?;
            changed = true;
        }
        if values.contains_key("useplatformclock") {
            bcd_delete("useplatformclock")?;
            changed = true;
        }
        if values.contains_key("useplatformtick") {
            bcd_delete("useplatformtick")?;
            changed = true;
        }
        Ok(changed)
    }

    fn timer_core_revert() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        if values.contains_key("disabledynamictick") {
            bcd_delete("disabledynamictick")?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn timer_tsc_applied(values: &HashMap<String, String>) -> bool {
        values
            .get("tscsyncpolicy")
            .is_some_and(|value| bcd_normalized(value) == "enhanced")
    }

    fn timer_tsc_apply() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        if timer_tsc_applied(&values) {
            return Ok(false);
        }
        bcd_set("tscsyncpolicy", "Enhanced")?;
        Ok(true)
    }

    fn timer_tsc_revert() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        if values.contains_key("tscsyncpolicy") {
            bcd_delete("tscsyncpolicy")?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn timer_pci_applied(values: &HashMap<String, String>) -> bool {
        values.get("usefirmwarepcisettings").is_some_and(|value| {
            matches!(bcd_normalized(value).as_str(), "no" | "false" | "off" | "0")
        })
    }

    fn timer_pci_apply() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        if timer_pci_applied(&values) {
            return Ok(false);
        }
        bcd_set("usefirmwarepcisettings", "false")?;
        Ok(true)
    }

    fn timer_pci_revert() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        if values.contains_key("usefirmwarepcisettings") {
            bcd_delete("usefirmwarepcisettings")?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn mitigations_applied(values: &HashMap<String, String>) -> bool {
        values
            .get("nx")
            .is_some_and(|value| bcd_normalized(value) == "alwaysoff")
            && values
                .get("spectremitigation")
                .is_some_and(|value| bcd_normalized(value) == "disabled")
            && values
                .get("mitigations")
                .is_some_and(|value| matches!(bcd_normalized(value).as_str(), "off" | "disabled"))
    }

    fn mitigations_apply() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        let mut changed = false;
        if !values
            .get("nx")
            .is_some_and(|value| bcd_normalized(value) == "alwaysoff")
        {
            bcd_set("nx", "AlwaysOff")?;
            changed = true;
        }
        if !values
            .get("spectremitigation")
            .is_some_and(|value| bcd_normalized(value) == "disabled")
        {
            bcd_set("spectremitigation", "disabled")?;
            changed = true;
        }
        if !values
            .get("mitigations")
            .is_some_and(|value| matches!(bcd_normalized(value).as_str(), "off" | "disabled"))
        {
            bcd_set("mitigations", "off")?;
            changed = true;
        }
        Ok(changed)
    }

    fn mitigations_revert() -> Result<bool, ActionError> {
        let values = bcd_snapshot()?;
        let mut changed = false;
        if values
            .get("nx")
            .is_some_and(|value| bcd_normalized(value) == "alwaysoff")
        {
            bcd_set("nx", "OptIn")?;
            changed = true;
        }
        if values.contains_key("spectremitigation") {
            bcd_delete("spectremitigation")?;
            changed = true;
        }
        if values.contains_key("mitigations") {
            bcd_delete("mitigations")?;
            changed = true;
        }
        Ok(changed)
    }

    fn state_with_bcd(tweak: DpcTweak, bcd: Option<&HashMap<String, String>>) -> DpcTweakState {
        let bcd_state = |check: fn(&HashMap<String, String>) -> bool| match bcd {
            Some(values) => (check(values), true),
            None => (false, false),
        };
        let (applied, available) = match tweak {
            DpcTweak::Mmcss => (mmcss_applied(), true),
            DpcTweak::Network => network_state(),
            DpcTweak::TimerCore => bcd_state(timer_core_applied),
            DpcTweak::TimerTsc => bcd_state(timer_tsc_applied),
            DpcTweak::TimerPci => bcd_state(timer_pci_applied),
            DpcTweak::Mitigations => bcd_state(mitigations_applied),
        };
        DpcTweakState {
            tweak,
            applied,
            available,
            requires_reboot: tweak.requires_reboot(),
        }
    }

    fn state(tweak: DpcTweak) -> DpcTweakState {
        let needs_bcd = matches!(
            tweak,
            DpcTweak::TimerCore | DpcTweak::TimerTsc | DpcTweak::TimerPci | DpcTweak::Mitigations
        );
        let bcd = needs_bcd.then(|| bcd_snapshot().ok()).flatten();
        state_with_bcd(tweak, bcd.as_ref())
    }

    pub(super) fn states() -> Vec<DpcTweakState> {
        let bcd = bcd_snapshot().ok();
        DpcTweak::ALL
            .into_iter()
            .map(|tweak| state_with_bcd(tweak, bcd.as_ref()))
            .collect()
    }

    fn apply_one(tweak: DpcTweak) -> Result<bool, ActionError> {
        match tweak {
            DpcTweak::Mmcss => mmcss_apply(),
            DpcTweak::Network => network_apply(),
            DpcTweak::TimerCore => timer_core_apply(),
            DpcTweak::TimerTsc => timer_tsc_apply(),
            DpcTweak::TimerPci => timer_pci_apply(),
            DpcTweak::Mitigations => mitigations_apply(),
        }
    }

    fn revert_one(tweak: DpcTweak) -> Result<bool, ActionError> {
        match tweak {
            DpcTweak::Mmcss => mmcss_revert(),
            DpcTweak::Network => network_revert(),
            DpcTweak::TimerCore => timer_core_revert(),
            DpcTweak::TimerTsc => timer_tsc_revert(),
            DpcTweak::TimerPci => timer_pci_revert(),
            DpcTweak::Mitigations => mitigations_revert(),
        }
    }

    pub(super) fn apply(targets: DpcTweakTargets) -> DpcTweakReport {
        let mut report = DpcTweakReport::default();
        let selected: Vec<DpcTweak> = DpcTweak::ALL
            .into_iter()
            .filter(|tweak| targets.get(*tweak))
            .collect();
        if selected.is_empty() {
            return report;
        }
        if !crate::privilege::is_elevated() {
            report.admin_required = true;
            for tweak in selected {
                report.failed.push(DpcTweakFailure {
                    tweak,
                    error: ActionError::AccessDenied,
                });
            }
            return report;
        }
        for tweak in selected {
            match apply_one(tweak) {
                Ok(true) => {
                    report.changed.push(tweak);
                    report.needs_reboot |= tweak.requires_reboot();
                }
                Ok(false) => report.unchanged.push(tweak),
                Err(error) => {
                    if matches!(error, ActionError::AccessDenied) {
                        report.admin_required = true;
                    }
                    report.failed.push(DpcTweakFailure { tweak, error });
                }
            }
        }
        report
    }

    pub(super) fn revert() -> DpcTweakReport {
        let mut report = DpcTweakReport::default();
        if !crate::privilege::is_elevated() {
            for tweak in DpcTweak::ALL {
                if state(tweak).applied {
                    report.admin_required = true;
                    report.failed.push(DpcTweakFailure {
                        tweak,
                        error: ActionError::AccessDenied,
                    });
                }
            }
            return report;
        }
        for tweak in DpcTweak::ALL {
            match revert_one(tweak) {
                Ok(true) => report.changed.push(tweak),
                Ok(false) => report.unchanged.push(tweak),
                Err(error) => {
                    if matches!(error, ActionError::AccessDenied) {
                        report.admin_required = true;
                    }
                    report.failed.push(DpcTweakFailure { tweak, error });
                }
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_select_the_expected_tweaks() {
        assert_eq!(DpcTweakTargets::gentle().count(), 1);
        assert_eq!(DpcTweakTargets::balanced().count(), 4);
        assert_eq!(DpcTweakTargets::deep().count(), 6);
        let balanced = DpcTweakTargets::balanced();
        assert!(balanced.timer_core && balanced.timer_tsc && balanced.timer_pci);
        assert!(!balanced.network && !balanced.mitigations);
        assert!(
            DpcTweakPreset::Deep
                .targets(DpcTweakTargets::none())
                .mitigations
        );
        assert_eq!(
            DpcTweakPreset::Custom
                .targets(DpcTweakTargets::gentle())
                .count(),
            1
        );
        assert!(!DpcTweakTargets::none().any());
    }

    #[test]
    fn targets_round_trip_through_serde() {
        let targets = DpcTweakTargets::deep();
        let value = serde_json::to_value(targets).unwrap();
        assert_eq!(value["timerCore"], true);
        assert_eq!(value["mitigations"], true);
        let parsed: DpcTweakTargets = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, targets);
        let fallback: DpcTweakTargets =
            serde_json::from_value(serde_json::json!({ "scheduler": true })).unwrap();
        assert_eq!(fallback, DpcTweakTargets::none());
    }

    #[test]
    fn tweak_ids_and_reboot_flags_are_stable() {
        assert_eq!(DpcTweak::TimerCore.id(), "timerCore");
        assert_eq!(DpcTweak::Mitigations.id(), "mitigations");
        assert!(DpcTweak::Network.requires_reboot());
        assert!(DpcTweak::TimerCore.requires_reboot());
        assert!(DpcTweak::TimerTsc.requires_reboot());
        assert!(DpcTweak::TimerPci.requires_reboot());
        assert!(DpcTweak::Mitigations.requires_reboot());
        assert!(!DpcTweak::Mmcss.requires_reboot());
        assert_eq!(
            serde_json::to_value(DpcTweak::TimerCore).unwrap(),
            "timerCore"
        );
    }
}
