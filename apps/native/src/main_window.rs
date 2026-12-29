//! The main window, which the app can go on without.

use std::rc::Rc;

use gpui::{App, Context, Global, Window, WindowHandle};

use crate::{
    recorder::recorder,
    views::{Left, Shell},
};

type Open = Rc<dyn Fn(&mut App) -> anyhow::Result<WindowHandle<Shell>>>;

pub struct MainWindow {
    window: Option<WindowHandle<Shell>>,
    open: Option<Open>,
    /// Closing it ends the app now, tray or not.
    quitting: bool,
    /// Where it was when it was put away.
    left: Option<Left>,
}

impl Global for MainWindow {}

/// Sets how the window is opened, now and again later.
pub fn install(
    open: impl Fn(&mut App) -> anyhow::Result<WindowHandle<Shell>> + 'static,
    cx: &mut App,
) {
    cx.set_global(MainWindow {
        window: None,
        open: Some(Rc::new(open)),
        quitting: false,
        left: None,
    });
}

/// Takes a window that is already open.
#[cfg(any(test, feature = "test-support"))]
pub fn follow(window: WindowHandle<Shell>, cx: &mut App) {
    cx.set_global(MainWindow {
        window: Some(window),
        open: None,
        quitting: false,
        left: None,
    });
}

/// The window, when it is open.
pub fn window(cx: &App) -> Option<WindowHandle<Shell>> {
    let window = cx.try_global::<MainWindow>()?.window?;
    let is_open = |it: &gpui::AnyWindowHandle| it.window_id() == window.window_id();
    cx.windows().iter().any(is_open).then_some(window)
}

/// Opens it when it was closed.
pub fn open(cx: &mut App) -> anyhow::Result<Option<WindowHandle<Shell>>> {
    if let Some(window) = window(cx) {
        return Ok(Some(window));
    }
    let open = cx
        .try_global::<MainWindow>()
        .and_then(|main| main.open.clone());
    let Some(open) = open else {
        return Ok(None);
    };
    let window = open(cx)?;
    cx.global_mut::<MainWindow>().window = Some(window);
    Ok(Some(window))
}

/// Brings the window to the front, open or not, and does something in it.
pub fn show(
    then: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut App,
) {
    // It may be the window that asks.
    cx.defer(move |cx| match open(cx) {
        Ok(Some(window)) => {
            cx.activate(true);
            let shown = window.update(cx, |shell, window, cx| {
                window.activate_window();
                then(shell, window, cx);
            });
            if let Err(error) = shown {
                tracing::error!(%error, "the main window is gone");
            }
        }
        Ok(None) => {}
        Err(error) => tracing::error!(%error, "could not open the window"),
    });
}

/// Whether the person has something else in front.
pub fn is_away(cx: &mut App) -> bool {
    window(cx)
        .and_then(|window| {
            window
                .update(cx, |_, window, _| window.is_window_active())
                .ok()
        })
        .is_none_or(|active| !active)
}

/// Whether it has to be opened again.
pub fn is_closed(cx: &App) -> bool {
    let main = cx.try_global::<MainWindow>();
    main.is_some_and(|main| main.open.is_some()) && window(cx).is_none()
}

/// Whether the window that just closed was this one.
pub fn was_closed(cx: &mut App) -> bool {
    let is_gone = cx
        .try_global::<MainWindow>()
        .is_some_and(|it| it.window.is_some())
        && window(cx).is_none();
    if is_gone {
        cx.global_mut::<MainWindow>().window = None;
    }
    is_gone
}

pub fn is_quitting(cx: &App) -> bool {
    cx.try_global::<MainWindow>().is_some_and(|it| it.quitting)
}

pub fn keep_place(left: Left, cx: &mut App) {
    if cx.has_global::<MainWindow>() {
        cx.global_mut::<MainWindow>().left = Some(left);
    }
}

pub fn take_place(cx: &mut App) -> Option<Left> {
    cx.try_global::<MainWindow>()?.left.as_ref()?;
    cx.global_mut::<MainWindow>().left.take()
}

/// Ends the app, after what records is stored.
pub fn quit(cx: &mut App) {
    if cx.has_global::<MainWindow>() {
        cx.global_mut::<MainWindow>().quitting = true;
    }
    if let Some(window) = window(cx) {
        cx.defer(move |cx| {
            let _ = window.update(cx, |shell, window, cx| shell.close(window, cx));
        });
        return;
    }
    let finished = recorder(cx).update(cx, |recorder, cx| recorder.finish(cx));
    cx.spawn(async move |cx| {
        finished.await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}
