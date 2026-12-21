//! Which apps have a camera open, to offer recording when a video call
//! starts without the microphone being picked up first.
//!
//! Linux reads `/proc/<pid>/fd` for open `/dev/video*` devices. Windows reads
//! the camera privacy log under `CapabilityAccessManager\ConsentStore\webcam`,
//! where an app with a start time and no stop time has the camera now.
//! macOS is not supported yet: `None` means "cannot tell here".

use super::InstalledApp;

/// Apps with a camera open now, or `None` where this cannot be told.
pub fn list_camera_using_apps() -> Option<Vec<InstalledApp>> {
    platform_list().map(|apps| {
        apps.into_iter()
            .filter(|app| !super::is_self_app(app))
            .collect()
    })
}

fn platform_list() -> Option<Vec<InstalledApp>> {
    #[cfg(target_os = "linux")]
    {
        Some(linux::list(
            std::path::Path::new("/proc"),
            std::process::id(),
        ))
    }
    #[cfg(target_os = "windows")]
    {
        Some(windows::list())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

#[cfg(any(test, target_os = "linux"))]
mod linux {
    use std::path::Path;

    use super::InstalledApp;

    /// Scans a procfs root for processes, other than `own_pid`, holding a
    /// video device open. Processes we may not read are skipped.
    pub fn list(proc_root: &Path, own_pid: u32) -> Vec<InstalledApp> {
        let Ok(entries) = std::fs::read_dir(proc_root) else {
            return Vec::new();
        };
        let mut apps: Vec<InstalledApp> = Vec::new();
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(pid) = file_name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            if pid == own_pid || !holds_video_device(&entry.path().join("fd")) {
                continue;
            }
            let name = std::fs::read_to_string(entry.path().join("comm"))
                .map(|comm| comm.trim().to_string())
                .unwrap_or_default();
            if name.is_empty() || apps.iter().any(|app| app.id == name) {
                continue;
            }
            apps.push(InstalledApp {
                id: name.clone(),
                name,
            });
        }
        apps.sort_by(|a, b| a.id.cmp(&b.id));
        apps
    }

    fn holds_video_device(fd_dir: &Path) -> bool {
        let Ok(fds) = std::fs::read_dir(fd_dir) else {
            return false;
        };
        fds.flatten().any(|fd| {
            std::fs::read_link(fd.path()).is_ok_and(|target| {
                target
                    .to_str()
                    .is_some_and(|target| target.starts_with("/dev/video"))
            })
        })
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

    use super::InstalledApp;

    const WEBCAM_KEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";

    pub fn list() -> Vec<InstalledApp> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let Ok(webcam) = hkcu.open_subkey_with_flags(WEBCAM_KEY, KEY_READ) else {
            return Vec::new();
        };
        let mut apps = Vec::new();
        collect(&webcam, false, &mut apps);
        if let Ok(non_packaged) = webcam.open_subkey_with_flags("NonPackaged", KEY_READ) {
            collect(&non_packaged, true, &mut apps);
        }
        apps
    }

    fn collect(parent: &RegKey, non_packaged: bool, apps: &mut Vec<InstalledApp>) {
        for name in parent.enum_keys().flatten() {
            if name == "NonPackaged" {
                continue;
            }
            let Ok(key) = parent.open_subkey_with_flags(&name, KEY_READ) else {
                continue;
            };
            let start: u64 = key.get_value("LastUsedTimeStart").unwrap_or(0);
            let stop: u64 = key.get_value("LastUsedTimeStop").unwrap_or(1);
            if start == 0 || stop != 0 {
                continue;
            }
            let id = if non_packaged {
                // `C:#Program Files#Zoom#bin#Zoom.exe` → `zoom`, as the
                // microphone detector names apps after the executable stem.
                name.rsplit('#')
                    .next()
                    .and_then(|exe| exe.rsplit_once('.').map(|(stem, _)| stem))
                    .unwrap_or(&name)
                    .to_lowercase()
            } else {
                name.split('_').next().unwrap_or(&name).to_string()
            };
            apps.push(InstalledApp {
                name: id.clone(),
                id,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::linux;

    #[cfg(unix)]
    #[test]
    fn processes_holding_a_video_device_are_listed_once() {
        use std::os::unix::fs::symlink;

        let root = tempfile_dir();
        let make = |pid: &str, comm: &str, targets: &[&str]| {
            let fd = root.join(pid).join("fd");
            std::fs::create_dir_all(&fd).unwrap();
            std::fs::write(root.join(pid).join("comm"), format!("{comm}\n")).unwrap();
            for (index, target) in targets.iter().enumerate() {
                symlink(target, fd.join(index.to_string())).unwrap();
            }
        };
        make("10", "zoom", &["/dev/null", "/dev/video0"]);
        make("11", "zoom", &["/dev/video0"]);
        make("12", "firefox", &["/dev/snd/pcmC0D0c"]);
        make("13", "librelog", &["/dev/video0"]);
        std::fs::create_dir_all(root.join("self")).unwrap();

        let apps = linux::list(&root, 13);
        assert_eq!(
            apps.iter().map(|app| app.id.as_str()).collect::<Vec<_>>(),
            vec!["zoom"]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "anlg-detect-camera-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
