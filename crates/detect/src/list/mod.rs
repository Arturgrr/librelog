mod camera;
pub use camera::list_camera_using_apps;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub fn list_installed_apps() -> Vec<InstalledApp> {
    Vec::new()
}

const SELF_BUNDLE_IDS: &[&str] = &[
    "com.arturgrr.librelog",
    "com.arturgrr.librelog.dev",
    "com.arturgrr.librelog.staging",
    "com.arturgrr.librelog.nightly",
    "com.arturgrr.librelog.desktop",
    "io.github.arturgrr.librelog",
];

const SELF_APP_NAMES: &[&str] = &[
    "librelog",
    "librelog dev",
    "librelog staging",
    "librelog nightly",
];

const SELF_APP_PATH_SEGMENTS: &[&str] = &[
    "/librelog.app/",
    "/librelog dev.app/",
    "/librelog staging.app/",
    "/librelog nightly.app/",
];

fn is_self_app(app: &InstalledApp) -> bool {
    let id = app.id.to_lowercase();
    let name = app.name.to_lowercase();

    SELF_BUNDLE_IDS.contains(&id.as_str())
        || SELF_APP_NAMES.contains(&name.as_str())
        || SELF_APP_PATH_SEGMENTS
            .iter()
            .any(|segment| id.contains(segment))
}

pub fn list_mic_using_apps() -> Result<Vec<InstalledApp>, crate::Error> {
    let apps = {
        #[cfg(target_os = "macos")]
        {
            macos::list_mic_using_apps()?
        }
        #[cfg(target_os = "linux")]
        {
            linux::list_mic_using_apps()?
        }
        #[cfg(target_os = "windows")]
        {
            windows::list_mic_using_apps()?
        }

        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            Vec::<InstalledApp>::new()
        }
    };

    Ok(apps.into_iter().filter(|app| !is_self_app(app)).collect())
}

// Windows names an app on the microphone after its executable's stem
// (list_mic_using_apps), so an installed app takes the same id from the
// executable its uninstall entry shows as its icon, `"C:\…\Zoom.exe",0`
// becoming `zoom`. Excluding or choosing an app in Settings then matches its
// microphone events. Icons that are not an app's own executable give none.
#[cfg(any(test, target_os = "windows"))]
fn windows_app_id_from_display_icon(icon: &str) -> Option<String> {
    let path = icon.trim();
    let path = path
        .rsplit_once(',')
        .filter(|(_, index)| index.trim().parse::<i32>().is_ok())
        .map_or(path, |(path, _)| path)
        .trim()
        .trim_matches('"');
    let file = path.rsplit(['\\', '/']).next()?;
    let stem = file
        .get(file.len().checked_sub(4)?..)
        .filter(|extension| extension.eq_ignore_ascii_case(".exe"))
        .map(|_| &file[..file.len() - 4])?
        .trim()
        .to_ascii_lowercase();
    let uninstaller = stem.starts_with("unins") || stem.starts_with("uninst");
    (!stem.is_empty() && !uninstaller).then_some(stem)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> InstalledApp {
        InstalledApp {
            id: id.to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn windows_app_id_comes_from_the_executable_icon() {
        for (icon, expected) in [
            (
                r#""C:\Users\me\AppData\Roaming\Zoom\bin\Zoom.exe",0"#,
                Some("zoom"),
            ),
            (r"C:\Program Files\Slack\slack.exe", Some("slack")),
            (r"C:\Users\me\AppData\Local\Discord\app.ico", None),
            (r"C:\Program Files\Webex\unins000.exe,0", None),
            (r"C:\Program Files\App\Uninstall.EXE", None),
            ("", None),
            (".exe", None),
        ] {
            assert_eq!(
                windows_app_id_from_display_icon(icon).as_deref(),
                expected,
                "{icon:?}"
            );
        }
    }

    #[test]
    fn is_self_app_matches_only_librelog_identities() {
        for (id, name, expected) in [
            ("com.arturgrr.librelog", "Librelog", true),
            ("pid:42", "Librelog", true),
            ("pid:43", "Librelog Nightly", true),
            (
                "/Applications/Librelog.app/Contents/MacOS/librelog",
                "Unknown",
                true,
            ),
            ("com.hyprnote.stable", "Anarlog", false),
            ("com.adobe.character-animator", "Character Animator", false),
            (
                "/Applications/Chart.app/Contents/MacOS/Chart",
                "Chart",
                false,
            ),
        ] {
            assert_eq!(
                is_self_app(&app(id, name)),
                expected,
                "is_self_app({id:?}, {name:?})"
            );
        }
    }
}
