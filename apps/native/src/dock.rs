//! The icon in the Dock of macOS. With its window closed the app lives in the
//! menu bar, unless there is no icon there to open it again.

use gpui::App;

#[cfg(target_os = "macos")]
pub fn follow(cx: &mut App) {
    // The window may be the one that is closing.
    cx.defer(|cx| {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

        // Only the app itself has the icon: tests have neither.
        let (Some(tray), Some(main_thread)) = (crate::tray::tray(cx), MainThreadMarker::new())
        else {
            return;
        };
        let settings = crate::preferences::preferences(cx).read(cx).settings();
        let app = NSApplication::sharedApplication(main_thread);
        let is_open = app.isHidden() || crate::main_window::window(cx).is_some();
        let policy =
            if settings.is_on("show_app_in_dock") && (is_open || !tray.read(cx).brings_back()) {
                NSApplicationActivationPolicy::Regular
            } else {
                NSApplicationActivationPolicy::Accessory
            };
        if app.activationPolicy() != policy && !app.setActivationPolicy(policy) {
            tracing::warn!("the Dock did not change");
        }
    });
}

#[cfg(not(target_os = "macos"))]
pub fn follow(_: &mut App) {}
