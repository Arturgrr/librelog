//! Starting the app when the person signs in to the computer.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::identity::{APP_ID, REPLACES};

/// Apart from the name of the current app, whose entry would be taken for one
/// of this app's.
const NAME: &str = if REPLACES {
    "Librelog"
} else {
    "Librelog native"
};

struct Entry {
    folder: PathBuf,
    executable: PathBuf,
}

fn entry() -> Option<Entry> {
    let executable = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())?;
    let folder = if cfg!(target_os = "macos") {
        dirs::home_dir()?.join("Library/LaunchAgents")
    } else {
        dirs::config_dir()?.join("autostart")
    };
    Some(Entry { folder, executable })
}

pub fn is_available() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos")) && entry().is_some()
}

pub fn is_on() -> bool {
    entry().is_some_and(|entry| entry.is_on())
}

pub fn set(on: bool) -> io::Result<()> {
    entry().ok_or(io::ErrorKind::NotFound)?.set(on)
}

/// The app may be somewhere else since it was last opened.
pub fn refresh() {
    if let Some(entry) = entry().filter(Entry::is_on)
        && let Err(error) = entry.set(true)
    {
        tracing::warn!(%error, "could not write how the app starts at login");
    }
}

#[cfg(target_os = "linux")]
impl Entry {
    fn autostart(&self) -> anlg_desktop_portal::autostart::Autostart<'_> {
        anlg_desktop_portal::autostart::Autostart {
            identifier: APP_ID,
            name: NAME,
            executable: &self.executable,
            args: &[],
        }
    }

    fn is_on(&self) -> bool {
        self.autostart().is_enabled(&self.folder)
    }

    fn set(&self, on: bool) -> io::Result<()> {
        if on {
            self.autostart().enable(&self.folder)
        } else {
            self.autostart().disable(&self.folder)
        }
    }
}

/// As the current app does it: a launch agent of the person.
#[cfg(not(target_os = "linux"))]
impl Entry {
    fn file(&self) -> PathBuf {
        self.folder.join(format!("{NAME}.plist"))
    }

    fn is_on(&self) -> bool {
        self.file().is_file()
    }

    fn set(&self, on: bool) -> io::Result<()> {
        if on {
            std::fs::create_dir_all(&self.folder)?;
            return std::fs::write(self.file(), launch_agent(&self.executable));
        }
        match std::fs::remove_file(self.file()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn launch_agent(executable: &Path) -> String {
    let program = executable
        .display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{APP_ID}</string>
  <key>ProgramArguments</key>
  <array><string>{program}</string></array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_at_login_is_turned_on_and_off() {
        let folder = tempfile::tempdir().unwrap();
        // As the current app has it.
        let other = folder.path().join("Librelog.desktop");
        std::fs::write(&other, "Comment=Librelogstartup script").unwrap();
        let entry = Entry {
            folder: folder.path().into(),
            executable: "/opt/librelog native/app".into(),
        };
        assert!(!entry.is_on());
        entry.set(true).unwrap();
        assert!(entry.is_on());
        entry.set(false).unwrap();
        entry.set(false).unwrap();
        assert!(!entry.is_on());
        assert!(other.exists());
    }

    #[test]
    fn a_launch_agent_names_the_program() {
        let agent = launch_agent(Path::new("/Applications/A & B.app/Contents/MacOS/app"));
        assert!(agent.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/app</string>"));
    }
}
