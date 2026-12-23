//! Tells the installed browsers where the native messaging host is. Only
//! browsers with a folder of their own on this computer are written to, and
//! only while the setting is on.

use std::io;
use std::path::{Path, PathBuf};

use chrome_native_host::{CHROME_ORIGIN, FIREFOX_ID, HOST_NAME};

const BINARY: &str = if cfg!(windows) {
    "librelog-chrome-native-host.exe"
} else {
    "librelog-chrome-native-host"
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Chromium,
    Firefox,
}

fn manifest(family: Family, host: &Path) -> serde_json::Value {
    let mut manifest = serde_json::json!({
        "name": HOST_NAME,
        "description": "Librelog browser meeting bridge",
        "path": host,
        "type": "stdio",
    });
    match family {
        Family::Chromium => manifest["allowed_origins"] = serde_json::json!([CHROME_ORIGIN]),
        Family::Firefox => manifest["allowed_extensions"] = serde_json::json!([FIREFOX_ID]),
    }
    manifest
}

/// The host shipped next to the app. Where the app runs from a place that
/// changes at each start, as an AppImage does, a copy in `dir` stands in.
fn host_binary(dir: &Path) -> io::Result<PathBuf> {
    let app = std::env::current_exe()?;
    let shipped = app.with_file_name(BINARY);
    if !shipped.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "this build has no browser bridge",
        ));
    }
    if std::env::var_os("APPIMAGE").is_none() {
        return Ok(shipped);
    }
    let copy = dir.join(BINARY);
    let next = dir.join(format!("{BINARY}.new"));
    std::fs::copy(&shipped, &next)?;
    std::fs::rename(&next, &copy)?;
    Ok(copy)
}

#[cfg(not(windows))]
mod places {
    use super::*;

    pub(super) struct Browser {
        pub name: &'static str,
        pub family: Family,
        /// Exists when the browser was used here.
        pub profile: PathBuf,
        pub hosts: PathBuf,
    }

    pub(super) fn browsers() -> Vec<Browser> {
        let base = if cfg!(target_os = "macos") {
            dirs::data_dir()
        } else {
            dirs::config_dir()
        };
        match (base, dirs::home_dir()) {
            (Some(base), Some(home)) => browsers_in(&base, &home),
            _ => vec![],
        }
    }

    pub(super) fn browsers_in(base: &Path, home: &Path) -> Vec<Browser> {
        let chromium: &[(&str, &str)] = if cfg!(target_os = "macos") {
            &[
                ("Chrome", "Google/Chrome"),
                ("Chromium", "Chromium"),
                ("Brave", "BraveSoftware/Brave-Browser"),
                ("Edge", "Microsoft Edge"),
                ("Arc", "Arc/User Data"),
            ]
        } else {
            &[
                ("Chrome", "google-chrome"),
                ("Chromium", "chromium"),
                ("Brave", "BraveSoftware/Brave-Browser"),
                ("Edge", "microsoft-edge"),
            ]
        };
        let firefox = if cfg!(target_os = "macos") {
            Browser {
                name: "Firefox",
                family: Family::Firefox,
                profile: base.join("Firefox"),
                hosts: base.join("Mozilla/NativeMessagingHosts"),
            }
        } else {
            Browser {
                name: "Firefox",
                family: Family::Firefox,
                profile: home.join(".mozilla/firefox"),
                hosts: home.join(".mozilla/native-messaging-hosts"),
            }
        };
        chromium
            .iter()
            .map(|(name, folder)| Browser {
                name,
                family: Family::Chromium,
                profile: base.join(folder),
                hosts: base.join(folder).join("NativeMessagingHosts"),
            })
            .chain([firefox])
            .collect()
    }

    pub(super) fn write(browsers: &[Browser], host: &Path) -> io::Result<Vec<String>> {
        let mut told = vec![];
        for browser in browsers.iter().filter(|browser| browser.profile.is_dir()) {
            std::fs::create_dir_all(&browser.hosts)?;
            std::fs::write(
                browser.hosts.join(format!("{HOST_NAME}.json")),
                serde_json::to_vec_pretty(&manifest(browser.family, host))?,
            )?;
            told.push(browser.name.to_owned());
        }
        Ok(told)
    }

    pub(super) fn remove(browsers: &[Browser]) {
        for browser in browsers {
            let _ = std::fs::remove_file(browser.hosts.join(format!("{HOST_NAME}.json")));
        }
    }
}

#[cfg(not(windows))]
pub(super) fn register(dir: &Path) -> io::Result<Vec<String>> {
    places::write(&places::browsers(), &host_binary(dir)?)
}

#[cfg(not(windows))]
pub(super) fn unregister() {
    places::remove(&places::browsers());
}

/// On Windows the browsers find the manifest through the user's registry.
#[cfg(windows)]
const BROWSERS: [(&str, &str, Family); 4] = [
    ("Chrome", r"Software\Google\Chrome", Family::Chromium),
    ("Chromium", r"Software\Chromium", Family::Chromium),
    ("Edge", r"Software\Microsoft\Edge", Family::Chromium),
    ("Firefox", r"Software\Mozilla", Family::Firefox),
];

#[cfg(windows)]
pub(super) fn register(dir: &Path) -> io::Result<Vec<String>> {
    // It would leave an entry in this computer's registry that points to a drive about to go.
    if anlg_portable::is_portable() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "a portable copy of Librelog doesn't register itself with browsers",
        ));
    }
    let host = host_binary(dir)?;
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let mut told = vec![];
    for (name, key, family) in BROWSERS {
        if user.open_subkey(key).is_err() {
            continue;
        }
        let path = dir.join(match family {
            Family::Chromium => "chromium-host.manifest",
            Family::Firefox => "firefox-host.manifest",
        });
        std::fs::write(&path, serde_json::to_vec_pretty(&manifest(family, &host))?)?;
        let (entry, _) = user.create_subkey(format!(r"{key}\NativeMessagingHosts\{HOST_NAME}"))?;
        entry.set_value("", &path.as_os_str())?;
        told.push(name.to_owned());
    }
    Ok(told)
}

#[cfg(windows)]
pub(super) fn unregister() {
    // The entry there would be an installed copy's.
    if anlg_portable::is_portable() {
        return;
    }
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    for (_, key, _) in BROWSERS {
        let _ = user.delete_subkey(format!(r"{key}\NativeMessagingHosts\{HOST_NAME}"));
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn only_installed_browsers_are_told_and_all_are_cleaned() {
        let home = tempfile::tempdir().unwrap();
        let browsers = places::browsers_in(home.path(), home.path());
        for name in ["Chrome", "Firefox"] {
            let browser = browsers.iter().find(|browser| browser.name == name);
            std::fs::create_dir_all(&browser.unwrap().profile).unwrap();
        }
        let told = places::write(&browsers, Path::new("/opt/librelog/host")).unwrap();
        assert_eq!(told, ["Chrome", "Firefox"]);
        let read = |name: &str| -> serde_json::Value {
            let browser = browsers.iter().find(|browser| browser.name == name);
            let path = browser.unwrap().hosts.join(format!("{HOST_NAME}.json"));
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
        };
        assert_eq!(read("Chrome")["allowed_origins"][0], CHROME_ORIGIN);
        assert_eq!(read("Firefox")["allowed_extensions"][0], FIREFOX_ID);
        assert!(read("Firefox").get("allowed_origins").is_none());
        places::remove(&browsers);
        assert!(
            browsers
                .iter()
                .all(|browser| !browser.hosts.join(format!("{HOST_NAME}.json")).exists())
        );
    }
}
