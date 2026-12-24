//! The tray icon's right click menu: a small window at the pointer, drawn in
//! the interface's own language rather than as a native popup menu.
use std::sync::OnceLock;

use argus_core::tr;
use gpui_kit::*;

use super::Desktop;
use super::theme::{self, Palette, label};
use super::widgets;
use crate::{
    native_runtime::{Host, HostEvent},
    updater::UpdatePhase,
};

/// Empty space around the surface for its shadow.
const SHADOW: f32 = 10.;
/// The surface's width and the window's height, in the full and compact modes.
const FULL: (f32, f32) = (300., 462.);
const COMPACT: (f32, f32) = (250., 272.);
const PADDING: f32 = 12.;
/// How many processes the full menu lists.
const BUSIEST: usize = 3;

/// Opens the menu at the pointer, up and to the left of it. `full` shows the
/// readings with the busiest processes; otherwise only compact readings.
/// `bits` is the lists' network unit (`netUnit`): the readings follow it.
pub(in crate::frontend) fn open(
    host: Host,
    full: bool,
    bits: bool,
    _window: &mut Window,
    cx: &mut Context<Desktop>,
) {
    let (width, height) = if full { FULL } else { COMPACT };
    let size = size(px(width + 2. * SHADOW), px(height + 2. * SHADOW));
    let origin = crate::platform::popup_origin_at_pointer(size)
        .or_else(|| {
            cx.primary_display()
                .map(|display| display.visible_bounds().origin)
        })
        .unwrap_or_else(|| point(px(0.), px(0.)));
    // A test instance opens the menu without taking the foreground, and so is
    // not closed by a change of it either.
    let activate = !test_instance();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, size))),
        titlebar: None,
        focus: activate,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        inactive_frame_interval: None,
        ..Default::default()
    };
    let viewing = host.clone();
    // The window is made at once: its view takes the readings as it is built.
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| TrayMenu::new(viewing, full, bits, activate, window, cx))
    });
    if let Err(error) = opened {
        argus_core::diagnostics::warn(
            "tray menu window",
            argus_core::diagnostics::error_chain(error.as_ref()),
        );
    }
}

/// Whether this is an isolated `--test` instance.
fn test_instance() -> bool {
    static TEST: OnceLock<bool> = OnceLock::new();
    *TEST.get_or_init(|| {
        let args: Vec<_> = std::env::args().collect();
        args.iter().any(|arg| arg == "--test")
            && args.windows(2).any(|pair| {
                pair[0] == "--identifier" && pair[1].starts_with("dev.argusx.taskmanager.test.")
            })
    })
}

/// A percentage as the interface writes it.
fn percent(value: f64) -> String {
    crate::regional::number!("{value:.0}%")
}

/// What the menu shows about the machine, taken once when it opens: the menu
/// lives for seconds, so it needs no live readings.
#[derive(Default)]
struct Readings {
    /// A snapshot was available when the menu opened.
    present: bool,
    cpu: f64,
    cpu_kernel: f64,
    mem_used: f64,
    mem_total: f64,
    gpu: Option<f64>,
    gpu_name: Option<String>,
    rx: f64,
    tx: f64,
    /// The busiest processes: name and CPU percent, highest first.
    top: Vec<(String, f64)>,
}

impl Readings {
    fn take(host: &Host) -> Self {
        let snapshot = host.latest().0.read().unwrap().clone();
        let Some(snapshot) = snapshot else {
            return Self::default();
        };
        let system = &snapshot.system;
        let gpu = snapshot
            .hardware
            .gpus
            .iter()
            .max_by(|a, b| a.util.total_cmp(&b.util));
        let (rx, tx) = snapshot
            .hardware
            .nics
            .iter()
            .fold((0u64, 0u64), |(rx, tx), nic| (rx + nic.rx, tx + nic.tx));
        let mut busiest: Vec<&argus_core::ProcessRow> = snapshot
            .processes
            .iter()
            .filter(|process| process.pid > 0)
            .collect();
        busiest.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        Self {
            present: true,
            cpu: f64::from(system.cpu),
            cpu_kernel: f64::from(system.cpu_kernel),
            mem_used: system.mem_used as f64,
            mem_total: system.mem_total as f64,
            gpu: gpu.map(|gpu| f64::from(gpu.util)),
            gpu_name: gpu.map(|gpu| gpu.info.name.clone()),
            rx: rx as f64,
            tx: tx as f64,
            top: busiest
                .into_iter()
                .take(BUSIEST)
                .map(|process| {
                    let name = process
                        .description
                        .as_deref()
                        .filter(|description| !description.trim().is_empty())
                        .unwrap_or(&process.name)
                        .to_owned();
                    (name, f64::from(process.cpu))
                })
                .collect(),
        }
    }

    fn memory_percent(&self) -> Option<f64> {
        (self.mem_total > 0.).then(|| self.mem_used / self.mem_total * 100.)
    }
}

/// What an action does, for the rows of the menu's action area.
#[derive(Clone, Copy)]
enum Action {
    Show,
    Update,
    Quit,
}

struct TrayMenu {
    host: Host,
    full: bool,
    /// Network rates in bits per second (the lists' `netUnit`).
    bits: bool,
    readings: Readings,
    /// The version of an update that is offered or ready, if any.
    update: Option<String>,
    focus: FocusHandle,
    /// Whether the window has ever been active: one that never took the
    /// foreground (a test instance) is not closed by losing it.
    active: bool,
    _activation: Option<Subscription>,
}

impl TrayMenu {
    fn new(
        host: Host,
        full: bool,
        bits: bool,
        activate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let deferred = focus.clone();
        window.defer(cx, move |window, cx| deferred.focus(window, cx));
        let status = crate::commands::update_status(&host);
        let update = status
            .version
            .clone()
            .filter(|_| matches!(status.state, UpdatePhase::Available | UpdatePhase::Ready));
        let readings = Readings::take(&host);
        let active = window.is_window_active();
        let activation = activate.then(|| {
            cx.observe_window_activation(
                window,
                |this: &mut Self, window, _: &mut Context<Self>| {
                    if window.is_window_active() {
                        this.active = true;
                    } else if this.active {
                        window.remove_window();
                    }
                },
            )
        });
        Self {
            host,
            full,
            bits,
            readings,
            update,
            focus,
            active,
            _activation: activation,
        }
    }

    /// The product, its version, and the line under them in the full mode.
    fn header(&self, p: &Palette) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(13.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(argus_app::config::product_name()),
            )
            .child(
                div()
                    .ml_auto()
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn separator(&self, p: &Palette) -> Div {
        div().flex_shrink_0().h(px(1.)).bg(p.stroke)
    }

    /// One reading of the full menu: its name, the figure to the right of it
    /// and a line of detail under them.
    fn reading(&self, p: &Palette, name: String, figure: String, detail: String) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(name),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(theme::font(13.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(figure),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(detail),
            )
    }

    /// One reading of the compact menu: its name with the figure at the end.
    fn compact_reading(&self, p: &Palette, name: String, figure: String) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.))
            .h(px(22.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(name),
            )
            .child(
                div()
                    .ml_auto()
                    .text_size(theme::font(12.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(figure),
            )
    }

    fn missing(&self) -> String {
        label("format.missing")
    }

    fn cpu_figure(&self) -> String {
        if self.readings.present {
            percent(self.readings.cpu)
        } else {
            self.missing()
        }
    }

    fn cpu_detail(&self) -> String {
        if self.readings.present {
            tr!(
                "tray.menu.cpuDetail",
                kernel = theme::cpu(self.readings.cpu_kernel)
            )
        } else {
            self.missing()
        }
    }

    fn memory_figure(&self) -> String {
        match self.readings.memory_percent() {
            Some(value) => percent(value),
            None => self.missing(),
        }
    }

    fn memory_detail(&self) -> String {
        if !self.readings.present {
            return self.missing();
        }
        tr!(
            "memory.overview.usedValue",
            used = theme::memory(self.readings.mem_used),
            total = theme::memory(self.readings.mem_total)
        )
    }

    fn gpu_figure(&self) -> String {
        self.readings
            .gpu
            .map(percent)
            .unwrap_or_else(|| self.missing())
    }

    fn gpu_detail(&self) -> String {
        self.readings
            .gpu_name
            .clone()
            .unwrap_or_else(|| self.missing())
    }

    fn network_figure(&self) -> String {
        if !self.readings.present {
            return self.missing();
        }
        let total = self.readings.rx + self.readings.tx;
        if total > 0. {
            theme::network(total, self.bits)
        } else {
            theme::idle_rate(self.bits)
        }
    }

    fn network_detail(&self) -> String {
        if !self.readings.present {
            return self.missing();
        }
        tr!(
            "performance.network.sub",
            rx = theme::network(self.readings.rx, self.bits),
            tx = theme::network(self.readings.tx, self.bits)
        )
    }

    fn readings_block(&self, p: &Palette) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap(px(9.))
            .child(self.reading(
                p,
                label("common.resource.cpu"),
                self.cpu_figure(),
                self.cpu_detail(),
            ))
            .child(self.reading(
                p,
                label("common.resource.memory"),
                self.memory_figure(),
                self.memory_detail(),
            ))
            .child(self.reading(
                p,
                label("common.resource.gpu"),
                self.gpu_figure(),
                self.gpu_detail(),
            ))
            .child(self.reading(
                p,
                label("common.resource.network"),
                self.network_figure(),
                self.network_detail(),
            ))
    }

    fn compact_readings(&self, p: &Palette) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap(px(2.))
            .child(self.compact_reading(p, label("common.resource.cpu"), self.cpu_figure()))
            .child(self.compact_reading(p, label("common.resource.memory"), self.memory_figure()))
            .child(self.compact_reading(p, label("common.resource.gpu"), self.gpu_figure()))
            .child(self.compact_reading(p, label("common.resource.network"), self.network_figure()))
    }

    /// The busiest processes by CPU, as the full menu lists them.
    fn busiest(&self, p: &Palette) -> Div {
        let rows = if self.readings.top.is_empty() {
            vec![
                div()
                    .flex_shrink_0()
                    .h(px(20.))
                    .text_color(p.faint)
                    .child(self.missing())
                    .into_any_element(),
            ]
        } else {
            self.readings
                .top
                .iter()
                .map(|(name, cpu)| {
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(8.))
                        .h(px(20.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::font(12.))
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex_shrink_0()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(percent(*cpu)),
                        )
                        .into_any_element()
                })
                .collect()
        };
        div()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex_shrink_0()
                    .pb(px(2.))
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .child(label("tray.menu.top")),
            )
            .children(rows)
    }

    fn action(
        &self,
        p: &Palette,
        action: Action,
        glyph: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, color) = match action {
            Action::Show => ("tray-menu-show", p.ink),
            Action::Update => ("tray-menu-update", p.ink),
            Action::Quit => ("tray-menu-quit", p.ink),
        };
        div()
            .id(id)
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(4.))
            .text_size(theme::font(12.))
            .text_color(color)
            .hover(move |style| style.bg(p.hover))
            .child(theme::icon(glyph, p.muted).size(px(14.)))
            .child(text)
            .on_click(cx.listener(move |this, _, window, _| this.run(action, window)))
    }

    fn actions(&self, p: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (update, glyph) = match &self.update {
            Some(version) => (
                tr!("tray.update", version = format!("v{version}")),
                "UpdateIcon",
            ),
            None => (label("settings.update.check"), "UpdateIcon"),
        };
        vec![
            self.action(p, Action::Show, "ComputerIcon", tr!("tray.show"), cx)
                .into_any_element(),
            self.action(p, Action::Update, glyph, update, cx)
                .into_any_element(),
            self.action(p, Action::Quit, "SignOutIcon", tr!("tray.quit"), cx)
                .into_any_element(),
        ]
    }

    /// Runs an action and closes the menu. Opening the window comes first so
    /// that the dialog the update asks for finds it open.
    fn run(&mut self, action: Action, window: &mut Window) {
        window.remove_window();
        match action {
            Action::Show => crate::shell::show_main(&self.host),
            Action::Update => {
                if self.update.is_none() {
                    crate::commands::check_update(&self.host);
                }
                crate::shell::show_main(&self.host);
                self.host.emit(HostEvent::ShowUpdate);
            }
            Action::Quit => self.host.exit(0),
        }
    }

    fn body(&self, p: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut body = vec![self.header(p).into_any_element()];
        body.push(self.separator(p).into_any_element());
        if self.full {
            body.push(self.readings_block(p).into_any_element());
            body.push(self.separator(p).into_any_element());
            body.push(self.busiest(p).into_any_element());
        } else {
            body.push(self.compact_readings(p).into_any_element());
        }
        // The actions sit at the bottom, whatever the readings took.
        body.push(div().flex_1().into_any_element());
        body.push(self.separator(p).into_any_element());
        body.extend(self.actions(p, cx));
        body
    }
}

impl Render for TrayMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let body = self.body(&p, cx);
        div()
            .id("tray-menu")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .size_full()
            .p(px(SHADOW))
            .child(
                div()
                    .id("tray-menu-surface")
                    .occlude()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(PADDING))
                    .overflow_hidden()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.stroke_strong)
                    .bg(widgets::solid(p.flyout))
                    .shadow(widgets::flyout_shadow(p.dark))
                    .text_color(p.ink)
                    .text_size(theme::font(12.))
                    .line_height(theme::line_height())
                    .children(body),
            )
    }
}
