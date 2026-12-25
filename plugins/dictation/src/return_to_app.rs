//! A dictation goes into the app it started in. Another app can come to the front meanwhile (the
//! person moves on, a window pops up); this brings the starting app back before the text goes in,
//! on macOS with the window it started in. When it can't be brought back (the desktop gives no
//! way, refuses, or it doesn't arrive in time), the text goes where focus is, as it did before
//! this existed.
//!
//! Ported from Hex's `src/paste/return_to_app.rs` (MIT, © 2026 Christopher Langton), which does
//! this on macOS; Windows and Linux bring a window back where their desktop lets an app do so.

use std::future::Future;
use std::time::Duration;

/// How long the starting app gets to come to the front.
const RETURN_TIMEOUT: Duration = Duration::from_secs(1);
/// How often it asks which app is in front while it waits.
const RETURN_POLL: Duration = Duration::from_millis(10);
/// A short settle once it is in front, so its window takes the text.
const RETURN_SETTLE: Duration = Duration::from_millis(100);

/// An app in front, as a dictation starts or as its text goes in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReturnTarget {
    pub pid: u32,
    /// Its window, where one can be brought back: a window handle on Windows, an X11 window id,
    /// KWin's id for the window, or, on macOS, a number of our own for it.
    pub window: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    /// Insert where focus is now.
    Stay,
    /// Bring the starting app to the front first.
    ReturnTo,
}

/// Only an app other than the starting one, or another of its windows where `windows` says they
/// can be told apart, positively in front, needs a switch: one that can't be told inserts as
/// before, and Librelog itself is never returned to.
fn decision(start: &ReturnTarget, now: Option<&ReturnTarget>, own: u32, windows: bool) -> Decision {
    match now {
        Some(now) if start.pid != 0 && start.pid != own && !arrived(start, now, windows) => {
            Decision::ReturnTo
        }
        _ => Decision::Stay,
    }
}

fn arrived(start: &ReturnTarget, now: &ReturnTarget, windows: bool) -> bool {
    let other_window = windows
        && start
            .window
            .as_ref()
            .zip(now.window.as_ref())
            .is_some_and(|(start, now)| start != now);
    now.pid == start.pid && !other_window
}

/// Which app is in front, and a way to ask for another.
pub trait Front {
    /// Whether another window of the same app is somewhere else too, as on macOS, where one app
    /// holds every terminal or browser window. Elsewhere only the app is compared.
    const WINDOWS: bool = false;
    fn current(&self) -> impl Future<Output = Option<ReturnTarget>> + Send;
    /// Asks for `target` to come to the front; false when it is gone or can't be brought back.
    fn activate(&self, target: &ReturnTarget) -> impl Future<Output = bool> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The starting app is in front, or it can't be told which app is.
    Stayed,
    /// The starting app came back to the front.
    Returned,
    /// It couldn't be brought back; the text goes where focus is.
    NotReturned,
}

/// Brings `start` back to the front if another app took it.
pub async fn bring_back(front: &impl Front, start: &ReturnTarget) -> Outcome {
    bring_back_from(front, start, std::process::id()).await
}

async fn bring_back_from<F: Front>(front: &F, start: &ReturnTarget, own: u32) -> Outcome {
    if decision(start, front.current().await.as_ref(), own, F::WINDOWS) == Decision::Stay {
        return Outcome::Stayed;
    }
    if !front.activate(start).await {
        tracing::info!(
            pid = start.pid,
            "could not bring back the app a dictation started in"
        );
        return Outcome::NotReturned;
    }
    let back = tokio::time::timeout(RETURN_TIMEOUT, async {
        loop {
            if front
                .current()
                .await
                .is_some_and(|now| arrived(start, &now, F::WINDOWS))
            {
                return;
            }
            tokio::time::sleep(RETURN_POLL).await;
        }
    })
    .await;
    if back.is_err() {
        tracing::info!(
            pid = start.pid,
            "the app a dictation started in did not come back in time"
        );
        return Outcome::NotReturned;
    }
    tokio::time::sleep(RETURN_SETTLE).await;
    Outcome::Returned
}

/// The app in front now.
pub async fn front() -> Option<ReturnTarget> {
    Native.current().await
}

pub struct Native;

/// The app and window in front now, read on the calling thread, which must not be the main one.
#[cfg(target_os = "macos")]
pub(crate) fn front_now() -> Option<ReturnTarget> {
    let pid = objc2::rc::autoreleasepool(|_| {
        objc2_app_kit::NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier())
    })?;
    let window = anlg_dictation_ui_macos::front_window(pid);
    Some(ReturnTarget {
        pid: u32::try_from(pid).ok()?,
        window: window.map(|window| window.to_string()),
    })
}

#[cfg(target_os = "macos")]
impl Front for Native {
    const WINDOWS: bool = true;

    async fn current(&self) -> Option<ReturnTarget> {
        tauri::async_runtime::spawn_blocking(front_now)
            .await
            .ok()
            .flatten()
    }

    async fn activate(&self, target: &ReturnTarget) -> bool {
        let Ok(pid) = i32::try_from(target.pid) else {
            return false;
        };
        let window = target
            .window
            .as_deref()
            .and_then(|window| window.parse().ok());
        tauri::async_runtime::spawn_blocking(move || {
            let asked = objc2::rc::autoreleasepool(|_| {
                let Some(app) =
                    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(
                        pid,
                    )
                else {
                    return false;
                };
                if app.isTerminated() {
                    return false;
                }
                // Still what raises another app over Librelog's own panels from the background.
                #[allow(deprecated)]
                let _ = app.activateWithOptions(
                    objc2_app_kit::NSApplicationActivationOptions::ActivateIgnoringOtherApps,
                );
                true
            });
            if asked {
                anlg_dictation_ui_macos::bring_forward(pid, window);
            }
            asked
        })
        .await
        .unwrap_or(false)
    }
}

#[cfg(target_os = "windows")]
impl Front for Native {
    async fn current(&self) -> Option<ReturnTarget> {
        tauri::async_runtime::spawn_blocking(windows::foreground)
            .await
            .ok()
            .flatten()
    }

    async fn activate(&self, target: &ReturnTarget) -> bool {
        let target = target.clone();
        tauri::async_runtime::spawn_blocking(move || windows::activate(&target))
            .await
            .unwrap_or(false)
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        SetForegroundWindow,
    };

    use super::ReturnTarget;

    pub fn foreground() -> Option<ReturnTarget> {
        unsafe {
            let window = GetForegroundWindow();
            if window.is_invalid() {
                return None;
            }
            let mut pid = 0_u32;
            GetWindowThreadProcessId(window, Some(&mut pid));
            (pid != 0).then(|| ReturnTarget {
                pid,
                window: Some((window.0 as isize).to_string()),
            })
        }
    }

    /// Asks Windows to bring the window back, only while it is still the same process's,
    /// visible and not minimized. Windows may refuse a background app the foreground; that is
    /// left as a refusal rather than worked around.
    pub fn activate(target: &ReturnTarget) -> bool {
        let Some(handle) = target
            .window
            .as_deref()
            .and_then(|window| window.parse::<isize>().ok())
        else {
            return false;
        };
        let window = HWND(handle as *mut core::ffi::c_void);
        unsafe {
            if !IsWindow(Some(window)).as_bool()
                || !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
            {
                return false;
            }
            let mut pid = 0_u32;
            if GetWindowThreadProcessId(window, Some(&mut pid)) == 0
                || pid != target.pid
                || pid == GetCurrentProcessId()
            {
                return false;
            }
            SetForegroundWindow(window).as_bool()
        }
    }
}

#[cfg(target_os = "linux")]
impl Front for Native {
    /// KWin where it runs, X11's active window in an X11 session, else the app AT-SPI finds
    /// active, which can be told but not brought back.
    async fn current(&self) -> Option<ReturnTarget> {
        if crate::kwin::on_kde() {
            let window = crate::kwin::active_window().await?;
            return Some(ReturnTarget {
                pid: window.pid?,
                window: Some(window.id).filter(|id| !id.is_empty()),
            });
        }
        if crate::insertion::x11_session() {
            return tauri::async_runtime::spawn_blocking(|| {
                let (window, pid) = crate::insertion::x11_active_window()?;
                Some(ReturnTarget {
                    pid: pid?,
                    window: Some(window.to_string()),
                })
            })
            .await
            .ok()
            .flatten();
        }
        let pid = crate::target_app::frontmost_pid().await?;
        Some(ReturnTarget { pid, window: None })
    }

    /// GNOME and other Wayland desktops give no app a way to bring another's window forward, so
    /// the text goes where focus is there.
    async fn activate(&self, target: &ReturnTarget) -> bool {
        let Some(window) = target.window.clone() else {
            return false;
        };
        if crate::kwin::on_kde() {
            return crate::kwin::activate(&window).await;
        }
        if crate::insertion::x11_session() {
            let pid = target.pid;
            return tauri::async_runtime::spawn_blocking(move || {
                window
                    .parse()
                    .is_ok_and(|window| crate::insertion::x11_activate(window, pid))
            })
            .await
            .unwrap_or(false);
        }
        false
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl Front for Native {
    async fn current(&self) -> Option<ReturnTarget> {
        None
    }

    async fn activate(&self, _target: &ReturnTarget) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn app(pid: u32) -> ReturnTarget {
        ReturnTarget { pid, window: None }
    }

    #[test]
    fn only_another_app_or_window_positively_in_front_needs_a_switch() {
        let decide =
            |start: &ReturnTarget, now: Option<&ReturnTarget>| decision(start, now, 1, true);
        assert_eq!(decide(&app(7), Some(&app(7))), Decision::Stay);
        assert_eq!(decide(&app(1), Some(&app(2))), Decision::Stay, "Librelog");
        assert_eq!(decide(&app(0), Some(&app(2))), Decision::Stay, "no pid");
        assert_eq!(decide(&app(7), None), Decision::Stay, "can't tell");
        assert_eq!(decide(&app(7), Some(&app(9))), Decision::ReturnTo);
        assert_eq!(decide(&app(7), Some(&app(1))), Decision::ReturnTo);

        let window = |window: &str| ReturnTarget {
            pid: 7,
            window: Some(window.into()),
        };
        assert_eq!(decide(&window("1"), Some(&window("1"))), Decision::Stay);
        assert_eq!(decide(&window("1"), Some(&app(7))), Decision::Stay);
        let (start, now) = (window("1"), window("2"));
        assert_eq!(decide(&start, Some(&now)), Decision::ReturnTo);
        assert_eq!(decision(&start, Some(&now), 1, false), Decision::Stay);
    }

    /// The apps in front, one per question, the last one for good.
    struct Fake {
        fronts: Mutex<Vec<Option<u32>>>,
        activates: bool,
    }

    impl Front for Fake {
        async fn current(&self) -> Option<ReturnTarget> {
            let mut fronts = self.fronts.lock().unwrap();
            let front = if fronts.len() > 1 {
                fronts.remove(0)
            } else {
                fronts[0]
            };
            front.map(app)
        }

        async fn activate(&self, _target: &ReturnTarget) -> bool {
            self.activates
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_dictation_returns_once_its_app_is_back_in_time_and_otherwise_stays() {
        let fake = |fronts: Vec<Option<u32>>, activates| Fake {
            fronts: Mutex::new(fronts),
            activates,
        };
        let back = |front: Fake| async move { bring_back_from(&front, &app(7), 1).await };
        assert_eq!(
            back(fake(vec![Some(9), Some(9), Some(7)], true)).await,
            Outcome::Returned
        );
        assert_eq!(back(fake(vec![Some(7)], false)).await, Outcome::Stayed);
        let not = Outcome::NotReturned;
        assert_eq!(back(fake(vec![Some(9)], false)).await, not, "refused");
        assert_eq!(back(fake(vec![Some(9)], true)).await, not, "timed out");
        assert_eq!(back(fake(vec![Some(9), None], true)).await, not);
    }
}
