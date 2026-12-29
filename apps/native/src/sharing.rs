//! Leaves the app's windows out of screen sharing while the settings say so.

use gpui::{AnyWindowHandle, App, Global, Window};

use crate::preferences::preferences;

/// Linux has no way to ask for it.
pub const AVAILABLE: bool = cfg!(any(target_os = "macos", windows));

/// The windows that follow the setting. The indicators of what records are
/// always left out.
#[derive(Default)]
struct Windows {
    open: Vec<AnyWindowHandle>,
    hidden: bool,
}

impl Global for Windows {}

pub fn install(cx: &mut App) {
    if !AVAILABLE {
        return;
    }
    cx.set_global(Windows {
        open: Vec::new(),
        hidden: is_wanted(cx),
    });
    cx.observe(&preferences(cx), |_, cx| {
        let hidden = is_wanted(cx);
        if cx.global::<Windows>().hidden == hidden {
            return;
        }
        let windows = cx.global_mut::<Windows>();
        windows.hidden = hidden;
        // The ones that closed are forgotten.
        let mut open = std::mem::take(&mut windows.open);
        open.retain(|window| {
            window
                .update(cx, |_, window, _| system::hide(window, hidden))
                .is_ok()
        });
        cx.global_mut::<Windows>().open = open;
    })
    .detach();
}

fn is_wanted(cx: &App) -> bool {
    preferences(cx)
        .read(cx)
        .settings()
        .is_on("hide_windows_from_screen_share")
}

/// Leaves out a window whatever the setting says.
pub fn keep_out(window: &Window) {
    if AVAILABLE {
        system::hide(window, true);
    }
}

/// Has a window that just opened follow the setting.
pub fn follow(window: &Window, cx: &mut App) {
    if !cx.has_global::<Windows>() {
        return;
    }
    let there: Vec<_> = cx.windows().iter().map(|it| it.window_id()).collect();
    let windows = cx.global_mut::<Windows>();
    windows.open.retain(|it| there.contains(&it.window_id()));
    windows.open.push(window.window_handle());
    if windows.hidden {
        system::hide(window, true);
    }
}

#[cfg(target_os = "macos")]
mod system {
    use gpui::Window;
    use objc2_app_kit::{NSView, NSWindowSharingType};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    pub fn hide(window: &Window, hidden: bool) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: the view is GPUI's, alive while its handle is, and GPUI only
        // gives windows on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        if let Some(window) = view.window() {
            window.setSharingType(if hidden {
                NSWindowSharingType::None
            } else {
                NSWindowSharingType::ReadOnly
            });
        }
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const NONE: u32 = 0;
    const EXCLUDE_FROM_CAPTURE: u32 = 0x11;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowDisplayAffinity(window: *mut c_void, affinity: u32) -> i32;
    }

    pub fn hide(window: &Window, hidden: bool) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let affinity = if hidden { EXCLUDE_FROM_CAPTURE } else { NONE };
        // SAFETY: the window is GPUI's, alive while its handle is.
        if unsafe { SetWindowDisplayAffinity(handle.hwnd.get() as *mut c_void, affinity) } == 0 {
            tracing::warn!("a window could not change whether it is shared");
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    pub fn hide(_: &gpui::Window, _: bool) {}
}
