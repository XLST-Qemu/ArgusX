//! DPC / ISR latency page: live kernel latencies, driver module table, and history chart.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::widgets::{ButtonExt, ToastKind, Tone};
use argus_app::dpc::{DpcPoll, DpcSessionState};
use argus_core::dpc::{
    CATEGORIES, DpcEvent, DpcLive, DpcModule, DpcStat, DpcThresholds, DpcWakeStats,
};
use argus_core::dpc_tweaks::{
    DpcTweak, DpcTweakPreset, DpcTweakReport, DpcTweakState, DpcTweakTargets,
};
use gpui_kit::StatefulInteractiveElement;
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

/// How long a poll's figures take to glide into place.
const GLIDE: Duration = Duration::from_millis(240);
const LOG_LIMIT: usize = 300;
const RANGES: [usize; 3] = [60, 300, 900];

/// Figures that keep their width (`tnum`) across live samples.
fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

fn series_label(index: usize) -> String {
    match index {
        0 => label("dpc.series.interrupts"),
        1 => label("dpc.series.dpc"),
        2 => label("dpc.series.timer"),
        _ => label("dpc.series.threaded"),
    }
}

fn range_label(seconds: usize) -> String {
    match seconds {
        60 => label("dpc.history.1min"),
        900 => label("dpc.history.15min"),
        _ => label("dpc.history.5min"),
    }
}

fn range_active(range_seconds: usize, seconds: usize) -> bool {
    range_seconds == seconds
}

fn tweak_preset_label(preset: DpcTweakPreset) -> String {
    match preset {
        DpcTweakPreset::Gentle => label("dpc.tweaks.preset.gentle"),
        DpcTweakPreset::Balanced => label("dpc.tweaks.preset.balanced"),
        DpcTweakPreset::Deep => label("dpc.tweaks.preset.deep"),
        DpcTweakPreset::Custom => label("dpc.tweaks.preset.custom"),
    }
}

fn tweak_name(tweak: DpcTweak) -> String {
    match tweak {
        DpcTweak::Mmcss => label("dpc.tweaks.mmcss.name"),
        DpcTweak::Network => label("dpc.tweaks.network.name"),
        DpcTweak::TimerCore => label("dpc.tweaks.timerCore.name"),
        DpcTweak::TimerTsc => label("dpc.tweaks.timerTsc.name"),
        DpcTweak::TimerPci => label("dpc.tweaks.timerPci.name"),
        DpcTweak::Mitigations => label("dpc.tweaks.mitigations.name"),
    }
}

fn tweak_desc(tweak: DpcTweak) -> String {
    match tweak {
        DpcTweak::Mmcss => label("dpc.tweaks.mmcss.desc"),
        DpcTweak::Network => label("dpc.tweaks.network.desc"),
        DpcTweak::TimerCore => label("dpc.tweaks.timerCore.desc"),
        DpcTweak::TimerTsc => label("dpc.tweaks.timerTsc.desc"),
        DpcTweak::TimerPci => label("dpc.tweaks.timerPci.desc"),
        DpcTweak::Mitigations => label("dpc.tweaks.mitigations.desc"),
    }
}

fn tweak_risk(tweak: DpcTweak) -> (&'static str, &'static str) {
    match tweak {
        DpcTweak::Mmcss | DpcTweak::TimerCore => ("low", "ok"),
        DpcTweak::Network | DpcTweak::TimerTsc | DpcTweak::TimerPci => ("medium", "busy"),
        DpcTweak::Mitigations => ("high", "danger"),
    }
}

fn tweak_risk_label(tweak: DpcTweak) -> String {
    match tweak_risk(tweak).0 {
        "low" => label("dpc.tweaks.risk.low"),
        "high" => label("dpc.tweaks.risk.high"),
        _ => label("dpc.tweaks.risk.medium"),
    }
}

fn matches_driver_query(candidate: &str, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    candidate
        .to_ascii_lowercase()
        .contains(&trimmed.to_ascii_lowercase())
}

/// View state and retained telemetry for the DPC page.
pub(in crate::frontend) struct DpcPage {
    pub tab: String,
    pub state: DpcSessionState,
    pub paused: bool,
    pub warmup: bool,
    pub thread_dpc_enabled: bool,
    pub total_events: u64,
    pub modules_revision: u64,
    pub loaded_revision: u64,
    pub live: Vec<DpcLive>,
    pub stats: Vec<DpcStat>,
    pub modules: Vec<DpcModule>,
    pub log: VecDeque<DpcEvent>,
    /// One-second samples from the monitor, oldest first (`[ISR, DPC, TimerDPC, ThreadedDPC]`).
    pub history: VecDeque<[f64; CATEGORIES]>,
    /// Timer-expiry to wake scheduling latency, live figures and one-second peaks.
    pub wake: DpcWakeStats,
    pub wake_history: VecDeque<f64>,
    /// Selection on the tweaks tab; applying sends the effective targets.
    pub tweak_preset: DpcTweakPreset,
    pub tweak_custom: DpcTweakTargets,
    /// Live bars glide from `from` to `shown` across all 4 categories.
    shown: [f64; CATEGORIES],
    from: [f64; CATEGORIES],
    moved: Option<Instant>,
    curve: Option<Instant>,
    pub range: usize,
    pub stats_sort: (usize, bool),
    pub modules_sort: (usize, bool),
    pub log_sort: (usize, bool),
    pub inputs: HashMap<&'static str, Entity<InputState>>,
    pub stats_search: Option<Entity<InputState>>,
    pub modules_search: Option<Entity<InputState>>,
    pub page_scroll: ScrollHandle,
    pub stats_scroll: ScrollHandle,
    pub modules_scroll: ScrollHandle,
    pub log_scroll: ScrollHandle,
}

impl Default for DpcPage {
    fn default() -> Self {
        Self {
            tab: "live".into(),
            state: DpcSessionState::Starting,
            paused: false,
            warmup: false,
            thread_dpc_enabled: true,
            total_events: 0,
            modules_revision: 0,
            loaded_revision: u64::MAX,
            live: Vec::new(),
            stats: Vec::new(),
            modules: Vec::new(),
            log: VecDeque::new(),
            history: VecDeque::new(),
            wake: DpcWakeStats::default(),
            wake_history: VecDeque::new(),
            tweak_preset: DpcTweakPreset::default(),
            tweak_custom: DpcTweakTargets::default(),
            shown: [0.; CATEGORIES],
            from: [0.; CATEGORIES],
            moved: None,
            curve: None,
            range: 300,
            stats_sort: (5, false),
            modules_sort: (0, true),
            log_sort: (0, false),
            inputs: HashMap::new(),
            stats_search: None,
            modules_search: None,
            page_scroll: ScrollHandle::new(),
            stats_scroll: ScrollHandle::new(),
            modules_scroll: ScrollHandle::new(),
            log_scroll: ScrollHandle::new(),
        }
    }
}

impl DpcPage {
    pub fn set_state(&mut self, state: DpcSessionState) {
        self.state = state;
    }

    /// Applies one poll; history advances once per second of monitoring.
    pub fn ingest(&mut self, poll: DpcPoll) {
        self.state = poll.state;
        if self.state != DpcSessionState::Running {
            return;
        }
        let snap = poll.snapshot;
        self.warmup = snap.warmup;
        self.thread_dpc_enabled = snap.thread_dpc_enabled;
        self.total_events = snap.total_events;
        self.modules_revision = snap.modules_revision;
        self.live = snap.live;
        self.stats = snap.stats;
        for event in snap.events {
            self.log.push_front(event);
        }
        while self.log.len() > LOG_LIMIT {
            self.log.pop_back();
        }
        let before = (
            self.history.len(),
            self.history.back().copied(),
            self.wake_history.len(),
            self.wake_history.back().copied(),
        );
        self.history = snap.history.into_iter().collect();
        self.wake = snap.wake;
        self.wake_history = snap.wake_history.into_iter().collect();
        if before
            != (
                self.history.len(),
                self.history.back().copied(),
                self.wake_history.len(),
                self.wake_history.back().copied(),
            )
        {
            self.curve = Some(Instant::now());
        }
        let mut target = [0f64; CATEGORIES];
        for (index, category) in self.live.iter().take(CATEGORIES).enumerate() {
            target[index] = category.current;
        }
        if target != self.shown {
            self.from = self.shown;
            self.shown = target;
            self.moved = Some(Instant::now());
        }
    }

    pub fn set_modules(&mut self, modules: Vec<DpcModule>) {
        self.modules = modules;
        self.loaded_revision = self.modules_revision;
    }

    pub fn sync_threshold_inputs(
        &self,
        settings: &Value,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) {
        let thresholds = thresholds_from_value(settings);
        let pairs = [
            ("warning", thresholds.warning.round() as u32),
            ("critical", thresholds.critical.round() as u32),
            ("timerWarning", thresholds.timer_warning.round() as u32),
            ("timerCritical", thresholds.timer_critical.round() as u32),
            (
                "interruptWarning",
                thresholds.interrupt_warning.round() as u32,
            ),
            (
                "interruptCritical",
                thresholds.interrupt_critical.round() as u32,
            ),
            ("wakeWarning", thresholds.wake_warning.round() as u32),
            ("wakeCritical", thresholds.wake_critical.round() as u32),
        ];
        for (key, val) in pairs {
            if let Some(input) = self.inputs.get(key) {
                let text = val.to_string();
                if input.read(cx).value().as_ref() != text {
                    input.update(cx, |state, cx| state.set_value(text, window, cx));
                }
            }
        }
    }

    fn eased(&self) -> f32 {
        ease(self.moved)
    }

    fn curve_eased(&self) -> f32 {
        ease(self.curve)
    }

    fn animating(&self) -> bool {
        [self.moved, self.curve]
            .into_iter()
            .flatten()
            .any(|start| start.elapsed() < GLIDE)
    }

    fn live_value(&self, index: usize, eased: f32) -> f64 {
        self.from[index] + (self.shown[index] - self.from[index]) * f64::from(eased)
    }
}

fn thresholds_from_value(value: &Value) -> DpcThresholds {
    let mut thresholds = serde_json::from_value::<DpcThresholds>(value.clone()).unwrap_or_default();
    thresholds.normalize();
    thresholds
}

fn ease(start: Option<Instant>) -> f32 {
    let Some(start) = start else {
        return 1.;
    };
    let progress = (start.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).clamp(0., 1.);
    1. - (1. - progress).powi(3)
}

fn micros(value: f64) -> String {
    format!("{value:.1}")
}

fn percent(value: f64, top: f64) -> f32 {
    if top <= 0.0 {
        0.0
    } else {
        (value / top).clamp(0.0, 1.0) as f32
    }
}

/// 1, 2 or 5 times a power of ten, so the top grid line has a readable label.
fn nice_ceiling(value: f64) -> f64 {
    let value = value.max(1.);
    let exponent = value.log10().floor();
    let base = 10f64.powf(exponent);
    let fraction = value / base;
    let step = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    step * base
}

fn cell(
    text: impl Into<SharedString>,
    width: f32,
    right: bool,
    mono_num: bool,
    color: Hsla,
) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .flex()
        .items_center()
        .px(px(6.))
        .text_size(theme::font(12.))
        .text_color(color)
        .when(mono_num, |d| d.font_features(tabular()))
        .when(right, |d| d.justify_end())
        .truncate()
        .child(text.into())
        .into_any_element()
}

fn fill_cell(text: impl Into<SharedString>, right: bool, color: Hsla) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .px(px(6.))
        .text_size(theme::font(12.))
        .text_color(color)
        .when(right, |d| d.justify_end())
        .truncate()
        .child(text.into())
        .into_any_element()
}

fn compare_stats(a: &DpcStat, b: &DpcStat, column: usize) -> Ordering {
    match column {
        0 => a
            .driver
            .to_ascii_lowercase()
            .cmp(&b.driver.to_ascii_lowercase()),
        1 => a
            .event_type
            .to_ascii_lowercase()
            .cmp(&b.event_type.to_ascii_lowercase()),
        2 => a.offset.cmp(&b.offset),
        3 => a.current.total_cmp(&b.current),
        4 => a.average.total_cmp(&b.average),
        5 => a.max.total_cmp(&b.max),
        6 => a.routine.cmp(&b.routine),
        7 => a.base.cmp(&b.base),
        8 => a
            .version
            .to_ascii_lowercase()
            .cmp(&b.version.to_ascii_lowercase()),
        9 => a.warnings.cmp(&b.warnings),
        10 => a.criticals.cmp(&b.criticals),
        _ => a.total.cmp(&b.total),
    }
}

fn compare_events(a: &DpcEvent, b: &DpcEvent, column: usize) -> Ordering {
    match column {
        0 => a.at.cmp(&b.at),
        1 => a
            .driver
            .to_ascii_lowercase()
            .cmp(&b.driver.to_ascii_lowercase()),
        2 => a
            .event_type
            .to_ascii_lowercase()
            .cmp(&b.event_type.to_ascii_lowercase()),
        3 => a.offset.cmp(&b.offset),
        4 => a.duration.total_cmp(&b.duration),
        5 => a.routine.cmp(&b.routine),
        6 => a.base.cmp(&b.base),
        7 => a
            .version
            .to_ascii_lowercase()
            .cmp(&b.version.to_ascii_lowercase()),
        _ => a.cpu.cmp(&b.cpu),
    }
}

fn compare_modules(a: &DpcModule, b: &DpcModule, column: usize) -> Ordering {
    match column {
        0 => a
            .name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase()),
        1 => a.base.cmp(&b.base),
        2 => a.size.cmp(&b.size),
        3 => a
            .version
            .to_ascii_lowercase()
            .cmp(&b.version.to_ascii_lowercase()),
        _ => a.image_load.cmp(&b.image_load),
    }
}

fn time_of_day(unix_ms: u64) -> String {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp((unix_ms / 1000) as i64) else {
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

impl Desktop {
    pub(in crate::frontend) fn dpc_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let state = self.perf.dpc.state;
        let paused = self.perf.dpc.paused;
        let tweaks_tab = self.perf.dpc.tab == "tweaks";
        let background = boolean(&self.data["settings"], "dpcBackground");

        let tabs = self.segments(
            "dpc-tabs",
            vec![
                (
                    label("dpc.tab.live"),
                    None,
                    FrontendAction::DpcTab("live".into()),
                    self.perf.dpc.tab == "live",
                ),
                (
                    label("dpc.tab.drivers"),
                    None,
                    FrontendAction::DpcTab("drivers".into()),
                    self.perf.dpc.tab == "drivers",
                ),
                (
                    label("dpc.tab.history"),
                    None,
                    FrontendAction::DpcTab("history".into()),
                    self.perf.dpc.tab == "history",
                ),
                (
                    label("dpc.tab.tweaks"),
                    None,
                    FrontendAction::DpcTab("tweaks".into()),
                    tweaks_tab,
                ),
            ],
            cx,
        );

        let blocked = matches!(
            state,
            DpcSessionState::NotElevated | DpcSessionState::ServiceOutdated
        );
        let toggle_run = (!blocked).then(|| {
            let is_paused = paused || state == DpcSessionState::Stopped;
            let text = if is_paused {
                label("dpc.controls.start")
            } else {
                label("dpc.controls.pause")
            };
            let glyph = if is_paused { "PlayIcon" } else { "PauseIcon" };
            let tone = if is_paused { Tone::Accent } else { Tone::Plain };
            self.btn_small("dpc-toggle-run", text, Some(glyph), tone)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if is_paused {
                        this.perf.dpc.paused = false;
                        this.perf.dpc.state = DpcSessionState::Starting;
                        this.request(
                            AppCommand::DpcStart,
                            Some("dpcStart"),
                            RequestMeta::default(),
                            window,
                            cx,
                        );
                    } else {
                        this.perf.dpc.paused = true;
                        this.perf.dpc.state = DpcSessionState::Stopped;
                        this.request(
                            AppCommand::DpcStop,
                            None,
                            RequestMeta::default(),
                            window,
                            cx,
                        );
                    }
                    cx.notify();
                }))
                .into_any_element()
        });

        let bg_switch = div()
            .id("dpc-background-group")
            .flex()
            .items_center()
            .gap(px(8.))
            .tooltip(|window, cx| {
                widgets::tooltip(label("dpc.controls.backgroundHint"), window, cx)
            })
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("dpc.controls.background")),
            )
            .child(self.toggle(
                "dpc-background-toggle",
                label("dpc.controls.background"),
                background,
                blocked,
                |this, on, window, cx| {
                    if on && this.perf.dpc.paused {
                        this.perf.dpc.paused = false;
                        this.perf.dpc.state = DpcSessionState::Starting;
                    }
                    this.request(
                        AppCommand::DpcSetBackground { enabled: on },
                        Some("dpcBackground"),
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                    cx.notify();
                },
                window,
                cx,
            ))
            .into_any_element();

        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(12.))
            .child(tabs)
            .children(if tweaks_tab { None } else { toggle_run })
            .when(!tweaks_tab, |d| d.child(bg_switch))
            .into_any_element();

        let note = if tweaks_tab {
            None
        } else if paused || state == DpcSessionState::Stopped {
            Some(label("dpc.controls.paused"))
        } else if state == DpcSessionState::Running {
            Some(tr!("dpc.eventsCount", count = self.perf.dpc.total_events))
        } else {
            None
        };
        let head = self.perf_head(label("shell.page.dpc"), note, Some(controls), cx);

        let banner = if tweaks_tab {
            None
        } else if !paused
            && state == DpcSessionState::Starting
            && self.perf.dpc.stats.is_empty()
            && self.perf.dpc.total_events == 0
        {
            Some(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_1()
                    .border_color(p.accent.opacity(0.45))
                    .rounded(px(8.))
                    .bg(p.accent.opacity(0.08))
                    .child(icon("GaugeIcon", p.accent).size(px(15.)))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.ink)
                            .child(label("dpc.warmup")),
                    )
                    .into_any_element(),
            )
        } else if paused || state == DpcSessionState::Stopped {
            Some(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(8.))
                    .bg(p.layer)
                    .child(icon("PauseIcon", p.muted).size(px(15.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("dpc.stopped.hint")),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let body = if tweaks_tab {
            self.dpc_tweaks_card(cx)
        } else {
            match state {
                DpcSessionState::NotElevated => self.dpc_privilege_card(false, cx),
                DpcSessionState::ServiceOutdated => self.dpc_privilege_card(true, cx),
                DpcSessionState::Unavailable => self.dpc_retry_card(cx),
                _ if self.perf.dpc.tab == "drivers" => self.dpc_modules_card(window, cx),
                _ if self.perf.dpc.tab == "history" => self.dpc_history(cx),
                _ => self.dpc_live(window, cx),
            }
        };

        if self.perf.dpc.animating() {
            window.request_animation_frame();
        }

        div()
            .relative()
            .size_full()
            .flex_1()
            .min_h_0()
            .bg(p.background)
            .child(
                div()
                    .id("dpc-content")
                    .track_scroll(&self.perf.dpc.page_scroll)
                    .overflow_y_scroll()
                    .size_full()
                    .pr(px(scrollbar::SIZE))
                    .child(
                        div()
                            .w_full()
                            .px(px(16.))
                            .py(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(head)
                            .children(banner)
                            .child(body),
                    ),
            )
            .child(scrollbar::scrollbar(
                "dpc-page-scrollbar",
                &self.perf.dpc.page_scroll,
                p.dark,
            ))
            .into_any_element()
    }

    pub(in crate::frontend) fn ensure_dpc_tweaks(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.contains_key("dpcTweaks")
            || self
                .pending
                .values()
                .any(|pending| pending.cache.as_deref() == Some("dpcTweaks"))
        {
            return;
        }
        self.request(
            AppCommand::DpcTweaksStatus,
            Some("dpcTweaks"),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn dpc_tweaks_busy(&self) -> bool {
        self.pending
            .values()
            .any(|pending| pending.cache.as_deref() == Some("dpcTweakReport"))
    }

    fn dpc_tweaks_state(&self) -> Option<Vec<DpcTweakState>> {
        self.data
            .get("dpcTweaks")
            .and_then(|value| serde_json::from_value::<Vec<DpcTweakState>>(value.clone()).ok())
    }

    pub(in crate::frontend) fn notify_dpc_tweak_toast(
        &mut self,
        report: &DpcTweakReport,
        reverting: bool,
    ) {
        if !report.failed.is_empty() {
            let failed = report.failed.len();
            if report.admin_required && report.changed.is_empty() && report.unchanged.is_empty() {
                self.notify_toast(ToastKind::Error, label("dpc.tweaks.actions.adminHint"));
                return;
            }
            let message = if reverting {
                tr!("dpc.tweaks.toast.revertFailed", failed = failed)
            } else {
                tr!("dpc.tweaks.toast.applyFailed", failed = failed)
            };
            self.notify_toast(ToastKind::Error, message);
        } else if reverting {
            if report.changed.is_empty() {
                self.notify_toast(ToastKind::Info, tr!("dpc.tweaks.toast.revertedNone"));
            } else {
                self.notify_toast(
                    ToastKind::Success,
                    tr!("dpc.tweaks.toast.reverted", count = report.changed.len()),
                );
            }
        } else if report.changed.is_empty() {
            self.notify_toast(ToastKind::Info, tr!("dpc.tweaks.toast.appliedNone"));
        } else if report.needs_reboot {
            self.notify_toast(
                ToastKind::Success,
                tr!(
                    "dpc.tweaks.toast.appliedReboot",
                    count = report.changed.len()
                ),
            );
        } else {
            self.notify_toast(
                ToastKind::Success,
                tr!("dpc.tweaks.toast.applied", count = report.changed.len()),
            );
        }
    }

    fn dpc_tweaks_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let busy = self.dpc_tweaks_busy();
        let loaded = self.data.contains_key("dpcTweaks");
        let states = self.dpc_tweaks_state().unwrap_or_default();
        let preset = self.perf.dpc.tweak_preset;
        let custom = self.perf.dpc.tweak_custom;
        let effective = preset.targets(custom);
        let applied_count = states.iter().filter(|state| state.applied).count();

        let preset_choices = [
            (DpcTweakPreset::Gentle, "SparkleIcon"),
            (DpcTweakPreset::Balanced, "ShieldIcon"),
            (DpcTweakPreset::Deep, "TrashIcon"),
            (DpcTweakPreset::Custom, "MemoryIcon"),
        ];
        let mut preset_row = div().flex().flex_wrap().items_center().gap(px(8.));
        for (choice, glyph) in preset_choices {
            let selected = preset == choice;
            let seeded = if choice == DpcTweakPreset::Custom && preset != DpcTweakPreset::Custom {
                effective
            } else {
                custom
            };
            let button = self
                .btn(
                    format!("dpc-tweak-preset-{}", choice.as_str()),
                    tweak_preset_label(choice),
                    Some(glyph),
                    if selected { Tone::Accent } else { Tone::Plain },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if choice == DpcTweakPreset::Custom {
                        this.perf.dpc.tweak_custom = seeded;
                    }
                    this.perf.dpc.tweak_preset = choice;
                    cx.notify();
                }));
            preset_row = preset_row.child(button);
        }

        let mut rows = div().flex().flex_col().gap(px(8.));
        for tweak in DpcTweak::ALL {
            let selected = effective.get(tweak);
            let state = states.iter().find(|state| state.tweak == tweak).cloned();
            let available = state.as_ref().map_or(true, |state| state.available);
            let applied = state.as_ref().is_some_and(|state| state.applied);
            let risk = tweak_risk(tweak);
            let risk_pill = self.state_pill(tweak_risk_label(tweak), risk.1);
            let reboot_pill = tweak
                .requires_reboot()
                .then(|| self.state_pill(label("dpc.tweaks.rebootBadge"), "busy"));
            let state_pill = if !loaded || !available {
                self.state_pill(label("dpc.tweaks.state.unavailable"), "muted")
            } else if applied {
                self.state_pill(label("dpc.tweaks.state.applied"), "ok")
            } else {
                self.state_pill(label("dpc.tweaks.state.default"), "muted")
            };
            let toggle_base = effective;
            let row = div()
                .id(SharedString::from(format!("dpc-tweak-{}", tweak.id())))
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
                .when(available && !busy, |d| {
                    d.cursor_pointer()
                        .hover(|style| style.bg(p.control_face))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut next = if this.perf.dpc.tweak_preset == DpcTweakPreset::Custom {
                                this.perf.dpc.tweak_custom
                            } else {
                                toggle_base
                            };
                            let now = !toggle_base.get(tweak);
                            next.set(tweak, now);
                            this.perf.dpc.tweak_custom = next;
                            this.perf.dpc.tweak_preset = DpcTweakPreset::Custom;
                            cx.notify();
                        }))
                })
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
                                .child(tweak_name(tweak)),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(tweak_desc(tweak)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(6.))
                        .flex_shrink_0()
                        .child(risk_pill),
                )
                .child(state_pill)
                .children(reboot_pill);
            rows = rows.child(row);
        }

        let apply_label = if busy {
            label("dpc.tweaks.actions.applying")
        } else {
            label("dpc.tweaks.actions.apply")
        };
        let apply = self
            .btn(
                "dpc-tweaks-apply",
                apply_label,
                Some("PlayIcon"),
                Tone::Accent,
            )
            .inert(busy || !loaded || !effective.any())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request(
                    AppCommand::ApplyDpcTweaks { targets: effective },
                    Some("dpcTweakReport"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));
        let revert = self
            .btn(
                "dpc-tweaks-revert",
                label("dpc.tweaks.actions.revert"),
                Some("ShieldIcon"),
                Tone::Plain,
            )
            .inert(busy || !loaded)
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    AppCommand::RevertDpcTweaks,
                    Some("dpcTweakReport"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(preset_row)
            .when(!loaded, |d| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("dpc.tweaks.loading")),
                )
            })
            .when(loaded, |d| d.child(rows))
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("dpc.tweaks.hint")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(apply)
                    .child(revert)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(tr!(
                                "dpc.tweaks.actions.selected",
                                count = effective.count()
                            )),
                    )
                    .child(self.state_pill(label("dpc.tweaks.actions.adminHint"), "muted")),
            )
            .into_any_element();
        let summary = self.state_pill(
            tr!(
                "dpc.tweaks.status.active",
                count = applied_count,
                total = DpcTweak::ALL.len()
            ),
            if applied_count > 0 { "ok" } else { "muted" },
        );
        self.dpc_card(
            label("dpc.tweaks.title"),
            Some(label("dpc.tweaks.desc")),
            Some(summary),
            body,
        )
    }

    fn dpc_privilege_card(&self, outdated: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let title = if outdated {
            label("dpc.privilege.outdatedTitle")
        } else {
            label("dpc.privilege.title")
        };
        let desc = if outdated {
            label("dpc.privilege.outdatedDesc")
        } else {
            label("dpc.privilege.desc")
        };
        let button = self
            .btn(
                "dpc-open-privilege-settings",
                label("dpc.privilege.openSettings"),
                Some("ShieldIcon"),
                Tone::Accent,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_settings_section("privilege", window, cx);
            }))
            .into_any_element();

        self.card(
            title,
            None,
            None,
            true,
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .child(desc),
                )
                .child(div().flex().items_center().child(button)),
        )
    }

    fn dpc_retry_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let button = self
            .btn(
                "dpc-retry-start",
                label("dpc.failed.retry"),
                Some("RefreshIcon"),
                Tone::Accent,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.perf.dpc.paused = false;
                this.perf.dpc.state = DpcSessionState::Starting;
                this.request(
                    AppCommand::DpcStart,
                    Some("dpcStart"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
                this.poll_dpc(window, cx);
                cx.notify();
            }))
            .into_any_element();

        self.card(
            label("dpc.failed.title"),
            None,
            None,
            true,
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .child(label("dpc.failed.desc")),
                )
                .child(div().flex().items_center().child(button)),
        )
    }

    fn dpc_live(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let cfg = thresholds_from_value(&self.data["settings"]["dpcThresholds"]);
        let warning = cfg.warning;
        let critical = cfg.critical;
        let timer_warning = cfg.timer_warning;
        let timer_critical = cfg.timer_critical;
        let interrupt_warning = cfg.interrupt_warning;
        let interrupt_critical = cfg.interrupt_critical;
        let wake_warning = cfg.wake_warning;
        let wake_critical = cfg.wake_critical;

        let warning_input = self.dpc_number_input("warning", warning.round() as u32, window, cx);
        let critical_input = self.dpc_number_input("critical", critical.round() as u32, window, cx);
        let timer_warning_input =
            self.dpc_number_input("timerWarning", timer_warning.round() as u32, window, cx);
        let timer_critical_input =
            self.dpc_number_input("timerCritical", timer_critical.round() as u32, window, cx);
        let interrupt_warning_input = self.dpc_number_input(
            "interruptWarning",
            interrupt_warning.round() as u32,
            window,
            cx,
        );
        let interrupt_critical_input = self.dpc_number_input(
            "interruptCritical",
            interrupt_critical.round() as u32,
            window,
            cx,
        );
        let wake_warning_input =
            self.dpc_number_input("wakeWarning", wake_warning.round() as u32, window, cx);
        let wake_critical_input =
            self.dpc_number_input("wakeCritical", wake_critical.round() as u32, window, cx);

        let unit = label("dpc.unit");
        let group = |name: String,
                     warning: Entity<InputState>,
                     critical: Entity<InputState>|
         -> AnyElement {
            let boxed = |input: &Entity<InputState>| {
                div()
                    .w(px(58.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .px(px(6.))
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(4.))
                    .bg(p.control_face)
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .text_size(theme::font(12.)),
                    )
            };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .mr(px(4.))
                        .text_size(theme::font(12.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("dpc.warning")),
                )
                .child(boxed(&warning))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(unit.clone()),
                )
                .child(
                    div()
                        .ml(px(4.))
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("dpc.critical")),
                )
                .child(boxed(&critical))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(unit.clone()),
                )
                .into_any_element()
        };
        let thresholds = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(18.))
            .gap_y(px(8.))
            .child(group(label("dpc.group.dpc"), warning_input, critical_input))
            .child(group(
                label("dpc.group.timer"),
                timer_warning_input,
                timer_critical_input,
            ))
            .child(group(
                label("dpc.group.interrupt"),
                interrupt_warning_input,
                interrupt_critical_input,
            ))
            .child(group(
                label("dpc.group.wake"),
                wake_warning_input,
                wake_critical_input,
            ));

        let scale = self
            .perf
            .dpc
            .live
            .iter()
            .map(|category| category.max)
            .fold(warning.max(timer_warning).max(interrupt_warning), f64::max)
            .max(1.);
        let eased = self.perf.dpc.eased();
        let thread_dpc_enabled = self.perf.dpc.thread_dpc_enabled;
        let label_col_w = if thread_dpc_enabled { 116. } else { 186. };
        let colors = [p.network, p.accent, p.io, p.cpu];
        let mut bars = div().flex().flex_col().gap(px(10.));
        for (index, bar_color) in colors.into_iter().enumerate() {
            let category = self.perf.dpc.live.get(index);
            let current = self.perf.dpc.live_value(index, eased);
            let max = category.map_or(0., |row| row.max);
            let driver = category.map_or("", |row| row.driver.as_str());
            let threshold = match index {
                0 => interrupt_warning,
                2 => timer_warning,
                _ => warning,
            };
            let fraction = percent(current, scale);
            let marker = percent(threshold, scale);
            let is_threaded = index == 3;
            let mut label_box = div()
                .w(px(label_col_w))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(
                    div()
                        .truncate()
                        .text_size(theme::font(12.))
                        .text_color(bar_color)
                        .child(series_label(index)),
                );
            if is_threaded {
                if !thread_dpc_enabled {
                    label_box =
                        label_box.child(self.state_pill(label("dpc.threadedDisabled"), "muted"));
                } else {
                    label_box = label_box.child(icon("InfoIcon", p.muted).size(px(12.)));
                }
            }
            let row = div()
                .id(format!("dpc-live-row-{index}"))
                .flex()
                .items_center()
                .gap(px(10.))
                .when(is_threaded, |d| {
                    d.tooltip(|window, cx| widgets::tooltip(label("dpc.threadedHint"), window, cx))
                })
                .child(label_box)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(8.))
                        .relative()
                        .rounded(px(4.))
                        .bg(p.control_face)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .rounded(px(4.))
                                .bg(bar_color),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(0.))
                                .left(relative(marker))
                                .h_full()
                                .w(px(1.))
                                .bg(p.danger.opacity(0.7)),
                        ),
                )
                .child(
                    div()
                        .w(px(72.))
                        .flex_shrink_0()
                        .text_right()
                        .font_features(tabular())
                        .text_size(theme::font(12.))
                        .child(format!("{} {}", micros(current), label("dpc.unit"))),
                )
                .child(
                    div()
                        .w(px(86.))
                        .flex_shrink_0()
                        .font_features(tabular())
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(format!("{} {}", label("dpc.live.max"), micros(max))),
                )
                .child(
                    div()
                        .w(px(140.))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(driver.to_owned()),
                );
            bars = bars.child(row);
        }
        let live_card = self.dpc_card(
            label("dpc.live.title"),
            None,
            None,
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(thresholds)
                .child(bars)
                .into_any_element(),
        );
        let wake_card = self.dpc_wake_card(wake_warning, wake_critical);
        let stats = self.dpc_stats_card(window, cx);
        let log = self.dpc_log_card(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(live_card)
            .child(wake_card)
            .child(stats)
            .child(log)
            .into_any_element()
    }

    /// Timer-expiry to wake scheduling latency: a wake-up delay that includes
    /// ISR/DPC blocking and scheduler wait, so it reacts to stutter even when
    /// every individual DPC routine is short.
    fn dpc_wake_card(&self, warning: f64, critical: f64) -> AnyElement {
        let p = self.nav.palette;
        let wake = self.perf.dpc.wake;
        let status = if !wake.available {
            ("muted", label("dpc.wake.status.unavailable"))
        } else if wake.current >= critical {
            ("danger", label("dpc.wake.status.critical"))
        } else if wake.current >= warning {
            ("warn", label("dpc.wake.status.warning"))
        } else {
            ("ok", label("dpc.wake.status.normal"))
        };
        let pill = self.state_pill(status.1, status.0);
        let body = if !wake.available {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("dpc.wake.unavailable"))
                .into_any_element()
        } else {
            let stat = |caption: String, value: String| -> AnyElement {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(86.))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(caption),
                    )
                    .child(
                        div()
                            .font_features(tabular())
                            .text_size(theme::font(13.))
                            .child(value),
                    )
                    .into_any_element()
            };
            let stats = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(18.))
                .gap_y(px(8.))
                .child(stat(
                    label("dpc.wake.current"),
                    format!("{} {}", micros(wake.current), label("dpc.unit")),
                ))
                .child(stat(
                    label("dpc.wake.average"),
                    format!("{} {}", micros(wake.average), label("dpc.unit")),
                ))
                .child(stat(
                    label("dpc.wake.min"),
                    format!("{} {}", micros(wake.min), label("dpc.unit")),
                ))
                .child(stat(
                    label("dpc.wake.max"),
                    format!("{} {}", micros(wake.max), label("dpc.unit")),
                ))
                .child(stat(label("dpc.wake.samples"), wake.samples.to_string()));

            let samples: Vec<f64> = self
                .perf
                .dpc
                .wake_history
                .iter()
                .rev()
                .take(60)
                .rev()
                .copied()
                .collect();
            let scale = wake.max.max(critical).max(1.);
            let mut spark = div()
                .id("dpc-wake-spark")
                .flex()
                .items_end()
                .gap(px(2.))
                .h(px(52.))
                .w_full()
                .rounded(px(4.))
                .bg(p.control_face)
                .px(px(4.))
                .py(px(4.));
            for (index, sample) in samples.iter().enumerate() {
                let color = if *sample >= critical {
                    p.danger
                } else if *sample >= warning {
                    p.io
                } else {
                    p.battery
                };
                let height = (percent(*sample, scale) * 44.0).max(1.0);
                spark = spark.child(
                    div()
                        .id(SharedString::from(format!("dpc-wake-bar-{index}")))
                        .flex_1()
                        .min_w(px(1.))
                        .h(px(height))
                        .rounded(px(1.))
                        .bg(color),
                );
            }
            let legend = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_x(px(14.))
                .gap_y(px(4.))
                .child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(label("dpc.wake.recent")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(div().size(px(8.)).rounded_full().bg(p.io))
                        .child(div().text_size(theme::font(11.)).text_color(p.muted).child(
                            format!(
                                "{} {} {}",
                                label("dpc.warning"),
                                micros(warning),
                                label("dpc.unit")
                            ),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(div().size(px(8.)).rounded_full().bg(p.danger))
                        .child(div().text_size(theme::font(11.)).text_color(p.muted).child(
                            format!(
                                "{} {} {}",
                                label("dpc.critical"),
                                micros(critical),
                                label("dpc.unit")
                            ),
                        )),
                );
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(stats)
                .child(spark)
                .child(legend)
                .child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(label("dpc.wake.hint")),
                )
                .into_any_element()
        };
        self.dpc_card(label("dpc.wake.title"), None, Some(pill), body)
    }

    fn dpc_number_input(
        &mut self,
        key: &'static str,
        value: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.perf.dpc.inputs.get(key).cloned() {
            return input;
        }
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(value.to_string(), window, cx);
            state
        });
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            move |this, input, event, window, cx| match event {
                InputEvent::Change => {
                    let text = input.read(cx).value();
                    let kept: String = text.chars().filter(char::is_ascii_digit).collect();
                    if kept != text.as_ref() {
                        input.update(cx, |state, cx| state.set_value(kept, window, cx));
                    }
                }
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.dpc_commit_thresholds(window, cx);
                }
                _ => {}
            },
        ));
        self.perf.dpc.inputs.insert(key, input.clone());
        input
    }

    fn dpc_filter_input(
        &mut self,
        stats: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let slot = if stats {
            &self.perf.dpc.stats_search
        } else {
            &self.perf.dpc.modules_search
        };
        if let Some(existing) = slot.clone() {
            return existing;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.subscriptions
            .push(cx.subscribe_in(&input, window, move |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        if stats {
            self.perf.dpc.stats_search = Some(input.clone());
        } else {
            self.perf.dpc.modules_search = Some(input.clone());
        }
        input
    }

    fn dpc_commit_thresholds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fallback = thresholds_from_value(&self.data["settings"]["dpcThresholds"]);
        let read = |inputs: &HashMap<&'static str, Entity<InputState>>,
                    key: &'static str,
                    default_val: f64,
                    cx: &App| {
            inputs
                .get(key)
                .and_then(|input| input.read(cx).value().parse::<u32>().ok())
                .map_or(default_val, f64::from)
        };
        let mut thresholds = DpcThresholds {
            warning: read(&self.perf.dpc.inputs, "warning", fallback.warning, cx),
            critical: read(&self.perf.dpc.inputs, "critical", fallback.critical, cx),
            timer_warning: read(
                &self.perf.dpc.inputs,
                "timerWarning",
                fallback.timer_warning,
                cx,
            ),
            timer_critical: read(
                &self.perf.dpc.inputs,
                "timerCritical",
                fallback.timer_critical,
                cx,
            ),
            interrupt_warning: read(
                &self.perf.dpc.inputs,
                "interruptWarning",
                fallback.interrupt_warning,
                cx,
            ),
            interrupt_critical: read(
                &self.perf.dpc.inputs,
                "interruptCritical",
                fallback.interrupt_critical,
                cx,
            ),
            wake_warning: read(
                &self.perf.dpc.inputs,
                "wakeWarning",
                fallback.wake_warning,
                cx,
            ),
            wake_critical: read(
                &self.perf.dpc.inputs,
                "wakeCritical",
                fallback.wake_critical,
                cx,
            ),
        };
        thresholds.normalize();
        let synced = serde_json::to_value(thresholds).unwrap_or(Value::Null);
        self.perf.dpc.sync_threshold_inputs(&synced, window, cx);
        self.request(
            AppCommand::DpcSetThresholds { thresholds },
            Some("dpcThresholds"),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn dpc_card(
        &self,
        title: String,
        note: Option<String>,
        action: Option<AnyElement>,
        body: AnyElement,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .min_w_0()
            .pt(px(14.))
            .px(px(16.))
            .pb(px(16.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(8.))
            .bg(p.layer)
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .mb(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_baseline()
                            .text_size(theme::font(14.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(title)
                            .when_some(note, |d, note| {
                                d.child(
                                    div()
                                        .ml(px(6.))
                                        .text_size(theme::font(12.))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(p.muted)
                                        .child(note),
                                )
                            }),
                    )
                    .child(div().flex_1())
                    .children(action),
            )
            .child(body)
            .into_any_element()
    }

    fn dpc_stats_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let search_input = self.dpc_filter_input(true, window, cx);
        let query = search_input.read(cx).value().to_string();
        let search_box = div()
            .w(px(220.))
            .child(self.text_field(
                &search_input,
                widgets::input(&search_input),
                widgets::Field::Boxed,
                label("dpc.search.drivers").into(),
                true,
                window,
                cx,
            ))
            .into_any_element();

        let sort = self.perf.dpc.stats_sort;
        let mut rows: Vec<&DpcStat> = self
            .perf
            .dpc
            .stats
            .iter()
            .filter(|row| matches_driver_query(&row.driver, &query))
            .collect();
        rows.sort_by(|a, b| {
            let ord = compare_stats(a, b, sort.0);
            if sort.1 { ord } else { ord.reverse() }
        });

        let columns: [(&str, String, Option<f32>, usize, bool); 12] = [
            ("driver", label("dpc.col.driver"), None, 0, false),
            ("eventType", label("dpc.col.type"), Some(84.), 1, false),
            ("offset", label("dpc.col.offset"), Some(82.), 2, true),
            ("current", label("dpc.col.current"), Some(78.), 3, true),
            ("average", label("dpc.col.average"), Some(78.), 4, true),
            ("max", label("dpc.col.max"), Some(78.), 5, true),
            ("routine", label("dpc.col.routine"), Some(136.), 6, false),
            ("base", label("dpc.col.base"), Some(136.), 7, false),
            ("version", label("dpc.col.version"), Some(108.), 8, false),
            ("warnings", label("dpc.col.warnings"), Some(64.), 9, true),
            ("criticals", label("dpc.col.criticals"), Some(64.), 10, true),
            ("total", label("dpc.col.total"), Some(72.), 11, true),
        ];

        let mut header = div()
            .flex()
            .items_center()
            .h(px(26.))
            .pr(px(scrollbar::SIZE))
            .border_b_1()
            .border_color(p.stroke);
        for (key, title, width, column, right) in columns {
            let active = sort.0 == column;
            let direction = sort.1;
            let title = format!(
                "{title}{}",
                if active {
                    if direction { " ↑" } else { " ↓" }
                } else {
                    ""
                }
            );
            let button = div()
                .id(SharedString::from(format!("dpc-stat-{key}")))
                .h_full()
                .flex()
                .items_center()
                .px(px(6.))
                .cursor_pointer()
                .when_some(width, |d, width| d.w(px(width)).flex_shrink_0())
                .when(width.is_none(), |d| d.flex_1().min_w_0())
                .when(right, |d| d.justify_end())
                .truncate()
                .text_size(theme::font(12.))
                .text_color(if active { p.ink } else { p.muted })
                .child(title);
            header = header.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.perf.dpc.stats_sort = if this.perf.dpc.stats_sort.0 == column {
                    (column, !this.perf.dpc.stats_sort.1)
                } else {
                    (column, !right)
                };
                cx.notify();
            })));
        }

        let mut body = div().flex().flex_col();
        if rows.is_empty() {
            body = body.child(
                div()
                    .py(px(18.))
                    .flex()
                    .justify_center()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("dpc.empty")),
            );
        }
        for (index, row) in rows.iter().enumerate() {
            let values = [
                fill_cell(row.driver.clone(), false, p.ink),
                cell(row.event_type.clone(), 84., false, false, p.muted),
                cell(format!("0x{:X}", row.offset), 82., true, true, p.muted),
                cell(micros(row.current), 78., true, true, p.ink),
                cell(micros(row.average), 78., true, true, p.muted),
                cell(micros(row.max), 78., true, true, p.heat),
                cell(row.routine.clone(), 136., false, true, p.muted),
                cell(row.base.clone(), 136., false, true, p.muted),
                cell(row.version.clone(), 108., false, false, p.muted),
                cell(row.warnings.to_string(), 64., true, true, p.io),
                cell(row.criticals.to_string(), 64., true, true, p.danger),
                cell(row.total.to_string(), 72., true, true, p.muted),
            ];
            body = body.child(
                div()
                    .id(SharedString::from(format!("dpc-stat-row-{index}")))
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.5))
                    .hover(move |style| style.bg(p.hover))
                    .children(values),
            );
        }

        let scroll_area = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("dpc-stats")
                    .track_scroll(&self.perf.dpc.stats_scroll)
                    .overflow_y_scroll()
                    .pr(px(scrollbar::SIZE))
                    .max_h(px(320.))
                    .child(body),
            )
            .child(scrollbar::scrollbar(
                "dpc-stats-scrollbar",
                &self.perf.dpc.stats_scroll,
                p.dark,
            ));

        self.dpc_card(
            label("dpc.stats.title"),
            Some(label("dpc.stats.hint")),
            Some(search_box),
            div()
                .flex()
                .flex_col()
                .child(header)
                .child(scroll_area)
                .into_any_element(),
        )
    }

    fn dpc_log_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let sort = self.perf.dpc.log_sort;
        let mut rows: Vec<&DpcEvent> = self.perf.dpc.log.iter().collect();
        rows.sort_by(|a, b| {
            let ord = compare_events(a, b, sort.0);
            if sort.1 { ord } else { ord.reverse() }
        });
        let row_count = rows.len();

        let columns: [(&str, String, Option<f32>, usize, bool); 9] = [
            ("at", label("dpc.col.time"), Some(100.), 0, false),
            ("driver", label("dpc.col.driver"), None, 1, false),
            ("eventType", label("dpc.col.type"), Some(84.), 2, false),
            ("offset", label("dpc.col.offset"), Some(82.), 3, true),
            ("duration", label("dpc.col.duration"), Some(92.), 4, true),
            ("routine", label("dpc.col.routine"), Some(136.), 5, false),
            ("base", label("dpc.col.base"), Some(136.), 6, false),
            ("version", label("dpc.col.version"), Some(100.), 7, false),
            ("cpu", label("dpc.col.cpu"), Some(54.), 8, true),
        ];

        let mut header = div()
            .flex()
            .items_center()
            .h(px(26.))
            .pr(px(scrollbar::SIZE))
            .border_b_1()
            .border_color(p.stroke);
        for (key, title, width, column, right) in columns {
            let active = sort.0 == column;
            let direction = sort.1;
            let title = format!(
                "{title}{}",
                if active {
                    if direction { " ↑" } else { " ↓" }
                } else {
                    ""
                }
            );
            let button = div()
                .id(SharedString::from(format!("dpc-log-{key}")))
                .h_full()
                .flex()
                .items_center()
                .px(px(6.))
                .cursor_pointer()
                .when_some(width, |d, width| d.w(px(width)).flex_shrink_0())
                .when(width.is_none(), |d| d.flex_1().min_w_0())
                .when(right, |d| d.justify_end())
                .truncate()
                .text_size(theme::font(12.))
                .text_color(if active { p.ink } else { p.muted })
                .child(title);
            header = header.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.perf.dpc.log_sort = if this.perf.dpc.log_sort.0 == column {
                    (column, !this.perf.dpc.log_sort.1)
                } else {
                    (column, !right)
                };
                cx.notify();
            })));
        }

        let mut body = div().flex().flex_col();
        if rows.is_empty() {
            body = body.child(
                div()
                    .py(px(18.))
                    .flex()
                    .justify_center()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("dpc.log.empty")),
            );
        }
        for (index, row) in rows.iter().enumerate() {
            let values = [
                cell(time_of_day(row.at), 100., false, true, p.muted),
                fill_cell(row.driver.clone(), false, p.ink),
                cell(row.event_type.clone(), 84., false, false, p.muted),
                cell(format!("0x{:X}", row.offset), 82., true, true, p.muted),
                cell(micros(row.duration), 92., true, true, p.heat),
                cell(row.routine.clone(), 136., false, true, p.muted),
                cell(row.base.clone(), 136., false, true, p.muted),
                cell(row.version.clone(), 100., false, false, p.muted),
                cell(row.cpu.to_string(), 54., true, true, p.muted),
            ];
            body = body.child(
                div()
                    .id(SharedString::from(format!("dpc-log-row-{index}")))
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.5))
                    .hover(move |style| style.bg(p.hover))
                    .children(values),
            );
        }

        let scroll_area = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("dpc-log")
                    .track_scroll(&self.perf.dpc.log_scroll)
                    .overflow_y_scroll()
                    .pr(px(scrollbar::SIZE))
                    .max_h(px(260.))
                    .child(body),
            )
            .child(scrollbar::scrollbar(
                "dpc-log-scrollbar",
                &self.perf.dpc.log_scroll,
                p.dark,
            ));

        let clear = self
            .btn_small("dpc-log-clear", label("dpc.log.clear"), None, Tone::Plain)
            .on_click(cx.listener(|this, _, window, cx| {
                this.perf.dpc.log.clear();
                this.request(
                    AppCommand::DpcClear,
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            }))
            .into_any_element();

        self.dpc_card(
            label("dpc.log.title"),
            Some(tr!("dpc.log.count", count = row_count)),
            Some(clear),
            div()
                .flex()
                .flex_col()
                .child(header)
                .child(scroll_area)
                .into_any_element(),
        )
    }

    fn dpc_modules_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let search_input = self.dpc_filter_input(false, window, cx);
        let query = search_input.read(cx).value().to_string();
        let search_box = div()
            .w(px(220.))
            .child(self.text_field(
                &search_input,
                widgets::input(&search_input),
                widgets::Field::Boxed,
                label("dpc.search.drivers").into(),
                true,
                window,
                cx,
            ))
            .into_any_element();

        let sort = self.perf.dpc.modules_sort;
        let mut rows: Vec<&DpcModule> = self
            .perf
            .dpc
            .modules
            .iter()
            .filter(|row| matches_driver_query(&row.name, &query))
            .collect();
        rows.sort_by(|a, b| {
            let ord = compare_modules(a, b, sort.0);
            if sort.1 { ord } else { ord.reverse() }
        });
        let row_count = rows.len();

        let columns: [(&str, String, Option<f32>, usize, bool); 5] = [
            ("name", label("dpc.col.module"), None, 0, false),
            ("base", label("dpc.col.base"), Some(150.), 1, false),
            ("size", label("dpc.col.size"), Some(96.), 2, true),
            ("version", label("dpc.col.version"), Some(180.), 3, false),
            (
                "imageLoad",
                label("dpc.col.imageLoad"),
                Some(136.),
                4,
                false,
            ),
        ];

        let mut header = div()
            .flex()
            .items_center()
            .h(px(26.))
            .pr(px(scrollbar::SIZE))
            .border_b_1()
            .border_color(p.stroke);
        for (key, title, width, column, right) in columns {
            let active = sort.0 == column;
            let direction = sort.1;
            let title = format!(
                "{title}{}",
                if active {
                    if direction { " ↑" } else { " ↓" }
                } else {
                    ""
                }
            );
            let button = div()
                .id(SharedString::from(format!("dpc-module-{key}")))
                .h_full()
                .flex()
                .items_center()
                .px(px(6.))
                .cursor_pointer()
                .when_some(width, |d, width| d.w(px(width)).flex_shrink_0())
                .when(width.is_none(), |d| d.flex_1().min_w_0())
                .when(right, |d| d.justify_end())
                .truncate()
                .text_size(theme::font(12.))
                .text_color(if active { p.ink } else { p.muted })
                .child(title);
            header = header.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.perf.dpc.modules_sort = if this.perf.dpc.modules_sort.0 == column {
                    (column, !this.perf.dpc.modules_sort.1)
                } else {
                    (column, !right)
                };
                cx.notify();
            })));
        }

        let mut body = div().flex().flex_col();
        if rows.is_empty() {
            body = body.child(
                div()
                    .py(px(18.))
                    .flex()
                    .justify_center()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("dpc.modules.empty")),
            );
        }
        for (index, row) in rows.iter().enumerate() {
            let values = [
                fill_cell(row.name.clone(), false, p.ink),
                cell(row.base.clone(), 150., false, true, p.muted),
                cell(
                    theme::bytes(f64::from(row.size), false),
                    96.,
                    true,
                    true,
                    p.muted,
                ),
                cell(row.version.clone(), 180., false, false, p.muted),
                cell(
                    if row.image_load {
                        label("dpc.yes")
                    } else {
                        label("dpc.no")
                    },
                    136.,
                    false,
                    false,
                    p.muted,
                ),
            ];
            body = body.child(
                div()
                    .id(SharedString::from(format!("dpc-module-row-{index}")))
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.5))
                    .hover(move |style| style.bg(p.hover))
                    .children(values),
            );
        }

        let scroll_area = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("dpc-modules")
                    .track_scroll(&self.perf.dpc.modules_scroll)
                    .overflow_y_scroll()
                    .pr(px(scrollbar::SIZE))
                    .max_h(px(560.))
                    .child(body),
            )
            .child(scrollbar::scrollbar(
                "dpc-modules-scrollbar",
                &self.perf.dpc.modules_scroll,
                p.dark,
            ));

        self.dpc_card(
            label("dpc.modules.title"),
            Some(tr!("dpc.modules.count", count = row_count)),
            Some(search_box),
            div()
                .flex()
                .flex_col()
                .child(header)
                .child(scroll_area)
                .into_any_element(),
        )
    }

    fn dpc_history(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let cfg = thresholds_from_value(&self.data["settings"]["dpcThresholds"]);
        let warning = cfg.warning;
        let critical = cfg.critical;
        let current_range = self.perf.dpc.range;
        let ranges = self.segments(
            "dpc-range",
            RANGES
                .iter()
                .map(|seconds| {
                    (
                        range_label(*seconds),
                        None,
                        FrontendAction::DpcTab(format!("range:{seconds}")),
                        range_active(current_range, *seconds),
                    )
                })
                .collect(),
            cx,
        );

        let data = {
            let history = &self.perf.dpc.history;
            let take = current_range.min(history.len());
            history
                .iter()
                .skip(history.len() - take)
                .copied()
                .collect::<Vec<_>>()
        };
        let wake_data = {
            let history = &self.perf.dpc.wake_history;
            let take = current_range.min(history.len());
            history
                .iter()
                .skip(history.len() - take)
                .copied()
                .collect::<Vec<_>>()
        };
        let wake_warning = cfg.wake_warning;
        let peak = data
            .iter()
            .flat_map(|sample| sample.iter())
            .chain(wake_data.iter())
            .fold(0f64, |peak, value| peak.max(*value));
        let top = nice_ceiling(peak.max(warning).max(wake_warning).max(1.));
        let sample_count = data.len();
        let wake_count = wake_data.len();
        let span = (current_range.saturating_sub(1)).max(1) as f32;
        let glide = 1. - self.perf.dpc.curve_eased();
        let colors = [p.network, p.accent, p.io, p.cpu];
        let wake_color = p.battery;
        let chart = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let size = bounds.size;
                let width = f32::from(size.width);
                let height = f32::from(size.height);
                let grid = p.stroke.opacity(0.5);
                for step in 0..=4 {
                    let y = px(height * step as f32 / 4.);
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(point(bounds.left(), bounds.top() + y));
                    path.line_to(point(bounds.right(), bounds.top() + y));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, grid);
                    }
                }
                let mut line = |value: f64, color: Hsla| {
                    if value > top {
                        return;
                    }
                    let y = height * (1.0 - value / top) as f32;
                    let y = px(y.clamp(0., height));
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(point(bounds.left(), bounds.top() + y));
                    path.line_to(point(bounds.right(), bounds.top() + y));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                };
                line(warning, p.io.opacity(0.65));
                line(critical, p.danger.opacity(0.65));
                if sample_count < 2 && wake_count < 2 {
                    return;
                }
                let per_sample = width / span;
                let smooth = per_sample > 3.;
                for (index, color) in colors.iter().enumerate() {
                    let points = data
                        .iter()
                        .enumerate()
                        .map(|(position, sample)| (position as f64, sample[index].clamp(0., top)))
                        .collect::<Vec<_>>();
                    let points = if smooth {
                        crate::frontend::charts::smooth_run(&points)
                    } else {
                        points
                    };
                    let mut path = PathBuilder::stroke(px(1.5));
                    for (position, (at, value)) in points.iter().enumerate() {
                        let right_offset = (sample_count.saturating_sub(1) as f32 - *at as f32
                            + glide)
                            * per_sample;
                        let x = (width - right_offset).clamp(0., width);
                        let y = height * (1.0 - *value as f32 / top as f32);
                        let pt = point(bounds.left() + px(x), bounds.top() + px(y));
                        if position == 0 {
                            path.move_to(pt);
                        } else {
                            path.line_to(pt);
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, *color);
                    }
                }
                if !wake_data.is_empty() {
                    let points = wake_data
                        .iter()
                        .enumerate()
                        .map(|(position, value)| (position as f64, value.clamp(0., top)))
                        .collect::<Vec<_>>();
                    let points = if smooth {
                        crate::frontend::charts::smooth_run(&points)
                    } else {
                        points
                    };
                    let mut path = PathBuilder::stroke(px(1.5));
                    for (position, (at, value)) in points.iter().enumerate() {
                        let right_offset =
                            (wake_count.saturating_sub(1) as f32 - *at as f32 + glide) * per_sample;
                        let x = (width - right_offset).clamp(0., width);
                        let y = height * (1.0 - *value as f32 / top as f32);
                        let pt = point(bounds.left() + px(x), bounds.top() + px(y));
                        if position == 0 {
                            path.move_to(pt);
                        } else {
                            path.line_to(pt);
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, wake_color);
                    }
                }
            },
        )
        .size_full();

        let y_labels = div()
            .w(px(60.))
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .pr(px(6.))
            .children((0..=4).rev().map(|step| {
                let value = top * step as f64 / 4.;
                div()
                    .font_features(tabular())
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(format!("{} {}", micros(value), label("dpc.unit")))
                    .into_any_element()
            }));
        let plot = div()
            .flex_1()
            .min_w_0()
            .h(px(300.))
            .flex()
            .child(y_labels)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(chart),
            );
        let ago = match current_range {
            60 => label("dpc.history.ago.1"),
            900 => label("dpc.history.ago.15"),
            _ => label("dpc.history.ago.5"),
        };
        let axis = div()
            .flex()
            .mt(px(6.))
            .pl(px(60.))
            .text_size(theme::font(11.))
            .text_color(p.faint)
            .child(ago)
            .child(div().flex_1())
            .child(label("dpc.history.now"));
        let legend = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .mt(px(10.))
            .children((0..CATEGORIES).map(|index| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(10.)).h(px(2.)).bg(colors[index]))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(series_label(index)),
                    )
                    .into_any_element()
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(10.)).h(px(2.)).bg(wake_color))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(label("dpc.series.wake")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(10.)).h(px(1.)).bg(p.danger.opacity(0.65)))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(label("dpc.history.thresholds")),
                    ),
            );
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(12.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("dpc.history.range")),
            )
            .child(ranges)
            .child(div().flex_1())
            .child(
                div()
                    .font_features(tabular())
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(format!(
                        "{} {} {}",
                        label("dpc.history.peak"),
                        micros(peak),
                        label("dpc.unit")
                    )),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.card(label("dpc.history.title"), None, None, false, controls))
            .child(
                self.card(
                    label("dpc.history.chart"),
                    None,
                    None,
                    false,
                    div()
                        .flex()
                        .flex_col()
                        .child(plot)
                        .child(axis)
                        .child(legend),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DpcLive, DpcPage, DpcPoll, DpcSessionState, DpcStat, RANGES, compare_stats,
        matches_driver_query, range_active,
    };
    use argus_core::dpc::DpcSnapshot;

    #[test]
    fn stats_offset_column_sorts_numerically_instead_of_lexicographically() {
        let stat = |offset: u64| DpcStat {
            driver: "nvlddmkm.sys".into(),
            event_type: "DPC".into(),
            offset,
            current: 10.0,
            average: 10.0,
            max: 20.0,
            routine: "0000000000000000".into(),
            base: "0000000000000000".into(),
            version: "1.0".into(),
            warnings: 0,
            criticals: 0,
            total: 1,
        };
        let mut rows = [stat(0x100), stat(0x9), stat(0x20)];
        rows.sort_by(|a, b| compare_stats(a, b, 2));
        assert_eq!(rows.map(|r| r.offset), [0x9, 0x20, 0x100]);
    }

    #[test]
    fn live_ingest_tracks_all_four_categories_including_threaded_dpc() {
        let mut page = DpcPage::default();
        let mut snapshot = DpcSnapshot::empty();
        snapshot.warmup = false;
        snapshot.live = vec![
            DpcLive {
                kind: "Interrupt".into(),
                current: 12.5,
                max: 20.0,
                driver: "acpi.sys".into(),
            },
            DpcLive {
                kind: "DPC".into(),
                current: 45.0,
                max: 90.0,
                driver: "ndis.sys".into(),
            },
            DpcLive {
                kind: "TimerDPC".into(),
                current: 18.0,
                max: 30.0,
                driver: "ntoskrnl.exe".into(),
            },
            DpcLive {
                kind: "ThreadedDPC".into(),
                current: 64.0,
                max: 120.0,
                driver: "dxgkrnl.sys".into(),
            },
        ];
        page.ingest(DpcPoll {
            state: DpcSessionState::Running,
            snapshot,
        });
        assert!(!page.warmup);
        assert_eq!(page.shown, [12.5, 45.0, 18.0, 64.0]);
        assert_eq!(page.live_value(3, 1.0), 64.0);
    }

    #[test]
    fn history_range_selector_matches_seconds_directly() {
        for chosen in RANGES {
            let active: Vec<usize> = RANGES
                .into_iter()
                .filter(|seconds| range_active(chosen, *seconds))
                .collect();
            assert_eq!(active, vec![chosen]);
        }
    }

    #[test]
    fn driver_query_filters_case_insensitively() {
        assert!(matches_driver_query("nvlddmkm.sys", "  NVLDD "));
        assert!(matches_driver_query("Wdf01000.sys", ""));
        assert!(!matches_driver_query("ntoskrnl.exe", "dxgkrnl"));
    }
}
