use gpui::{Div, SharedString, div, prelude::*, px};

use super::notes::WIDTH;
use crate::ui::{a11y::Accessible, components::TEXT, theme::MEDIUM};

/// The second column of a screen that has a list.
pub fn list_column() -> Div {
    div()
        .w(WIDTH)
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .px_2()
        .pb_2()
}

/// What the list is of, before what can be done to it.
pub fn list_header(title: SharedString) -> Div {
    div()
        .h_12()
        .flex_shrink_0()
        .pl(px(6.))
        .flex()
        .items_center()
        .text_size(TEXT)
        .child(
            div()
                .id("list-title")
                .a11y_heading(title.clone(), 1)
                .min_w_0()
                .flex_1()
                .truncate()
                .font_weight(MEDIUM)
                .child(title),
        )
}
