//! Moving between the controls of a window with Tab.
//!
//! Buttons take the focus only while the person moves with the keyboard: with
//! the mouse, it stays in what is being written.

use std::cell::Cell;

use gpui::{
    App, BoxShadow, FocusHandle, InteractiveElement, KeyDownEvent, StatefulInteractiveElement,
    Styled as _, Window, point, px,
};

use super::theme::focus_ring;

thread_local! {
    /// Only the main thread draws.
    static BY_KEYBOARD: Cell<bool> = const { Cell::new(false) };
}

/// More than the controls of any screen.
const MOST: usize = 2_000;

/// Something that Tab stops at, and that Enter and the space bar press.
pub fn stop<E: InteractiveElement + StatefulInteractiveElement>(view: E) -> E {
    if !BY_KEYBOARD.get() {
        return view;
    }
    view.tab_index(0).focus_visible(|style| {
        style.shadow(vec![BoxShadow {
            color: focus_ring(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(2.),
            inset: true,
        }])
    })
}

/// Goes to the next control for Tab, or to the one before with Shift, inside of
/// `within` when there is one. Whether the key was that.
pub fn step(
    event: &KeyDownEvent,
    within: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let key = &event.keystroke;
    let others = key.modifiers.control || key.modifiers.alt || key.modifiers.platform;
    if key.key != "tab" || others {
        return false;
    }
    let (back, within) = (key.modifiers.shift, within.cloned());
    let first = !BY_KEYBOARD.replace(true);
    if !first {
        go(back, within.as_ref(), window, cx);
        return true;
    }
    window.refresh();
    window.defer(cx, move |window, cx| {
        // What Tab stops at is known after it is drawn as such.
        window.draw(cx).clear(cx);
        go(back, within.as_ref(), window, cx);
    });
    true
}

fn go(back: bool, within: Option<&FocusHandle>, window: &mut Window, cx: &mut App) {
    let before = window.focused(cx);
    for _ in 0..MOST {
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        if within.is_none_or(|within| within.contains_focused(window, cx)) {
            return;
        }
    }
    if let Some(before) = before {
        window.focus(&before, cx);
    }
}

/// The mouse is used again.
pub fn by_mouse(window: &mut Window) {
    if BY_KEYBOARD.replace(false) {
        window.refresh();
    }
}
