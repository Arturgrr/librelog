//! What covers the window while the app is locked.

use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};

use crate::{
    i18n::tr,
    lock::{self, Locks},
    ui::{
        a11y::Accessible,
        components::{icon, primary_button},
        theme::theme,
    },
};

/// How this computer asks who is there.
pub fn hint() -> SharedString {
    if cfg!(target_os = "macos") {
        tr("Use Touch ID or enter your password to view.")
    } else if cfg!(windows) {
        tr("Use Windows Hello face, PIN, or password to view.")
    } else {
        tr("Authenticate to continue.")
    }
}

pub fn lock_screen(window: &Window, cx: &App) -> AnyElement {
    let colors = theme(window);
    let asking = cx.global::<Locks>().asking();
    let title = tr("Librelog is Locked");
    let label = if asking {
        tr("Authenticating…")
    } else {
        tr("View Librelog")
    };
    let button = primary_button("app-unlock", label, window)
        .debug_selector(|| "app-unlock".into())
        .mt_6()
        .when(asking, |view| view.opacity(0.5))
        .when(!asking, |view| {
            view.on_click(|_, _, cx| lock::open_app(cx).detach())
        });
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px_6()
        .bg(colors.bg_page)
        .child(
            div()
                .size(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(colors.surface_raised_base)
                .child(icon("LockPasswordIcon", px(24.), colors.text_base)),
        )
        .child(
            div()
                .id("app-locked")
                .a11y_heading(title.clone(), 1)
                .mt_5()
                .text_size(px(18.))
                .line_height(px(28.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .mt_2()
                .max_w(px(384.))
                .text_center()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(colors.text_muted)
                .child(hint()),
        )
        .child(button)
        .into_any_element()
}
