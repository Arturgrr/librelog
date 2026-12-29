use gpui::{App, Div, DragMoveEvent, SharedString, div, prelude::*, px};

use crate::{
    ui::{a11y::Accessible, components::TEXT, theme::MEDIUM},
    view_state,
};

struct ListEdge;

/// The second column of a screen that has a list.
pub fn list_column(cx: &App) -> Div {
    div()
        .relative()
        .w(view_state::list_width(cx))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .px_2()
        .pb_2()
        .child(edge())
}

/// Changes the width of the lists of every screen.
pub fn edge() -> impl IntoElement {
    div()
        .id("list-edge")
        .absolute()
        .right(px(-3.))
        .top_0()
        .bottom_0()
        .w(px(6.))
        .occlude()
        .cursor_col_resize()
        .on_drag(ListEdge, |_, _, _, cx| cx.new(|_| gpui::Empty))
        .on_drag_move(|event: &DragMoveEvent<ListEdge>, _, cx| {
            let moved = event.event.position.x - event.bounds.center().x;
            view_state::set_list_width(view_state::list_width(cx) + moved, cx);
            cx.refresh_windows();
        })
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
