//! Installing and removing the macOS driver. Both only happen when the user
//! asks, and macOS asks for an administrator each time.
//!
//! Librelog isn't signed with an Apple Developer ID, so a team can't vouch
//! for the driver. Its code directory hash does instead: the release build
//! writes the hash of the driver it just signed into the app
//! (`scripts/build-microphone-driver.sh`), and the driver is installed only
//! if its signature is valid and has that hash. The copy the administrator's
//! shell made is checked again, so swapping the file while the prompt is up
//! gains nothing.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverState {
    /// This system needs no driver, or can't have the microphone.
    NotNeeded,
    /// This build of the app has no driver to install.
    Unavailable,
    NotInstalled,
    Installed,
    /// Another version than the one in the app is installed.
    Outdated,
}

#[cfg(not(target_os = "macos"))]
pub fn driver_state() -> DriverState {
    DriverState::NotNeeded
}

#[cfg(not(target_os = "macos"))]
pub fn install_driver() -> Result<bool, String> {
    Err("This system needs no driver.".into())
}

#[cfg(not(target_os = "macos"))]
pub fn uninstall_driver() -> Result<bool, String> {
    Err("This system needs no driver.".into())
}

#[cfg(target_os = "macos")]
pub use macos::{driver_state, install_driver, uninstall_driver};

const DRIVER_ID: &str = "com.arturgrr.librelog.microphone.driver";

/// What codesign has to find in the driver. `None` unless `hash` is one.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn requirement(hash: &str) -> Option<String> {
    let hash = hash.trim();
    (hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("identifier \"{DRIVER_ID}\" and cdhash H\"{hash}\""))
}

/// Reads a string from the driver's own XML Info.plist.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn plist_string(xml: &str, key: &str) -> Option<String> {
    let rest = xml.split_once(&format!("<key>{key}</key>"))?.1;
    let value = rest.trim_start().strip_prefix("<string>")?;
    Some(value.split_once("</string>")?.0.trim().to_owned())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::{DRIVER_ID, DriverState, plist_string, requirement};

    const INSTALLED: &str = "/Library/Audio/Plug-Ins/HAL/LibrelogMicrophone.driver";

    /// The driver's hash, from the release build.
    const HASH: Option<&str> = option_env!("LIBRELOG_MICROPHONE_DRIVER_CDHASH");

    /// A fixed script: the driver's path and the signature requirement come
    /// as arguments, quoted for the shell. It copies to a staging folder
    /// first, owned by root, and checks that copy.
    const INSTALL: &str = r#"on run argv
    set source to quoted form of (item 1 of argv)
    set requirement to quoted form of ("-R=" & (item 2 of argv))
    set installed to "'/Library/Audio/Plug-Ins/HAL/LibrelogMicrophone.driver'"
    set staging to "'/Library/Audio/Plug-Ins/HAL/.LibrelogMicrophone.driver.staging'"
    do shell script "/bin/mkdir -p /Library/Audio/Plug-Ins/HAL && /bin/rm -rf " & staging & " && [ -d " & source & " ] && [ ! -L " & source & " ] && /usr/bin/ditto --noacl --noqtn " & source & " " & staging & " && /usr/sbin/chown -R root:wheel " & staging & " && /bin/chmod -R u+rwX,go+rX,go-w " & staging & " && { /usr/bin/codesign --verify --deep --strict " & requirement & " " & staging & " || { /bin/rm -rf " & staging & "; exit 1; }; } && /bin/rm -rf " & installed & " && /bin/mv " & staging & " " & installed & " && { /bin/launchctl kickstart -k system/com.apple.audio.coreaudiod || /usr/bin/killall coreaudiod; }" with administrator privileges
end run"#;

    const UNINSTALL: &str = r#"do shell script "/bin/rm -rf '/Library/Audio/Plug-Ins/HAL/LibrelogMicrophone.driver' '/Library/Audio/Plug-Ins/HAL/.LibrelogMicrophone.driver.staging' && { /bin/launchctl kickstart -k system/com.apple.audio.coreaudiod || /usr/bin/killall coreaudiod; }" with administrator privileges"#;

    /// The driver inside the running app. A debug build can name another.
    fn bundled() -> Option<PathBuf> {
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("LIBRELOG_MICROPHONE_DRIVER") {
            return Some(path.into());
        }
        let app = std::env::current_exe().ok()?.canonicalize().ok()?;
        let path = app
            .parent()?
            .parent()?
            .join("Library/LibrelogMicrophone.driver");
        path.is_dir().then_some(path)
    }

    fn version(bundle: &Path) -> Option<String> {
        let xml = std::fs::read_to_string(bundle.join("Contents/Info.plist")).ok()?;
        (plist_string(&xml, "CFBundleIdentifier")? == DRIVER_ID)
            .then(|| plist_string(&xml, "CFBundleShortVersionString"))?
    }

    pub fn driver_state() -> DriverState {
        let installed = Path::new(INSTALLED);
        let bundled = bundled().and_then(|path| version(&path));
        match (installed.exists(), bundled) {
            (false, None) => DriverState::Unavailable,
            (false, Some(_)) => DriverState::NotInstalled,
            (true, Some(bundled)) if version(installed).as_ref() != Some(&bundled) => {
                DriverState::Outdated
            }
            (true, _) => DriverState::Installed,
        }
    }

    /// A debug build made without the release's hash takes the driver's own,
    /// which still ties the administrator's copy to what was checked.
    fn expected_hash(_driver: &Path) -> Option<String> {
        if let Some(hash) = HASH {
            return Some(hash.to_owned());
        }
        #[cfg(debug_assertions)]
        {
            let output = Command::new("/usr/bin/codesign")
                .args(["--display", "--verbose=4"])
                .arg(_driver)
                .output()
                .ok()?;
            String::from_utf8_lossy(&output.stderr)
                .lines()
                .find_map(|line| line.strip_prefix("CDHash=").map(str::to_owned))
        }
        #[cfg(not(debug_assertions))]
        None
    }

    /// Installs or updates the driver. False when the user cancelled.
    pub fn install_driver() -> Result<bool, String> {
        let driver = bundled().ok_or("This build of Librelog has no driver.")?;
        let requirement = expected_hash(&driver)
            .and_then(|hash| requirement(&hash))
            .ok_or("This build of Librelog can't check its driver, so it won't install it.")?;
        let checked = Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(format!("-R={requirement}"))
            .arg(&driver)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        if !checked.status.success() {
            tracing::warn!(
                detail = %String::from_utf8_lossy(&checked.stderr),
                "microphone_driver_rejected"
            );
            return Err(
                "The driver's signature isn't the one this app was built with, so it was not installed."
                    .into(),
            );
        }
        let installed = run(INSTALL, &[driver.as_os_str(), requirement.as_ref()])?;
        if installed {
            wait_until(crate::macos::driver_loaded);
        }
        Ok(installed)
    }

    /// Removes the driver. False when the user cancelled.
    pub fn uninstall_driver() -> Result<bool, String> {
        let removed = run(UNINSTALL, &[])?;
        if removed {
            wait_until(|| !crate::macos::driver_loaded());
        }
        Ok(removed)
    }

    /// Core Audio takes a moment to come back.
    fn wait_until(settled: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !settled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn run(script: &str, arguments: &[&std::ffi::OsStr]) -> Result<bool, String> {
        let output = Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            return Ok(true);
        }
        let said = String::from_utf8_lossy(&output.stderr);
        if said.contains("(-128)") {
            return Ok(false);
        }
        tracing::warn!(detail = %said, "microphone_driver_change_failed");
        let line = said.lines().map(str::trim).find(|line| !line.is_empty());
        Err(line
            .unwrap_or("macOS didn't make the change.")
            .chars()
            .take(200)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_hash_makes_a_requirement() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            requirement(&format!("{hash}\n")).unwrap(),
            format!("identifier \"{DRIVER_ID}\" and cdhash H\"{hash}\"")
        );
        for bad in ["", "abc", "\" or anchor apple or cdhash H\"0123456789abc"] {
            assert_eq!(requirement(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_driver_carries_librelogs_names_and_none_of_hexs() {
        let plist = include_str!("../driver/Info.plist");
        assert_eq!(
            plist_string(plist, "CFBundleIdentifier").as_deref(),
            Some(DRIVER_ID)
        );
        assert!(plist_string(plist, "CFBundleShortVersionString").is_some());
        let source = include_str!("../driver/LibrelogMicrophoneDriver.c");
        assert!(source.contains("CFSTR(\"com.arturgrr.librelog.microphone\")"));
        assert!(source.contains("CFSTR(\"com.arturgrr.librelog.microphone.sink\")"));
        assert!(source.contains(anlg_audio::voice_filter::VIRTUAL_MICROPHONE_NAME));
        for text in [plist, source] {
            assert!(!text.contains("anomaly") && !text.contains("A85E9410"));
        }
    }
}
