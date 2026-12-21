//! Runs a spoken command the person confirmed: scrolling and going back press keys where focus
//! is, and opening an app asks the system for the app with that name. Nothing goes through the
//! clipboard, and nothing runs through a shell.

use anlg_dictation_core::voice_command::VoiceCommand;

use crate::insertion::{EditKey, press_edit_key};

pub const APP_NOT_FOUND: &str = "No app with that name was found.";

pub async fn run(command: VoiceCommand) -> Result<(), String> {
    match command {
        VoiceCommand::ScrollDown => press_edit_key(EditKey::PageDown, 1).await,
        VoiceCommand::ScrollUp => press_edit_key(EditKey::PageUp, 1).await,
        VoiceCommand::GoBack => press_edit_key(EditKey::Back, 1).await,
        VoiceCommand::Open { app } => tauri::async_runtime::spawn_blocking(move || open_app(&app))
            .await
            .map_err(|error| error.to_string())?,
    }
}

#[cfg(target_os = "macos")]
fn open_app(name: &str) -> Result<(), String> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-a")
        .arg(name)
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(APP_NOT_FOUND.into())
    }
}

#[cfg(target_os = "linux")]
fn open_app(name: &str) -> Result<(), String> {
    let apps: Vec<(std::path::PathBuf, Vec<String>)> = linux_apps()
        .into_iter()
        .filter_map(|path| {
            let mut names = desktop_entry_names(&std::fs::read_to_string(&path).ok()?);
            if names.is_empty() {
                return None;
            }
            names.extend(
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned()),
            );
            Some((path, names))
        })
        .collect();
    // A name said in full wins over one that only starts an app's name ("Firefox" for "Firefox
    // Web Browser").
    let path = [same_name as fn(&str, &str) -> bool, starts_name]
        .iter()
        .find_map(|matches| {
            apps.iter()
                .find(|(_, names)| names.iter().any(|entry| matches(entry, name)))
                .map(|(path, _)| path.clone())
        })
        .ok_or(APP_NOT_FOUND)?;
    std::process::Command::new("gio")
        .arg("launch")
        .arg(&path)
        .spawn()
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn linux_apps() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".local/share"))
        });
    let dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(std::env::split_paths(&dirs))
        .chain([std::path::PathBuf::from("/var/lib/flatpak/exports/share")])
        .flat_map(|dir| {
            std::fs::read_dir(dir.join("applications"))
                .into_iter()
                .flatten()
        })
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "desktop"))
        .collect()
}

/// The names a desktop entry's main section gives its app, unless it hides itself.
#[cfg(any(test, target_os = "linux"))]
fn desktop_entry_names(entry: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut main = false;
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
            continue;
        }
        if !main {
            continue;
        }
        if matches!(line, "NoDisplay=true" | "Hidden=true") {
            return Vec::new();
        }
        if let Some(value) = line
            .strip_prefix("Name=")
            .or_else(|| line.strip_prefix("GenericName="))
            .or_else(|| {
                line.split_once('=')
                    .filter(|(key, _)| key.starts_with("Name["))
                    .map(|(_, value)| value)
            })
        {
            names.push(value.to_owned());
        }
    }
    names
}

#[cfg(any(test, target_os = "linux"))]
fn name_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(any(test, target_os = "linux"))]
fn same_name(entry: &str, said: &str) -> bool {
    let said = name_key(said);
    !said.is_empty() && name_key(entry) == said
}

#[cfg(any(test, target_os = "linux"))]
fn starts_name(entry: &str, said: &str) -> bool {
    let said = name_key(said);
    said.chars().count() >= 3 && name_key(entry).starts_with(&said)
}

#[cfg(target_os = "windows")]
fn open_app(_name: &str) -> Result<(), String> {
    Err("Opening apps by voice isn't available on Windows yet.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_names_of_shown_desktop_entries() {
        let entry = "[Desktop Entry]\nName=Firefox Web Browser\nName[pt_BR]=Navegador Firefox\nGenericName=Web Browser\n[Desktop Action new]\nName=New Window\n";
        assert_eq!(
            desktop_entry_names(entry),
            ["Firefox Web Browser", "Navegador Firefox", "Web Browser"]
        );
        assert!(desktop_entry_names("[Desktop Entry]\nName=X\nNoDisplay=true\n").is_empty());
        assert!(same_name("Visual Studio Code", "visual studio code."));
        assert!(!same_name("", ""));
        assert!(starts_name("Firefox Web Browser", "firefox"));
        assert!(!starts_name("Firefox", "fi"));
    }
}
