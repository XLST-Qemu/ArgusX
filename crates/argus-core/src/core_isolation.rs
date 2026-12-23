//! Core isolation ("core rule"): a foreground rule process keeps the foreground
//! core set while other ordinary processes are gathered into the isolation zone,
//! and a background rule process is placed in the isolation zone alone.
//!
//! The manager tracks the affinity it wrote for every process it moved and puts
//! the original affinity back when the foreground workload exits or the rule is
//! removed. A process that was already in the target zone, or that refused the
//! change, is left untouched and remembered until the target zone changes.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::actions::ActionError;
use crate::identity::ProcessBirthMs;
use crate::rules::{CoreRule, ProcessRule};
use crate::scheduling::OriginalProcessState;

/// Core isolation configuration: the isolation zone as a group-0 bitmask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CoreIsolationConfig {
    /// Isolation-zone logical processors (group 0 bitmask); 0 turns it off.
    pub isolation_mask: u64,
}

impl CoreIsolationConfig {
    /// Whether a valid isolation/foreground partition can be formed.
    pub fn partition(self, all_mask: u64) -> Option<(u64, u64)> {
        let isolation = self.isolation_mask & all_mask;
        let foreground = all_mask & !isolation;
        (isolation != 0 && foreground != 0).then_some((isolation, foreground))
    }
}

/// Capture and apply operations routed through the host or privileged service.
pub trait CorePlacement {
    fn capture(&mut self, pid: u32, created: ProcessBirthMs) -> Option<OriginalProcessState>;
    fn apply(
        &mut self,
        rule: &ProcessRule,
        pid: u32,
        created: ProcessBirthMs,
    ) -> Result<(), ActionError>;
}

struct Pinned {
    original: OriginalProcessState,
    pinned_mask: u64,
}

/// Tracks core-isolation pins across samples.
#[derive(Default)]
pub struct CoreIsolation {
    pinned: HashMap<(u32, ProcessBirthMs), Pinned>,
    /// Processes left alone for `desired_mask` (already in the zone or refused).
    skipped: HashMap<(u32, ProcessBirthMs), u64>,
    effective_isolation: u64,
}

impl CoreIsolation {
    /// Whether pinned processes still need a sample to restore them.
    pub fn has_work(&self) -> bool {
        !self.pinned.is_empty()
    }

    pub fn pinned_count(&self) -> usize {
        self.pinned.len()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        processes: impl Iterator<Item = (u32, ProcessBirthMs, String, Vec<String>)>,
        rules: &[ProcessRule],
        config: CoreIsolationConfig,
        all_mask: u64,
        own_pid: u32,
        placement: &mut impl CorePlacement,
    ) {
        let live: Vec<(u32, ProcessBirthMs, String, Vec<String>)> = processes.collect();
        let live_keys: HashSet<(u32, ProcessBirthMs)> = live
            .iter()
            .map(|(pid, created, _, _)| (*pid, *created))
            .collect();
        let partition = config.partition(all_mask);
        let isolation = partition.map_or(0, |(iso, _)| iso);
        if isolation != self.effective_isolation {
            self.effective_isolation = isolation;
            self.skipped.clear();
        }
        self.pinned.retain(|key, _| live_keys.contains(key));
        self.skipped.retain(|key, _| live_keys.contains(key));

        let Some((isolation, foreground)) = partition else {
            for (key, entry) in self.pinned.drain() {
                restore(placement, key, entry, &live_keys);
            }
            return;
        };

        let matching_core = |name: &str, services: &[String]| -> Option<CoreRule> {
            rules
                .iter()
                .filter(|rule| rule.is_active() && rule.core_rule.is_some())
                .filter(|rule| !has_explicit_placement(rule))
                .find(|rule| rule.matches(name, services))
                .and_then(|rule| rule.core_rule)
        };
        let has_explicit_rule = |name: &str, services: &[String]| -> bool {
            rules
                .iter()
                .filter(|rule| rule.is_active() && has_explicit_placement(rule))
                .any(|rule| rule.matches(name, services))
        };
        let foreground_active = live.iter().any(|(_, _, name, services)| {
            matching_core(name, services) == Some(CoreRule::Foreground)
        });

        let mut desired = Vec::with_capacity(live.len());
        for (pid, created, name, services) in &live {
            let key = (*pid, *created);
            let lower = name.to_ascii_lowercase();
            let excluded = *pid <= 4
                || *pid == own_pid
                || skipped_name(&lower)
                || crate::actions::essential_image(&lower)
                || has_explicit_rule(name, services);
            let target = if excluded {
                None
            } else {
                match matching_core(name, services) {
                    Some(CoreRule::Foreground) => Some(foreground),
                    Some(CoreRule::Background) => Some(isolation),
                    None if foreground_active => Some(isolation),
                    None => None,
                }
            };
            desired.push((key, target));
        }

        // Restore processes that should no longer be pinned.
        let mut restore_keys: Vec<(u32, ProcessBirthMs)> = Vec::new();
        for (key, target) in &desired {
            if target.is_none() && self.pinned.contains_key(key) {
                restore_keys.push(*key);
            }
        }
        for key in restore_keys {
            if let Some(entry) = self.pinned.remove(&key) {
                restore(placement, key, entry, &live_keys);
            }
        }

        // Pin or move processes that should be in a zone.
        for (key, target) in desired {
            let Some(target_mask) = target else {
                continue;
            };
            let (pid, created) = key;
            if let Some(entry) = self.pinned.get_mut(&key) {
                if entry.pinned_mask != target_mask {
                    let rule = ProcessRule {
                        affinity: Some(target_mask),
                        ..ProcessRule::default()
                    };
                    if placement.apply(&rule, pid, created).is_ok() {
                        entry.pinned_mask = target_mask;
                    } else {
                        self.pinned.remove(&key);
                        self.skipped.insert(key, target_mask);
                    }
                }
                continue;
            }
            if self.skipped.get(&key) == Some(&target_mask) {
                continue;
            }
            let Some(original) = placement.capture(pid, created) else {
                self.skipped.insert(key, target_mask);
                continue;
            };
            if original.affinity == Some(target_mask) {
                self.skipped.insert(key, target_mask);
                continue;
            }
            let rule = ProcessRule {
                affinity: Some(target_mask),
                ..ProcessRule::default()
            };
            if placement.apply(&rule, pid, created).is_ok() {
                self.pinned.insert(
                    key,
                    Pinned {
                        original,
                        pinned_mask: target_mask,
                    },
                );
            } else {
                self.skipped.insert(key, target_mask);
            }
        }
    }
}

fn restore(
    placement: &mut impl CorePlacement,
    key: (u32, ProcessBirthMs),
    entry: Pinned,
    live: &HashSet<(u32, ProcessBirthMs)>,
) {
    if !live.contains(&key) {
        return;
    }
    let Some(current) = placement.capture(key.0, key.1) else {
        return;
    };
    // Respect a placement someone else changed after us.
    if current.affinity != Some(entry.pinned_mask) {
        return;
    }
    let Some(affinity) = entry.original.affinity.filter(|mask| *mask != 0) else {
        return;
    };
    let rule = ProcessRule {
        affinity: Some(affinity),
        cpu_sets: entry.original.cpu_sets.clone(),
        ..ProcessRule::default()
    };
    let _ = placement.apply(&rule, key.0, key.1);
}

fn has_explicit_placement(rule: &ProcessRule) -> bool {
    rule.affinity.is_some_and(|mask| mask != 0) || rule.cpu_sets.is_some() || rule.ideal.is_some()
}

fn skipped_name(lower: &str) -> bool {
    static SKIP: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SKIP.get_or_init(|| {
        [
            "system",
            "registry",
            "secure system",
            "memory compression",
            "idle",
            "smss",
            "csrss",
            "wininit",
            "winlogon",
            "services",
            "lsass",
            "lsaiso",
            "argusx",
            "argusx.exe",
            "argus",
            "argus.exe",
        ]
        .into_iter()
        .collect()
    })
    .contains(lower)
}

/// Group-0 logical processor bitmask of the machine.
pub fn group0_all_mask() -> u64 {
    crate::scheduling::topology()
        .sets
        .iter()
        .filter(|set| set.group == 0 && set.logical < 64)
        .fold(0u64, |mask, set| mask | (1u64 << set.logical))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Priority;
    use crate::scheduling::OriginalProcessState;

    #[derive(Default)]
    struct Fake {
        capture: HashMap<u32, OriginalProcessState>,
        applied: Vec<(u32, Option<u64>, Option<Vec<u32>>)>,
    }

    impl CorePlacement for Fake {
        fn capture(&mut self, pid: u32, _created: ProcessBirthMs) -> Option<OriginalProcessState> {
            self.capture.get(&pid).cloned()
        }
        fn apply(
            &mut self,
            rule: &ProcessRule,
            pid: u32,
            _created: ProcessBirthMs,
        ) -> Result<(), ActionError> {
            self.applied
                .push((pid, rule.affinity, rule.cpu_sets.clone()));
            if let Some(entry) = self.capture.get_mut(&pid)
                && let Some(mask) = rule.affinity
            {
                entry.affinity = Some(mask);
            }
            Ok(())
        }
    }

    fn original(mask: u64) -> OriginalProcessState {
        OriginalProcessState {
            priority: Some(Priority::Normal),
            efficiency: Some(false),
            affinity: Some(mask),
            cpu_sets: Some(Vec::new()),
            job_quota: Default::default(),
        }
    }

    fn rule(name: &str, core: CoreRule) -> ProcessRule {
        ProcessRule {
            id: name.into(),
            name: name.into(),
            core_rule: Some(core),
            ..Default::default()
        }
    }

    fn birth() -> ProcessBirthMs {
        ProcessBirthMs::from_raw(10)
    }

    fn obs(pid: u32, name: &str) -> (u32, ProcessBirthMs, String, Vec<String>) {
        (pid, birth(), name.into(), Vec::new())
    }

    #[test]
    fn foreground_pins_itself_and_gathers_others_then_restores() {
        let rules = vec![rule("game.exe", CoreRule::Foreground)];
        let config = CoreIsolationConfig {
            isolation_mask: 0x0F,
        };
        let mut fake = Fake {
            capture: HashMap::from([(10, original(0xFF)), (11, original(0xFF))]),
            ..Default::default()
        };
        let mut manager = CoreIsolation::default();
        manager.apply(
            [obs(10, "game.exe"), obs(11, "worker.exe")].into_iter(),
            &rules,
            config,
            0xFF,
            99,
            &mut fake,
        );
        assert_eq!(fake.applied[0], (10, Some(0xF0), None));
        assert_eq!(fake.applied[1], (11, Some(0x0F), None));
        assert_eq!(manager.pinned_count(), 2);

        // Workload exits: both restore their original affinity.
        manager.apply(
            [obs(11, "worker.exe")].into_iter(),
            &rules,
            config,
            0xFF,
            99,
            &mut fake,
        );
        assert_eq!(fake.applied.last(), Some(&(11, Some(0xFF), Some(vec![]))));
        assert_eq!(manager.pinned_count(), 0);
    }

    #[test]
    fn background_rule_pins_only_its_own_process() {
        let rules = vec![rule("fetch.exe", CoreRule::Background)];
        let config = CoreIsolationConfig {
            isolation_mask: 0x0F,
        };
        let mut fake = Fake {
            capture: HashMap::from([(10, original(0xFF)), (11, original(0xFF))]),
            ..Default::default()
        };
        let mut manager = CoreIsolation::default();
        manager.apply(
            [obs(10, "fetch.exe"), obs(11, "worker.exe")].into_iter(),
            &rules,
            config,
            0xFF,
            99,
            &mut fake,
        );
        assert_eq!(fake.applied, vec![(10, Some(0x0F), None)]);
        assert_eq!(manager.pinned_count(), 1);
    }

    #[test]
    fn explicit_placement_and_invalid_partition_are_left_alone() {
        let rules = vec![ProcessRule {
            id: "r".into(),
            name: "game.exe".into(),
            affinity: Some(0x30),
            core_rule: Some(CoreRule::Foreground),
            ..Default::default()
        }];
        let mut fake = Fake {
            capture: HashMap::from([(10, original(0xFF))]),
            ..Default::default()
        };
        let mut manager = CoreIsolation::default();
        manager.apply(
            [obs(10, "game.exe")].into_iter(),
            &rules,
            CoreIsolationConfig {
                isolation_mask: 0x0F,
            },
            0xFF,
            99,
            &mut fake,
        );
        assert!(fake.applied.is_empty());

        // All cores in the isolation zone leaves no foreground zone.
        assert_eq!(
            CoreIsolationConfig {
                isolation_mask: 0xFF
            }
            .partition(0xFF),
            None
        );
    }
}
