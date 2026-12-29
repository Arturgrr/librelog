use gpui::{
    AnyView, App, BoxShadow, Context, Render, SharedString, Window, div, point, prelude::*, px,
};

use super::{
    components::TEXT_XS,
    theme::{SANS, theme},
};

struct Tooltip {
    label: SharedString,
    keys: Option<SharedString>,
}

/// For `.tooltip(…)`: what a control does and the keys that do the same.
pub fn tooltip(
    label: SharedString,
    keys: Option<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        let (label, keys) = (label.clone(), keys.clone());
        cx.new(|_| Tooltip { label, keys }).into()
    }
}

/// `⌘S`, or `Ctrl+S` where there is no Command key.
pub fn shortcut(key: &str, shift: bool) -> SharedString {
    let shift = if shift { "⇧" } else { "" };
    let command = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    format!("{shift}{command}{key}").into()
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        div()
            .max_w(px(300.))
            .px(px(7.))
            .py_1()
            .flex()
            .gap(px(6.))
            .rounded(px(5.))
            .border(px(0.5))
            .border_color(colors.tooltip_border)
            .bg(colors.tooltip_bg)
            .shadow(vec![BoxShadow {
                color: gpui::rgba(0x0000001a).into(),
                offset: point(px(0.), px(4.)),
                blur_radius: px(6.),
                spread_radius: px(-1.),
                inset: false,
            }])
            .font_family(SANS)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(colors.tooltip_fg)
            .child(self.label.clone())
            .children(self.keys.clone().map(|keys| div().opacity(0.6).child(keys)))
    }
}
