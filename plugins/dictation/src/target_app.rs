/// The application that has focus: its display name, and its bundle
/// identifier (macOS), executable (Windows, Linux) when known.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct TargetApp {
    pub name: String,
    pub id: Option<String>,
}

/// Librelog's own id as [`frontmost`] reports it: its bundle identifier on macOS, its
/// executable elsewhere.
pub fn own_id() -> Option<&'static str> {
    static OWN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            objc2::rc::autoreleasepool(|_| {
                objc2_app_kit::NSRunningApplication::currentApplication()
                    .bundleIdentifier()
                    .map(|id| id.to_string())
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let path = std::env::current_exe().ok()?;
            Some(path.file_name()?.to_string_lossy().into_owned())
        }
    })
    .as_deref()
}

#[cfg(target_os = "macos")]
pub async fn frontmost() -> Option<TargetApp> {
    tauri::async_runtime::spawn_blocking(|| {
        objc2::rc::autoreleasepool(|_| {
            let app = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?;
            let id = app.bundleIdentifier().map(|id| id.to_string());
            let name = app
                .localizedName()
                .map(|name| name.to_string())
                .or_else(|| id.clone())?;
            Some(TargetApp { name, id })
        })
    })
    .await
    .ok()
    .flatten()
}

#[cfg(target_os = "windows")]
pub async fn frontmost() -> Option<TargetApp> {
    tauri::async_runtime::spawn_blocking(windows::frontmost)
        .await
        .ok()
        .flatten()
}

/// The app in front now, read on the calling thread.
#[cfg(target_os = "windows")]
pub fn frontmost_now() -> Option<TargetApp> {
    windows::frontmost()
}

#[cfg(target_os = "linux")]
pub async fn frontmost() -> Option<TargetApp> {
    let found = tokio::time::timeout(std::time::Duration::from_secs(2), linux::frontmost())
        .await
        .ok()
        .flatten();
    match found {
        Some(app) => Some(app),
        // Plasma keeps Qt apps off AT-SPI unless accessibility is turned on.
        None => linux::kwin_frontmost().await,
    }
}

/// The process of the app AT-SPI finds active, for a dictation to tell whether it is still in
/// front.
#[cfg(target_os = "linux")]
pub async fn frontmost_pid() -> Option<u32> {
    tokio::time::timeout(std::time::Duration::from_secs(2), linux::active())
        .await
        .ok()
        .flatten()
        .and_then(|(_, process)| process)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub async fn frontmost() -> Option<TargetApp> {
    None
}

/// The apps with windows open now, for choosing the apps a dictation mode applies to. Librelog
/// itself is left out.
pub async fn running() -> Vec<TargetApp> {
    let mut apps = running_apps().await;
    let own = own_id().map(str::to_lowercase);
    apps.retain(|app| own.is_none() || app.id.as_deref().map(str::to_lowercase) != own);
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name) && a.id == b.id);
    apps
}

#[cfg(target_os = "macos")]
async fn running_apps() -> Vec<TargetApp> {
    tauri::async_runtime::spawn_blocking(|| {
        objc2::rc::autoreleasepool(|_| {
            objc2_app_kit::NSWorkspace::sharedWorkspace()
                .runningApplications()
                .iter()
                .filter(|app| {
                    app.activationPolicy() == objc2_app_kit::NSApplicationActivationPolicy::Regular
                })
                .filter_map(|app| {
                    let id = app.bundleIdentifier().map(|id| id.to_string());
                    let name = app.localizedName().map(|name| name.to_string())?;
                    Some(TargetApp { name, id })
                })
                .collect()
        })
    })
    .await
    .unwrap_or_default()
}

#[cfg(target_os = "windows")]
async fn running_apps() -> Vec<TargetApp> {
    tauri::async_runtime::spawn_blocking(windows::running)
        .await
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
async fn running_apps() -> Vec<TargetApp> {
    tokio::time::timeout(std::time::Duration::from_secs(2), linux::running())
        .await
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
async fn running_apps() -> Vec<TargetApp> {
    Vec::new()
}

#[cfg(target_os = "windows")]
mod windows {
    use windows::Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowTextLengthW, GetWindowThreadProcessId,
            IsWindowVisible,
        },
    };
    use windows::core::{BOOL, HSTRING, PWSTR};

    use super::TargetApp;

    pub fn frontmost() -> Option<TargetApp> {
        app_of(unsafe { GetForegroundWindow() })
    }

    fn app_of(window: HWND) -> Option<TargetApp> {
        let path = window_executable(window)?;
        let executable = std::path::Path::new(&path);
        let id = executable.file_name()?.to_string_lossy().into_owned();
        let name = file_description(&path)
            .or_else(|| Some(executable.file_stem()?.to_string_lossy().into_owned()))?;
        Some(TargetApp { name, id: Some(id) })
    }

    /// The apps of the visible, titled top-level windows: the ones the taskbar shows.
    pub fn running() -> Vec<TargetApp> {
        unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
            unsafe {
                if IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
                    (*(windows.0 as *mut Vec<HWND>)).push(window);
                }
            }
            true.into()
        }
        let mut windows: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumWindows(
                Some(collect),
                LPARAM(&mut windows as *mut Vec<HWND> as isize),
            );
        }
        windows.into_iter().filter_map(app_of).collect()
    }

    fn window_executable(window: HWND) -> Option<String> {
        unsafe {
            if window.is_invalid() {
                return None;
            }
            let mut process_id = 0_u32;
            GetWindowThreadProcessId(window, Some(&mut process_id));
            if process_id == 0 {
                return None;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?;
            let mut buffer = [0_u16; 1024];
            let mut length = buffer.len() as u32;
            let queried = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            );
            let _ = CloseHandle(process);
            queried.ok()?;
            Some(String::from_utf16_lossy(&buffer[..length as usize]))
        }
    }

    /// The executable's "FileDescription" version resource, the name Windows
    /// shows for an app in Task Manager.
    fn file_description(path: &str) -> Option<String> {
        let path = HSTRING::from(path);
        unsafe {
            let size = GetFileVersionInfoSizeW(&path, None);
            if size == 0 {
                return None;
            }
            let mut data = vec![0_u8; size as usize];
            GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
            let mut translation = std::ptr::null_mut();
            let mut length = 0_u32;
            if !VerQueryValueW(
                data.as_ptr().cast(),
                &HSTRING::from("\\VarFileInfo\\Translation"),
                &mut translation,
                &mut length,
            )
            .as_bool()
                || length < 4
            {
                return None;
            }
            let [language, code_page] = *translation.cast::<[u16; 2]>();
            let mut value = std::ptr::null_mut();
            let mut length = 0_u32;
            if !VerQueryValueW(
                data.as_ptr().cast(),
                &HSTRING::from(format!(
                    "\\StringFileInfo\\{language:04x}{code_page:04x}\\FileDescription"
                )),
                &mut value,
                &mut length,
            )
            .as_bool()
                || length == 0
            {
                return None;
            }
            let text = std::slice::from_raw_parts(value.cast::<u16>(), length as usize);
            let text = String::from_utf16_lossy(text);
            let text = text.trim_end_matches('\0').trim();
            (!text.is_empty()).then(|| text.to_string())
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use atspi::proxy::accessible::{AccessibleProxy, ObjectRefExt};
    use atspi::{AccessibilityConnection, State};

    use super::TargetApp;

    /// The AT-SPI application owning the active window, named as it names
    /// itself, with its executable when the bus knows the process.
    pub async fn frontmost() -> Option<TargetApp> {
        let (app, process) = active().await?;
        Some(TargetApp {
            id: process.and_then(executable),
            ..app
        })
    }

    /// The active window's app, with its process when the bus knows it.
    pub async fn active() -> Option<(TargetApp, Option<u32>)> {
        let connection = AccessibilityConnection::new().await.ok()?;
        let bus = connection.connection();
        let root = AccessibleProxy::builder(bus)
            .destination("org.a11y.atspi.Registry")
            .ok()?
            .path("/org/a11y/atspi/accessible/root")
            .ok()?
            .build()
            .await
            .ok()?;
        for application in root.get_children().await.ok()? {
            let Ok(proxy) = application.clone().into_accessible_proxy(bus).await else {
                continue;
            };
            let Ok(windows) = proxy.get_children().await else {
                continue;
            };
            for window in windows {
                let Ok(window) = window.into_accessible_proxy(bus).await else {
                    continue;
                };
                if !window
                    .get_state()
                    .await
                    .is_ok_and(|states| states.contains(State::Active))
                {
                    continue;
                }
                let name = proxy.name().await.ok().filter(|name| !name.is_empty())?;
                let owner = application.name.to_string();
                let process = bus
                    .call_method(
                        Some("org.freedesktop.DBus"),
                        "/org/freedesktop/DBus",
                        Some("org.freedesktop.DBus"),
                        "GetConnectionUnixProcessID",
                        &owner.as_str(),
                    )
                    .await
                    .ok()
                    .and_then(|reply| reply.body().deserialize::<u32>().ok());
                return Some((TargetApp { name, id: None }, process));
            }
        }
        None
    }

    /// The apps AT-SPI knows, named as they name themselves, that have a window.
    pub async fn running() -> Vec<TargetApp> {
        let Ok(connection) = AccessibilityConnection::new().await else {
            return Vec::new();
        };
        let bus = connection.connection();
        let Ok(root) = async {
            AccessibleProxy::builder(bus)
                .destination("org.a11y.atspi.Registry")?
                .path("/org/a11y/atspi/accessible/root")?
                .build()
                .await
        }
        .await
        else {
            return Vec::new();
        };
        let mut apps = Vec::new();
        for application in root.get_children().await.unwrap_or_default() {
            let Ok(proxy) = application.clone().into_accessible_proxy(bus).await else {
                continue;
            };
            if proxy.child_count().await.unwrap_or(0) == 0 {
                continue;
            }
            let Some(name) = proxy.name().await.ok().filter(|name| !name.is_empty()) else {
                continue;
            };
            let owner = application.name.to_string();
            let process = bus
                .call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "GetConnectionUnixProcessID",
                    &owner.as_str(),
                )
                .await
                .ok()
                .and_then(|reply| reply.body().deserialize::<u32>().ok());
            apps.push(TargetApp {
                name,
                id: process.and_then(executable),
            });
        }
        apps
    }

    fn executable(process: u32) -> Option<String> {
        let path = std::fs::read_link(format!("/proc/{process}/exe")).ok()?;
        Some(path.file_name()?.to_string_lossy().into_owned())
    }

    /// KWin's active window, named as its desktop entry names it.
    pub async fn kwin_frontmost() -> Option<TargetApp> {
        let window = crate::kwin::active_window().await?;
        let name = window
            .desktop_file
            .as_deref()
            .and_then(entry_name)
            .or_else(|| Some(window.name.clone()).filter(|name| !name.is_empty()))
            .or_else(|| Some(window.class.clone()).filter(|class| !class.is_empty()))?;
        Some(TargetApp {
            name,
            id: window.pid.and_then(executable),
        })
    }

    /// `Name=` from `<id>.desktop` in the XDG data folders.
    fn entry_name(id: &str) -> Option<String> {
        let home = std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".local/share"))
            });
        let dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let text = home
            .into_iter()
            .chain(dirs.split(':').map(std::path::PathBuf::from))
            .find_map(|dir| {
                std::fs::read_to_string(dir.join("applications").join(format!("{id}.desktop"))).ok()
            })?;
        let mut in_entry = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_entry = line == "[Desktop Entry]";
            } else if in_entry && let Some(name) = line.strip_prefix("Name=") {
                return Some(name.trim().to_owned()).filter(|name| !name.is_empty());
            }
        }
        None
    }
}
