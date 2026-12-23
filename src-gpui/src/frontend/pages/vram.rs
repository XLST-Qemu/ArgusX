//! VRAM page: adapter memory budget (discrete dedicated or UMA unified pool),
//! health diagnosis, and per-process GPU memory & engine usage with safe actions.
use super::*;
use std::collections::{HashMap, HashSet, VecDeque};

use argus_view_logic::vram::{
    DEFAULT_ALERT_PERCENT, MIB_BYTES, VramBreakdown, alert_cleared, alert_triggered,
    compute_breakdown, compute_vram_summary, is_leaker, is_protected_process,
    is_release_candidate, match_process_for_adapter, sum_process_vram,
};
use gpui_kit::StatefulInteractiveElement;

/// Figures that keep their width (`tnum`) across live samples.
fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// One sampled adapter usage for the in-page trend.
#[derive(Clone, Debug)]
pub(in crate::frontend) struct VramSample {
    pub adapter: String,
    pub timestamp: i64,
    pub used: u64,
    pub process: u64,
    pub top: Option<String>,
    pub top_bytes: u64,
}

/// Result of a finished safe release, reported on the next sample.
pub(in crate::frontend) struct ReleaseReport {
    pub before_used: u64,
    pub adapter: String,
    pub requested: usize,
    pub reclaimed: u64,
}

/// Progress of a safe release run.
pub(in crate::frontend) struct ReleaseState {
    pub before_used: u64,
    pub adapter: String,
    pub requested: usize,
    pub done: usize,
    pub reclaimed: u64,
}

/// View state for the VRAM page.
pub(in crate::frontend) struct VramPage {
    pub adapter: Option<String>,
    /// `(column_index, ascending)` — column `4` is Total VRAM (descending by default).
    pub sort: (usize, bool),
    pub page_scroll: ScrollHandle,
    pub scroll: ScrollHandle,
    /// Recent adapter usage samples (all adapters, filtered when drawn).
    pub trend: VecDeque<VramSample>,
    /// Recent per-process VRAM samples keyed by `(pid, create_time)`.
    pub process_trend: HashMap<(u32, i64), VecDeque<(i64, u64)>>,
    /// Highest VRAM seen per process.
    pub process_peak: HashMap<(u32, i64), u64>,
    /// Whether per-process trend columns show (off by default).
    pub show_process_trend: bool,
    /// In-page trend window in minutes (1, 5 or 15).
    pub trend_minutes: u32,
    /// Pressure alert threshold in percent; 0 turns alerts off.
    pub alert_threshold: u32,
    /// Whether the current high-usage episode already alerted.
    pub alert_fired: bool,
    pub release: Option<ReleaseState>,
    pub release_report: Option<ReleaseReport>,
    pub featured_peak: HashMap<String, u64>,
    /// Adapter that the per-process history belongs to.
    pub history_adapter: Option<String>,
}

impl Default for VramPage {
    fn default() -> Self {
        Self {
            adapter: None,
            sort: (4, false),
            page_scroll: ScrollHandle::new(),
            scroll: ScrollHandle::new(),
            trend: VecDeque::new(),
            process_trend: HashMap::new(),
            process_peak: HashMap::new(),
            show_process_trend: false,
            trend_minutes: 5,
            alert_threshold: DEFAULT_ALERT_PERCENT,
            alert_fired: false,
            release: None,
            release_report: None,
            featured_peak: HashMap::new(),
            history_adapter: None,
        }
    }
}

/// The top processes by VRAM on one adapter, as `name size, ...`.
fn top_vram_text(snapshot: &argus_core::Snapshot, adapter: &str, limit: usize) -> String {
    let mut rows: Vec<(String, u64)> = snapshot
        .processes
        .iter()
        .filter_map(|process| {
            let entry = match_process_for_adapter(process, adapter, "")?;
            (entry.total > 0).then(|| (process.name.to_string(), entry.total))
        })
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    rows.truncate(limit);
    if rows.is_empty() {
        return "—".to_owned();
    }
    rows.iter()
        .map(|(name, bytes)| format!("{name} {}", theme::bytes(*bytes as f64, false)))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Desktop {
    pub(in crate::frontend) fn vram_view(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(snapshot) = self.snapshot.clone() else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(tr!("shell.loadingProcesses"))
                .into_any_element();
        };
        let gpus = &snapshot.hardware.gpus;
        if gpus.is_empty() {
            return div()
                .size_full()
                .min_h_0()
                .px(px(16.))
                .py(px(16.))
                .child(
                    self.card(
                        label("vram.title"),
                        None,
                        None,
                        false,
                        div()
                            .py(px(20.))
                            .flex()
                            .justify_center()
                            .text_size(theme::font(13.))
                            .text_color(p.muted)
                            .child(label("vram.none")),
                    ),
                )
                .into_any_element();
        }

        let selected = self
            .perf
            .vram
            .adapter
            .as_ref()
            .and_then(|id| gpus.iter().position(|gpu| &gpu.info.id == id))
            .unwrap_or_else(|| {
                // Prefer the discrete adapter with the largest dedicated VRAM budget.
                gpus.iter()
                    .enumerate()
                    .max_by_key(|(_, gpu)| (gpu.info.dedicated_total, gpu.info.shared_total))
                    .map_or(0, |(index, _)| index)
            });

        let gpu = &gpus[selected];
        let info = &gpu.info;
        let adapter_id = info.id.clone();
        let adapter_name = info.name.clone();
        let driver = info.driver_version.clone().unwrap_or_default();
        let summary = compute_vram_summary(
            info.dedicated_total,
            info.shared_total,
            gpu.dedicated_used,
            gpu.shared_used,
        );
        let (process_dedicated, process_shared) =
            sum_process_vram(snapshot.processes.iter(), &adapter_id);
        let breakdown = compute_breakdown(
            info.dedicated_total,
            info.shared_total,
            gpu.dedicated_used,
            gpu.shared_used,
            process_dedicated,
            process_shared,
        );
        let stamp = time_of_day(snapshot.timestamp);

        let mut header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_wrap()
            .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(p.network))
            .child(
                div()
                    .font_family(theme::display_font(cx))
                    .text_size(theme::font_dimension("pageTitleSize"))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("vram.title")),
            )
            .child(div().w(px(1.)).h(px(14.)).bg(p.stroke))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(adapter_name),
            );
        if !driver.is_empty() {
            header = header.child(div().w(px(1.)).h(px(14.)).bg(p.stroke)).child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(format!("{} {driver}", label("vram.driver"))),
            );
        }
        header = header.child(div().flex_1());
        if gpus.len() > 1 {
            let ids: Vec<String> = gpus.iter().map(|g| g.info.id.clone()).collect();
            let names: Vec<String> = gpus.iter().map(|g| g.info.name.clone()).collect();
            header = header.child(self.select(
                "vram-adapter",
                label("vram.adapter"),
                names,
                Some(selected),
                false,
                move |this, index, _, cx| {
                    if let Some(id) = ids.get(index) {
                        this.perf.vram.adapter = Some(id.clone());
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        header = header
            .child(
                self.btn_small(
                    "vram-release",
                    label("vram.release.button"),
                    Some("SparkleIcon"),
                    widgets::Tone::Plain,
                )
                .tooltip(|window, cx| widgets::tooltip(label("vram.release.tip"), window, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.act(FrontendAction::VramRelease, window, cx);
                })),
            )
            .child(
                self.btn_small(
                    "vram-view-history",
                    label("vram.viewHistory"),
                    Some("HistoryIcon"),
                    widgets::Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_vram_history(window, cx);
                })),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .font_features(tabular())
                    .child(format!("{} : {stamp}", label("vram.updated"))),
            );

        let health_color = match summary.health {
            0 => p.network,
            1 => p.io,
            _ => p.danger,
        };
        let system_title = if summary.unified {
            label("vram.system.unifiedTitle")
        } else {
            label("vram.system.title")
        };
        let usage = self.card(
            system_title,
            None,
            None,
            false,
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(theme::font(24.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .font_features(tabular())
                                .child(theme::bytes(summary.used as f64, false)),
                        )
                        .child(
                            div()
                                .text_size(theme::font(14.))
                                .text_color(p.muted)
                                .font_features(tabular())
                                .child(format!("/ {}", theme::bytes(summary.total as f64, false))),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.faint)
                                .child(label("vram.total")),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(theme::font(20.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .font_features(tabular())
                                .text_color(health_color)
                                .child(format!("{:.1} %", summary.percent)),
                        ),
                )
                .child(self.breakdown_bar(&breakdown, summary.unified))
                .child(self.breakdown_legend(&breakdown, summary.unified))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(28.))
                        .child(self.vram_stat("vram.used", summary.dedicated_used, p.ink))
                        .child(self.vram_stat("vram.shared", summary.shared_used, p.ink))
                        .child(self.vram_stat("vram.available", summary.available, p.network)),
                ),
        );

        let alert_threshold = self.perf.vram.alert_threshold;
        let alert_options = vec![
            label("vram.alert.off"),
            "80%".to_owned(),
            "85%".to_owned(),
            "90%".to_owned(),
            "95%".to_owned(),
        ];
        let alert_selected = match alert_threshold {
            0 => Some(0),
            80 => Some(1),
            85 => Some(2),
            90 => Some(3),
            95 => Some(4),
            _ => None,
        };
        let alert_select = self.select(
            "vram-alert-threshold",
            label("vram.alert.label"),
            alert_options,
            alert_selected,
            false,
            |this, index, _, cx| {
                let value = match index {
                    0 => 0,
                    1 => 80,
                    2 => 85,
                    3 => 90,
                    _ => 95,
                };
                this.perf.vram.alert_threshold = value;
                this.perf.vram.alert_fired = false;
                this.prefs.set("vramAlertPercent", &value);
                cx.notify();
            },
            cx,
        );
        let mut diagnosis_body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.))
                            .text_size(theme::font(13.))
                            .text_color(health_color)
                            .child(label(health_message(summary.health))),
                    )
                    .child(alert_select),
            );
        if alert_triggered(summary.percent, alert_threshold) {
            let top = top_vram_text(&snapshot, &adapter_id, 3);
            diagnosis_body = diagnosis_body.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(p.danger.opacity(0.12))
                    .text_size(theme::font(12.))
                    .text_color(p.danger)
                    .child(tr!(
                        "vram.alert.banner",
                        percent = format!("{:.0}", summary.percent),
                        threshold = alert_threshold,
                        top = top
                    )),
            );
        }
        let diagnosis = self.card(
            label("vram.diagnosis.title"),
            None,
            None,
            alert_triggered(summary.percent, alert_threshold),
            diagnosis_body,
        );

        let trend = self.vram_trend_card(&snapshot, &adapter_id, summary.total, cx);
        let featured = self.vram_featured_card(&snapshot, &adapter_id);
        let processes = self.vram_processes(&snapshot, &adapter_id, cx);

        div()
            .relative()
            .size_full()
            .flex_1()
            .min_h_0()
            .bg(p.background)
            .child(
                div()
                    .id("vram-content")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.perf.vram.page_scroll)
                    .pr(px(scrollbar::SIZE))
                    .child(
                        div()
                            .w_full()
                            .px(px(16.))
                            .py(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(header)
                            .child(usage)
                            .child(trend)
                            .child(featured)
                            .child(diagnosis)
                            .child(processes),
                    ),
            )
            .child(scrollbar::scrollbar(
                "vram-page-scrollbar",
                &self.perf.vram.page_scroll,
                p.dark,
            ))
            .into_any_element()
    }

    fn vram_stat(&self, key: &str, bytes: u64, color: Hsla) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_baseline()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(key)),
            )
            .child(
                div()
                    .text_size(theme::font(13.))
                    .font_features(tabular())
                    .text_color(color)
                    .child(theme::bytes(bytes as f64, false)),
            )
            .into_any_element()
    }

    fn vram_processes(
        &mut self,
        snapshot: &argus_core::Snapshot,
        adapter: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let query_lower = self.process.query.trim().to_lowercase();
        let own_pid = std::process::id();
        let desktop_shell = self.data.get("desktopShell").and_then(|shell| {
            let pid = shell["pid"].as_u64()? as u32;
            let ct = shell["createTime"].as_i64()?;
            Some((pid, ct))
        });

        let mut rows: Vec<_> = snapshot
            .processes
            .iter()
            .filter_map(|process| match_process_for_adapter(process, adapter, &query_lower))
            .collect();

        let sort = self.perf.vram.sort;
        let show_trend = self.perf.vram.show_process_trend;
        let peaks = &self.perf.vram.process_peak;
        rows.sort_by(|a, b| {
            let order = match sort.0 {
                0 => a
                    .base_name
                    .cmp(&b.base_name)
                    .then_with(|| a.process.pid.cmp(&b.process.pid)),
                1 => a.process.pid.cmp(&b.process.pid),
                2 => a.dedicated.cmp(&b.dedicated),
                3 => a.shared.cmp(&b.shared),
                4 => a.total.cmp(&b.total),
                6 => {
                    let peak = |entry: &argus_view_logic::vram::VramProcessEntry<'_>| {
                        peaks
                            .get(&(entry.process.pid, entry.process.create_time.0))
                            .copied()
                            .unwrap_or(0)
                    };
                    peak(a).cmp(&peak(b))
                }
                _ => a.util.total_cmp(&b.util),
            };
            if sort.1 { order } else { order.reverse() }
        });

        let wanted = rows.len();
        let header_cell = |title: &str, width: Option<f32>, right: bool, column: usize| {
            let active = sort.0 == column;
            let direction = sort.1;
            let text = format!(
                "{}{}",
                label(title),
                if active {
                    if direction { " ↑" } else { " ↓" }
                } else {
                    ""
                }
            );
            div()
                .id(SharedString::from(format!("vram-head-{column}")))
                .h_full()
                .flex()
                .items_center()
                .when(right, |d| d.justify_end().text_right())
                .px(px(6.))
                .when_some(width, |d, width| d.w(px(width)).flex_shrink_0())
                .when(width.is_none(), |d| d.flex_1().min_w_0())
                .text_size(theme::font(12.))
                .text_color(if active { p.ink } else { p.muted })
                .cursor_pointer()
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.perf.vram.sort = if this.perf.vram.sort.0 == column {
                        (column, !this.perf.vram.sort.1)
                    } else {
                        // Default ascending for Name/PID, descending for numeric metrics.
                        (column, matches!(column, 0 | 1))
                    };
                    cx.notify();
                }))
        };

        let mut header = div()
            .flex()
            .items_center()
            .h(px(28.))
            .pr(px(scrollbar::SIZE))
            .border_b_1()
            .border_color(p.stroke)
            .child(header_cell("vram.col.process", None, false, 0))
            .child(header_cell("vram.col.pid", Some(84.), true, 1))
            .child(header_cell("vram.col.dedicated", Some(110.), true, 2))
            .child(header_cell("vram.col.shared", Some(104.), true, 3))
            .child(header_cell("vram.col.total", Some(110.), true, 4))
            .child(header_cell("vram.col.gpu", Some(140.), true, 5));
        if show_trend {
            header = header
                .child(
                    div()
                        .w(px(84.))
                        .flex_shrink_0()
                        .px(px(6.))
                        .text_right()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("vram.col.trend")),
                )
                .child(header_cell("vram.col.peak", Some(92.), true, 6));
        }
        header = header.child(div().w(px(34.)).flex_shrink_0());

        let mut body = div().flex().flex_col();
        if rows.is_empty() {
            body = body.child(
                div()
                    .py(px(18.))
                    .flex()
                    .justify_center()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("vram.empty")),
            );
        }

        for (index, entry) in rows.iter().enumerate() {
            let process = entry.process;
            let leaker = is_leaker(&entry.base_name);
            let protected = is_protected_process(
                process.pid,
                process.create_time.0,
                &entry.base_name,
                own_pid,
                desktop_shell,
            );
            let identity_ready = process.create_time.0 >= 0;
            let can_end = !protected && identity_ready;
            let pid = process.pid;
            let create_time = process.create_time.0;
            let proc_name = process.name.to_string();
            let proc_path = process.path.as_deref().map(str::to_owned);
            let member_json = serde_json::to_value(process).unwrap_or(Value::Null);

            let mut name_cell = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .child(self.process_icon(Some(process), 16., cx))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::font(12.))
                        .text_color(if protected { p.muted } else { p.ink })
                        .child(proc_name.clone()),
                );
            if leaker {
                name_cell = name_cell.child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.io)
                        .child("⚠"),
                );
            }
            if let Some(tip) = hw_accel_tip(&entry.base_name) {
                let mark = div()
                    .id(SharedString::from(format!("vram-tip-{index}")))
                    .flex()
                    .items_center()
                    .child(icon("InfoIcon", p.accent).size(px(12.)));
                let mark = mark.tooltip(move |window, cx| widgets::tooltip(label(tip), window, cx));
                name_cell = name_cell.child(mark);
            }

            let end_args = json!({
                "members": [member_json],
                "name": proc_name,
            });
            let end_button_args = end_args.clone();
            let featured_name = process.name.to_string();

            let kill = if !can_end {
                div().w(px(34.)).flex_shrink_0().into_any_element()
            } else {
                let btn = div()
                    .id(SharedString::from(format!("vram-kill-{index}")))
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|style| style.bg(p.danger.opacity(0.15)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(
                            FrontendAction::Dialog("end".into(), end_button_args.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(icon("EndIcon", p.danger).size(px(13.)))
                    .tooltip(move |window, cx| {
                        widgets::tooltip(label("vram.kill.tip"), window, cx)
                    });
                div()
                    .w(px(34.))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(btn)
                    .into_any_element()
            };

            body = body.child(
                div()
                    .id(SharedString::from(format!("vram-row-{index}")))
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.5))
                    .hover(|style| style.bg(p.hover))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let items = vec![
                                MenuItem::new(
                                    label("common.goToProcess"),
                                    FrontendAction::RevealProcess(json!({
                                        "pid": pid,
                                        "createTime": create_time,
                                    })),
                                )
                                .icon("GoToIcon"),
                                MenuItem::new(
                                    label("common.openFileLocation"),
                                    FrontendAction::Invoke(
                                        crate::app_command::UiCommand::RevealInExplorer {
                                            path: proc_path.clone().unwrap_or_default(),
                                        },
                                    ),
                                )
                                .icon("FolderIcon")
                                .disabled(proc_path.is_none()),
                                MenuItem::separator(),
                                MenuItem::new(
                                    label(if this.process.featured.has(&featured_name) {
                                        "processes.featured.remove"
                                    } else {
                                        "processes.featured.add"
                                    }),
                                    FrontendAction::Featured(Some(featured_name.clone())),
                                )
                                .icon(if this.process.featured.has(&featured_name) {
                                    "StarFilledIcon"
                                } else {
                                    "StarIcon"
                                }),
                                MenuItem::separator(),
                                MenuItem::new(
                                    label("common.endProcess"),
                                    FrontendAction::Dialog("end".into(), end_args.clone()),
                                )
                                .icon("EndIcon")
                                .danger()
                                .disabled(!can_end),
                            ];
                            this.open_popup(items, window, cx);
                        }),
                    )
                    .child(name_cell)
                    .child(pid_cell(pid, 84., p.muted))
                    .child(bytes_cell(entry.dedicated, 110., p.ink))
                    .child(bytes_cell(entry.shared, 104., p.muted))
                    .child(bytes_cell(entry.total, 110., p.ink))
                    .child(
                        div()
                            .w(px(140.))
                            .flex_shrink_0()
                            .px(px(6.))
                            .text_right()
                            .font_features(tabular())
                            .text_size(theme::font(12.))
                            .text_color(if entry.util >= 5.0 { p.io } else { p.muted })
                            .child(if entry.util >= 0.5 {
                                let short = short_engine(&entry.engine);
                                if short.is_empty() {
                                    format!("{}%", entry.util.round() as u32)
                                } else {
                                    format!("{}% {short}", entry.util.round() as u32)
                                }
                            } else {
                                "—".to_string()
                            }),
                    )
                    .when(show_trend, |row| {
                        let key = (pid, create_time);
                        let peak = self
                            .perf
                            .vram
                            .process_peak
                            .get(&key)
                            .copied()
                            .unwrap_or(0);
                        row.child(self.process_sparkline(key, 84.))
                            .child(bytes_cell(peak, 92., p.muted))
                    })
                    .child(kill),
            );
        }

        let trend_toggle = self
            .btn_small(
                "vram-trend-toggle",
                label(if show_trend {
                    "vram.trend.toggleOn"
                } else {
                    "vram.trend.toggleOff"
                }),
                Some("ChartLineIcon"),
                if show_trend {
                    widgets::Tone::Accent
                } else {
                    widgets::Tone::Plain
                },
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let next = !this.perf.vram.show_process_trend;
                this.perf.vram.show_process_trend = next;
                this.prefs.set("vramProcessTrend", &next);
                cx.notify();
            }));
        let mut footer = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .mt(px(10.))
            .text_size(theme::font(11.))
            .text_color(p.faint)
            .child(format!("⚠ = {}", label("vram.legend.leakers")))
            .child("|")
            .child(label("vram.legend.filter"));
        if let Some(release) = &self.perf.vram.release {
            footer = footer.child(
                div()
                    .text_color(p.accent)
                    .child(tr!(
                        "vram.release.running",
                        done = release.done,
                        total = release.requested
                    )),
            );
        }
        footer = footer.child(div().flex_1()).child(trend_toggle);

        let scroll_area = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("vram-processes")
                    .track_scroll(&self.perf.vram.scroll)
                    .overflow_y_scroll()
                    .pr(px(scrollbar::SIZE))
                    .max_h(px(520.))
                    .child(body),
            )
            .child(scrollbar::scrollbar(
                "vram-processes-scrollbar",
                &self.perf.vram.scroll,
                p.dark,
            ));

        self.card(
            format!("{} ({wanted})", label("vram.processes.title")),
            Some(label("vram.processes.hint")),
            None,
            false,
            div()
                .flex()
                .flex_col()
                .child(header)
                .child(scroll_area)
                .child(footer),
        )
    }

    fn breakdown_segments(
        &self,
        breakdown: &VramBreakdown,
        unified: bool,
    ) -> Vec<(u64, Hsla, &'static str)> {
        let p = self.nav.palette;
        let mut segments = vec![(
            breakdown.process_dedicated,
            p.accent,
            "vram.breakdown.process",
        )];
        if unified {
            segments.push((
                breakdown.process_shared,
                p.io,
                "vram.breakdown.shared",
            ));
            segments.push((
                breakdown
                    .unattributed_dedicated
                    .saturating_add(breakdown.unattributed_shared),
                p.muted,
                "vram.breakdown.unattributed",
            ));
        } else {
            segments.push((
                breakdown.unattributed_dedicated,
                p.muted,
                "vram.breakdown.unattributed",
            ));
        }
        segments.push((breakdown.free, p.control_face, "vram.breakdown.free"));
        segments
    }

    fn breakdown_bar(&self, breakdown: &VramBreakdown, unified: bool) -> AnyElement {
        let p = self.nav.palette;
        let total = breakdown.total.max(1) as f64;
        let mut bar = div()
            .h(px(10.))
            .w_full()
            .rounded(px(5.))
            .bg(p.control_face)
            .overflow_hidden()
            .flex();
        for (bytes, color, _) in self.breakdown_segments(breakdown, unified) {
            if bytes == 0 {
                continue;
            }
            bar = bar.child(
                div()
                    .h_full()
                    .w(relative((bytes as f64 / total) as f32))
                    .bg(color),
            );
        }
        bar.into_any_element()
    }

    fn breakdown_legend(&self, breakdown: &VramBreakdown, unified: bool) -> AnyElement {
        let p = self.nav.palette;
        let entries: Vec<(u64, Hsla, &'static str)> = if unified {
            self.breakdown_segments(breakdown, true)
        } else {
            vec![
                (breakdown.process_dedicated, p.accent, "vram.breakdown.process"),
                (breakdown.process_shared, p.io, "vram.breakdown.shared"),
                (breakdown.unattributed_dedicated, p.muted, "vram.breakdown.unattributed"),
                (breakdown.free, p.control_face, "vram.breakdown.free"),
            ]
        };
        let mut row = div().flex().items_center().flex_wrap().gap(px(16.));
        for (bytes, color, key) in entries {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(8.)).h(px(8.)).rounded(px(2.)).bg(color))
                    .child(
                        div()
                            .text_size(theme::font(11.5))
                            .text_color(p.muted)
                            .child(label(key)),
                    )
                    .child(
                        div()
                            .text_size(theme::font(11.5))
                            .font_features(tabular())
                            .text_color(p.ink)
                            .child(theme::bytes(bytes as f64, false)),
                    ),
            );
        }
        row.into_any_element()
    }

    fn process_sparkline(&self, key: (u32, i64), width: f32) -> AnyElement {
        let p = self.nav.palette;
        let mut cell = div()
            .w(px(width))
            .flex_shrink_0()
            .h(px(20.))
            .px(px(6.))
            .flex()
            .items_end()
            .justify_end()
            .gap(px(1.));
        match self.perf.vram.process_trend.get(&key) {
            Some(samples) if samples.len() >= 2 => {
                let max = samples
                    .iter()
                    .map(|(_, value)| *value)
                    .max()
                    .unwrap_or(1)
                    .max(1) as f32;
                let start = samples.len().saturating_sub(24);
                for (_, value) in samples.iter().skip(start) {
                    let height = ((*value as f32 / max) * 14.).max(1.);
                    cell = cell.child(
                        div()
                            .w(px(2.))
                            .h(px(height))
                            .rounded(px(1.))
                            .bg(p.io.opacity(0.85)),
                    );
                }
            }
            _ => {
                cell = cell.child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child("—"),
                );
            }
        }
        cell.into_any_element()
    }

    fn vram_trend_card(
        &mut self,
        snapshot: &argus_core::Snapshot,
        adapter: &str,
        total: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let minutes = match self.perf.vram.trend_minutes {
            1 => 1,
            15 => 15,
            _ => 5,
        };
        let cutoff = snapshot.timestamp - i64::from(minutes) * 60_000;
        let samples: Vec<VramSample> = self
            .perf
            .vram
            .trend
            .iter()
            .filter(|sample| sample.adapter == adapter && sample.timestamp >= cutoff)
            .cloned()
            .collect();
        let threshold = self.perf.vram.alert_threshold;

        let mut peak: Option<&VramSample> = None;
        let mut peak_ratio = -1.0_f64;
        for sample in &samples {
            let ratio = if total > 0 {
                sample.used as f64 / total as f64
            } else {
                0.0
            };
            if ratio > peak_ratio {
                peak_ratio = ratio;
                peak = Some(sample);
            }
        }
        let peak_text = match peak {
            Some(sample) if samples.len() >= 2 => tr!(
                "vram.trend.peak",
                percent = format!("{:.0}", (peak_ratio * 100.).clamp(0., 999.)),
                time = time_of_day(sample.timestamp),
                name = sample.top.clone().unwrap_or_else(|| "—".to_owned()),
                value = theme::bytes(sample.top_bytes as f64, false)
            ),
            _ => label("vram.trend.collecting"),
        };

        let options = vec![
            label("vram.trend.1m"),
            label("vram.trend.5m"),
            label("vram.trend.15m"),
        ];
        let selected = match minutes {
            1 => Some(0),
            15 => Some(2),
            _ => Some(1),
        };
        let window_select = self.select(
            "vram-trend-window",
            label("vram.trend.window"),
            options,
            selected,
            false,
            |this, index, _, cx| {
                let minutes = match index {
                    0 => 1,
                    2 => 15,
                    _ => 5,
                };
                this.perf.vram.trend_minutes = minutes;
                this.prefs.set("vramTrendMinutes", &minutes);
                cx.notify();
            },
            cx,
        );

        let chart: AnyElement = if samples.len() >= 2 {
            let used_points: Vec<f32> = samples
                .iter()
                .map(|sample| {
                    if total > 0 {
                        (sample.used as f64 / total as f64).clamp(0., 1.) as f32
                    } else {
                        0.
                    }
                })
                .collect();
            let process_points: Vec<f32> = samples
                .iter()
                .map(|sample| {
                    if total > 0 {
                        (sample.process as f64 / total as f64).clamp(0., 1.) as f32
                    } else {
                        0.
                    }
                })
                .collect();
            let threshold_ratio = if threshold > 0 {
                (threshold as f32 / 100.).clamp(0., 1.)
            } else {
                -1.
            };
            let accent = p.accent;
            let io = p.io;
            let danger = p.danger;
            let grid = p.stroke;
            div()
                .h(px(90.))
                .w_full()
                .rounded(px(6.))
                .bg(p.control_face)
                .border_1()
                .border_color(p.stroke)
                .overflow_hidden()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            for step in 0..=4 {
                                let y = height * step as f32 / 4.;
                                let mut path = PathBuilder::stroke(px(1.));
                                path.move_to(point(bounds.left(), bounds.top() + px(y)));
                                path.line_to(point(bounds.right(), bounds.top() + px(y)));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, grid.opacity(0.35));
                                }
                            }
                            let line = |values: &[f32], color: Hsla, thickness: f32, window: &mut Window| {
                                let count = values.len();
                                if count < 2 {
                                    return;
                                }
                                let mut path = PathBuilder::stroke(px(thickness));
                                for (index, value) in values.iter().enumerate() {
                                    let x = width * index as f32 / (count - 1) as f32;
                                    let y = height * (1. - value.clamp(0., 1.));
                                    let at = point(
                                        bounds.left() + px(x),
                                        bounds.top() + px(y),
                                    );
                                    if index == 0 {
                                        path.move_to(at);
                                    } else {
                                        path.line_to(at);
                                    }
                                }
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, color);
                                }
                            };
                            if threshold_ratio >= 0. {
                                let y = height * (1. - threshold_ratio);
                                let mut path = PathBuilder::stroke(px(1.));
                                path.move_to(point(bounds.left(), bounds.top() + px(y)));
                                path.line_to(point(bounds.right(), bounds.top() + px(y)));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, danger.opacity(0.55));
                                }
                            }
                            line(&process_points, io.opacity(0.85), 1.2, window);
                            line(&used_points, accent, 1.6, window);
                        },
                    )
                    .size_full(),
                )
                .into_any_element()
        } else {
            div()
                .h(px(90.))
                .w_full()
                .rounded(px(6.))
                .bg(p.control_face)
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::font(12.))
                .text_color(p.faint)
                .child(label("vram.trend.collecting"))
                .into_any_element()
        };

        let mut legend = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(16.))
            .text_size(theme::font(11.5))
            .text_color(p.muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(12.)).h(px(2.)).bg(p.accent))
                    .child(label("vram.trend.legend.used")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(12.)).h(px(2.)).bg(p.io.opacity(0.85)))
                    .child(label("vram.trend.legend.process")),
            );
        if threshold > 0 {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(12.)).h(px(2.)).bg(p.danger.opacity(0.55)))
                    .child(label("vram.trend.legend.threshold")),
            );
        }
        legend = legend.child(div().flex_1()).child(window_select);

        self.card(
            label("vram.trend.title"),
            Some(peak_text),
            None,
            false,
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(chart)
                .child(legend),
        )
    }

    fn vram_featured_card(
        &self,
        snapshot: &argus_core::Snapshot,
        adapter: &str,
    ) -> AnyElement {
        let p = self.nav.palette;
        let names = self.process.featured.names().to_vec();
        let body: AnyElement = if names.is_empty() {
            div()
                .text_size(theme::font(12.))
                .text_color(p.faint)
                .child(label("vram.featured.hint"))
                .into_any_element()
        } else {
            let mut list = div().flex().flex_col().gap(px(4.));
            let mut total_current = 0_u64;
            let mut total_peak = 0_u64;
            for name in &names {
                let folded = argus_view_logic::search_fold::fold(name);
                let mut current = 0_u64;
                let mut running = false;
                for process in &snapshot.processes {
                    if !argus_view_logic::search_fold::contains(&process.name, &folded) {
                        continue;
                    }
                    running = true;
                    if let Some(device) = process
                        .gpu_devices
                        .iter()
                        .find(|device| device.id.as_ref() == adapter)
                    {
                        current = current.saturating_add(
                            device.dedicated.unwrap_or(0).saturating_add(device.shared.unwrap_or(0)),
                        );
                    }
                }
                let peak = self
                    .perf
                    .vram
                    .featured_peak
                    .get(&folded)
                    .copied()
                    .unwrap_or(0);
                total_current = total_current.saturating_add(current);
                total_peak = total_peak.saturating_add(peak);
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(24.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::font(12.))
                                .text_color(if running { p.ink } else { p.faint })
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .w(px(110.))
                                .flex_shrink_0()
                                .text_right()
                                .font_features(tabular())
                                .text_size(theme::font(12.))
                                .text_color(p.ink)
                                .child(if running {
                                    theme::bytes(current as f64, false)
                                } else {
                                    label("vram.featured.notRunning")
                                }),
                        )
                        .child(
                            div()
                                .w(px(120.))
                                .flex_shrink_0()
                                .text_right()
                                .font_features(tabular())
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(format!(
                                    "{} {}",
                                    label("vram.featured.peak"),
                                    theme::bytes(peak as f64, false)
                                )),
                        ),
                );
            }
            let header = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(theme::font(11.5))
                .text_color(p.muted)
                .child(div().flex_1().child(label("vram.featured.name")))
                .child(
                    div()
                        .w(px(110.))
                        .text_right()
                        .child(label("vram.featured.current")),
                )
                .child(
                    div()
                        .w(px(120.))
                        .text_right()
                        .child(label("vram.featured.peak")),
                );
            let total = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .pt(px(6.))
                .border_t_1()
                .border_color(p.stroke)
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(div().flex_1().child(label("vram.featured.total")))
                .child(
                    div()
                        .w(px(110.))
                        .text_right()
                        .font_features(tabular())
                        .text_color(p.ink)
                        .child(theme::bytes(total_current as f64, false)),
                )
                .child(
                    div()
                        .w(px(120.))
                        .text_right()
                        .font_features(tabular())
                        .child(format!(
                            "{} {}",
                            label("vram.featured.peak"),
                            theme::bytes(total_peak as f64, false)
                        )),
                );
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(header)
                .child(
                    div()
                        .id("vram-featured-list")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .child(list),
                )
                .child(total)
                .into_any_element()
        };
        self.card(
            format!("{} ({})", label("vram.featured.title"), running_any_text(&names, &snapshot.processes)),
            None,
            None,
            false,
            body,
        )
    }

    /// Records one sample of adapter and process VRAM, prunes old samples,
    /// and raises the pressure alert once per high-usage episode.
    pub(in crate::frontend) fn vram_record(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let gpus = &snapshot.hardware.gpus;
        if gpus.is_empty() {
            return;
        }
        let selected = self
            .perf
            .vram
            .adapter
            .as_ref()
            .and_then(|id| gpus.iter().position(|gpu| &gpu.info.id == id))
            .unwrap_or_else(|| {
                gpus.iter()
                    .enumerate()
                    .max_by_key(|(_, gpu)| (gpu.info.dedicated_total, gpu.info.shared_total))
                    .map_or(0, |(index, _)| index)
            });
        let gpu = &gpus[selected];
        let info = &gpu.info;
        let adapter = info.id.clone();
        let summary = compute_vram_summary(
            info.dedicated_total,
            info.shared_total,
            gpu.dedicated_used,
            gpu.shared_used,
        );
        let (process_dedicated, process_shared) =
            sum_process_vram(snapshot.processes.iter(), &adapter);
        let process_total = if summary.unified {
            process_dedicated.saturating_add(process_shared)
        } else {
            process_dedicated
        };
        if self.perf.vram.history_adapter.as_deref() != Some(adapter.as_str()) {
            self.perf.vram.history_adapter = Some(adapter.clone());
            self.perf.vram.process_trend.clear();
            self.perf.vram.process_peak.clear();
            self.perf.vram.featured_peak.clear();
        }
        let mut top: Option<(String, u64)> = None;
        let mut seen: HashSet<(u32, i64)> = HashSet::new();
        let featured = self.process.featured.names().to_vec();
        let featured_folds: HashSet<String> = featured
            .iter()
            .map(|name| argus_view_logic::search_fold::fold(name))
            .collect();
        let mut featured_current: HashMap<String, u64> = HashMap::new();
        for process in &snapshot.processes {
            let Some(entry) = match_process_for_adapter(process, &adapter, "") else {
                continue;
            };
            if entry.total >= MIB_BYTES {
                let key = (process.pid, process.create_time.0);
                seen.insert(key);
                let samples = self.perf.vram.process_trend.entry(key).or_default();
                samples.push_back((snapshot.timestamp, entry.total));
                while samples.len() > 120 {
                    samples.pop_front();
                }
                let peak = self.perf.vram.process_peak.entry(key).or_default();
                *peak = (*peak).max(entry.total);
            }
            if entry.total > 0 && top.as_ref().is_none_or(|(_, bytes)| entry.total > *bytes) {
                top = Some((process.name.to_string(), entry.total));
            }
            for folded in &featured_folds {
                if argus_view_logic::search_fold::contains(&process.name, folded) {
                    let slot = featured_current.entry(folded.clone()).or_default();
                    *slot = slot.saturating_add(entry.total);
                }
            }
        }
        let page = &mut self.perf.vram;
        page.process_trend.retain(|key, _| seen.contains(key));
        page.process_peak.retain(|key, _| seen.contains(key));
        page.featured_peak
            .retain(|name, _| featured_folds.contains(name));
        for (name, current) in featured_current {
            let peak = page.featured_peak.entry(name).or_default();
            *peak = (*peak).max(current);
        }
        page.trend.push_back(VramSample {
            adapter: adapter.clone(),
            timestamp: snapshot.timestamp,
            used: summary.used,
            process: process_total.min(summary.used),
            top: top.as_ref().map(|(name, _)| name.clone()),
            top_bytes: top.as_ref().map_or(0, |(_, bytes)| *bytes),
        });
        let cutoff = snapshot.timestamp - 15 * 60_000;
        while page.trend.front().is_some_and(|sample| sample.timestamp < cutoff) {
            page.trend.pop_front();
        }
        while page.trend.len() > 1800 {
            page.trend.pop_front();
        }

        let threshold = page.alert_threshold;
        if alert_cleared(summary.percent, threshold) {
            page.alert_fired = false;
        }
        let mut notify: Option<(String, String)> = None;
        if alert_triggered(summary.percent, threshold) && !page.alert_fired {
            page.alert_fired = true;
            let top_text = top_vram_text(&snapshot, &adapter, 3);
            let title = label("vram.alert.notifyTitle");
            let body = tr!(
                "vram.alert.notifyBody",
                percent = format!("{:.0}", summary.percent),
                used = theme::bytes(summary.used as f64, false),
                total = theme::bytes(summary.total as f64, false),
                top = top_text
            );
            notify = Some((title, body));
        }
        if let Some((title, body)) = notify {
            crate::shell::notify_tray(&title, &body);
            self.notify_toast(widgets::ToastKind::Info, body);
            window.refresh();
            cx.notify();
        }
        if let Some(report) = self.perf.vram.release_report.take() {
            let after_used = snapshot
                .hardware
                .gpus
                .iter()
                .find(|gpu| gpu.info.id == report.adapter)
                .map(|gpu| {
                    compute_vram_summary(
                        gpu.info.dedicated_total,
                        gpu.info.shared_total,
                        gpu.dedicated_used,
                        gpu.shared_used,
                    )
                    .used
                })
                .unwrap_or(report.before_used);
            let freed = report.before_used.saturating_sub(after_used);
            self.notify_toast(
                widgets::ToastKind::Success,
                tr!(
                    "vram.release.done",
                    count = report.requested,
                    ws = theme::bytes(report.reclaimed as f64, false),
                    freed = theme::bytes(freed as f64, false)
                ),
            );
        }
    }

    /// Trims the working sets of high-VRAM, non-critical processes.
    pub(in crate::frontend) fn vram_release(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.perf.vram.release.is_some() {
            return;
        }
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let gpus = &snapshot.hardware.gpus;
        if gpus.is_empty() {
            return;
        }
        let selected = self
            .perf
            .vram
            .adapter
            .as_ref()
            .and_then(|id| gpus.iter().position(|gpu| &gpu.info.id == id))
            .unwrap_or_else(|| {
                gpus.iter()
                    .enumerate()
                    .max_by_key(|(_, gpu)| (gpu.info.dedicated_total, gpu.info.shared_total))
                    .map_or(0, |(index, _)| index)
            });
        let gpu = &gpus[selected];
        let info = &gpu.info;
        let adapter = info.id.clone();
        let summary = compute_vram_summary(
            info.dedicated_total,
            info.shared_total,
            gpu.dedicated_used,
            gpu.shared_used,
        );
        let own_pid = std::process::id();
        let desktop_shell = self.data.get("desktopShell").and_then(|shell| {
            let pid = shell["pid"].as_u64()? as u32;
            let ct = shell["createTime"].as_i64()?;
            Some((pid, ct))
        });
        let mut candidates: Vec<(String, u32, i64, u64)> = snapshot
            .processes
            .iter()
            .filter_map(|process| {
                let entry = match_process_for_adapter(process, &adapter, "")?;
                let protected = is_protected_process(
                    process.pid,
                    process.create_time.0,
                    &entry.base_name,
                    own_pid,
                    desktop_shell,
                );
                let identity_ready = process.create_time.0 >= 0;
                is_release_candidate(entry.total, protected, identity_ready).then(|| {
                    (
                        process.name.to_string(),
                        process.pid,
                        process.create_time.0,
                        entry.total,
                    )
                })
            })
            .collect();
        candidates.sort_by(|a, b| b.3.cmp(&a.3));
        candidates.truncate(32);
        if candidates.is_empty() {
            self.notify_toast(
                widgets::ToastKind::Info,
                label("vram.release.none"),
            );
            return;
        }
        let requested = candidates.len();
        self.perf.vram.release = Some(ReleaseState {
            before_used: summary.used,
            adapter,
            requested,
            done: 0,
            reclaimed: 0,
        });
        for (name, pid, create_time, _) in candidates {
            let (command, mut meta) = crate::app_command::UiCommand::TrimWorkingSet {
                pid,
                create_time,
                name: Some(name),
            }
            .into_request();
            meta.vram_release = true;
            self.request(command, None, meta, window, cx);
        }
        cx.notify();
    }

    /// Collects one safe-release reply; reports when all have answered.
    pub(in crate::frontend) fn vram_release_done(
        &mut self,
        reclaimed: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(release) = self.perf.vram.release.as_mut() else {
            return;
        };
        release.done += 1;
        release.reclaimed = release.reclaimed.saturating_add(reclaimed);
        if release.done < release.requested {
            cx.notify();
            return;
        }
        let release = self.perf.vram.release.take().unwrap();
        self.perf.vram.release_report = Some(ReleaseReport {
            before_used: release.before_used,
            adapter: release.adapter,
            requested: release.requested,
            reclaimed: release.reclaimed,
        });
        window.refresh();
        cx.notify();
    }
}

/// How many featured entries are running, as `running/total`.
fn running_any_text(names: &[String], processes: &[argus_core::ProcessRow]) -> String {
    let running = names
        .iter()
        .filter(|name| {
            let folded = argus_view_logic::search_fold::fold(name);
            processes
                .iter()
                .any(|process| argus_view_logic::search_fold::contains(&process.name, &folded))
        })
        .count();
    format!("{running}/{}", names.len())
}

fn pid_cell(pid: u32, width: f32, color: Hsla) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .px(px(6.))
        .text_right()
        .font_features(tabular())
        .text_size(theme::font(12.))
        .text_color(color)
        .child(pid.to_string())
        .into_any_element()
}

fn bytes_cell(bytes: u64, width: f32, color: Hsla) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .px(px(6.))
        .text_right()
        .font_features(tabular())
        .text_size(theme::font(12.))
        .text_color(color)
        .child(if bytes == 0 {
            "—".to_string()
        } else {
            theme::bytes(bytes as f64, false)
        })
        .into_any_element()
}

/// `GPU 0 - 3D` reads as `3D` in the narrow column.
fn short_engine(engine: &str) -> &str {
    engine.rsplit_once(" - ").map_or(engine, |(_, name)| name)
}

fn health_message(health: u8) -> &'static str {
    match health {
        1 => "vram.health.high",
        2 => "vram.health.saturated",
        _ => "vram.health.good",
    }
}

fn hw_accel_tip(name: &str) -> Option<&'static str> {
    match name {
        "dwm" => Some("vram.tip.dwm"),
        "csrss" => Some("vram.tip.csrss"),
        "chrome" | "msedge" | "firefox" | "opera" | "brave" | "vivaldi" => Some("vram.tip.browser"),
        "discord" | "teams" | "slack" | "zoom" => Some("vram.tip.chat"),
        "obs64" | "obs32" | "streamlabs" => Some("vram.tip.recorder"),
        _ => None,
    }
}

fn time_of_day(unix_ms: i64) -> String {
    if unix_ms <= 0 {
        return label("format.missing");
    }
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(unix_ms.div_euclid(1000)) else {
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
