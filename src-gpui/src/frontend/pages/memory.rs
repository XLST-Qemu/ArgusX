//! Memory page: live memory composition, system-wide cleanup targets/presets,
//! automation, the Memory Guard (moved from the scheduling page), cleanup history
//! and the global cleanup shortcut.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::widgets::{ButtonExt, Field, ToastKind, Tone};
use argus_app::settings::MemoryCleanerPrefs;
use argus_core::memory::{
    MAX_CLEAN_LOG_ENTRIES, MemoryCleanLogEntry, MemoryCleanPreset, MemoryCleanReport,
    MemoryCleanTargets, memory_usage_percent, now_unix_ms,
};
use argus_core::rules::MemoryGuardConfig;
use gpui_kit::StatefulInteractiveElement;

const TARGET_KEYS: [&str; 6] = [
    "workingSets",
    "lowPriorityStandby",
    "standbyList",
    "systemFileCache",
    "modifiedPageList",
    "combinePages",
];
const TARGET_RISK: [&str; 6] = ["low", "low", "medium", "medium", "medium", "low"];

pub(in crate::frontend) struct MemoryPage {
    pub scroll: ScrollHandle,
    pub started_at_ms: i64,
    pub last_auto_attempt_ms: Option<i64>,
}

impl Default for MemoryPage {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            started_at_ms: now_unix_ms(),
            last_auto_attempt_ms: None,
        }
    }
}

fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

fn fraction(value: f64, top: f64) -> f32 {
    if top <= 0.0 {
        0.0
    } else {
        (value / top).clamp(0.0, 1.0) as f32
    }
}

fn sync_form(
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

fn preset_key(preset: MemoryCleanPreset) -> &'static str {
    match preset {
        MemoryCleanPreset::Gentle => "gentle",
        MemoryCleanPreset::Deep => "deep",
        MemoryCleanPreset::WorkingSets => "workingSets",
        MemoryCleanPreset::Custom => "custom",
    }
}

fn trigger_key(trigger: &str) -> &'static str {
    match trigger {
        "threshold" => "threshold",
        "interval" => "interval",
        "hotkey" => "hotkey",
        _ => "manual",
    }
}

fn target_enabled(targets: MemoryCleanTargets, index: usize) -> bool {
    match index {
        0 => targets.working_sets,
        1 => targets.low_priority_standby,
        2 => targets.standby_list,
        3 => targets.system_file_cache,
        4 => targets.modified_page_list,
        _ => targets.combine_pages,
    }
}

fn set_target(targets: &mut MemoryCleanTargets, index: usize, value: bool) {
    match index {
        0 => targets.working_sets = value,
        1 => targets.low_priority_standby = value,
        2 => targets.standby_list = value,
        3 => targets.system_file_cache = value,
        4 => targets.modified_page_list = value,
        _ => targets.combine_pages = value,
    }
}

fn parse_prefs(value: &Value) -> MemoryCleanerPrefs {
    let cleaner = if value.get("memoryCleaner").is_some() {
        &value["memoryCleaner"]
    } else {
        value
    };
    let mut prefs: MemoryCleanerPrefs = serde_json::from_value(cleaner.clone()).unwrap_or_default();
    prefs.normalize();
    prefs
}

fn parse_history(value: &Value) -> Vec<MemoryCleanLogEntry> {
    let cleaner = if value.get("memoryCleaner").is_some() {
        &value["memoryCleaner"]
    } else {
        value
    };
    let mut history: Vec<MemoryCleanLogEntry> =
        serde_json::from_value(cleaner["history"].clone()).unwrap_or_default();
    history.truncate(MAX_CLEAN_LOG_ENTRIES);
    history
}

fn last_clean_at(value: &Value) -> Option<i64> {
    let cleaner = if value.get("memoryCleaner").is_some() {
        &value["memoryCleaner"]
    } else {
        value
    };
    cleaner["lastCleanAt"].as_i64()
}

impl Desktop {
    /// Polls live Governor state for Memory Guard stats and the cleanup shortcut.
    pub(in crate::frontend) fn poll_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.data.contains_key("settings") {
            self.request(
                AppCommand::GetSettings,
                Some("settings"),
                RequestMeta::default(),
                window,
                cx,
            );
        }
        self.request(
            AppCommand::GovernorState,
            Some("governor"),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn memory_busy(&self) -> bool {
        self.pending
            .values()
            .any(|pending| pending.cache.as_deref() == Some("memoryCleanReport"))
    }

    fn save_memory_prefs(
        &mut self,
        prefs: MemoryCleanerPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.remove("memoryConfigError");
        self.request(
            AppCommand::SetMemoryCleanerConfig { prefs },
            None,
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn memory_clean_now(
        &mut self,
        prefs: &MemoryCleanerPrefs,
        trigger: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let targets = prefs.targets();
        if !targets.any() {
            return;
        }
        self.request(
            AppCommand::CleanMemory {
                preset: prefs.preset,
                targets,
                trigger: trigger.into(),
            },
            Some("memoryCleanReport"),
            RequestMeta::default(),
            window,
            cx,
        );
        cx.notify();
    }

    /// Called whenever a fresh process/memory snapshot arrives, also while the
    /// memory page is closed, so automatic cleanup keeps working in the tray.
    pub(in crate::frontend) fn maybe_auto_clean_memory(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.test || self.options.fixture.is_some() || self.memory_busy() {
            return;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let used = snapshot.system.mem_used;
        let total = snapshot.system.mem_total;
        let Some(settings) = self.data.get("settings").cloned() else {
            return;
        };
        let prefs = parse_prefs(&settings);
        if !prefs.auto_threshold_enabled && !prefs.auto_interval_enabled {
            return;
        }
        let now = now_unix_ms();
        let last_clean = last_clean_at(&settings);
        let cooldown_ms = i64::from(prefs.cooldown_seconds.max(10)) * 1000;
        let last_activity = last_clean.or(self.perf.memory.last_auto_attempt_ms);
        if let Some(last) = last_activity
            && now.saturating_sub(last) < cooldown_ms
        {
            return;
        }
        let mut trigger = None;
        if prefs.auto_threshold_enabled {
            let percent = memory_usage_percent(used, total);
            if percent >= prefs.auto_threshold_percent {
                trigger = Some("threshold");
            }
        }
        if trigger.is_none() && prefs.auto_interval_enabled {
            let base = last_clean.unwrap_or(self.perf.memory.started_at_ms);
            let interval_ms = i64::from(prefs.auto_interval_minutes.max(5)) * 60_000;
            if now.saturating_sub(base) >= interval_ms {
                trigger = Some("interval");
            }
        }
        let Some(trigger) = trigger else {
            return;
        };
        self.perf.memory.last_auto_attempt_ms = Some(now);
        self.memory_clean_now(&prefs, trigger, window, cx);
    }

    pub(in crate::frontend) fn notify_memory_clean_toast(&mut self, report: &MemoryCleanReport) {
        let freed = theme::bytes(report.freed_bytes as f64, false);
        let msg = if report.admin_required {
            tr!(
                "memory.toast.admin",
                freed = freed,
                before = report.before_percent,
                after = report.after_percent
            )
        } else {
            tr!(
                "memory.toast.freed",
                freed = freed,
                before = report.before_percent,
                after = report.after_percent
            )
        };
        self.notify_toast(
            if report.admin_required {
                ToastKind::Info
            } else {
                ToastKind::Success
            },
            msg,
        );
    }

    pub(in crate::frontend) fn memory_cleaner_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.data.contains_key("settings") {
            self.poll_memory(window, cx);
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(label("memory.loading"))
                .into_any_element();
        }
        let p = self.nav.palette;
        let settings = self.data["settings"].clone();
        let prefs = parse_prefs(&settings);
        let history = parse_history(&settings);
        let last_clean = last_clean_at(&settings);
        let busy = self.memory_busy();

        let model = last_clean
            .map(|at| tr!("memory.lastClean", time = super::date_time(at as f64)))
            .or_else(|| Some(label("memory.neverCleaned")));
        let head = self.perf_head(label("shell.page.memory"), model, None, cx);

        let overview = self.memory_overview_card();
        let cleaner = self.memory_cleaner_card(&prefs, busy, cx);
        let guard = self.memory_guard_card(window, cx);
        let automation = self.memory_automation_card(&prefs, &settings, window, cx);
        let shortcut = self.memory_hotkey_card(&prefs, &settings, window, cx);
        let history_card = self.memory_history_card(&history, &settings);

        let body = div()
            .w_full()
            .max_w(px(920.))
            .mx_auto()
            .px(px(16.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(head)
            .child(overview)
            .child(cleaner)
            .child(guard)
            .child(automation)
            .child(shortcut)
            .child(history_card);

        let scroll = &self.perf.memory.scroll;
        let content = div()
            .id("memory-content")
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
                "memory-scrollbar",
                &scroll_copy,
                p.dark,
            ))
            .into_any_element()
    }

    fn memory_stat_tile(&self, caption: String, value: String, note: Option<String>) -> AnyElement {
        let p = self.nav.palette;
        div()
            .min_w(px(150.))
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(3.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(caption),
            )
            .child(
                div()
                    .font_family(theme::MONO_FONT)
                    .font_features(tabular())
                    .text_size(theme::font(15.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(value),
            )
            .when_some(note, |d, note| {
                d.child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(note),
                )
            })
            .into_any_element()
    }

    fn memory_overview_card(&mut self) -> AnyElement {
        let p = self.nav.palette;
        let system = self.snapshot.as_deref().map(|snapshot| &snapshot.system);
        let Some(system) = system else {
            return self.card(
                label("memory.overview.title"),
                None,
                None,
                false,
                div()
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .child(label("memory.loading")),
            );
        };
        let total = system.mem_total.max(1);
        let used = system.mem_used;
        let used_percent = memory_usage_percent(used, total);
        let lists = system.memory_lists;
        let modified = lists.map_or(0, |l| l.modified);
        let used_pages = used.saturating_sub(modified);
        let standby = lists.map_or(0, |l| l.standby);
        let free = lists
            .map(|l| l.free)
            .unwrap_or_else(|| system.mem_available);
        let reclaimable = modified.saturating_add(standby);
        let compressed = system.memory_compression.map_or(0, |c| c.resident);

        let segment = |value: u64, color: Hsla, id: &'static str| -> AnyElement {
            div()
                .id(id)
                .h_full()
                .w(relative(fraction(value as f64, total as f64)))
                .bg(color)
                .into_any_element()
        };
        let bar = div()
            .flex()
            .w_full()
            .h(px(14.))
            .rounded(px(7.))
            .overflow_hidden()
            .bg(p.control_face)
            .child(segment(used_pages, p.memory, "memory-seg-used"))
            .child(segment(modified, p.battery, "memory-seg-modified"))
            .child(segment(standby, p.accent, "memory-seg-standby"))
            .child(segment(free, p.muted.opacity(0.35), "memory-seg-free"));

        let legend_item = |color: Hsla, caption: String, value: u64| -> AnyElement {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(8.)).rounded(px(4.)).bg(color))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(caption),
                )
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .font_features(tabular())
                        .text_size(theme::font(12.))
                        .child(theme::bytes(value as f64, false)),
                )
                .into_any_element()
        };
        let legend = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(6.))
            .child(legend_item(
                p.memory,
                label("memory.composition.used"),
                used_pages,
            ))
            .child(legend_item(
                p.battery,
                label("memory.composition.modified"),
                modified,
            ))
            .child(legend_item(
                p.accent,
                label("memory.composition.standby"),
                standby,
            ))
            .child(legend_item(
                p.muted.opacity(0.45),
                label("memory.composition.free"),
                free,
            ));

        let commit_note = if system.commit_limit > 0 {
            Some(tr!(
                "memory.overview.commitNote",
                limit = theme::bytes(system.commit_limit as f64, false)
            ))
        } else {
            None
        };
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .child(self.memory_stat_tile(
                label("memory.overview.used"),
                tr!(
                    "memory.overview.usedValue",
                    used = theme::bytes(used as f64, false),
                    total = theme::bytes(total as f64, false)
                ),
                Some(tr!("memory.overview.percentNote", percent = used_percent)),
            ))
            .child(self.memory_stat_tile(
                label("memory.overview.reclaimable"),
                theme::bytes(reclaimable as f64, false),
                Some(label("memory.overview.reclaimableNote")),
            ))
            .child(self.memory_stat_tile(
                label("memory.overview.cached"),
                theme::bytes(system.cached as f64, false),
                None,
            ))
            .child(self.memory_stat_tile(
                label("memory.overview.commit"),
                theme::bytes(system.commit_used as f64, false),
                commit_note,
            ))
            .child(self.memory_stat_tile(
                label("memory.overview.kernel"),
                format!(
                    "{} / {}",
                    theme::bytes(system.kernel_paged as f64, false),
                    theme::bytes(system.kernel_nonpaged as f64, false)
                ),
                Some(label("memory.overview.kernelNote")),
            ))
            .child(self.memory_stat_tile(
                label("memory.overview.compressed"),
                theme::bytes(compressed as f64, false),
                system.memory_compression.map(|compression| {
                    tr!(
                        "memory.overview.compressedNote",
                        stored = theme::bytes(compression.stored as f64, false)
                    )
                }),
            ));

        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(bar)
            .child(legend)
            .child(tiles)
            .into_any_element();
        self.card(
            label("memory.overview.title"),
            Some(label("memory.overview.desc")),
            Some(tr!("memory.overview.summary", percent = used_percent)),
            false,
            body,
        )
    }

    fn memory_cleaner_card(
        &mut self,
        prefs: &MemoryCleanerPrefs,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let effective = prefs.targets();
        let preset_buttons = [
            (MemoryCleanPreset::Gentle, "SparkleIcon"),
            (MemoryCleanPreset::Deep, "TrashIcon"),
            (MemoryCleanPreset::WorkingSets, "MemoryIcon"),
            (MemoryCleanPreset::Custom, "ShieldIcon"),
        ];
        let mut preset_row = div().flex().flex_wrap().items_center().gap(px(8.));
        for (preset, glyph) in preset_buttons {
            let selected = prefs.preset == preset;
            let base = prefs.clone();
            let button = self
                .btn(
                    format!("memory-preset-{}", preset_key(preset)),
                    label(&format!("memory.preset.{}", preset_key(preset))),
                    Some(glyph),
                    if selected { Tone::Accent } else { Tone::Plain },
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut next = base.clone();
                    next.preset = preset;
                    this.save_memory_prefs(next, window, cx);
                }));
            preset_row = preset_row.child(button);
        }
        let preset_desc = div()
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .child(label(&format!(
                "memory.preset.{}Desc",
                preset_key(prefs.preset)
            )));

        let mut target_rows = div().flex().flex_col().gap(px(8.));
        for index in 0..TARGET_KEYS.len() {
            let key = TARGET_KEYS[index];
            let selected = target_enabled(effective, index);
            let base_prefs = prefs.clone();
            let risk_tone = match TARGET_RISK[index] {
                "medium" => "busy",
                _ => "ok",
            };
            let row = div()
                .id(SharedString::from(format!("memory-target-{key}")))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(6.))
                .border_1()
                .border_color(if selected {
                    p.accent.opacity(0.55)
                } else {
                    p.stroke
                })
                .bg(if selected {
                    p.accent.opacity(0.07)
                } else {
                    p.layer
                })
                .cursor_pointer()
                .hover(|style| style.bg(p.control_face))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut next_prefs = base_prefs.clone();
                    let current = next_prefs.targets();
                    let now = !target_enabled(current, index);
                    let mut custom = if next_prefs.preset == MemoryCleanPreset::Custom {
                        next_prefs.custom_targets
                    } else {
                        current
                    };
                    set_target(&mut custom, index, now);
                    if index == 1 && now {
                        custom.standby_list = false;
                    }
                    if index == 2 && now {
                        custom.low_priority_standby = false;
                    }
                    next_prefs.preset = MemoryCleanPreset::Custom;
                    next_prefs.custom_targets = custom.normalized();
                    this.save_memory_prefs(next_prefs, window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(if selected { p.accent } else { p.muted })
                        .bg(if selected { p.accent } else { p.control_face })
                        .children(selected.then(|| icon("CheckIcon", p.on_accent).size(px(12.)))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(theme::font(13.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .child(label(&format!("memory.targets.{key}.name"))),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(label(&format!("memory.targets.{key}.desc"))),
                        ),
                )
                .child(self.state_pill(
                    label(&format!("memory.risk.{}", TARGET_RISK[index])),
                    risk_tone,
                ));
            target_rows = target_rows.child(row);
        }

        let clean_label = if busy {
            label("memory.actions.cleaning")
        } else {
            label("memory.actions.cleanNow")
        };
        let clean_btn = self
            .btn(
                "memory-clean-now",
                clean_label,
                Some("SparkleIcon"),
                Tone::Accent,
            )
            .inert(busy || !effective.any())
            .on_click(cx.listener({
                let prefs = prefs.clone();
                move |this, _, window, cx| {
                    this.memory_clean_now(&prefs, "manual", window, cx);
                }
            }));

        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(clean_btn)
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!(
                        "memory.actions.targetSummary",
                        count = effective.count(),
                        preset = label(&format!("memory.preset.{}", preset_key(prefs.preset)))
                    )),
            )
            .child(self.state_pill(label("memory.actions.adminHint"), "muted"));

        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(preset_row)
                    .child(preset_desc),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("memory.targets.title")),
            )
            .child(target_rows)
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("memory.targets.hint")),
            )
            .child(footer);

        let last_report = self
            .data
            .get("memoryCleanReport")
            .and_then(|value| serde_json::from_value::<MemoryCleanReport>(value.clone()).ok());
        let summary = last_report.as_ref().map(|report| {
            tr!(
                "memory.result.summary",
                freed = theme::bytes(report.freed_bytes as f64, false),
                before = report.before_percent,
                after = report.after_percent
            )
        });
        self.card(
            label("memory.cleaner.title"),
            Some(label("memory.cleaner.desc")),
            summary,
            false,
            body,
        )
    }

    /// Memory Guard, moved here from the scheduling page. Polls Governor state,
    /// edits `MemoryGuardConfig` and keeps the XLST-ACE yield indicator.
    fn memory_guard_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let governor = self.data.get("governor").cloned().unwrap_or(Value::Null);
        let base_mg: MemoryGuardConfig =
            serde_json::from_value(governor["memoryGuard"].clone()).unwrap_or_default();
        let enabled = base_mg.enabled;
        let mg_yielded = boolean(&governor["xlst"], "memoryGuardYielded");
        let stats = &governor["memoryGuardStats"];
        let trimmed = stats["trimmedProcesses"].as_u64().unwrap_or(0);
        let reclaimed = stats["reclaimedBytes"].as_u64().unwrap_or(0);

        let high_str = format!("{:.0}", base_mg.high_percent);
        let sustain_str = base_mg.sustain_secs.to_string();
        let minws_str = base_mg.min_working_set_mb.to_string();
        let cooldown_str = base_mg.cooldown_secs.to_string();
        let high_in = sync_form(self, "memory-mg-high", &high_str, window, cx);
        let sustain_in = sync_form(self, "memory-mg-sustain", &sustain_str, window, cx);
        let minws_in = sync_form(self, "memory-mg-minws", &minws_str, window, cx);
        let cooldown_in = sync_form(self, "memory-mg-cooldown", &cooldown_str, window, cx);

        let num_box = |this: &Self,
                       input: &Entity<InputState>,
                       placeholder: &'static str,
                       window: &Window,
                       cx: &mut Context<Self>| {
            this.text_field(
                input,
                Input::new(input).font_family(theme::MONO_FONT),
                Field::Boxed,
                SharedString::from(placeholder),
                true,
                window,
                cx,
            )
        };
        let high_field = num_box(self, &high_in, "90", window, cx);
        let sustain_field = num_box(self, &sustain_in, "15", window, cx);
        let minws_field = num_box(self, &minws_in, "300", window, cx);
        let cooldown_field = num_box(self, &cooldown_in, "300", window, cx);

        let toggle = self.toggle(
            "memory-guard-enabled",
            label("memory.guard.enabled"),
            enabled,
            false,
            move |this, on, window, cx| {
                this.overlay.errors.remove("memoryGuard");
                let mut config = base_mg;
                config.enabled = on;
                config.normalize();
                this.request(
                    AppCommand::SetMemoryGuard { config },
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );

        let apply_btn = self
            .btn_small(
                "memory-mg-apply",
                label("memory.guard.apply"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let high = this
                    .overlay
                    .forms
                    .get("memory-mg-high")
                    .and_then(|f| f.read(cx).value().trim().parse::<f32>().ok());
                let sustain = this
                    .overlay
                    .forms
                    .get("memory-mg-sustain")
                    .and_then(|f| f.read(cx).value().trim().parse::<u32>().ok());
                let min_ws = this
                    .overlay
                    .forms
                    .get("memory-mg-minws")
                    .and_then(|f| f.read(cx).value().trim().parse::<u64>().ok());
                let cooldown = this
                    .overlay
                    .forms
                    .get("memory-mg-cooldown")
                    .and_then(|f| f.read(cx).value().trim().parse::<u64>().ok());
                let (Some(high), Some(sustain), Some(min_ws), Some(cooldown)) =
                    (high, sustain, min_ws, cooldown)
                else {
                    this.overlay
                        .errors
                        .insert("memoryGuard".into(), label("memory.guard.invalid"));
                    cx.notify();
                    return;
                };
                if !(50.0..=99.0).contains(&high)
                    || !(1..=600).contains(&sustain)
                    || min_ws < 32
                    || !(10..=86_400).contains(&cooldown)
                {
                    this.overlay
                        .errors
                        .insert("memoryGuard".into(), label("memory.guard.invalid"));
                    cx.notify();
                    return;
                }
                this.overlay.errors.remove("memoryGuard");
                let mut config = MemoryGuardConfig {
                    enabled,
                    high_percent: high,
                    sustain_secs: sustain,
                    min_working_set_mb: min_ws,
                    cooldown_secs: cooldown,
                    ..base_mg
                };
                config.normalize();
                this.request(
                    AppCommand::SetMemoryGuard { config },
                    Some("governor"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let stats_pill = self.state_pill(
            tr!(
                "memory.guard.stats",
                count = trimmed,
                reclaimed = theme::bytes(reclaimed as f64, false)
            ),
            if trimmed > 0 { "ok" } else { "muted" },
        );
        let mut header_controls = Vec::new();
        if mg_yielded {
            header_controls.push(self.state_pill(label("memory.guard.yieldedBadge"), "busy"));
        }
        header_controls.push(stats_pill);
        header_controls.push(toggle);

        let labeled_input = |caption: String, width: f32, field: Div| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(caption),
                )
                .child(div().w(px(width)).child(field))
        };
        let controls_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(labeled_input(
                label("memory.guard.highPercent"),
                62.,
                high_field,
            ))
            .child(labeled_input(
                label("memory.guard.sustainSecs"),
                62.,
                sustain_field,
            ))
            .child(labeled_input(
                label("memory.guard.minWorkingSetMb"),
                72.,
                minws_field,
            ))
            .child(labeled_input(
                label("memory.guard.cooldownSecs"),
                72.,
                cooldown_field,
            ))
            .child(apply_btn)
            .when_some(self.overlay.errors.get("memoryGuard").cloned(), |d, err| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.danger)
                        .child(err),
                )
            });

        self.setting_card(
            "memory-guard",
            self.glyph("MemoryIcon"),
            label("memory.guard.title"),
            Some(label("memory.guard.desc").into_any_element()),
            None,
            header_controls,
            Some(controls_row.into_any_element()),
        )
    }

    fn memory_automation_card(
        &mut self,
        prefs: &MemoryCleanerPrefs,
        settings: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let threshold_str = prefs.auto_threshold_percent.to_string();
        let interval_str = prefs.auto_interval_minutes.to_string();
        let cooldown_str = prefs.cooldown_seconds.to_string();
        let threshold_in = sync_form(self, "memory-auto-threshold", &threshold_str, window, cx);
        let interval_in = sync_form(self, "memory-auto-interval", &interval_str, window, cx);
        let cooldown_in = sync_form(self, "memory-auto-cooldown", &cooldown_str, window, cx);
        let num_box = |this: &Self,
                       input: &Entity<InputState>,
                       placeholder: &'static str,
                       window: &Window,
                       cx: &mut Context<Self>| {
            div().w(px(66.)).child(this.text_field(
                input,
                Input::new(input).font_family(theme::MONO_FONT),
                Field::Boxed,
                SharedString::from(placeholder),
                true,
                window,
                cx,
            ))
        };
        let threshold_field = num_box(self, &threshold_in, "80", window, cx);
        let interval_field = num_box(self, &interval_in, "30", window, cx);
        let cooldown_field = num_box(self, &cooldown_in, "60", window, cx);

        let threshold_base = prefs.clone();
        let threshold_toggle = self.toggle(
            "memory-auto-threshold-enabled",
            label("memory.auto.threshold"),
            prefs.auto_threshold_enabled,
            false,
            move |this, on, window, cx| {
                let mut next = threshold_base.clone();
                next.auto_threshold_enabled = on;
                this.save_memory_prefs(next, window, cx);
            },
            window,
            cx,
        );
        let interval_base = prefs.clone();
        let interval_toggle = self.toggle(
            "memory-auto-interval-enabled",
            label("memory.auto.interval"),
            prefs.auto_interval_enabled,
            false,
            move |this, on, window, cx| {
                let mut next = interval_base.clone();
                next.auto_interval_enabled = on;
                this.save_memory_prefs(next, window, cx);
            },
            window,
            cx,
        );

        let apply_base = prefs.clone();
        let save_btn = self
            .btn_small(
                "memory-auto-apply",
                label("memory.actions.apply"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let threshold = this
                    .overlay
                    .forms
                    .get("memory-auto-threshold")
                    .and_then(|f| f.read(cx).value().trim().parse::<u8>().ok());
                let interval = this
                    .overlay
                    .forms
                    .get("memory-auto-interval")
                    .and_then(|f| f.read(cx).value().trim().parse::<u32>().ok());
                let cooldown = this
                    .overlay
                    .forms
                    .get("memory-auto-cooldown")
                    .and_then(|f| f.read(cx).value().trim().parse::<u32>().ok());
                let (Some(threshold), Some(interval), Some(cooldown)) =
                    (threshold, interval, cooldown)
                else {
                    this.data.insert("memoryConfigError".into(), json!(true));
                    cx.notify();
                    return;
                };
                if !(50..=95).contains(&threshold)
                    || !(5..=1440).contains(&interval)
                    || !(10..=3600).contains(&cooldown)
                {
                    this.data.insert("memoryConfigError".into(), json!(true));
                    cx.notify();
                    return;
                }
                this.data.remove("memoryConfigError");
                let mut next = apply_base.clone();
                next.auto_threshold_percent = threshold;
                next.auto_interval_minutes = interval;
                next.cooldown_seconds = cooldown;
                this.save_memory_prefs(next, window, cx);
            }));

        let threshold_row = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(threshold_toggle)
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("memory.auto.thresholdDesc")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("memory.auto.thresholdPercent")),
                    )
                    .child(threshold_field),
            );
        let interval_row = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(interval_toggle)
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("memory.auto.intervalDesc")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("memory.auto.intervalMinutes")),
                    )
                    .child(interval_field)
                    .child(
                        div()
                            .ml(px(8.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("memory.auto.cooldown")),
                    )
                    .child(cooldown_field),
            );
        let error = self.data.get("memoryConfigError").and_then(Value::as_bool) == Some(true);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(28.))
                    .child(div().min_w(px(240.)).flex_1().child(threshold_row))
                    .child(div().min_w(px(280.)).flex_1().child(interval_row)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(save_btn)
                    .when(error, |d| {
                        d.child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.danger)
                                .child(label("memory.auto.invalid")),
                        )
                    })
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(label("memory.auto.nextHint")),
                    ),
            )
            .into_any_element();
        let summary = tr!(
            "memory.auto.summary",
            threshold = prefs.auto_threshold_percent,
            interval = prefs.auto_interval_minutes,
            cooldown = prefs.cooldown_seconds
        );
        let _ = settings;
        self.card(
            label("memory.auto.title"),
            Some(label("memory.auto.desc")),
            Some(summary),
            false,
            body,
        )
    }

    fn memory_hotkey_card(
        &mut self,
        prefs: &MemoryCleanerPrefs,
        settings: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let hotkey_in = sync_form(self, "memory-hotkey", &prefs.hotkey, window, cx);
        let hotkey_field = self.text_field(
            &hotkey_in,
            Input::new(&hotkey_in).font_family(theme::MONO_FONT),
            Field::Boxed,
            SharedString::from(label("memory.hotkey.placeholder")),
            true,
            window,
            cx,
        );
        let save_btn = self
            .btn_small(
                "memory-hotkey-save",
                label("memory.actions.save"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                let hotkey = this
                    .overlay
                    .forms
                    .get("memory-hotkey")
                    .map(|form| form.read(cx).value().trim().to_owned())
                    .unwrap_or_default();
                this.request(
                    AppCommand::SetMemoryHotkey { hotkey },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));
        let enable_toggle = self.toggle(
            "memory-hotkey-enabled",
            label("memory.hotkey.enabled"),
            prefs.hotkey_enabled,
            false,
            move |this, on, window, cx| {
                this.request(
                    AppCommand::SetMemoryHotkeyEnabled { enabled: on },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
        let error_key = settings["memoryHotkeyError"]["kind"]
            .as_str()
            .map(|kind| match kind {
                "taken" => "memory.hotkey.error.taken",
                "selfConflict" => "memory.hotkey.error.conflict",
                "invalid" => "memory.hotkey.error.invalid",
                "saveFailed" => "memory.hotkey.error.saveFailed",
                _ => "memory.hotkey.error.failed",
            });
        let error = error_key.map(|key| label(key));
        let body = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(enable_toggle)
            .child(div().w(px(180.)).child(hotkey_field))
            .child(save_btn)
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.danger)
                        .child(error),
                )
            })
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("memory.hotkey.note")),
            );
        self.card(
            label("memory.hotkey.title"),
            Some(label("memory.hotkey.desc")),
            None,
            false,
            body,
        )
    }

    fn memory_history_card(&self, history: &[MemoryCleanLogEntry], settings: &Value) -> AnyElement {
        let p = self.nav.palette;
        let total_freed: u64 = history.iter().map(|entry| entry.freed_bytes).sum();
        let latest_clean = last_clean_at(settings);
        let summary = tr!(
            "memory.history.summary",
            count = history.len(),
            freed = theme::bytes(total_freed as f64, false)
        );
        let mut body = div().flex().flex_col().gap(px(10.));
        if history.is_empty() {
            body = body.child(
                div()
                    .py(px(14.))
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .child(label("memory.history.empty")),
            );
        } else {
            // A compact original sparkline of freed memory over recent cleanups.
            let mut bars = div()
                .flex()
                .items_end()
                .gap(px(4.))
                .h(px(44.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer);
            let max = history
                .iter()
                .map(|entry| entry.freed_bytes)
                .max()
                .unwrap_or(1)
                .max(1);
            let recent: Vec<&MemoryCleanLogEntry> = history.iter().take(16).collect();
            for entry in recent.into_iter().rev() {
                let height =
                    ((entry.freed_bytes as f64 / max as f64).clamp(0.05, 1.0) * 32.0) as f32;
                bars = bars.child(
                    div()
                        .w(px(8.))
                        .h(px(height))
                        .rounded(px(2.))
                        .bg(if entry.admin_required { p.io } else { p.accent }),
                );
            }
            let recent_note = tr!(
                "memory.history.totalNote",
                freed = theme::bytes(total_freed as f64, false)
            );
            body = body.child(
                div().flex().flex_col().gap(px(4.)).child(bars).child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(recent_note),
                ),
            );
            let mut rows = div().flex().flex_col();
            for (index, entry) in history.iter().enumerate() {
                let at = super::date_time(entry.at as f64);
                let trigger = label(&format!(
                    "memory.history.triggers.{}",
                    trigger_key(&entry.trigger)
                ));
                let preset = label(&format!("memory.preset.{}", preset_key(entry.preset)));
                let mut row = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(14.))
                    .gap_y(px(4.))
                    .py(px(8.))
                    .when(index > 0, |d| {
                        d.border_t_1().border_color(p.stroke.opacity(0.6))
                    })
                    .child(
                        div()
                            .w(px(132.))
                            .font_features(tabular())
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(at),
                    )
                    .child(div().w(px(78.)).text_size(theme::font(12.)).child(trigger))
                    .child(self.state_pill(preset, "muted"))
                    .child(
                        div()
                            .min_w(px(120.))
                            .font_family(theme::MONO_FONT)
                            .font_features(tabular())
                            .text_size(theme::font(12.))
                            .child(theme::bytes(entry.freed_bytes as f64, false)),
                    )
                    .child(
                        div()
                            .font_family(theme::MONO_FONT)
                            .font_features(tabular())
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(tr!(
                                "memory.history.delta",
                                before = entry.before_percent,
                                after = entry.after_percent
                            )),
                    )
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(tr!("memory.history.duration", ms = entry.duration_ms)),
                    );
                if entry.admin_required {
                    row = row.child(self.state_pill(label("memory.history.admin"), "busy"));
                }
                rows = rows.child(row);
            }
            body = body.child(rows);
        }
        let _ = latest_clean;
        self.card(
            label("memory.history.title"),
            Some(label("memory.history.desc")),
            Some(summary),
            false,
            body,
        )
    }
}
