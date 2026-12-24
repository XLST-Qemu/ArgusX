use argus_app::commands as app_commands;

use super::HostShellPort;
use super::settings::settings_view;
use crate::native_runtime::Host;
use crate::settings::{SettingsView, UpdateChannel, UpdateRoute};
use crate::updater::{self, UpdateStatus};

pub fn update_status(app: &Host) -> UpdateStatus {
    updater::status(app)
}

/// Starts a check; progress arrives as `update-status` events.
pub fn check_update(app: &Host) -> UpdateStatus {
    let handle = app.clone();
    crate::async_runtime::spawn(async move { updater::check(&handle).await });
    updater::status(app)
}

/// Runs the downloaded installer; Argus exits and the installer relaunches it.
pub fn install_update(app: &Host) -> Result<(), updater::InstallError> {
    updater::install(app)
}

pub fn set_update_settings(
    app: &Host,
    check: bool,
    channel: UpdateChannel,
    route: UpdateRoute,
    proxy: String,
) -> Result<SettingsView, String> {
    let proxy = updater::normalize_proxy(&proxy)?;
    let store = app.settings();
    let previous = store.get().update_channel;
    store
        .update(|s| {
            s.update_check = check;
            s.update_channel = channel;
            s.update_route = route;
            s.update_proxy = proxy;
        })
        .map_err(|e| e.to_string())?;
    // A downloaded update belongs to the old channel; look at the new one now.
    if previous != channel {
        updater::reset(app);
        let handle = app.clone();
        crate::async_runtime::spawn(async move { updater::check(&handle).await });
    }
    Ok(settings_view(app))
}

pub fn open_release_page(version: String) -> Result<(), String> {
    updater::open_release_page(&version)
}

pub fn open_sensor_driver_page() -> Result<(), String> {
    app_commands::open_sensor_driver_page(&HostShellPort(None))
}

/// Opens the source repository, where releases and issues are too.
pub fn open_repository() -> Result<(), String> {
    app_commands::open_repository(&HostShellPort(None), argus_app::config::repository())
}

/// Opens the upstream open-source Argus repository (`https://github.com/Ray-lea/Argus`).
pub fn open_upstream_repository() -> Result<(), String> {
    app_commands::open_upstream_repository(&HostShellPort(None))
}

/// Opens the maintainer's own page, linked beside the repository.
pub fn open_author_page() -> Result<(), String> {
    app_commands::open_author_page(&HostShellPort(None))
}

/// Opens one of the project's pages named by `argus_app::commands::project_page`.
pub fn open_project_page(page: String) -> Result<(), String> {
    app_commands::open_project_page(&HostShellPort(None), argus_app::config::repository(), page)
}

/// Opens the newest release on GitHub, with the installer among its files.
pub fn open_latest_release() -> Result<(), String> {
    app_commands::open_latest_release(&HostShellPort(None), argus_app::config::repository())
}
