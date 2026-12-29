//! The small windows of dictation, over the app in front: the picker of earlier
//! dictations, the answers, the drafts of edits by voice, and what it offers.

mod answer;
mod draft;
mod offer;
mod picker;
mod scratchpad;

use std::sync::Arc;

use anlg_db_core::Db;
use anlg_dictation_engine::return_to_app::ReturnTarget;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Div, Entity, Global, Pixels, Render,
    SharedString, Size, TitlebarOptions, Window, WindowBounds, WindowKind, WindowOptions, div,
    point, prelude::*, px, size,
};

use super::{Dictation, actions::Deed, answer::Answer, draft::Draft};
use crate::{
    i18n::tr,
    identity::APP_ID,
    ui::{
        components::TEXT,
        theme::{SANS, theme},
    },
};

const MARGIN: Pixels = px(16.);

/// The ones that are open, one of each kind.
#[derive(Default)]
struct Open {
    picker: Option<AnyWindowHandle>,
    answer: Option<AnyWindowHandle>,
    draft: Option<AnyWindowHandle>,
    offer: Option<AnyWindowHandle>,
    scratchpad: Option<AnyWindowHandle>,
}

impl Global for Open {}

type Place = fn(&mut Open) -> &mut Option<AnyWindowHandle>;

#[cfg(feature = "test-support")]
pub(super) fn all(cx: &mut App) -> Vec<(&'static str, AnyWindowHandle)> {
    let open = cx.default_global::<Open>();
    [
        ("picker", &mut open.picker),
        ("answer", &mut open.answer),
        ("draft", &mut open.draft),
        ("offer", &mut open.offer),
        ("scratchpad", &mut open.scratchpad),
    ]
    .into_iter()
    .filter_map(|(name, window)| Some((name, window.take()?)))
    .collect()
}

fn close(place: Place, cx: &mut App) {
    if let Some(window) = place(cx.default_global::<Open>()).take() {
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }
}

struct Look {
    title: SharedString,
    size: Size<Pixels>,
    resizable: bool,
    /// In the corner, without taking the focus.
    aside: bool,
}

fn open<V: Render>(
    place: Place,
    look: Look,
    view: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    cx: &mut App,
) {
    close(place, cx);
    let mut bounds = Bounds::centered(None, look.size, cx);
    if look.aside
        && let Some(display) = cx.primary_display()
    {
        let screen = display.visible_bounds();
        bounds.origin = point(
            screen.right() - look.size.width - MARGIN,
            screen.top() + MARGIN,
        );
    }
    // X11 gives no keys to the windows that stay over the others.
    let floats = look.aside || !cfg!(target_os = "linux");
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: (!look.aside).then(|| TitlebarOptions {
            title: Some(look.title),
            ..Default::default()
        }),
        focus: !look.aside,
        kind: if floats {
            WindowKind::PopUp
        } else {
            WindowKind::Normal
        },
        is_resizable: look.resizable,
        is_minimizable: false,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| cx.new(|cx| view(window, cx))) {
        Ok(window) => *place(cx.default_global::<Open>()) = Some(window.into()),
        Err(error) => tracing::error!(%error, "a window of dictation did not open"),
    }
}

/// What every one of them is drawn in.
fn page(window: &Window) -> Div {
    let colors = theme(window);
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .bg(colors.background)
        .text_color(colors.foreground)
        .font_family(SANS)
        .text_size(TEXT)
        .line_height(px(20.))
}

pub(super) fn is_picking(cx: &mut App) -> bool {
    let picker = cx.default_global::<Open>().picker;
    picker.is_some_and(|window| window.update(cx, |_, _, _| ()).is_ok())
}

/// Lets the person choose one of their dictations, to be typed `into` the app
/// that was in front.
pub(super) fn pick(db: Arc<Db>, into: Option<ReturnTarget>, cx: &mut App) {
    let look = Look {
        title: tr("Paste a dictation"),
        size: size(px(560.), px(420.)),
        resizable: false,
        aside: false,
    };
    open(
        |open| &mut open.picker,
        look,
        |window, cx| picker::Picker::new(db, into, window, cx),
        cx,
    );
}

pub(super) fn show_answer(answer: Entity<Answer>, cx: &mut App) {
    let look = Look {
        title: tr("Answer"),
        size: size(px(440.), px(360.)),
        resizable: true,
        aside: false,
    };
    open(
        |open| &mut open.answer,
        look,
        |window, cx| answer::Panel::new(answer, window, cx),
        cx,
    );
}

pub(super) fn show_draft(draft: Entity<Draft>, cx: &mut App) {
    let look = Look {
        title: tr("Edit by voice"),
        size: size(px(460.), px(380.)),
        resizable: true,
        aside: false,
    };
    open(
        |open| &mut open.draft,
        look,
        |window, cx| draft::Panel::new(draft, window, cx),
        cx,
    );
}

pub(super) fn close_draft(cx: &mut App) {
    close(|open| &mut open.draft, cx);
}

/// Brings the scratchpad over the app in front, or puts it away when it is there.
pub(super) fn toggle_scratchpad(cx: &mut App) {
    let shown = cx.default_global::<Open>().scratchpad;
    let in_front = shown.and_then(|window| {
        window
            .update(cx, |_, window, _| {
                let in_front = window.is_window_active();
                if !in_front {
                    window.activate_window();
                }
                in_front
            })
            .ok()
    });
    match in_front {
        Some(true) => close(|open| &mut open.scratchpad, cx),
        Some(false) => {}
        None => {
            let look = Look {
                title: tr("Scratchpad"),
                size: size(px(420.), px(360.)),
                resizable: true,
                aside: false,
            };
            open(
                |open| &mut open.scratchpad,
                look,
                scratchpad::Scratchpad::new,
                cx,
            );
        }
    }
}

/// Tells something in a corner, for a moment.
pub(super) fn tell(title: SharedString, about: SharedString, cx: &mut Context<Dictation>) {
    aside(title, Some(about), None, cx);
}

/// Asks in a corner whether to do something.
pub(super) fn offer(
    title: SharedString,
    about: Option<SharedString>,
    button: SharedString,
    deed: Deed,
    cx: &mut Context<Dictation>,
) {
    aside(title, about, Some((button, deed)), cx);
}

fn aside(
    title: SharedString,
    about: Option<SharedString>,
    asks: Option<(SharedString, Deed)>,
    cx: &mut Context<Dictation>,
) {
    let dictation = cx.entity();
    cx.defer(move |cx| {
        let height = if about.is_some() { 118. } else { 92. };
        let look = Look {
            title: title.clone(),
            size: size(px(340.), px(height)),
            resizable: false,
            aside: true,
        };
        open(
            |open| &mut open.offer,
            look,
            move |_, cx| offer::Offer::new(dictation, title, about, asks, cx),
            cx,
        );
    });
}
