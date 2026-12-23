//! Memory timing page: live DDR5 UMC timings, clocks, SPD module details,
//! PMIC telemetry and CPU voltage/temperature sensors.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::widgets::Tone;
use argus_core::hardware::memory_timing::{
    MemoryDimm, MemoryTimingReport, MemoryTimings, STATUS_PARTIAL, STATUS_SERVICE_OUTDATED,
    STATUS_SERVICE_UNAVAILABLE, STATUS_UNAVAILABLE,
};
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::gpui::{linear_color_stop, linear_gradient};

const CARD_MIN: f32 = 360.;

fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

fn fmt_f(value: f32, decimals: usize) -> String {
    if value.is_finite() && value != 0.0 {
        format!("{value:.decimals$}")
    } else {
        "—".into()
    }
}

fn fmt_millic(value: Option<i32>) -> String {
    value
        .map(|value| format!("{:.1} °C", value as f32 / 1000.0))
        .unwrap_or_else(|| "—".into())
}

fn fmt_mv(value: i32) -> String {
    if value > 0 {
        format!("{:.3} V", value as f32 / 1000.0)
    } else {
        "—".into()
    }
}

fn fmt_capacity(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.0} GB", mb as f64 / 1024.0)
    } else if mb > 0 {
        format!("{mb} MB")
    } else {
        "—".into()
    }
}

fn dimm_label(slot: u32) -> String {
    let letter = (b'A' + slot.min(25) as u8) as char;
    format!("DIMM {letter}")
}

pub(in crate::frontend) struct MemoryTimingPage {
    pub scroll: ScrollHandle,
    pub report: Option<MemoryTimingReport>,
    pub loading: bool,
}

impl Default for MemoryTimingPage {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            report: None,
            loading: true,
        }
    }
}

impl MemoryTimingPage {
    pub fn ingest(&mut self, report: MemoryTimingReport) {
        self.report = Some(report);
        self.loading = false;
    }
}

impl Desktop {
    pub(in crate::frontend) fn poll_memory_timing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(
            AppCommand::MemoryTimingSnapshot,
            Some("memoryTiming"),
            RequestMeta::default(),
            window,
            cx,
        );
        if self.perf.memory_timing.report.is_none() && !self.perf.memory_timing.loading {
            self.perf.memory_timing.loading = true;
        }
    }

    pub(in crate::frontend) fn memory_timing_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let report = self.perf.memory_timing.report.clone();
        let loading = self.perf.memory_timing.loading;

        let model = report.as_ref().and_then(|report| {
            let name = if report.system.cpu_name.trim().is_empty() {
                report.system.platform.clone()
            } else {
                report.system.cpu_name.clone()
            };
            (!name.is_empty()).then_some(name)
        });

        let status = if loading && report.is_some() {
            self.state_pill(label("memoryTiming.refreshing"), "busy")
        } else {
            self.state_pill(label("memoryTiming.live"), "ok")
        };
        let refresh = self
            .btn_small(
                "memory-timing-refresh",
                label("memoryTiming.refresh"),
                Some("RefreshIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.perf.memory_timing.loading = true;
                this.request(
                    AppCommand::MemoryTimingSnapshot,
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            }))
            .into_any_element();
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .child(status)
            .child(refresh)
            .into_any_element();
        let head = self.perf_head(label("shell.page.memoryTiming"), model, Some(controls), cx);

        let mut banner = None;
        let body = match report.as_ref() {
            Some(report) if report.ready() => {
                if report.status == STATUS_PARTIAL {
                    banner = Some(self.memory_timing_banner(label("memoryTiming.partial"), p.io));
                }
                self.memory_timing_ready(report, cx)
            }
            Some(report) => self.memory_timing_state_card(report, window, cx),
            None => self.memory_timing_loading_card(cx),
        };

        div()
            .relative()
            .size_full()
            .flex_1()
            .min_h_0()
            .bg(p.background)
            .child(
                div()
                    .id("memory-timing-content")
                    .track_scroll(&self.perf.memory_timing.scroll)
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
                "memory-timing-page-scrollbar",
                &self.perf.memory_timing.scroll,
                p.dark,
            ))
            .into_any_element()
    }

    fn memory_timing_banner(&self, text: String, color: Hsla) -> AnyElement {
        let p = self.nav.palette;
        div()
            .px(px(14.))
            .py(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_1()
            .border_color(color.opacity(0.45))
            .rounded(px(8.))
            .bg(color.opacity(0.08))
            .child(theme::icon("ShieldIcon", color).size(px(15.)))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.ink)
                    .child(text),
            )
            .into_any_element()
    }

    fn memory_timing_loading_card(&self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        self.card(
            label("memoryTiming.loading"),
            None,
            None,
            false,
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(self.spinner(16., p.accent))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .child(label("memoryTiming.loading")),
                ),
        )
    }

    fn memory_timing_state_card(
        &self,
        report: &MemoryTimingReport,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let (title, desc) = match report.status.as_str() {
            STATUS_SERVICE_OUTDATED => (
                label("memoryTiming.state.serviceOutdated.title"),
                label("memoryTiming.state.serviceOutdated.desc"),
            ),
            STATUS_SERVICE_UNAVAILABLE => (
                label("memoryTiming.state.serviceUnavailable.title"),
                label("memoryTiming.state.serviceUnavailable.desc"),
            ),
            _ => (
                label("memoryTiming.state.unavailable.title"),
                label("memoryTiming.state.unavailable.desc"),
            ),
        };
        let settings = self
            .btn(
                "memory-timing-open-settings",
                label("memoryTiming.state.openSettings"),
                Some("ShieldIcon"),
                Tone::Accent,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_settings_section("privilege", window, cx);
            }))
            .into_any_element();
        let retry = self
            .btn_small(
                "memory-timing-retry",
                label("memoryTiming.state.retry"),
                Some("RefreshIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.perf.memory_timing.loading = true;
                this.request(
                    AppCommand::MemoryTimingSnapshot,
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            }))
            .into_any_element();
        let buttons = if report.status == STATUS_UNAVAILABLE {
            div().flex().items_center().gap(px(8.)).child(retry)
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(settings)
                .child(retry)
        };
        let system_line = {
            let mut parts = Vec::new();
            if !report.system.cpu_name.is_empty() {
                parts.push(report.system.cpu_name.clone());
            }
            if !report.system.board_product.is_empty() {
                parts.push(report.system.board_product.clone());
            }
            parts.join(" · ")
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .child(desc),
            )
            .child(buttons);
        if let Some(error) = report.error.as_ref().filter(|e| !e.trim().is_empty()) {
            body = body.child(
                div()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .font_family("Consolas")
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(error.clone()),
            );
        }
        if !system_line.is_empty() {
            body = body.child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(system_line),
            );
        }
        self.card(title, None, None, true, body)
    }

    fn memory_timing_ready(
        &self,
        report: &MemoryTimingReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut children: Vec<AnyElement> = Vec::new();
        children.push(self.memory_timing_hero(report, cx));

        if let Some(timings) = &report.timings {
            children.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(400.))
                            .child(self.mt_primary_card(report, timings)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(300.))
                            .child(self.mt_settings_card(report)),
                    )
                    .into_any_element(),
            );
            children.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(CARD_MIN))
                            .child(self.mt_secondary_card(timings)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(CARD_MIN))
                            .child(self.mt_tertiary_card(timings)),
                    )
                    .into_any_element(),
            );
        }

        if !report.dimms.is_empty() {
            let cards = report
                .dimms
                .iter()
                .map(|dimm| {
                    div()
                        .flex_1()
                        .min_w(px(420.))
                        .child(self.mt_dimm_card(dimm))
                })
                .collect::<Vec<_>>();
            children.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .items_start()
                    .children(cards)
                    .into_any_element(),
            );
        }

        children.push(
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .items_start()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(CARD_MIN))
                        .child(self.mt_sensors_card(report)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(CARD_MIN))
                        .child(self.mt_pmic_card(report)),
                )
                .into_any_element(),
        );

        children.push(
            div()
                .text_size(theme::font(11.))
                .text_color(p.faint)
                .child(label("memoryTiming.footer"))
                .into_any_element(),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(children)
            .into_any_element()
    }

    fn memory_timing_hero(
        &self,
        report: &MemoryTimingReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let system = &report.system;
        let clocks = &report.clocks;
        let accent = p.memory;
        let frequency = if clocks.frequency_mts > 0.0 {
            format!("{:.0}", clocks.frequency_mts)
        } else {
            "—".into()
        };
        let uclk_chip = match clocks.uclk_mode.as_str() {
            "sync" => label("memoryTiming.hero.sync"),
            "div2" => label("memoryTiming.hero.div2"),
            _ => tr!(
                "memoryTiming.hero.ratio",
                mclk = fmt_f(clocks.mclk_mhz, 0),
                uclk = fmt_f(clocks.uclk_mhz, 0)
            ),
        };
        let gear_down = report
            .settings
            .as_ref()
            .map(|s| s.gear_down)
            .unwrap_or(false);
        let power_down = report
            .settings
            .as_ref()
            .map(|s| s.power_down)
            .unwrap_or(false);
        let chips = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(self.mt_chip(uclk_chip, accent))
            .child(self.mt_chip(
                format!(
                    "Gear Down {}",
                    if gear_down {
                        label("common.enabled")
                    } else {
                        label("common.disabled")
                    }
                ),
                if gear_down { p.io } else { p.muted },
            ))
            .child(self.mt_chip(
                format!(
                    "Power Down {}",
                    if power_down {
                        label("common.enabled")
                    } else {
                        label("common.disabled")
                    }
                ),
                if power_down { p.io } else { p.muted },
            ));

        let module_line = if clocks.module_count > 0 {
            let each = clocks.total_capacity_mb / clocks.module_count as u64;
            format!(
                "DDR5-{}  ·  {} × {}",
                fmt_f(clocks.frequency_mts, 0),
                clocks.module_count,
                fmt_capacity(each)
            )
        } else {
            fmt_capacity(clocks.total_capacity_mb)
        };

        let frequency_block = div()
            .flex_none()
            .min_w(px(214.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .child(label("memoryTiming.hero.frequency")),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_family(theme::display_font(cx))
                            .text_size(theme::font(44.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .line_height(relative(1.0))
                            .font_features(tabular())
                            .text_color(accent)
                            .child(frequency),
                    )
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .text_color(p.muted)
                            .child("MT/s"),
                    ),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .font_features(tabular())
                    .child(module_line),
            )
            .child(chips);

        let clock_tile = |title: String, value: String, unit: &'static str| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.stroke.opacity(0.8))
                .bg(p.layer_strong.opacity(0.55))
                .child(
                    div()
                        .truncate()
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .child(
                            div()
                                .font_family(theme::display_font(cx))
                                .text_size(theme::font(19.))
                                .font_features(tabular())
                                .text_color(p.ink)
                                .child(value),
                        )
                        .child(
                            div()
                                .ml(px(3.))
                                .text_size(theme::font(10.))
                                .text_color(p.muted)
                                .child(unit),
                        ),
                )
        };
        let clock_cell = |title: String, value: String| {
            div()
                .flex_1()
                .min_w_0()
                .child(clock_tile(title, value, "MHz"))
        };
        let clocks_grid = div()
            .flex_1()
            .min_w(px(250.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .child(label("memoryTiming.hero.clock")),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(clock_cell(
                        label("memoryTiming.hero.mclk"),
                        fmt_f(clocks.mclk_mhz, 0),
                    ))
                    .child(clock_cell(
                        label("memoryTiming.hero.fclk"),
                        fmt_f(clocks.fclk_mhz, 0),
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(clock_cell(
                        label("memoryTiming.hero.uclk"),
                        fmt_f(clocks.uclk_mhz, 0),
                    ))
                    .child(clock_cell(
                        label("memoryTiming.hero.bclk"),
                        fmt_f(clocks.bclk_mhz, 0),
                    )),
            );

        let mut system_rows = Vec::new();
        let mut push_kv = |key: &str, value: String| {
            if value.trim().is_empty() || value == "—" {
                return;
            }
            system_rows.push(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(key.to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(12.))
                            .text_color(p.ink)
                            .child(value),
                    ),
            );
        };
        let cpu = if system.cpu_name.trim().is_empty() {
            system.platform.clone()
        } else {
            system.cpu_name.clone()
        };
        push_kv(&label("memoryTiming.hero.cpu"), cpu);
        push_kv(
            &label("memoryTiming.hero.platform"),
            system.platform.clone(),
        );
        push_kv(
            &label("memoryTiming.hero.board"),
            [
                system.board_manufacturer.as_str(),
                system.board_product.as_str(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        );
        push_kv(
            &label("memoryTiming.hero.bios"),
            system.bios_version.clone(),
        );
        push_kv(
            &label("memoryTiming.hero.microcode"),
            system.microcode.clone(),
        );
        push_kv(
            &label("memoryTiming.hero.cores"),
            format!("{} / {}", system.cores, system.threads),
        );
        push_kv(
            &label("memoryTiming.hero.capacity"),
            fmt_capacity(clocks.total_capacity_mb.max(system.total_memory_mb)),
        );
        push_kv(
            &label("memoryTiming.hero.modules"),
            tr!(
                "memoryTiming.hero.modulesValue",
                count = clocks.module_count,
                slots = system.memory_slots
            ),
        );
        let system_block = div()
            .flex_none()
            .min_w(px(255.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mb(px(2.))
                    .child(theme::icon("ChipIcon", accent).size(px(14.)))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(label("memoryTiming.hero.system")),
                    ),
            )
            .children(system_rows);

        div()
            .relative()
            .overflow_hidden()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(accent.opacity(0.32))
            .child(div().absolute().size_full().bg(linear_gradient(
                115.,
                linear_color_stop(accent.opacity(0.16), 0.),
                linear_color_stop(p.background.opacity(0.0), 1.),
            )))
            .child(
                div()
                    .absolute()
                    .top(px(-90.))
                    .right(px(-70.))
                    .size(px(260.))
                    .rounded(px(130.))
                    .bg(accent.opacity(0.07)),
            )
            .child(
                div()
                    .relative()
                    .p(px(18.))
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(24.))
                    .child(frequency_block)
                    .child(clocks_grid)
                    .child(system_block),
            )
            .into_any_element()
    }

    fn mt_chip(&self, text: String, color: Hsla) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_center()
            .h(px(22.))
            .px(px(9.))
            .rounded(px(11.))
            .border_1()
            .border_color(color.opacity(0.35))
            .bg(color.opacity(0.1))
            .text_size(theme::font(10.))
            .text_color(p.ink)
            .child(text)
            .into_any_element()
    }

    fn mt_primary_card(&self, report: &MemoryTimingReport, timings: &MemoryTimings) -> AnyElement {
        let p = self.nav.palette;
        let cycle_ns = if report.clocks.mclk_mhz > 0.0 {
            1000.0 / report.clocks.mclk_mhz
        } else {
            0.0
        };
        let ns = |cycles: u32| {
            if cycle_ns > 0.0 {
                format!("{:.2} ns", cycles as f32 * cycle_ns)
            } else {
                String::new()
            }
        };
        let primary_tiles = [
            ("tCL", timings.cl, ns(timings.cl), p.accent),
            ("tRCDWR", timings.rcdwr, ns(timings.rcdwr), p.ink),
            ("tRCDRD", timings.rcdrd, ns(timings.rcdrd), p.ink),
            ("tRP", timings.rp, ns(timings.rp), p.ink),
            ("tRAS", timings.ras, ns(timings.ras), p.ink),
            ("tRC", timings.rc, ns(timings.rc), p.ink),
        ];
        let mut tile_elements = primary_tiles
            .into_iter()
            .map(|(name, value, note, accent)| {
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .px(px(12.))
                    .py(px(11.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.control_face)
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(theme::font(28.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .line_height(relative(1.05))
                            .font_features(tabular())
                            .text_color(accent)
                            .child(value.to_string()),
                    )
                    .when(!note.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(theme::font(10.))
                                .text_color(p.faint)
                                .font_features(tabular())
                                .child(note),
                        )
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let mut tile_rows = Vec::new();
        while !tile_elements.is_empty() {
            let count = tile_elements.len().min(3);
            let row: Vec<_> = tile_elements.drain(..count).collect();
            tile_rows.push(div().flex().gap(px(9.)).children(row));
        }
        let body = div().flex().flex_col().gap(px(9.)).children(tile_rows);

        let summary = format!(
            "{:.2} ns @ {} MT/s",
            timings.cl as f32 * cycle_ns,
            fmt_f(report.clocks.frequency_mts, 0)
        );
        self.card(
            label("memoryTiming.sections.primary"),
            Some(label("memoryTiming.sections.primaryNote")),
            Some(summary),
            false,
            body,
        )
    }

    fn mt_secondary_card(&self, timings: &MemoryTimings) -> AnyElement {
        let pairs = vec![
            ("tCWL", timings.cwl.to_string()),
            ("tRTP", timings.rtp.to_string()),
            ("tWR", timings.wr.to_string()),
            ("tMOD", timings.tmod.to_string()),
            ("tREFI", timings.refi.to_string()),
            ("tRFC", timings.rfc.to_string()),
            ("tRFC2", timings.rfc2.to_string()),
            ("tRFCsb", timings.rfcsb.to_string()),
            ("tRRDS", timings.rrd_s.to_string()),
            ("tRRDL", timings.rrd_l.to_string()),
            ("tFAW", timings.faw.to_string()),
            ("tWTRS", timings.wtr_s.to_string()),
            ("tWTRL", timings.wtr_l.to_string()),
            ("tRDRDSCL", timings.rdrdscl.to_string()),
            ("tRDRDSD", timings.rdrdsd.to_string()),
            ("tRDRDDD", timings.rdrddd.to_string()),
        ];
        self.card(
            label("memoryTiming.sections.secondary"),
            Some(label("memoryTiming.sections.secondaryNote")),
            None,
            false,
            self.mt_pair_grid(pairs, 2),
        )
    }

    fn mt_tertiary_card(&self, timings: &MemoryTimings) -> AnyElement {
        let pairs = vec![
            ("tWRWRSCL", timings.wrwrscl.to_string()),
            ("tWRWRSD", timings.wrwrsd.to_string()),
            ("tWRWRDD", timings.wrwrdd.to_string()),
            ("tRDWR", timings.rdwr.to_string()),
            ("tWRRD", timings.wrrd.to_string()),
            ("tPHYRDL", timings.phyrdl.to_string()),
            ("tPHYWRL", timings.phywrl.to_string()),
            ("tPHYWRD", timings.phywrd.to_string()),
            ("tMRRD", timings.mrrd.to_string()),
            ("tMRD", timings.mrd.to_string()),
            ("tMODPDA", timings.modpda.to_string()),
            ("tMRDPDA", timings.mrdpda.to_string()),
            ("tDLLK", timings.dllk.to_string()),
            ("tCSH", timings.csh.to_string()),
            ("tCACSH", timings.cacsh.to_string()),
            ("tXS", timings.xs.to_string()),
            ("tXP", timings.xp.to_string()),
            ("tPD", timings.pd.to_string()),
            ("tCCDL_WR2", timings.ccdl_wr2.to_string()),
        ];
        self.card(
            label("memoryTiming.sections.tertiary"),
            Some(label("memoryTiming.sections.tertiaryNote")),
            None,
            false,
            self.mt_pair_grid(pairs, 2),
        )
    }

    fn mt_settings_card(&self, report: &MemoryTimingReport) -> AnyElement {
        let Some(settings) = report.settings.as_ref() else {
            return div().into_any_element();
        };
        let on_off = |value: bool| {
            if value {
                label("common.enabled")
            } else {
                label("common.disabled")
            }
        };
        let refresh = match settings.refresh_mode.as_str() {
            "normal" => label("memoryTiming.mode.normal"),
            "fgr" => label("memoryTiming.mode.fgr"),
            "mixed" => label("memoryTiming.mode.mixed"),
            "pbOnly" => label("memoryTiming.mode.pbOnly"),
            _ => label("memoryTiming.mode.unknown"),
        };
        let burst_ctrl = match settings.burst_ctrl {
            0 => label("memoryTiming.settings.dynamic"),
            1 => label("memoryTiming.settings.fixed"),
            value => value.to_string(),
        };
        let burst_length = match settings.burst_length {
            0 => "BL2",
            1 => "BL4",
            2 => "BL8",
            3 => "BL16",
            _ => "—",
        };
        let post = |raw: u32| {
            if raw == 0 {
                "0.5 tCK".to_string()
            } else {
                format!("{raw} tCK")
            }
        };
        let pairs = vec![
            (
                label("memoryTiming.settings.gearDown"),
                on_off(settings.gear_down),
            ),
            (
                label("memoryTiming.settings.powerDown"),
                on_off(settings.power_down),
            ),
            (
                label("memoryTiming.settings.aggressivePowerDown"),
                on_off(settings.aggressive_power_down),
            ),
            (label("memoryTiming.settings.refreshMode"), refresh),
            (
                label("memoryTiming.settings.cmd2t"),
                if settings.cmd2t == 0 { "1T" } else { "2T" }.to_string(),
            ),
            (label("memoryTiming.settings.burstCtrl"), burst_ctrl),
            (
                label("memoryTiming.settings.burstLength"),
                burst_length.to_string(),
            ),
            (
                label("memoryTiming.settings.ecc"),
                on_off(settings.dimm_ecc),
            ),
            (
                label("memoryTiming.settings.bankGroup"),
                format!(
                    "{} · BGS {}",
                    on_off(settings.bank_group_enable),
                    settings.bgs
                ),
            ),
            (
                label("memoryTiming.settings.nitro"),
                format!(
                    "{}/{}/{}",
                    settings.nitro_rx, settings.nitro_tx, settings.nitro_ctrl
                ),
            ),
            (
                label("memoryTiming.settings.rdPre"),
                format!("{} tCK", settings.rd_pre_raw),
            ),
            (
                label("memoryTiming.settings.wrPre"),
                format!("{} tCK", settings.wr_pre_raw),
            ),
            (
                label("memoryTiming.settings.rdPost"),
                post(settings.rd_post_raw),
            ),
            (
                label("memoryTiming.settings.wrPost"),
                post(settings.wr_post_raw),
            ),
            (
                label("memoryTiming.settings.uclkGtFclk"),
                on_off(settings.uclk_gt_fclk),
            ),
        ];
        self.card(
            label("memoryTiming.sections.settings"),
            Some(label("memoryTiming.sections.settingsNote")),
            None,
            false,
            self.mt_pair_grid(pairs, 2),
        )
    }

    fn mt_pair_grid<N: Into<String>>(&self, pairs: Vec<(N, String)>, columns: usize) -> AnyElement {
        let p = self.nav.palette;
        let pairs = pairs
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect::<Vec<(String, String)>>();
        let columns = columns.max(1);
        let rows = pairs
            .chunks(columns)
            .map(|chunk| {
                let cells = chunk.iter().map(|(name, value)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap(px(10.))
                        .px(px(6.))
                        .py(px(5.))
                        .border_b_1()
                        .border_color(p.stroke.opacity(0.45))
                        .child(
                            div()
                                .flex_none()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_features(tabular())
                                .text_size(theme::font(12.))
                                .text_color(p.ink)
                                .child(value.clone()),
                        )
                });
                let mut row = div().flex().w_full().gap(px(6.)).children(cells);
                for _ in chunk.len()..columns {
                    row = row.child(div().flex_1());
                }
                row
            })
            .collect::<Vec<_>>();
        div().flex().flex_col().children(rows).into_any_element()
    }

    fn mt_dimm_card(&self, dimm: &MemoryDimm) -> AnyElement {
        let p = self.nav.palette;
        let title = dimm_label(dimm.slot);
        let temp = fmt_millic(dimm.hub_temp_milli_c);
        let (status_text, status_tone, status_color) = match dimm.hub_status.as_str() {
            "ok" => (label("memoryTiming.dimm.status.ok"), "ok", p.network),
            "warn" => (label("memoryTiming.dimm.status.warn"), "warn", p.io),
            "crit" => (label("memoryTiming.dimm.status.crit"), "danger", p.danger),
            _ => (label("memoryTiming.dimm.status.unknown"), "plain", p.muted),
        };
        let cas = if dimm.jedec_cas.is_empty() {
            "—".to_string()
        } else {
            dimm.jedec_cas
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
                .join("/")
        };
        let jedec = if dimm.jedec_speed_mts > 0 {
            format!(
                "{} MT/s · CL {} · tAA {:.2} ns",
                dimm.jedec_speed_mts, cas, dimm.jedec_taa_ns
            )
        } else {
            "—".into()
        };
        let pmic = [dimm.pmic_manufacturer.as_str(), dimm.pmic_type.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty() && *part != "N/A")
            .collect::<Vec<_>>()
            .join(" · ");
        let pairs = vec![
            (
                label("memoryTiming.dimm.vendor"),
                if dimm.module_vendor.is_empty() {
                    "—".into()
                } else {
                    dimm.module_vendor.clone()
                },
            ),
            (
                label("memoryTiming.dimm.dram"),
                if dimm.dram_vendor.is_empty() {
                    "—".into()
                } else {
                    dimm.dram_vendor.clone()
                },
            ),
            (
                label("memoryTiming.dimm.die"),
                format!(
                    "{} · {} · {}R/{}LR",
                    if dimm.dram_stepping.is_empty() {
                        "—"
                    } else {
                        dimm.dram_stepping.as_str()
                    },
                    if dimm.die_density.is_empty() {
                        "—"
                    } else {
                        dimm.die_density.as_str()
                    },
                    dimm.ranks,
                    dimm.logical_ranks
                ),
            ),
            (
                label("memoryTiming.dimm.width"),
                format!(
                    "{} bit · {} sub · {}x{}",
                    dimm.bus_width_bits, dimm.sub_channels, dimm.device_width_bits, dimm.die_count
                ),
            ),
            (
                label("memoryTiming.dimm.package"),
                if dimm.package.is_empty() {
                    "—".into()
                } else {
                    dimm.package.clone()
                },
            ),
            (
                label("memoryTiming.dimm.type"),
                format!(
                    "{} · {}",
                    if dimm.module_type.is_empty() {
                        "—"
                    } else {
                        dimm.module_type.as_str()
                    },
                    if dimm.heat_spreader {
                        "Heatsink"
                    } else {
                        "Bare"
                    }
                ),
            ),
            (
                label("memoryTiming.dimm.height"),
                format!("{} · {}", dimm.height, dimm.thickness),
            ),
            (
                label("memoryTiming.dimm.tempRange"),
                if dimm.temp_range.is_empty() {
                    "—".into()
                } else {
                    dimm.temp_range.clone()
                },
            ),
            (
                label("memoryTiming.dimm.manufactured"),
                if dimm.manufactured.is_empty() {
                    "—".into()
                } else {
                    dimm.manufactured.clone()
                },
            ),
            (
                label("memoryTiming.dimm.serial"),
                if dimm.serial.is_empty() {
                    "—".into()
                } else {
                    dimm.serial.clone()
                },
            ),
            (
                label("memoryTiming.dimm.spd"),
                format!(
                    "{} · {} {}",
                    dimm.spd_revision, dimm.spd_device, dimm.spd_device_vendor
                ),
            ),
            (
                label("memoryTiming.dimm.pmic"),
                if pmic.is_empty() { "—".into() } else { pmic },
            ),
            (
                label("memoryTiming.dimm.thermal"),
                if dimm.thermal_sensor.is_empty() {
                    "—".into()
                } else {
                    dimm.thermal_sensor.clone()
                },
            ),
            (label("memoryTiming.dimm.jedec"), jedec),
            (
                label("memoryTiming.dimm.voltages"),
                if dimm.voltages.is_empty() {
                    "—".into()
                } else {
                    dimm.voltages.clone()
                },
            ),
        ];
        let limit_hint = match (dimm.hub_high_limit_milli_c, dimm.hub_crit_limit_milli_c) {
            (Some(high), Some(crit)) => Some(tr!(
                "memoryTiming.dimm.limit",
                high = format!("{:.1}", high as f32 / 1000.0),
                crit = format!("{:.1}", crit as f32 / 1000.0)
            )),
            _ => None,
        };
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .mb(px(10.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(6.))
                            .bg(p.memory.opacity(0.16))
                            .text_size(theme::font(11.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.memory)
                            .child(title),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::font(15.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .child(format!(
                                        "{} · {}",
                                        fmt_capacity(dimm.capacity_mb),
                                        if dimm.part_number.is_empty() {
                                            "—"
                                        } else {
                                            dimm.part_number.as_str()
                                        }
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(theme::font(11.))
                                    .text_color(p.muted)
                                    .font_features(tabular())
                                    .child(format!(
                                        "0x{:02X} · {}R · {}",
                                        dimm.smbus_address,
                                        dimm.ranks,
                                        if dimm.module_vendor.is_empty() {
                                            "—"
                                        } else {
                                            dimm.module_vendor.as_str()
                                        }
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(theme::font(10.))
                            .text_color(p.muted)
                            .child(label("memoryTiming.dimm.temp")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(theme::font(20.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .font_features(tabular())
                                    .text_color(status_color)
                                    .child(temp),
                            )
                            .child(self.state_pill(status_text, status_tone)),
                    )
                    .when_some(limit_hint, |d, hint| {
                        d.child(
                            div()
                                .text_size(theme::font(10.))
                                .text_color(p.faint)
                                .child(hint),
                        )
                    }),
            );
        let body = div().flex().flex_col().gap(px(10.)).child(header).child(
            div()
                .pt(px(8.))
                .border_t_1()
                .border_color(p.stroke)
                .child(self.mt_pair_grid(pairs, 2)),
        );
        self.card(
            format!(
                "{} · {}",
                dimm_label(dimm.slot),
                fmt_capacity(dimm.capacity_mb)
            ),
            None,
            None,
            dimm.hub_status == "crit",
            body,
        )
    }

    fn mt_sensors_card(&self, report: &MemoryTimingReport) -> AnyElement {
        let sensors = &report.sensors;
        let temp = |value: Option<f32>| {
            value
                .map(|value| format!("{value:.1} °C"))
                .unwrap_or_else(|| "—".into())
        };
        let volts = |value: Option<f32>| {
            value
                .map(|value| format!("{value:.3} V"))
                .unwrap_or_else(|| "—".into())
        };
        let watts = |value: Option<f32>| {
            value
                .map(|value| format!("{value:.1} W"))
                .unwrap_or_else(|| "—".into())
        };
        let pairs = vec![
            (label("memoryTiming.sensor.tctl"), temp(sensors.tctl_c)),
            (label("memoryTiming.sensor.dieAvg"), temp(sensors.die_avg_c)),
            (label("memoryTiming.sensor.ccd1"), temp(sensors.ccd_c[0])),
            (label("memoryTiming.sensor.ccd2"), temp(sensors.ccd_c[1])),
            (label("memoryTiming.sensor.vdd"), volts(sensors.vdd_v)),
            (label("memoryTiming.sensor.socV"), volts(sensors.soc_v)),
            (label("memoryTiming.sensor.vddp"), volts(sensors.vddp_v)),
            (
                label("memoryTiming.sensor.vddgCcd"),
                volts(sensors.vddg_ccd_v),
            ),
            (
                label("memoryTiming.sensor.vddgIod"),
                volts(sensors.vddg_iod_v),
            ),
            (
                label("memoryTiming.sensor.packageW"),
                watts(sensors.package_w),
            ),
            (label("memoryTiming.sensor.ppt"), watts(sensors.ppt_w)),
            (
                label("memoryTiming.sensor.boostLimit"),
                sensors
                    .boost_limit_mhz
                    .map(|value| format!("{value} MHz"))
                    .unwrap_or_else(|| "—".into()),
            ),
            (
                label("memoryTiming.sensor.dramRead"),
                sensors
                    .dram_read_gbs
                    .map(|value| format!("{value:.1} GB/s"))
                    .unwrap_or_else(|| "—".into()),
            ),
            (
                label("memoryTiming.sensor.dramWrite"),
                sensors
                    .dram_write_gbs
                    .map(|value| format!("{value:.1} GB/s"))
                    .unwrap_or_else(|| "—".into()),
            ),
        ];
        self.card(
            label("memoryTiming.sections.sensors"),
            Some(label("memoryTiming.sections.sensorsNote")),
            None,
            false,
            self.mt_pair_grid(pairs, 2),
        )
    }

    fn mt_pmic_card(&self, report: &MemoryTimingReport) -> AnyElement {
        let p = self.nav.palette;
        if report.pmics.is_empty() {
            return self.card(
                label("memoryTiming.sections.pmic"),
                Some(label("memoryTiming.sections.pmicNote")),
                None,
                false,
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("memoryTiming.pmic.none")),
            );
        }
        let panels =
            report
                .pmics
                .iter()
                .enumerate()
                .map(|(index, pmic)| {
                    let label_text = (b'A' + index.min(25) as u8) as char;
                    let title = tr!(
                        "memoryTiming.pmic.title",
                        label = label_text.to_string(),
                        address = format!("{:02X}", pmic.address)
                    );
                    let fault = pmic.high_temp_warning
                        || pmic.over_voltage
                        || pmic.under_voltage
                        || pmic.high_current
                        || pmic.current_limit_hit
                        || pmic.power_not_good
                        || pmic.other_faults;
                    let mut faults = Vec::new();
                    if pmic.high_temp_warning {
                        faults.push(label("memoryTiming.pmic.highTemp"));
                    }
                    if pmic.over_voltage {
                        faults.push(label("memoryTiming.pmic.overVoltage"));
                    }
                    if pmic.under_voltage {
                        faults.push(label("memoryTiming.pmic.underVoltage"));
                    }
                    if pmic.high_current {
                        faults.push(label("memoryTiming.pmic.highCurrent"));
                    }
                    if pmic.current_limit_hit {
                        faults.push(label("memoryTiming.pmic.currentLimit"));
                    }
                    if pmic.power_not_good {
                        faults.push(label("memoryTiming.pmic.powerNotGood"));
                    }
                    if pmic.other_faults {
                        faults.push(label("memoryTiming.pmic.otherFault"));
                    }
                    let rail = |title: String, live: i32, target: i32| {
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .px(px(9.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.stroke.opacity(0.7))
                            .bg(p.control_face)
                            .child(
                                div()
                                    .text_size(theme::font(10.))
                                    .text_color(p.muted)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .font_features(tabular())
                                    .text_size(theme::font(14.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .text_color(p.ink)
                                    .child(fmt_mv(live)),
                            )
                            .when(target > 0, |d| {
                                d.child(
                                    div()
                                        .text_size(theme::font(9.))
                                        .text_color(p.faint)
                                        .font_features(tabular())
                                        .child(tr!("memoryTiming.pmic.target", value = target)),
                                )
                            })
                    };
                    let mut rails = vec![
                        rail(
                            label("memoryTiming.pmic.vdd"),
                            pmic.vdd_mv,
                            pmic.vdd_target_mv,
                        )
                        .into_any_element(),
                        rail(
                            label("memoryTiming.pmic.vddq"),
                            pmic.vddq_mv,
                            pmic.vddq_target_mv,
                        )
                        .into_any_element(),
                        rail(
                            label("memoryTiming.pmic.vpp"),
                            pmic.vpp_mv,
                            pmic.vpp_target_mv,
                        )
                        .into_any_element(),
                        rail(label("memoryTiming.pmic.vin"), pmic.vin_mv, 0).into_any_element(),
                        rail(
                            label("memoryTiming.pmic.v18"),
                            pmic.vout18_mv,
                            pmic.vout18_target_mv,
                        )
                        .into_any_element(),
                        rail(
                            label("memoryTiming.pmic.v10"),
                            pmic.vout10_mv,
                            pmic.vout10_target_mv,
                        )
                        .into_any_element(),
                    ];
                    let mut rail_rows = Vec::new();
                    while !rails.is_empty() {
                        let count = rails.len().min(3);
                        let row: Vec<_> = rails.drain(..count).collect();
                        rail_rows.push(div().flex().gap(px(6.)).children(row));
                    }
                    let grid = div().flex().flex_col().gap(px(6.)).children(rail_rows);
                    let telemetry = div()
                        .flex()
                        .flex_wrap()
                        .gap(px(14.))
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .font_features(tabular())
                        .child(tr!(
                            "memoryTiming.pmic.power",
                            total = format!("{:.2}", pmic.total_w),
                            vdd = format!("{:.2}", pmic.vdd_w),
                            vddq = format!("{:.2}", pmic.vddq_w),
                            vpp = format!("{:.2}", pmic.vpp_w)
                        ))
                        .child(tr!(
                            "memoryTiming.pmic.current",
                            vdd = format!("{:.2}", pmic.vdd_current_a),
                            vddq = format!("{:.2}", pmic.vddq_current_a),
                            vpp = format!("{:.2}", pmic.vpp_current_a)
                        ));
                    let mut body = div()
                        .flex()
                        .flex_col()
                        .gap(px(9.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(theme::font(12.))
                                        .font_weight(theme::LABEL_WEIGHT)
                                        .child(title),
                                )
                                .child(self.state_pill(
                                    if fault {
                                        label("memoryTiming.pmic.fault")
                                    } else {
                                        label("memoryTiming.pmic.ok")
                                    },
                                    if fault { "danger" } else { "ok" },
                                )),
                        )
                        .child(grid)
                        .child(telemetry);
                    if !faults.is_empty() {
                        body =
                            body.child(div().flex().flex_wrap().gap(px(5.)).children(
                                faults.into_iter().map(|text| self.mt_chip(text, p.danger)),
                            ));
                    }
                    let mut meta = Vec::new();
                    if !pmic.vendor.is_empty() || !pmic.revision.is_empty() {
                        meta.push(
                            format!("{} {}", pmic.vendor, pmic.revision)
                                .trim()
                                .to_string(),
                        );
                    }
                    if !pmic.mode.is_empty() {
                        meta.push(pmic.mode.clone());
                    }
                    if !pmic.pmic_temp.is_empty() {
                        meta.push(format!(
                            "{}: {}",
                            label("memoryTiming.pmic.temp"),
                            pmic.pmic_temp
                        ));
                    }
                    if !pmic.switching_frequency.is_empty() {
                        meta.push(format!(
                            "{}: {}",
                            label("memoryTiming.pmic.switching"),
                            pmic.switching_frequency
                        ));
                    }
                    if !meta.is_empty() {
                        body = body.child(
                            div()
                                .text_size(theme::font(10.))
                                .text_color(p.faint)
                                .child(meta.join(" · ")),
                        );
                    }
                    body.into_any_element()
                })
                .collect::<Vec<_>>();
        let content = div()
            .flex()
            .flex_wrap()
            .gap(px(16.))
            .items_start()
            .children(
                panels
                    .into_iter()
                    .map(|panel| div().flex_1().min_w(px(300.)).child(panel)),
            )
            .into_any_element();
        self.card(
            label("memoryTiming.sections.pmic"),
            Some(label("memoryTiming.sections.pmicNote")),
            None,
            false,
            content,
        )
    }
}
