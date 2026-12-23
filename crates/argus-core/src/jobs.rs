//! Per-process Windows Job Object hard quotas (CPU % hard cap & committed memory cap).
//!
//! Always preserves `JOB_OBJECT_LIMIT_BREAKAWAY_OK` so child processes spawned
//! with `CREATE_BREAKAWAY_FROM_JOB` never fail `CreateProcess`, and never clears
//! `JobObjectCpuRateControlInformation` unless `cpu_cap_active` was previously set.

#[cfg(windows)]
use std::collections::{HashMap, HashSet};
#[cfg(windows)]
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_CPU_RATE_CONTROL,
    JOB_OBJECT_CPU_RATE_CONTROL_ENABLE, JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
    JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOB_OBJECT_LIMIT_SCHEDULING_CLASS, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectCpuRateControlInformation,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};
#[cfg(windows)]
use windows::core::PCWSTR;

use crate::actions::ActionError;
use crate::identity::ProcessBirthMs;
#[cfg(windows)]
use crate::util::OwnedHandle;

/// Hard CPU rate (%) and per-process commit memory (MiB) limits applied via a
/// dedicated anonymous Windows Job Object.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobQuota {
    /// Hard CPU cap across total system capacity, `0.1..=100.0` (%).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_cap_percent: Option<f32>,
    /// Per-process committed memory limit in MiB (`JOB_OBJECT_LIMIT_PROCESS_MEMORY`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_cap_mb: Option<u64>,
    /// Job Object `SchedulingClass` (`0..=9`): weights the thread quantum of every
    /// process in the job. Lower is shorter, higher is longer; `None` leaves the
    /// system default. Classes above 5 need SeIncreaseBasePriorityPrivilege.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduling_class: Option<u8>,
}

impl JobQuota {
    pub fn is_empty(&self) -> bool {
        self.cpu_cap_percent.is_none()
            && self.memory_cap_mb.is_none()
            && self.scheduling_class.is_none()
    }

    /// Validates and normalizes `cpu_cap_percent` (`0.1..=100.0`),
    /// `memory_cap_mb` (`>= 1`) and `scheduling_class` (`0..=9`).
    pub fn normalized(self) -> Result<Self, ActionError> {
        let cpu_cap_percent = match self.cpu_cap_percent {
            Some(p) => {
                if !p.is_finite() || !(0.1..=100.0).contains(&p) {
                    return Err(ActionError::InvalidParameter);
                }
                Some((p * 10.0).round() / 10.0)
            }
            None => None,
        };
        let memory_cap_mb = match self.memory_cap_mb {
            Some(mb) => {
                if mb == 0 || mb > 16 * 1024 * 1024 {
                    return Err(ActionError::InvalidParameter);
                }
                Some(mb)
            }
            None => None,
        };
        if self.scheduling_class.is_some_and(|class| class > 9) {
            return Err(ActionError::InvalidParameter);
        }
        Ok(Self {
            cpu_cap_percent,
            memory_cap_mb,
            scheduling_class: self.scheduling_class,
        })
    }

    /// Converts a percentage (`0.1..=100.0`) to Windows `CpuRate` units (`1..=10_000`,
    /// hundredths of a percent).
    pub fn cpu_rate_units(percent: f32) -> u32 {
        (percent * 100.0).round().clamp(1.0, 10_000.0) as u32
    }
}

#[cfg(windows)]
struct ManagedJob {
    handle: OwnedHandle,
    cpu_cap_active: bool,
    cpu_cap_percent: Option<f32>,
    memory_cap_mb: Option<u64>,
    scheduling_class: Option<u8>,
}

/// Manages anonymous Windows Job Objects keyed by `(pid, create_time)`.
#[derive(Default)]
pub struct JobManager {
    #[cfg(windows)]
    jobs: HashMap<(u32, ProcessBirthMs), ManagedJob>,
}

impl JobManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queries the active [`JobQuota`] managed for `(pid, create_time)`.
    pub fn query(&mut self, pid: u32, create_time: ProcessBirthMs) -> JobQuota {
        #[cfg(windows)]
        {
            self.prune_dead();
            let Some(job) = self.jobs.get(&(pid, create_time)) else {
                return JobQuota::default();
            };
            JobQuota {
                cpu_cap_percent: job.cpu_cap_percent,
                memory_cap_mb: job.memory_cap_mb,
                scheduling_class: job.scheduling_class,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (pid, create_time);
            JobQuota::default()
        }
    }

    /// Sets, updates, or lifts CPU and memory quotas on `(pid, create_time)`.
    /// Never calls `SetInformationJobObject(JobObjectCpuRateControlInformation)`
    /// with `0` flags unless `cpu_cap_active == true`.
    pub fn set_quota(
        &mut self,
        pid: u32,
        create_time: ProcessBirthMs,
        quota: JobQuota,
    ) -> Result<JobQuota, ActionError> {
        let quota = quota.normalized()?;
        if pid <= 4 || pid == std::process::id() {
            return Err(ActionError::Refused);
        }
        #[cfg(windows)]
        {
            self.prune_dead();
            let key = (pid, create_time);

            // Fast no-op when clearing quotas on a process we have never placed in a job.
            if quota.is_empty() && !self.jobs.contains_key(&key) {
                return Ok(JobQuota::default());
            }

            let policy = crate::actions::InstancePolicy::from_birth(create_time)?;
            if !self.jobs.contains_key(&key) {
                let proc_handle = crate::actions::open_with_policy(
                    pid,
                    policy,
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA | PROCESS_TERMINATE,
                )?;
                validate_job_target(&proc_handle)?;

                let raw_job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
                let job_handle = OwnedHandle(raw_job);
                apply_extended_limits(job_handle.0, None, None)?;
                unsafe { AssignProcessToJobObject(job_handle.0, proc_handle.0) }?;

                self.jobs.insert(
                    key,
                    ManagedJob {
                        handle: job_handle,
                        cpu_cap_active: false,
                        cpu_cap_percent: None,
                        memory_cap_mb: None,
                        scheduling_class: None,
                    },
                );
            } else {
                // Verify target instance is still alive and unreplaced.
                let proc_handle = crate::actions::open_with_policy(
                    pid,
                    policy,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                )?;
                validate_job_target(&proc_handle)?;
            }

            let job = self.jobs.get_mut(&key).expect("job inserted");

            // 1. Update memory cap and quantum class together: both live in the
            // same extended limit block, so it has to be rewritten when either
            // changes, preserving BREAKAWAY_OK.
            if job.memory_cap_mb != quota.memory_cap_mb
                || job.scheduling_class != quota.scheduling_class
            {
                if quota.scheduling_class.is_some_and(|class| class >= 6) {
                    crate::privilege::enable_inc_base_priority_privilege();
                }
                apply_extended_limits(job.handle.0, quota.memory_cap_mb, quota.scheduling_class)?;
                job.memory_cap_mb = quota.memory_cap_mb;
                job.scheduling_class = quota.scheduling_class;
            }

            // 2. Update or lift CPU hard cap.
            match quota.cpu_cap_percent {
                Some(percent) => {
                    if !job.cpu_cap_active || job.cpu_cap_percent != Some(percent) {
                        let mut info = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
                            ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE
                                | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
                            ..Default::default()
                        };
                        info.Anonymous.CpuRate = JobQuota::cpu_rate_units(percent);
                        unsafe {
                            SetInformationJobObject(
                                job.handle.0,
                                JobObjectCpuRateControlInformation,
                                (&info as *const JOBOBJECT_CPU_RATE_CONTROL_INFORMATION).cast(),
                                size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
                            )
                        }?;
                        job.cpu_cap_active = true;
                        job.cpu_cap_percent = Some(percent);
                    }
                }
                None => {
                    // Windows rejects clearing CPU rate control if it was never enabled.
                    if job.cpu_cap_active {
                        let info = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
                            ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL(0),
                            ..Default::default()
                        };
                        unsafe {
                            SetInformationJobObject(
                                job.handle.0,
                                JobObjectCpuRateControlInformation,
                                (&info as *const JOBOBJECT_CPU_RATE_CONTROL_INFORMATION).cast(),
                                size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
                            )
                        }?;
                        job.cpu_cap_active = false;
                        job.cpu_cap_percent = None;
                    }
                }
            }

            Ok(JobQuota {
                cpu_cap_percent: job.cpu_cap_percent,
                memory_cap_mb: job.memory_cap_mb,
                scheduling_class: job.scheduling_class,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = create_time;
            Err(ActionError::UnsupportedPlatform)
        }
    }

    /// Prunes exited processes against a known set of live `(pid, create_time)` instances.
    #[cfg(windows)]
    pub fn prune_against_live(&mut self, live: &HashSet<(u32, ProcessBirthMs)>) {
        self.jobs.retain(|key, _| live.contains(key));
    }

    /// Prunes exited processes by checking handle liveness directly.
    #[cfg(windows)]
    pub fn prune_dead(&mut self) {
        self.jobs
            .retain(|&(pid, create_time), _| crate::actions::is_instance_alive(pid, create_time));
    }

    #[cfg(test)]
    pub(crate) fn tracked_count(&self) -> usize {
        #[cfg(windows)]
        {
            self.jobs.len()
        }
        #[cfg(not(windows))]
        {
            0
        }
    }
}

#[cfg(windows)]
fn validate_job_target(handle: &OwnedHandle) -> Result<(), ActionError> {
    if crate::actions::criticality(handle)? {
        return Err(ActionError::Critical);
    }
    if let Ok(img) = crate::actions::image_name(handle.0) {
        let lower = img.trim().to_ascii_lowercase();
        if crate::actions::essential_image(&lower)
            || crate::actions::is_xlst_ecosystem_image(&lower)
            || lower == "argusx.exe"
            || (lower.starts_with("argusx") && lower.ends_with(".exe"))
        {
            return Err(ActionError::Refused);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn apply_extended_limits(
    job_handle: windows::Win32::Foundation::HANDLE,
    memory_cap_mb: Option<u64>,
    scheduling_class: Option<u8>,
) -> Result<(), ActionError> {
    let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    let mut flags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    if let Some(mb) = memory_cap_mb {
        flags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        ext.ProcessMemoryLimit = mb.saturating_mul(1024 * 1024) as usize;
    }
    if let Some(class) = scheduling_class {
        flags |= JOB_OBJECT_LIMIT_SCHEDULING_CLASS;
        ext.BasicLimitInformation.SchedulingClass = u32::from(class);
    }
    ext.BasicLimitInformation.LimitFlags = flags;
    unsafe {
        SetInformationJobObject(
            job_handle,
            JobObjectExtendedLimitInformation,
            (&ext as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    }?;
    Ok(())
}

#[cfg(windows)]
fn global_jobs() -> &'static Mutex<JobManager> {
    static GLOBAL: OnceLock<Mutex<JobManager>> = OnceLock::new();
    GLOBAL.get_or_init(|| Mutex::new(JobManager::new()))
}

/// Queries the active [`JobQuota`] in the process-wide [`JobManager`].
pub fn query_job_quota(pid: u32, create_time: ProcessBirthMs) -> JobQuota {
    #[cfg(windows)]
    {
        global_jobs()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .query(pid, create_time)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time);
        JobQuota::default()
    }
}

/// Sets, updates, or clears the [`JobQuota`] in the process-wide [`JobManager`].
pub fn set_job_quota(
    pid: u32,
    create_time: ProcessBirthMs,
    quota: JobQuota,
) -> Result<JobQuota, ActionError> {
    #[cfg(windows)]
    {
        global_jobs()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_quota(pid, create_time, quota)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, quota);
        Err(ActionError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_validation_and_rate_units_are_bounded() {
        assert_eq!(JobQuota::cpu_rate_units(0.1), 10);
        assert_eq!(JobQuota::cpu_rate_units(25.0), 2500);
        assert_eq!(JobQuota::cpu_rate_units(100.0), 10_000);
        assert!(
            JobQuota {
                cpu_cap_percent: Some(0.0),
                memory_cap_mb: None,
                scheduling_class: None
            }
            .normalized()
            .is_err()
        );
        assert!(
            JobQuota {
                cpu_cap_percent: Some(105.0),
                memory_cap_mb: None,
                scheduling_class: None
            }
            .normalized()
            .is_err()
        );
        assert!(
            JobQuota {
                cpu_cap_percent: None,
                memory_cap_mb: Some(0),
                scheduling_class: None
            }
            .normalized()
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn job_manager_sets_lifts_and_clears_unset_cpu_cap_without_error() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows::Win32::Foundation::{FILETIME, HANDLE};
        use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetProcessTimes};

        let mut mgr = JobManager::new();
        let birth_dummy = ProcessBirthMs::from_raw(1_700_000_000_000);

        // Refuses self and kernel PIDs.
        assert_eq!(
            mgr.set_quota(
                std::process::id(),
                birth_dummy,
                JobQuota {
                    cpu_cap_percent: Some(50.0),
                    memory_cap_mb: None,
                    scheduling_class: None,
                }
            ),
            Err(ActionError::Refused)
        );
        assert_eq!(
            mgr.set_quota(
                4,
                birth_dummy,
                JobQuota {
                    cpu_cap_percent: Some(50.0),
                    memory_cap_mb: None,
                    scheduling_class: None,
                }
            ),
            Err(ActionError::Refused)
        );

        // Spawn an owned background child to exercise real kernel Job Object transitions.
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let ping = std::path::Path::new(&system)
            .join("System32")
            .join("PING.EXE");
        let mut child = std::process::Command::new(ping)
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe {
            GetProcessTimes(
                HANDLE(child.as_raw_handle()),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let created: FILETIME = created;
        let birth =
            crate::identity::NtBirthTicks(crate::util::filetime_ticks(created)).to_birth_ms();

        // 1. Clearing an unset quota before any job exists is a clean no-op.
        assert_eq!(
            mgr.set_quota(pid, birth, JobQuota::default()).unwrap(),
            JobQuota::default()
        );
        assert_eq!(mgr.tracked_count(), 0);

        // 2. Setting ONLY memory_cap_mb leaves cpu_cap_active == false; then clearing
        //    memory_cap_mb must NOT fail trying to clear an unset CPU rate cap!
        let mem_only = mgr
            .set_quota(
                pid,
                birth,
                JobQuota {
                    cpu_cap_percent: None,
                    memory_cap_mb: Some(256),
                    scheduling_class: None,
                },
            )
            .unwrap();
        assert_eq!(mem_only.memory_cap_mb, Some(256));
        assert_eq!(mem_only.cpu_cap_percent, None);

        let lifted_mem = mgr.set_quota(pid, birth, JobQuota::default()).unwrap();
        assert_eq!(lifted_mem, JobQuota::default());

        // 3. Setting CPU hard cap + memory cap, querying, and lifting both cleanly!
        let both = mgr
            .set_quota(
                pid,
                birth,
                JobQuota {
                    cpu_cap_percent: Some(25.0),
                    memory_cap_mb: Some(512),
                    scheduling_class: None,
                },
            )
            .unwrap();
        assert_eq!(
            both,
            JobQuota {
                cpu_cap_percent: Some(25.0),
                memory_cap_mb: Some(512),
                scheduling_class: None,
            }
        );
        assert_eq!(mgr.query(pid, birth), both);

        // 3b. Time slice class 5 (standard) round-trips and clears independently.
        let slic = mgr
            .set_quota(
                pid,
                birth,
                JobQuota {
                    scheduling_class: Some(5),
                    ..both
                },
            )
            .unwrap();
        assert_eq!(slic.scheduling_class, Some(5));
        assert_eq!(mgr.query(pid, birth).scheduling_class, Some(5));
        let lifted_slice = mgr
            .set_quota(
                pid,
                birth,
                JobQuota {
                    scheduling_class: None,
                    ..both
                },
            )
            .unwrap();
        assert_eq!(lifted_slice.scheduling_class, None);

        let lifted_all = mgr.set_quota(pid, birth, JobQuota::default()).unwrap();
        assert_eq!(lifted_all, JobQuota::default());
        assert_eq!(mgr.query(pid, birth), JobQuota::default());

        // 4. Exiting child is pruned automatically.
        let _ = child.kill();
        let _ = child.wait();
        mgr.prune_dead();
        assert_eq!(mgr.tracked_count(), 0);
    }
}
