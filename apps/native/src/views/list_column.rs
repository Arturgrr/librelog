use gpui::{
    App, Div, DragMoveEvent, Global, MouseButton, Pixels, SharedString, div, prelude::*, px,
};

use crate::{
    ui::{a11y::Accessible, components::TEXT, theme::MEDIUM},
    view_state,
};

struct ListEdge;

/// Dragging the edge this far in closes the list.
const CLOSES: Pixels = px(120.);

/// Whether the lists show, until the app closes.
#[derive(Default)]
struct Lists {
    closed: bool,
    /// Where the edge is dragged to, as a width.
    dragged: Option<Pixels>,
}

impl Global for Lists {}

/// Shows the lists again: a screen was chosen.
pub fn open_lists(cx: &mut App) {
    if cx.default_global::<Lists>().closed {
        cx.global_mut::<Lists>().closed = false;
        cx.refresh_windows();
    }
}

fn let_go(cx: &mut App) {
    let Some(width) = cx.default_global::<Lists>().dragged.take() else {
        return;
    };
    cx.global_mut::<Lists>().closed = width < CLOSES;
    cx.refresh_windows();
}

/// A column as wide as the person left it, or none when it is closed.
pub fn sized(column: Div, cx: &App) -> Div {
    let lists = cx.try_global::<Lists>();
    let closes = lists
        .and_then(|lists| lists.dragged)
        .is_some_and(|width| width < CLOSES);
    column
        .relative()
        .w(view_state::list_width(cx))
        .when(closes, |view| view.opacity(0.4))
        .when(lists.is_some_and(|lists| lists.closed), |view| {
            view.hidden()
        })
        .child(edge())
}

/// The second column of a screen that has a list.
pub fn list_column(cx: &App) -> Div {
    let column = div().h_full().flex_shrink_0().flex().flex_col();
    sized(column.px_2().pb_2(), cx)
}

/// Changes the width of the lists of every screen.
fn edge() -> impl IntoElement {
    div()
        .id("list-edge")
        .debug_selector(|| "list-edge".into())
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
            let width = view_state::list_width(cx) + moved;
            cx.default_global::<Lists>().dragged = Some(width);
            view_state::set_list_width(width, cx);
            cx.refresh_windows();
        })
        .on_mouse_up(MouseButton::Left, |_, _, cx| let_go(cx))
        .on_mouse_up_out(MouseButton::Left, |_, _, cx| let_go(cx))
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
