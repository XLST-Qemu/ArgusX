//! Data and history: the sampling interval and the background intervals,
//! freeing memory while the window is hidden, the byte and network units and
//! clearing the history. The history's own cards are in `history::settings`.
use super::*;
use crate::frontend::units::{self, ByteUnit, ByteUnitExt, MEGA};

/// The setting that holds the background interval for `away`
/// ("minimized" or "tray").
fn background_field(away: &str) -> &'static str {
    if away == "minimized" {
        "minimizedInterval"
    } else {
        "trayInterval"
    }
}

impl Desktop {
    // ---- Data -------------------------------------------------------------------

    pub(super) fn data_cards(
        &mut self,
        settings: &Value,
        cards: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let intervals = [500u64, 1000, 2000, 5000];
        let current = self.interval;
        let interval = self.select(
            "sample-interval",
            label("shell.interval.label"),
            intervals
                .iter()
                .map(|ms| {
                    tr!(
                        "shell.interval.option",
                        seconds = crate::regional::seconds(*ms)
                    )
                })
                .collect(),
            intervals.iter().position(|ms| *ms == current),
            false,
            move |this, index, window, cx| {
                this.act(FrontendAction::Interval(intervals[index]), window, cx)
            },
            cx,
        );
        cards.push(self.setting_text(
            "interval",
            "TimerIcon",
            "shell.interval.label",
            "settings.data.intervalDesc",
            vec![interval],
        ));
        cards.push(self.background_card(
            "settings",
            "minimizedInterval",
            "MinimizeIcon",
            "minimized",
            cx,
        ));
        cards.push(self.background_card("data", "trayInterval", "TimerIcon", "tray", cx));
        let minutes = self.release_hidden_minutes();
        let release = self.select(
            "settings-release-hidden",
            label("settings.data.releaseHidden.title"),
            RELEASE_HIDDEN_MINUTES
                .iter()
                .map(|m| match m {
                    0 => label("settings.data.releaseHidden.never"),
                    _ => tr!("settings.data.releaseHidden.option", minutes = *m),
                })
                .collect(),
            RELEASE_HIDDEN_MINUTES.iter().position(|m| *m == minutes),
            false,
            move |this, index, window, cx| {
                this.preference(
                    "memory.releaseHidden",
                    json!(RELEASE_HIDDEN_MINUTES[index]),
                    window,
                    cx,
                );
            },
            cx,
        );
        cards.push(self.setting_text(
            "releaseHidden",
            "MemoryIcon",
            "settings.data.releaseHidden.title",
            "settings.data.releaseHidden.desc",
            vec![release],
        ));
        let byte_unit = ByteUnit::load(&self.prefs);
        let byte_units = self.select(
            "settings-byte-unit",
            label("settings.data.byteUnit.title"),
            ByteUnit::ALL
                .iter()
                .map(|unit| label(&format!("settings.data.byteUnit.{}", unit.key())))
                .collect(),
            ByteUnit::ALL.iter().position(|unit| *unit == byte_unit),
            false,
            move |this, index, window, cx| {
                this.preference(
                    units::PREFERENCE,
                    json!(ByteUnit::ALL[index].key()),
                    window,
                    cx,
                );
            },
            cx,
        );
        cards.push(self.setting_text(
            "byteUnit",
            "ByteUnitIcon",
            "settings.data.byteUnit.title",
            "settings.data.byteUnit.desc",
            vec![byte_units],
        ));
        let unit = self.prefs.get::<String>("netUnit", "bytes".into());
        let units = self.segments(
            "setting-netUnit",
            vec![
                (
                    byte_unit.rate_symbol(MEGA).into(),
                    None,
                    FrontendAction::Preference("netUnit".into(), json!("bytes")),
                    unit != "bits",
                ),
                (
                    "Mbps".into(),
                    None,
                    FrontendAction::Preference("netUnit".into(), json!("bits")),
                    unit == "bits",
                ),
            ],
            cx,
        );
        cards.push(self.setting_text(
            "netUnit",
            "TransferIcon",
            "settings.data.netUnit.title",
            "settings.data.netUnit.desc",
            vec![units],
        ));
        let import = self
            .btn(
                "import-config",
                label("settings.data.config.import"),
                Some("DownloadIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.ask(
                    label("settings.data.config.importConfirmTitle"),
                    label("settings.data.config.importConfirmBody"),
                    label("settings.data.config.importConfirm"),
                    true,
                    |this, window, cx| {
                        this.request(
                            crate::app_command::AppCommand::ImportConfig { path: None },
                            None,
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    },
                    window,
                    cx,
                );
            }))
            .into_any_element();
        let export = self
            .btn(
                "export-config",
                label("settings.data.config.export"),
                Some("UploadIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::ExportConfig { path: None },
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }))
            .into_any_element();
        cards.push(self.setting_text(
            "configTransfer",
            "SettingsIcon",
            "settings.data.config.title",
            "settings.data.config.desc",
            vec![import, export],
        ));
        self.history_setting_cards(settings, cards, window, cx);
    }

    pub(in crate::frontend) fn clear_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let size = theme::bytes(
            self.data
                .get("historyUsage")
                .map(|v| number(v, "bytes"))
                .unwrap_or(0.),
            false,
        );
        self.ask(
            label("settings.data.history.confirm.title"),
            tr!("settings.data.history.confirm.body", size = size),
            label("settings.data.history.clear"),
            true,
            |this, window, cx| {
                if this.options.fixture.is_some() {
                    return;
                }
                this.overlay.busy.insert("clearHistory".into());
                this.request(
                    crate::app_command::AppCommand::ClearHistory,
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    /// How often to sample while minimized or in the tray; under 5 s only
    /// after a warning.
    pub(in crate::frontend) fn background_select(
        &self,
        place: &str,
        away: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let settings = &self.data["settings"];
        let current = settings[background_field(away)].as_u64();
        let choices = crate::settings::BACKGROUND_INTERVALS;
        self.select(
            format!("{place}-background-{away}"),
            label(&format!("settings.data.{away}.title")),
            choices
                .iter()
                .map(|ms| {
                    tr!(
                        "shell.interval.option",
                        seconds = crate::regional::seconds(*ms)
                    )
                })
                .collect(),
            choices.iter().position(|ms| Some(*ms) == current),
            false,
            move |this, index, window, cx| {
                let ms = choices[index];
                let save = move |this: &mut Desktop,
                                 window: &mut Window,
                                 cx: &mut Context<Desktop>| {
                    let settings = &this.data["settings"];
                    let mut minimized = settings["minimizedInterval"].as_u64().unwrap_or(10000);
                    let mut tray = settings["trayInterval"].as_u64().unwrap_or(10000);
                    if away == "minimized" {
                        minimized = ms;
                    } else {
                        tray = ms;
                    }
                    this.request(
                        crate::app_command::AppCommand::SetBackgroundIntervals { minimized, tray },
                        Some("settings"),
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                };
                if ms >= 5000 {
                    save(this, window, cx);
                } else {
                    let seconds = crate::regional::seconds(ms);
                    this.ask(
                        label(&format!("shell.background.confirm.{away}.title")),
                        argus_core::i18n::format(
                            &format!("shell.background.confirm.{away}.body"),
                            &[("seconds", &seconds)],
                        ),
                        tr!("shell.background.confirm.accept", seconds = seconds),
                        false,
                        save,
                        window,
                        cx,
                    );
                }
            },
            cx,
        )
    }

    /// A background interval's card.
    pub(in crate::frontend) fn background_card(
        &self,
        place: &str,
        id: &str,
        glyph: &str,
        away: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let select = self.background_select(place, away, cx);
        self.setting_text(
            id,
            glyph,
            &format!("settings.data.{away}.title"),
            &format!("settings.data.{away}.desc"),
            vec![select],
        )
    }
}
