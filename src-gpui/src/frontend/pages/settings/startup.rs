//! Startup and background: the page a start opens on, closing to the tray,
//! the page restored from the tray, and the tray icon style.
use super::*;

impl Desktop {
    /// The page a start opens on (`startPage`): any page but Settings, named
    /// as in the navigation; the card wears the chosen page's icon.
    pub(super) fn start_page_setting(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = start_page(&self.prefs.get("startPage", Value::Null));
        let pages = start_pages().collect::<Vec<_>>();
        let glyph = pages
            .iter()
            .find(|(page, _)| *page == current)
            .map_or(PAGES[0].1, |(_, glyph)| glyph);
        let select = self.select(
            "settings-start-page",
            label("settings.startup.startPage.title"),
            pages
                .iter()
                .map(|(page, _)| label(&format!("shell.page.{page}")))
                .collect(),
            pages.iter().position(|(page, _)| *page == current),
            false,
            move |this, index, window, cx| {
                this.preference("startPage", json!(pages[index].0), window, cx);
            },
            cx,
        );
        self.setting_text(
            "startPage",
            glyph,
            "settings.startup.startPage.title",
            "settings.startup.startPage.desc",
            vec![select],
        )
    }

    pub(super) fn tray_visible_setting(
        &self,
        settings: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible = settings["trayVisible"].as_bool().unwrap_or(true);
        let toggle = self.toggle(
            "trayVisible",
            label("settings.startup.trayVisible.title"),
            visible,
            false,
            |this, on, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetTray {
                        icon: None,
                        visible: Some(on),
                    },
                    Some("settings"),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
        self.setting_text(
            "trayVisible",
            "TrayIcon",
            "settings.startup.trayVisible.title",
            "settings.startup.trayVisible.desc",
            vec![toggle],
        )
    }

    pub(in crate::frontend) fn tray_page_setting(&self, cx: &mut Context<Self>) -> AnyElement {
        let modes = ["current", "default"];
        let current = self.prefs.get::<String>("trayPage", "current".into());
        let select = self.select(
            "settings-tray-page",
            label("settings.startup.trayPage.title"),
            modes
                .iter()
                .map(|mode| label(&format!("settings.startup.trayPage.{mode}")))
                .collect(),
            Some(modes.iter().position(|mode| *mode == current).unwrap_or(0)),
            false,
            move |this, index, window, cx| {
                this.preference("trayPage", json!(modes[index]), window, cx);
            },
            cx,
        );
        self.setting_text(
            "trayPage",
            "AppIcon",
            "settings.startup.trayPage.title",
            "settings.startup.trayPage.desc",
            vec![select],
        )
    }

    /// What a right click on the tray icon opens (`trayMenu`): the readings,
    /// the busiest processes and the actions, or compact readings and actions.
    pub(in crate::frontend) fn tray_menu_setting(&self, cx: &mut Context<Self>) -> AnyElement {
        let modes = ["full", "compact"];
        let current = self.prefs.get::<String>("trayMenu", "full".into());
        let select = self.select(
            "settings-tray-menu",
            label("settings.startup.trayMenu.title"),
            modes
                .iter()
                .map(|mode| label(&format!("settings.startup.trayMenu.{mode}")))
                .collect(),
            Some(modes.iter().position(|mode| *mode == current).unwrap_or(0)),
            false,
            move |this, index, window, cx| {
                this.preference("trayMenu", json!(modes[index]), window, cx);
            },
            cx,
        );
        self.setting_text(
            "trayMenu",
            "TrayIcon",
            "settings.startup.trayMenu.title",
            "settings.startup.trayMenu.desc",
            vec![select],
        )
    }

    pub(super) fn tray_icon_setting(&self, settings: &Value, cx: &mut Context<Self>) -> AnyElement {
        use crate::settings::TrayIcon;
        let choices = [
            ("logo", "settings.startup.trayIcon.logo", TrayIcon::Logo),
            ("load", "settings.startup.trayIcon.load", TrayIcon::Load),
            ("share", "settings.startup.trayIcon.share", TrayIcon::Share),
            (
                "number",
                "settings.startup.trayIcon.number",
                TrayIcon::Number,
            ),
        ];
        let current = text(settings, "trayIcon");
        let selected = choices
            .iter()
            .position(|(key, _, _)| *key == current)
            .unwrap_or(0);
        let select = self.select(
            "settings-tray-icon",
            label("settings.startup.trayIcon.title"),
            choices
                .iter()
                .map(|(_, label_key, _)| label(label_key))
                .collect(),
            Some(selected),
            false,
            move |this, index, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetTray {
                        icon: Some(choices[index].2),
                        visible: None,
                    },
                    Some("settings"),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            },
            cx,
        );
        self.setting_text(
            "trayIcon",
            "TrayIcon",
            "settings.startup.trayIcon.title",
            "settings.startup.trayIcon.desc",
            vec![select],
        )
    }
}
