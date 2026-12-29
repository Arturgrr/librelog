use std::path::PathBuf;

use anlg_agent_setup::cli::{
    BundledCli, EmbeddedCliStatus, command_name_from_identifier, find_binary,
};
use tauri::path::BaseDirectory;

fn bundled<R: tauri::Runtime, T: tauri::Manager<R>>(manager: &T) -> BundledCli {
    BundledCli {
        command_name: command_name_from_identifier(manager.config().identifier.as_ref()),
        app_version: manager.package_info().version.to_string(),
        binary: binary(manager),
        unavailable: cfg!(feature = "app-store")
            .then_some("The embedded CLI is unavailable in the Mac App Store build."),
    }
}

/// The CLI in this build, for the app to run itself.
pub fn binary<R: tauri::Runtime, T: tauri::Manager<R>>(manager: &T) -> Option<PathBuf> {
    let resources = manager.path().resolve("cli", BaseDirectory::Resource).ok();
    let sources = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("cli");
    find_binary(&resources.into_iter().chain([sources]).collect::<Vec<_>>())
}

pub fn check<R: tauri::Runtime, T: tauri::Manager<R>>(manager: &T) -> EmbeddedCliStatus {
    bundled(manager).check()
}

pub fn install<R: tauri::Runtime, T: tauri::Manager<R>>(
    manager: &T,
) -> Result<EmbeddedCliStatus, String> {
    bundled(manager).install()
}

#[cfg(not(feature = "app-store"))]
pub fn spawn_auto_install<R: tauri::Runtime>(app_handle: tauri::AppHandle<R>) {
    tauri::async_runtime::spawn_blocking(move || bundled(&app_handle).install_when_missing());
}
