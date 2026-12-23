//! Governor page: four scheduling profiles with inline rename, ordinary and
//! Scenario Mode process/thread rules with live `RuleStats`, CPU mask presets,
//! and the Scenario Mode global shortcut and launch actions.

mod dialogs;

use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::recorder;
use crate::frontend::widgets::{ButtonExt, Field, ToastKind, Tone};
use argus_app::settings::GovernorProfile;
use gpui_kit::StatefulInteractiveElement;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) const PRIORITIES: [&str; 6] = [
    "realtime",
    "high",
    "aboveNormal",
    "normal",
    "belowNormal",
    "idle",
];
/// Settable user-mode I/O priority levels (`Critical` is kernel-reserved).
pub(super) const SETTABLE_IO_PRIORITIES: [&str; 4] = ["veryLow", "low", "normal", "high"];
/// All 5 Windows memory priority levels (`1..=5`).
pub(super) const MEMORY_PRIORITIES: [&str; 5] =
    ["veryLow", "low", "medium", "belowNormal", "normal"];
/// Legal Win32 relative thread priorities (`THREAD_PRIORITY_IDLE` .. `THREAD_PRIORITY_TIME_CRITICAL`).
pub(super) const THREAD_PRIORITIES: [(i32, &str); 7] = [
    (-15, "idle"),
    (-2, "lowest"),
    (-1, "belowNormal"),
    (0, "normal"),
    (1, "aboveNormal"),
    (2, "highest"),
    (15, "timeCritical"),
];

static NEXT_UID: AtomicU64 = AtomicU64::new(1);

pub(in crate::frontend) fn new_rule_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT_UID.fetch_add(1, Ordering::Relaxed);
    format!("rule-{nanos}-{seq}")
}

pub(super) fn next_uid(prefix: &str) -> String {
    let seq = NEXT_UID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{seq}")
}

/// Parses a hex affinity mask (e.g. `"0xFF"` or `"FF"`). Returns `None` on empty or invalid input.
pub(super) fn parse_mask(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || hex.len() > 16 {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

/// Parses a comma/whitespace-separated list of CPU set IDs.
pub(super) fn read_cpu_sets(text: &str) -> Vec<u32> {
    let mut out: Vec<u32> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Localized summary of a `ProcessRule` JSON value.
pub(super) fn rule_summary(rule: &Value) -> String {
    let mut parts = Vec::new();
    let service = text(rule, "service").trim();
    if !service.is_empty() {
        parts.push(tr!("governor.rules.serviceMatch", service = service));
    }
    if let Some(p) = rule["priority"].as_str().filter(|p| !p.is_empty()) {
        let key = format!("governor.rules.priority.{p}");
        parts.push(label(&key));
    }
    match rule["efficiency"] {
        Value::Bool(true) => parts.push(label("governor.rules.efficiencyOn")),
        Value::Bool(false) => parts.push(label("governor.rules.efficiencyOff")),
        _ => {}
    }
    if let Some(mask) = rule["affinity"].as_u64().filter(|&m| m != 0) {
        parts.push(tr!(
            "governor.rules.affinitySet",
            mask = format!("0x{mask:X}")
        ));
    }
    if rule["cpuSets"].is_array() {
        parts.push(label("governor.rules.cpuSetsSet"));
    }
    if let Some(io) = rule["ioPriority"].as_str().filter(|s| !s.is_empty()) {
        let io_label = label(&format!("governor.scheduling.ioPriority.{io}"));
        parts.push(tr!("governor.rules.ioPrioritySet", priority = io_label));
    }
    if let Some(mem) = rule["memoryPriority"].as_str().filter(|s| !s.is_empty()) {
        let mem_label = label(&format!("governor.scheduling.memoryPriority.{mem}"));
        parts.push(tr!(
            "governor.rules.memoryPrioritySet",
            priority = mem_label
        ));
    }
    match rule["priorityBoost"] {
        Value::Bool(true) => parts.push(label("governor.rules.boostOn")),
        Value::Bool(false) => parts.push(label("governor.rules.boostOff")),
        _ => {}
    }
    if rule["ideal"].is_object() {
        parts.push(label("governor.rules.idealSet"));
    }
    if let Some(cap) = rule["cpuCap"].as_f64().filter(|&c| c > 0.0) {
        parts.push(tr!("governor.rules.cpuCapSet", value = format!("{cap:.1}")));
    }
    if let Some(mb) = rule["memoryCapMb"].as_u64().filter(|&m| m > 0) {
        parts.push(tr!("governor.rules.memoryCapSet", value = mb));
    }
    if let Some(class) = rule["schedulingClass"].as_u64().filter(|&c| c <= 9) {
        let key = crate::frontend::scheduling_dialogs::TIME_SLICES
            .iter()
            .find(|(value, _)| u64::from(*value) == class)
            .map_or("standard", |(_, key)| *key);
        parts.push(tr!(
            "governor.rules.timeSliceSet",
            value = label(&format!("governor.scheduling.timeSlice.{key}"))
        ));
    }
    if let Some(core) = rule["coreRule"].as_str() {
        if matches!(core, "foreground" | "background") {
            parts.push(tr!(
                "governor.rules.coreRuleSet",
                rule = label(&format!("governor.coreRule.{core}"))
            ));
        }
    }
    if rule["when"].is_object() {
        let mut conds = Vec::new();
        if let Some(cpu) = rule["when"]["cpuAbove"].as_f64().filter(|&c| c > 0.0) {
            conds.push(tr!(
                "governor.rules.whenCpuSummary",
                value = format!("{cpu:.1}")
            ));
        }
        if let Some(mb) = rule["when"]["memoryAboveMb"].as_u64().filter(|&m| m > 0) {
            conds.push(tr!("governor.rules.whenMemSummary", value = mb));
        }
        if !conds.is_empty() {
            let secs = rule["when"]["forSecs"].as_u64().unwrap_or(0);
            let joined = conds.join(" & ");
            if secs > 0 {
                parts.push(tr!(
                    "governor.rules.whenForSecsSummary",
                    cond = joined,
                    secs = secs
                ));
            } else {
                parts.push(tr!("governor.rules.whenInstantSummary", cond = joined));
            }
        }
    }
    let threads = values(&rule["threads"]).len();
    if threads > 0 {
        parts.push(tr!("governor.rules.threadsCount", count = threads));
    }
    if rule["launch"].is_object() {
        let prog = text(&rule["launch"], "program").trim();
        let cmd = text(&rule["launch"], "command").trim();
        if !prog.is_empty() || !cmd.is_empty() {
            parts.push(label("governor.rules.launchSet"));
        }
    }
    if parts.is_empty() {
        label("governor.rules.noActions")
    } else {
        parts.join(" · ")
    }
}

fn event_time_hms(unix_ms: i64) -> String {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(unix_ms / 1000) else {
        return label("format.missing");
    };
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    format!(
        "{:02}:{:02}:{:02}",
        value.hour(),
        value.minute(),
        value.second()
    )
}

fn governance_kind_badge(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "ruleApplied" => ("governor.events.kind.ruleApplied", "ok"),
        "ruleRestored" => ("governor.events.kind.ruleRestored", "muted"),
        "ruleLaunch" => ("governor.events.kind.ruleLaunch", "busy"),
        "proBalanceRestrain" => ("governor.events.kind.proBalanceRestrain", "warn"),
        "proBalanceEscalate" => ("governor.events.kind.proBalanceEscalate", "danger"),
        "proBalanceRestore" => ("governor.events.kind.proBalanceRestore", "ok"),
        "memoryGuardTrim" => ("governor.events.kind.memoryGuardTrim", "warn"),
        "yieldedToXlst" => ("governor.events.kind.yieldedToXlst", "busy"),
        _ => ("governor.events.kind.ruleApplied", "muted"),
    }
}

fn sync_unfocused_form(
    this: &mut Desktop,
    key: &str,
    expected: &str,
    window: &mut Window,
    cx: &mut Context<Desktop>,
) -> Entity<InputState> {
    if let Some(entity) = this.overlay.forms.get(key).cloned() {
        let current = entity.read(cx).value().to_string();
        if current != expected && !entity.read(cx).focus_handle(cx).is_focused(window) {
            let text = expected.to_owned();
            entity.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        entity
    } else {
        this.form(key, expected, window, cx);
        this.overlay.forms.get(key).unwrap().clone()
    }
}

impl Desktop {
    /// Polls live Governor state (`RuleStats`, memory guard stats, hotkey state) while on the page.
    pub(in crate::frontend) fn poll_governor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(
            AppCommand::GovernorState,
            Some("governor"),
            RequestMeta::default(),
            window,
            cx,
        );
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

    /// Shows the localized toast notification when Game Mode toggles (via UI button or global hotkey).
    pub(in crate::frontend) fn notify_gamemode_transition(
        &mut self,
        enabled: bool,
        launched: usize,
        errors: &[String],
    ) {
        let msg = match (enabled, launched > 0) {
            (true, true) => tr!("governor.gamemode.enabledWithPrograms", count = launched),
            (true, false) => label("governor.gamemode.enabled"),
            (false, true) => tr!("governor.gamemode.disabledWithPrograms", count = launched),
            (false, false) => label("governor.gamemode.disabled"),
        };
        self.notify_toast_for(ToastKind::Success, msg, 2600);
        if let Some(first) = errors.first() {
            self.notify_toast_for(
                ToastKind::Error,
                tr!("governor.gamemode.launchFailed", error = first),
                5000,
            );
        }
    }

    /// Dispatches `SaveGovernorProfile` from a modified JSON `GovernorProfile` value.
    pub(super) fn request_save_profile(
        &mut self,
        profile_val: Value,
        meta: RequestMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match serde_json::from_value::<GovernorProfile>(profile_val) {
            Ok(profile) => {
                self.request(
                    AppCommand::SaveGovernorProfile { profile },
                    Some("governor"),
                    meta,
                    window,
                    cx,
                );
            }
            Err(error) => {
                self.notify_toast(ToastKind::Error, error.to_string());
            }
        }
    }

    /// Renders the Governor page.
    pub(in crate::frontend) fn governor_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.data.get("governor").is_none_or(Value::is_null) {
            self.poll_governor(window, cx);
            if self.data.get("governor").is_none_or(Value::is_null) {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(label("governor.page.loading"))
                    .into_any_element();
            }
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

        let governor = self.data["governor"].clone();
        let active = number(&governor, "activeProfile").max(0.) as usize;
        let profiles = values(&governor["profiles"]);
        let profile = profiles.get(active).cloned().unwrap_or_else(|| json!({}));
        let gamemode_active = boolean(&governor, "gamemodeActive");
        let dry_run = boolean(&governor, "dryRun");
        let p = self.nav.palette;

        let toolbar = self.governor_toolbar(&governor, &profile, gamemode_active, window, cx);
        let dry_run_banner = dry_run.then(|| self.governor_dry_run_banner());
        let xlst_card = self.governor_xlst_card(&governor["xlst"], cx);
        let profile_bar = self.governor_profile_tabs(profiles, active, &profile, window, cx);
        let ordinary_rules = self.governor_rules_section(
            label("governor.rules.ordinary"),
            label("governor.rules.ordinaryDesc"),
            &profile["rules"],
            &governor["stats"],
            false,
            active,
            window,
            cx,
        );
        let gamemode_rules = self.governor_rules_section(
            label("governor.rules.game"),
            label("governor.rules.gameDesc"),
            &profile["gamemodeRules"],
            &governor["stats"],
            true,
            active,
            window,
            cx,
        );
        let masks_section = self.governor_masks_section(&profile, active, window, cx);
        let core_isolation_card = self.governor_core_isolation_card(&profile, active, window, cx);
        let blocked_card = self.governor_blocked_programs_card(&governor, window, cx);
        let gamemode_section = self.governor_gamemode_section(&governor, window, cx);
        let events_card = self.governor_events_card(&governor["events"], window, cx);

        let body = div()
            .w_full()
            .max_w(px(880.))
            .mx_auto()
            .px(px(16.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(toolbar)
            .children(dry_run_banner)
            .child(xlst_card)
            .child(profile_bar)
            .child(ordinary_rules)
            .child(gamemode_rules)
            .child(masks_section)
            .child(core_isolation_card)
            .child(blocked_card)
            .child(gamemode_section)
            .child(events_card);

        let scroll = &self.perf.governor_scroll;
        let content = div()
            .id("governor-content")
            .overflow_y_scroll()
            .track_scroll(scroll)
            .pr(px(scrollbar::SIZE))
            .size_full()
            .flex_1()
            .min_h_0()
            .bg(p.background)
            .child(body);

        let scroll_copy = scroll.clone();
        div()
            .relative()
            .size_full()
            .flex_1()
            .min_h_0()
            .child(content)
            .child(scrollbar::scrollbar(
                "governor-scrollbar",
                &scroll_copy,
                p.dark,
            ))
            .into_any_element()
    }

    fn governor_toolbar(
        &mut self,
        governor: &Value,
        profile: &Value,
        gamemode_active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let dry_run = boolean(governor, "dryRun");
        let toggle = self
            .btn(
                "governor-gamemode-toggle",
                if gamemode_active {
                    label("governor.gamemode.on")
                } else {
                    label("governor.gamemode.off")
                },
                Some("BoltIcon"),
                if gamemode_active {
                    Tone::Accent
                } else {
                    Tone::Plain
                },
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    AppCommand::ToggleGamemode,
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let status = self.state_pill(
            label(if gamemode_active {
                "governor.gamemode.statusOn"
            } else {
                "governor.gamemode.statusOff"
            }),
            if gamemode_active { "ok" } else { "muted" },
        );

        let dry_run_switch = div()
            .id("governor-dry-run-group")
            .flex()
            .items_center()
            .gap(px(8.))
            .tooltip(|window, cx| widgets::tooltip(label("governor.dryRun.bannerDesc"), window, cx))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(if dry_run { p.io } else { p.muted })
                    .font_weight(if dry_run {
                        theme::LABEL_WEIGHT
                    } else {
                        FontWeight::NORMAL
                    })
                    .child(label("governor.dryRun.toggle")),
            )
            .child(self.toggle(
                "governor-dry-run-toggle",
                label("governor.dryRun.toggle"),
                dry_run,
                false,
                |this, on, window, cx| {
                    this.request(
                        AppCommand::SetGovernorDryRun { dry_run: on },
                        Some("governor"),
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                },
                window,
                cx,
            ));

        let non_empty = !values(&profile["rules"]).is_empty()
            || !values(&profile["gamemodeRules"]).is_empty()
            || !values(&profile["masks"]).is_empty();
        let import = self
            .btn(
                "governor-import",
                label("governor.profile.import"),
                Some("DownloadIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if non_empty {
                    this.ask(
                        label("governor.profile.importConfirmTitle"),
                        label("governor.profile.importConfirmBody"),
                        label("governor.profile.importConfirm"),
                        true,
                        |this, window, cx| {
                            this.request(
                                AppCommand::ImportGovernorProfile { path: None },
                                None,
                                RequestMeta::default(),
                                window,
                                cx,
                            );
                        },
                        window,
                        cx,
                    );
                } else {
                    this.request(
                        AppCommand::ImportGovernorProfile { path: None },
                        None,
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                }
            }));

        let export = self
            .btn(
                "governor-export",
                label("governor.profile.export"),
                Some("UploadIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    AppCommand::ExportGovernorProfile { path: None },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let hotkey_err = recorder::hotkey_error_text(&governor["gamemodeHotkeyError"]);

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(toggle)
                    .child(status)
                    .when_some(hotkey_err, |d, err| {
                        d.child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.danger)
                                .child(err),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(dry_run_switch)
                    .child(import)
                    .child(export),
            )
            .into_any_element()
    }

    fn governor_dry_run_banner(&self) -> AnyElement {
        let p = self.nav.palette;
        div()
            .px(px(14.))
            .py(px(11.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.io.opacity(0.55))
            .bg(p.io.opacity(0.10))
            .flex()
            .items_start()
            .gap(px(10.))
            .child(icon("WarningIcon", p.io).size(px(16.)).mt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(label("governor.dryRun.bannerTitle")),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("governor.dryRun.bannerDesc")),
                    ),
            )
            .into_any_element()
    }

    fn governor_xlst_card(&self, xlst: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let installed = boolean(xlst, "installed");
        let running = boolean(xlst, "running");
        let deluxe = boolean(xlst, "deluxe");
        let has_exe = !text(xlst, "exePath").trim().is_empty();

        if !installed && !running {
            let expanded = self.perf.xlst_expanded;
            let toggle_btn = self
                .btn_small(
                    "governor-xlst-collapse-toggle",
                    label(if expanded {
                        "governor.xlst.collapse"
                    } else {
                        "governor.xlst.expand"
                    }),
                    Some(if expanded { "ChevronUp" } else { "ChevronDown" }),
                    Tone::Ghost,
                )
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.perf.xlst_expanded = !this.perf.xlst_expanded;
                    cx.notify();
                }));

            return div()
                .px(px(14.))
                .py(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(icon("ShieldCheckIcon", p.muted).size(px(16.)))
                                .child(
                                    div()
                                        .text_size(theme::font(13.))
                                        .font_weight(theme::LABEL_WEIGHT)
                                        .text_color(p.ink)
                                        .child(label("governor.xlst.title")),
                                )
                                .child(
                                    self.state_pill(
                                        label("governor.xlst.stateNotInstalled"),
                                        "muted",
                                    ),
                                ),
                        )
                        .child(toggle_btn),
                )
                .when(expanded, |d| {
                    d.child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("governor.xlst.notInstalledDesc")),
                    )
                })
                .into_any_element();
        }

        let state_pill = if running && deluxe {
            self.state_pill(label("governor.xlst.stateRunningDeluxe"), "ok")
        } else if running {
            self.state_pill(label("governor.xlst.stateRunningStd"), "ok")
        } else {
            self.state_pill(label("governor.xlst.stateInstalledIdle"), "muted")
        };

        let rules = values(&xlst["affinityRules"]);
        let mut algo_tags = BTreeSet::new();
        for r in rules {
            let alg = text(r, "algorithm").trim();
            if !alg.is_empty() {
                algo_tags.insert(alg.to_owned());
            }
            let strat = text(r, "strategy").trim();
            if !strat.is_empty() {
                algo_tags.insert(strat.to_owned());
            }
        }

        let bound_obj = xlst["boundPids"].as_object();
        let bound_count = bound_obj.map_or(0, |m| m.len());
        let mut bound_names = BTreeSet::new();
        if let Some(map) = bound_obj
            && let Some(snap) = self.snapshot.as_deref()
        {
            for pid_key in map.keys() {
                if let Ok(pid) = pid_key.parse::<u32>()
                    && let Some(proc) = snap.processes.iter().find(|pr| pr.pid == pid)
                {
                    bound_names.insert(proc.name.to_string());
                }
            }
        }

        let core_iso = boolean(xlst, "coreIsolationActive");
        let reserved_mask = xlst["reservedMask"].as_u64().unwrap_or(0);
        let gm_watch = boolean(xlst, "gamemodeWatch");
        let gm_target = text(xlst, "gamemodeActiveTarget").trim();
        let mg_yielded = boolean(xlst, "memoryGuardYielded");
        let auto_clean = boolean(xlst, "autoCleanupEnabled");
        let yielding_any = running && (bound_count > 0 || mg_yielded || core_iso);

        let mut pills: Vec<AnyElement> = vec![state_pill];
        if yielding_any {
            pills.push(self.state_pill(label("governor.xlst.yieldedPill"), "busy"));
        }

        let rules_text = if bound_names.is_empty() {
            tr!("governor.xlst.rulesCount", count = rules.len())
        } else {
            let names: Vec<_> = bound_names.into_iter().take(4).collect();
            tr!(
                "governor.xlst.rulesBound",
                count = rules.len(),
                targets = names.join(", ")
            )
        };

        let iso_text = if core_iso && reserved_mask != 0 {
            tr!(
                "governor.xlst.coreIsolationMask",
                mask = format!("0x{reserved_mask:X}")
            )
        } else if core_iso {
            label("governor.xlst.coreIsolationOn")
        } else {
            label("governor.xlst.coreIsolationOff")
        };

        let gm_text = if !gm_target.is_empty() {
            tr!("governor.xlst.gamemodeActive", target = gm_target)
        } else if gm_watch {
            label("governor.xlst.gamemodeWatch")
        } else {
            label("governor.xlst.gamemodeIdle")
        };

        let mem_text = if auto_clean {
            tr!(
                "governor.xlst.autoCleanOn",
                threshold = xlst["memoryThreshold"].as_u64().unwrap_or(80)
            )
        } else {
            label("governor.xlst.autoCleanOff")
        };

        let mut details = div().flex().flex_col().gap(px(8.)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(14.))
                .gap_y(px(6.))
                .text_size(theme::font(12.))
                .text_color(p.ink)
                .child(div().child(rules_text))
                .child(div().text_color(p.muted).child("·"))
                .child(div().child(iso_text))
                .child(div().text_color(p.muted).child("·"))
                .child(div().child(gm_text))
                .child(div().text_color(p.muted).child("·"))
                .child(div().child(mem_text)),
        );

        if !algo_tags.is_empty() {
            let tag_pills = algo_tags
                .into_iter()
                .map(|tag| self.state_pill(tag, "muted"))
                .collect::<Vec<_>>();
            details = details.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(tag_pills),
            );
        }

        if has_exe {
            let actions = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    self.btn_small(
                        "governor-xlst-open-main",
                        label("governor.xlst.openMain"),
                        Some("ExternalLinkIcon"),
                        Tone::Accent,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request(
                            AppCommand::XlstOpenMain,
                            None,
                            RequestMeta::default(),
                            window,
                            cx,
                        );
                    })),
                )
                .child(
                    self.btn_small(
                        "governor-xlst-open-gamemode",
                        label("governor.xlst.openGamemode"),
                        Some("BoltIcon"),
                        Tone::Plain,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request(
                            AppCommand::XlstOpenGamemode,
                            None,
                            RequestMeta::default(),
                            window,
                            cx,
                        );
                    })),
                )
                .child(
                    self.btn_small(
                        "governor-xlst-clean-memory",
                        label("governor.xlst.cleanMemory"),
                        Some("SparkleIcon"),
                        Tone::Plain,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request(
                            AppCommand::XlstCleanMemory,
                            None,
                            RequestMeta::default(),
                            window,
                            cx,
                        );
                    })),
                );
            details = details.child(actions);
        }

        self.setting_card(
            "governor-xlst-synergy",
            self.glyph("ShieldCheckIcon"),
            label("governor.xlst.title"),
            Some(label("governor.xlst.desc").into_any_element()),
            None,
            pills,
            Some(details.into_any_element()),
        )
    }

    fn governor_profile_tabs(
        &mut self,
        profiles: &[Value],
        active: usize,
        profile: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let tabs = profiles
            .iter()
            .enumerate()
            .map(|(index, slot)| {
                let raw_name = text(slot, "name").trim();
                let name = if raw_name.is_empty() {
                    tr!("governor.profile.slot", index = index + 1)
                } else {
                    raw_name.to_owned()
                };
                let selected = index == active;
                self.btn(
                    format!("governor-profile-{index}"),
                    name,
                    None,
                    if selected { Tone::Accent } else { Tone::Plain },
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Reset the inline profile rename input so the newly selected profile's name loads.
                    this.overlay.forms.remove("governor-profile-name");
                    this.request(
                        AppCommand::SetGovernorProfile { profile: index },
                        Some("governor"),
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element()
            })
            .collect::<Vec<_>>();

        let saved_name = text(profile, "name");
        let name_input = sync_unfocused_form(self, "governor-profile-name", saved_name, window, cx);
        let name_field = self.text_field(
            &name_input,
            Input::new(&name_input),
            Field::Boxed,
            SharedString::from(label("governor.profile.renamePlaceholder")),
            true,
            window,
            cx,
        );
        let save_name = self
            .btn_small(
                "governor-profile-rename-save",
                label("governor.profile.saveName"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let new_name = this
                    .overlay
                    .forms
                    .get("governor-profile-name")
                    .map(|f| f.read(cx).value().trim().to_owned())
                    .unwrap_or_default();
                let mut next = this.data["governor"]["profiles"][active].clone();
                next["name"] = json!(new_name);
                this.request_save_profile(next, RequestMeta::default(), window, cx);
            }));

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .p(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .rounded(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(tabs),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(220.)).child(name_field))
                    .child(save_name),
            )
            .into_any_element()
    }

    fn governor_blocked_programs_card(
        &mut self,
        governor: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let blocked: Vec<String> = values(&governor["blockedPrograms"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();

        if !self.overlay.forms.contains_key("governor-block-exe") {
            self.form("governor-block-exe", "", window, cx);
        }
        let exe_input = self
            .overlay
            .forms
            .get("governor-block-exe")
            .unwrap()
            .clone();
        let exe_field = self.text_field(
            &exe_input,
            Input::new(&exe_input).font_family(theme::MONO_FONT),
            Field::Boxed,
            SharedString::from(label("governor.block.placeholder")),
            true,
            window,
            cx,
        );

        let current_list = blocked.clone();
        let add_btn = self
            .btn_small(
                "governor-block-add",
                label("governor.block.add"),
                Some("PlusIcon"),
                Tone::Accent,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let raw = this
                    .overlay
                    .forms
                    .get("governor-block-exe")
                    .map(|f| f.read(cx).value().trim().to_string())
                    .unwrap_or_default();
                if raw.is_empty() {
                    return;
                }
                if argus_core::block::is_forbidden_block_target(&raw) {
                    this.overlay.errors.insert(
                        "blockedPrograms".into(),
                        tr!("governor.block.errorProtected", name = raw),
                    );
                    cx.notify();
                    return;
                }
                let Ok(clean) = argus_core::block::validate_blocked_exe(&raw) else {
                    this.overlay.errors.insert(
                        "blockedPrograms".into(),
                        label("governor.block.errorInvalid"),
                    );
                    cx.notify();
                    return;
                };
                this.overlay.errors.remove("blockedPrograms");
                if let Some(f) = this.overlay.forms.get("governor-block-exe").cloned() {
                    f.update(cx, |s, cx| s.set_value("", window, cx));
                }
                let mut next = current_list.clone();
                if !next.iter().any(|x| x.eq_ignore_ascii_case(&clean)) {
                    next.push(clean);
                }
                this.request(
                    AppCommand::SyncBlockedPrograms { blocked: next },
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let mut chips = div().flex().flex_wrap().items_center().gap(px(8.));
        if blocked.is_empty() {
            chips = chips.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("governor.block.empty")),
            );
        } else {
            for (idx, exe) in blocked.iter().enumerate() {
                let remove_target = exe.clone();
                let list_for_remove = blocked.clone();
                let chip = div()
                    .px(px(9.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_family(theme::MONO_FONT)
                            .text_size(theme::font(12.))
                            .text_color(p.ink)
                            .child(exe.clone()),
                    )
                    .child(
                        self.btn_small_glyph(
                            format!("governor-block-remove-{idx}"),
                            "",
                            "CloseIcon",
                            13.,
                            Tone::Ghost,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.overlay.errors.remove("blockedPrograms");
                                let next: Vec<String> = list_for_remove
                                    .iter()
                                    .filter(|x| !x.eq_ignore_ascii_case(&remove_target))
                                    .cloned()
                                    .collect();
                                this.request(
                                    AppCommand::SyncBlockedPrograms { blocked: next },
                                    Some("governor"),
                                    RequestMeta::default(),
                                    window,
                                    cx,
                                );
                            },
                        )),
                    );
                chips = chips.child(chip);
            }
        }

        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(260.)).child(exe_field))
                    .child(add_btn)
                    .when_some(
                        self.overlay.errors.get("blockedPrograms").cloned(),
                        |d, err| {
                            d.child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.danger)
                                    .child(err),
                            )
                        },
                    ),
            )
            .child(chips)
            .into_any_element();

        let count_pill = self.state_pill(
            tr!("governor.block.count", count = blocked.len()),
            if blocked.is_empty() { "muted" } else { "warn" },
        );

        self.setting_card(
            "governor-blocked-programs",
            self.glyph("LockIcon"),
            label("governor.block.title"),
            Some(label("governor.block.desc").into_any_element()),
            None,
            vec![count_pill],
            Some(body),
        )
    }

    fn governor_events_card(
        &mut self,
        events_val: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let all_events = values(events_val).to_vec();

        if !self.overlay.forms.contains_key("governor-events-filter") {
            self.form("governor-events-filter", "", window, cx);
            let input = self
                .overlay
                .forms
                .get("governor-events-filter")
                .unwrap()
                .clone();
            self.subscriptions.push(cx.subscribe_in(
                &input,
                window,
                |_this, _input, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        window.refresh();
                        cx.notify();
                    }
                },
            ));
        }
        let filter_input = self
            .overlay
            .forms
            .get("governor-events-filter")
            .unwrap()
            .clone();
        let needle = filter_input.read(cx).value().trim().to_lowercase();
        let filter_field = self.text_field(
            &filter_input,
            Input::new(&filter_input),
            Field::Boxed,
            SharedString::from(label("governor.events.searchPlaceholder")),
            true,
            window,
            cx,
        );

        let clear_btn = self
            .btn_small(
                "governor-events-clear",
                label("governor.events.clear"),
                Some("TrashIcon"),
                Tone::Plain,
            )
            .inert_dimmed(all_events.is_empty())
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    AppCommand::ClearGovernanceEvents,
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let visible: Vec<&Value> = all_events
            .iter()
            .rev()
            .filter(|ev| {
                if needle.is_empty() {
                    return true;
                }
                let pid_str = ev["pid"].as_u64().unwrap_or(0).to_string();
                let (kind_key, _) = governance_kind_badge(text(ev, "kind"));
                let kind_lbl = label(kind_key).to_lowercase();
                text(ev, "process").to_lowercase().contains(&needle)
                    || text(ev, "detail").to_lowercase().contains(&needle)
                    || pid_str.contains(&needle)
                    || kind_lbl.contains(&needle)
            })
            .collect();

        let scroll = self.perf.governor_events_scroll.clone();
        let mut list = div()
            .id("governor-events-list")
            .relative()
            .max_h(px(280.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(scrollbar::SIZE))
            .flex()
            .flex_col();

        for (idx, ev) in visible.iter().enumerate() {
            let at = event_time_hms(ev["at"].as_i64().unwrap_or(0));
            let (kind_key, tone) = governance_kind_badge(text(ev, "kind"));
            let pid = ev["pid"].as_u64().unwrap_or(0);
            let proc_name = text(ev, "process");
            let proc_display = if pid > 0 {
                format!("{proc_name} ({pid})")
            } else {
                proc_name.to_owned()
            };
            let detail = text(ev, "detail").to_owned();
            let is_dry = boolean(ev, "dryRun");

            let row = div()
                .id(format!("governor-event-row-{idx}"))
                .px(px(10.))
                .py(px(6.))
                .border_b_1()
                .border_color(p.stroke.opacity(0.6))
                .bg(p.control_face)
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(68.))
                        .flex_shrink_0()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(at),
                )
                .child(
                    div()
                        .w(px(116.))
                        .flex_shrink_0()
                        .child(self.state_pill(label(kind_key), tone)),
                )
                .when(is_dry, |d| {
                    d.child(self.state_pill(label("governor.events.dryRunTag"), "warn"))
                })
                .child(
                    div()
                        .w(px(154.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(12.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(proc_display),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.))
                        .truncate()
                        .font_family(theme::MONO_FONT)
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .child(detail),
                );
            list = list.child(row);
        }

        if visible.is_empty() {
            list = list.child(
                div()
                    .py(px(20.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(if all_events.is_empty() {
                        "governor.events.empty"
                    } else {
                        "governor.events.noMatch"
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
                "governor-events-scrollbar",
                &scroll,
                p.dark,
            )));

        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(filter_field))
                    .child(clear_btn),
            )
            .child(table_card)
            .into_any_element();

        let count_pill = self.state_pill(
            tr!("governor.events.count", count = all_events.len()),
            "muted",
        );

        self.setting_card(
            "governor-events-card",
            self.glyph("NotesIcon"),
            label("governor.events.title"),
            Some(label("governor.events.desc").into_any_element()),
            None,
            vec![count_pill],
            Some(body),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn governor_rules_section(
        &mut self,
        title: String,
        desc: String,
        rules: &Value,
        stats_map: &Value,
        game_mode: bool,
        active: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rules = values(rules);
        let add = self
            .btn(
                format!("governor-add-rule-{}", if game_mode { "gm" } else { "ord" }),
                label("governor.rules.add"),
                Some("PlusIcon"),
                Tone::Accent,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let draft = json!({
                    "id": new_rule_id(),
                    "name": "",
                    "enabled": true,
                    "threads": [],
                });
                this.open_governor_rule(draft, game_mode, window, cx);
            }));

        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(theme::LABEL_WEIGHT).child(title))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(self.nav.palette.muted)
                            .child(desc),
                    ),
            )
            .child(add);

        let cards = if rules.is_empty() {
            vec![self.setting(
                if game_mode {
                    "governor-empty-gm"
                } else {
                    "governor-empty-ord"
                },
                self.glyph("BoltIcon"),
                label("governor.rules.empty"),
                Some(label("governor.rules.emptyDesc").into_any_element()),
                None,
                vec![],
            )]
        } else {
            rules
                .iter()
                .map(|rule| {
                    let id = text(rule, "id");
                    let stat = &stats_map[id];
                    self.governor_rule_card(rule, stat, game_mode, active, window, cx)
                })
                .collect()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .children(cards)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn governor_rule_card(
        &mut self,
        rule: &Value,
        stat: &Value,
        game_mode: bool,
        active: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = text(rule, "id").to_owned();
        let name = text(rule, "name").trim();
        let service = text(rule, "service").trim();
        let title = if !service.is_empty() && name.is_empty() {
            service.to_owned()
        } else if name.is_empty() {
            label("governor.rules.unnamed")
        } else {
            name.to_owned()
        };
        let summary = rule_summary(rule);
        let enabled = boolean(rule, "enabled");

        let applied = stat["applied"].as_u64().unwrap_or(0);
        let launched = stat["launched"].as_u64().unwrap_or(0);
        let denied = stat["denied"].as_u64().unwrap_or(0);

        let mut badges: Vec<AnyElement> = Vec::new();
        if applied > 0 {
            badges.push(self.state_pill(tr!("governor.rules.statsApplied", count = applied), "ok"));
        }
        if launched > 0 {
            badges.push(self.state_pill(
                tr!("governor.rules.statsLaunched", count = launched),
                "muted",
            ));
        }
        if denied > 0 {
            badges.push(self.state_pill(tr!("governor.rules.statsDenied", count = denied), "warn"));
            badges.push(
                self.btn_small(
                    format!("governor-rule-{id}-priv"),
                    label("governor.rules.configurePrivilege"),
                    Some("ShieldAlertIcon"),
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.locate_setting("privilege", "privilegedService", window, cx);
                }))
                .into_any_element(),
            );
        }

        let toggle = self.toggle(
            format!("governor-rule-{id}-enabled"),
            label("governor.rules.enabled"),
            enabled,
            false,
            {
                let id = id.clone();
                move |this, enabled, window, cx| {
                    let mut profile = this.data["governor"]["profiles"][active].clone();
                    let key = if game_mode { "gamemodeRules" } else { "rules" };
                    if let Some(list) = profile[key].as_array_mut() {
                        for r in list.iter_mut() {
                            if text(r, "id") == id {
                                r["enabled"] = json!(enabled);
                            }
                        }
                    }
                    this.request_save_profile(profile, RequestMeta::default(), window, cx);
                }
            },
            window,
            cx,
        );

        let rule_owned = rule.clone();
        let edit = self
            .btn_small(
                format!("governor-rule-{id}-edit"),
                label("governor.rules.edit"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_governor_rule(rule_owned.clone(), game_mode, window, cx);
            }));

        let delete_id = id.clone();
        let delete_title = title.clone();
        let delete = self
            .btn_small(
                format!("governor-rule-{id}-delete"),
                label("governor.rules.delete"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let delete_id = delete_id.clone();
                let name = delete_title.clone();
                this.ask(
                    label("governor.rules.deleteTitle"),
                    tr!("governor.rules.deleteBody", name = name),
                    label("governor.rules.delete"),
                    true,
                    move |this, window, cx| {
                        let mut profile = this.data["governor"]["profiles"][active].clone();
                        let key = if game_mode { "gamemodeRules" } else { "rules" };
                        let list = values(&profile[key])
                            .iter()
                            .filter(|r| text(r, "id") != delete_id)
                            .cloned()
                            .collect::<Vec<_>>();
                        profile[key] = Value::Array(list);
                        this.request_save_profile(profile, RequestMeta::default(), window, cx);
                    },
                    window,
                    cx,
                );
            }));

        let desc_box = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .child(summary),
            )
            .when(!badges.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .children(badges),
                )
            })
            .into_any_element();

        self.setting(
            &format!("governor-rule-{id}"),
            self.glyph("BoltIcon"),
            title,
            Some(desc_box),
            None,
            vec![toggle, edit.into_any_element(), delete.into_any_element()],
        )
    }

    fn governor_core_isolation_card(
        &mut self,
        profile: &Value,
        active: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mask = profile["coreIsolationMask"].as_u64().unwrap_or(0);
        let topology = self.data.get("cpuTopology").cloned().unwrap_or(Value::Null);
        let group_cpus: Vec<u32> = values(&topology["groups"])
            .first()
            .map(|group| {
                values(&group["cpuSets"])
                    .iter()
                    .filter_map(|value| value.as_u64().map(|id| id as u32))
                    .collect()
            })
            .unwrap_or_default();
        let cpus = group_cpus
            .iter()
            .enumerate()
            .filter(|(bit, _)| *bit < 64 && mask & (1u64 << bit) != 0)
            .map(|(_, cpu)| cpu.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let desc = if mask == 0 {
            label("governor.coreIsolation.off")
        } else if cpus.is_empty() {
            tr!(
                "governor.coreIsolation.summaryNoCpus",
                mask = format!("0x{mask:X}")
            )
        } else {
            tr!(
                "governor.coreIsolation.summary",
                mask = format!("0x{mask:X}"),
                cpus = cpus
            )
        };
        let edit = self
            .btn_small(
                "governor-core-isolation-edit",
                label("governor.rules.edit"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_governor_core_isolation(window, cx);
            }));
        let mut controls: Vec<AnyElement> = vec![edit.into_any_element()];
        if mask != 0 {
            let clear = self
                .btn_small(
                    "governor-core-isolation-clear",
                    label("governor.coreIsolation.clear"),
                    None,
                    Tone::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut profile = this.data["governor"]["profiles"][active].clone();
                    profile["coreIsolationMask"] = json!(0u64);
                    this.request_save_profile(profile, RequestMeta::default(), window, cx);
                }));
            controls.push(clear.into_any_element());
        }
        self.setting(
            "governor-core-isolation",
            self.glyph("CpuIcon"),
            label("governor.coreIsolation.title"),
            Some(desc.into_any_element()),
            None,
            controls,
        )
    }

    fn governor_masks_section(
        &mut self,
        profile: &Value,
        active: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let masks = values(&profile["masks"]);
        let next_idx = masks.len();
        let add = self
            .btn(
                "governor-add-mask",
                label("governor.masks.add"),
                Some("PlusIcon"),
                Tone::Accent,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let name = tr!("governor.masks.custom", index = next_idx + 1);
                let draft = json!({
                    "id": next_uid("mask"),
                    "name": name,
                    "mask": 0u64,
                    "cpuSets": [],
                });
                this.open_governor_mask(next_idx, draft, window, cx);
            }));

        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("governor.masks.title")),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(self.nav.palette.muted)
                            .child(label("governor.masks.desc")),
                    ),
            )
            .child(add);

        let cards = if masks.is_empty() {
            vec![self.setting(
                "governor-masks-empty",
                self.glyph("CpuIcon"),
                label("governor.masks.empty"),
                Some(label("governor.masks.emptyDesc").into_any_element()),
                None,
                vec![],
            )]
        } else {
            masks
                .iter()
                .enumerate()
                .map(|(index, mask)| {
                    let sets = values(&mask["cpuSets"]);
                    let cpu_sets = if sets.is_empty() {
                        label("governor.scheduling.cpuSets.all")
                    } else {
                        sets.iter()
                            .map(|v| v.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    let mask_name = {
                        let raw = text(mask, "name").trim();
                        if raw.is_empty() {
                            tr!("governor.masks.custom", index = index + 1)
                        } else {
                            raw.to_owned()
                        }
                    };
                    let mask_owned = mask.clone();
                    let edit = self
                        .btn_small(
                            format!("governor-mask-{index}-edit"),
                            label("governor.rules.edit"),
                            None,
                            Tone::Plain,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_governor_mask(index, mask_owned.clone(), window, cx);
                        }));
                    let del_name = mask_name.clone();
                    let delete = self
                        .btn_small(
                            format!("governor-mask-{index}-delete"),
                            label("governor.rules.delete"),
                            None,
                            Tone::Plain,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let name = del_name.clone();
                            this.ask(
                                label("governor.masks.deleteTitle"),
                                tr!("governor.masks.deleteBody", name = name),
                                label("governor.rules.delete"),
                                true,
                                move |this, window, cx| {
                                    let mut profile =
                                        this.data["governor"]["profiles"][active].clone();
                                    if let Some(list) = profile["masks"].as_array_mut()
                                        && index < list.len()
                                    {
                                        list.remove(index);
                                    }
                                    this.request_save_profile(
                                        profile,
                                        RequestMeta::default(),
                                        window,
                                        cx,
                                    );
                                },
                                window,
                                cx,
                            );
                        }));
                    self.setting(
                        &format!("governor-mask-{index}"),
                        self.glyph("CpuIcon"),
                        mask_name,
                        Some(
                            tr!(
                                "governor.masks.summary",
                                mask = format!("0x{:X}", mask["mask"].as_u64().unwrap_or(0)),
                                sets = cpu_sets
                            )
                            .into_any_element(),
                        ),
                        None,
                        vec![edit.into_any_element(), delete.into_any_element()],
                    )
                })
                .collect()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .children(cards)
            .into_any_element()
    }

    fn governor_gamemode_section(
        &mut self,
        governor: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gamemode = &governor["gamemode"];
        let default_hotkey = governor["defaultGamemodeHotkey"]
            .as_str()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("Ctrl+Alt+G");
        let saved_hotkey = {
            let raw = text(gamemode, "hotkey");
            if raw.is_empty() {
                default_hotkey.to_owned()
            } else {
                recorder::shortcut_text(raw)
            }
        };
        let hotkey_enabled = boolean(gamemode, "hotkeyEnabled");
        let hotkey_err = recorder::hotkey_error_text(&governor["gamemodeHotkeyError"])
            .or_else(|| self.overlay.errors.get("gamemodeHotkey").cloned());

        let hotkey_entity =
            sync_unfocused_form(self, "governor-gamemode-hotkey", &saved_hotkey, window, cx);
        let hotkey_field = self.text_field(
            &hotkey_entity,
            Input::new(&hotkey_entity),
            Field::Boxed,
            SharedString::from(default_hotkey.to_owned()),
            true,
            window,
            cx,
        );
        let save_hotkey = self
            .btn_small(
                "governor-gamemode-hotkey-save",
                label("governor.gamemode.saveHotkey"),
                None,
                Tone::Accent,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.overlay.errors.remove("gamemodeHotkey");
                let value = this
                    .overlay
                    .forms
                    .get("governor-gamemode-hotkey")
                    .map(|f| f.read(cx).value().trim().to_owned())
                    .unwrap_or_default();
                this.request(
                    AppCommand::SetGamemodeHotkey { hotkey: value },
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));
        let hotkey_toggle = self.toggle(
            "governor-gamemode-hotkey-enabled",
            label("governor.gamemode.hotkey"),
            hotkey_enabled,
            false,
            |this, enabled, window, cx| {
                this.overlay.errors.remove("gamemodeHotkey");
                this.request(
                    AppCommand::SetGamemodeHotkeyEnabled { enabled },
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );

        let on_enable = values(&gamemode["onEnable"]).len();
        let on_disable = values(&gamemode["onDisable"]).len();
        let edit_launches = self
            .btn_small(
                "governor-gamemode-launches-edit",
                label("governor.rules.edit"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_governor_gamemode(window, cx);
            }));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("governor.gamemode.title")),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(self.nav.palette.muted)
                            .child(label("governor.gamemode.desc")),
                    ),
            )
            .child(self.setting(
                "governor-gamemode-hotkey",
                self.glyph("KeyboardIcon"),
                label("governor.gamemode.hotkey"),
                Some(label("governor.gamemode.hotkeyDesc").into_any_element()),
                hotkey_err,
                vec![
                    div().w(px(180.)).child(hotkey_field).into_any_element(),
                    save_hotkey.into_any_element(),
                    hotkey_toggle,
                ],
            ))
            .child(
                self.setting(
                    "governor-gamemode-launches",
                    self.glyph("PlayIcon"),
                    label("governor.gamemode.launches"),
                    Some(
                        tr!(
                            "governor.gamemode.launchesSummary",
                            on_enable = on_enable,
                            on_disable = on_disable
                        )
                        .into_any_element(),
                    ),
                    None,
                    vec![edit_launches.into_any_element()],
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::rule_summary;
    use serde_json::json;

    #[test]
    fn rule_summary_localizes_priority_and_attributes() {
        crate::catalog::register();
        crate::catalog::set_locale(argus_core::i18n::Locale::EnUs);
        let summary = rule_summary(&json!({
            "priority": "aboveNormal",
            "efficiency": false,
            "affinity": 0xFFu64,
            "priorityBoost": false,
            "service": "Audiosrv",
            "threads": [{"priority": 2}],
        }));
        assert!(summary.contains("Above normal"), "{summary}");
        assert!(!summary.contains("aboveNormal"), "{summary}");
        assert!(summary.contains("Audiosrv"), "{summary}");
        assert!(summary.contains("0xFF"), "{summary}");

        let quota_when = rule_summary(&json!({
            "cpuCap": 25.0,
            "memoryCapMb": 2048u64,
            "when": {"cpuAbove": 60.0, "memoryAboveMb": 1024u64, "forSecs": 10u32}
        }));
        assert!(quota_when.contains("25.0%"), "{quota_when}");
        assert!(quota_when.contains("2048"), "{quota_when}");
        assert!(quota_when.contains("60.0%"), "{quota_when}");
        assert!(quota_when.contains("10"), "{quota_when}");
    }
}
