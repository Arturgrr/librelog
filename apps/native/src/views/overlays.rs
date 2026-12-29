use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    AnyElement, AnyView, App, Bounds, Context, Div, Entity, FocusHandle, Focusable as _,
    ManagedView, Pixels, Point, Render, SharedString, Stateful, Subscription, Task, Window,
    anchored, canvas, deferred, div, point, prelude::*, px,
};

use super::{
    NewNote, Search, ToggleChat, ToggleSidebar,
    menu::{Menu, MenuItem},
};
use crate::{
    agents::{Agents, agents, asker},
    annotate::Request,
    calls::{Banner, calls},
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT, floating, icon_button, text_button},
        focus,
        theme::{MEDIUM, theme},
    },
};

const NOTICE_TIME: Duration = Duration::from_secs(5);

pub type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// Where a view is drawn, to open something next to it.
#[derive(Clone, Default)]
pub struct Anchor(Rc<Cell<Bounds<Pixels>>>);

impl Anchor {
    /// Goes inside the view, which must be `relative`.
    pub fn track(&self) -> impl IntoElement + use<> {
        let bounds = self.0.clone();
        canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
            .absolute()
            .inset_0()
    }

    pub fn below(&self) -> Point<Pixels> {
        self.0.get().bottom_left() + point(px(0.), px(4.))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    At(Point<Pixels>),
    Middle,
    /// Where a list that changes its height doesn't move.
    Top,
}

struct Layer {
    /// Tab stays inside of it.
    focus: FocusHandle,
    place: Place,
    view: AnyView,
    _dismissed: Subscription,
}

struct Notice {
    text: SharedString,
    failed: bool,
    actions: Vec<(SharedString, Action)>,
    _timer: Task<()>,
}

/// What is over the window: one menu, list or dialog at a time, and a notice.
#[derive(Default)]
pub struct Overlays {
    layer: Option<Layer>,
    /// What had the focus before.
    focus: Option<FocusHandle>,
    notice: Option<Notice>,
}

/// The windows' open layers, a list over a dialog after the dialog.
#[derive(Default)]
struct Open(Vec<(gpui::WindowId, gpui::EntityId)>);

impl gpui::Global for Open {}

impl Overlays {
    /// Forgets this one and what was over it.
    fn gone(&self, window: &Window, cx: &mut Context<Self>) {
        let own = (window.window_handle().window_id(), cx.entity_id());
        let open = &mut cx.default_global::<Open>().0;
        if let Some(at) = open.iter().position(|it| *it == own) {
            let mut later = open.split_off(at);
            later.retain(|it| it.0 != own.0);
            open.append(&mut later);
        }
    }

    /// Whether nothing is open over this one.
    fn is_top(&self, window: &Window, cx: &Context<Self>) -> bool {
        let id = window.window_handle().window_id();
        let open = cx.try_global::<Open>();
        let top = open.and_then(|open| open.0.iter().rfind(|it| it.0 == id));
        top.is_none_or(|top| top.1 == cx.entity_id())
    }

    /// Opens a menu or a list at a place of the window.
    pub fn open_at<V: ManagedView>(
        &mut self,
        position: Point<Pixels>,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Place::At(position), view, window, cx);
    }

    pub fn open_menu(
        &mut self,
        items: Vec<MenuItem>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = cx.new(|cx| Menu::new(items, cx));
        self.open_at(position, menu, window, cx);
    }

    pub fn open_dialog<V: ManagedView>(
        &mut self,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Place::Middle, view, window, cx);
    }

    pub fn open_at_top<V: ManagedView>(
        &mut self,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Place::Top, view, window, cx);
    }

    fn open<V: ManagedView>(
        &mut self,
        place: Place,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.layer.is_none() {
            self.focus = window.focused(cx);
        }
        self.gone(window, cx);
        let own = (window.window_handle().window_id(), cx.entity_id());
        cx.default_global::<Open>().0.push(own);
        let id = view.entity_id();
        let dismissed = cx.subscribe_in(&view, window, move |this, _, _, window, cx| {
            if this
                .layer
                .as_ref()
                .is_some_and(|layer| layer.view.entity_id() == id)
            {
                this.close(window, cx);
            }
        });
        view.focus_handle(cx).focus(window, cx);
        self.layer = Some(Layer {
            focus: cx.focus_handle(),
            place,
            view: view.into(),
            _dismissed: dismissed,
        });
        cx.notify();
    }

    /// Focuses something of the window, once nothing is over it.
    pub fn focus_below(&mut self, focus: FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
        if self.layer.is_some() {
            self.focus = Some(focus);
        } else {
            focus.focus(window, cx);
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layer.take().is_some() {
            self.gone(window, cx);
            if let Some(focus) = self.focus.take() {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub fn say(
        &mut self,
        text: SharedString,
        action: Option<(SharedString, Action)>,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(text, false, action, cx);
    }

    pub fn say_failed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        self.show_notice(text, true, None, cx);
    }

    pub fn show_notice(
        &mut self,
        text: SharedString,
        failed: bool,
        action: Option<(SharedString, Action)>,
        cx: &mut Context<Self>,
    ) {
        self.offer(text, failed, action.into_iter().collect(), cx);
    }

    /// A notice with any number of things to do about it.
    pub fn offer(
        &mut self,
        text: SharedString,
        failed: bool,
        actions: Vec<(SharedString, Action)>,
        cx: &mut Context<Self>,
    ) {
        self.notice = Some(Notice {
            text,
            failed,
            actions,
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(NOTICE_TIME).await;
                let _ = this.update(cx, |this, cx| {
                    this.notice = None;
                    cx.notify();
                });
            }),
        });
        cx.notify();
    }

    /// Says `failed` when the work doesn't end well.
    pub fn watch(
        &mut self,
        work: tokio::task::JoinHandle<anyhow::Result<()>>,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            if !succeeded(work).await {
                let _ = this.update(cx, |this, cx| this.say_failed(failed, cx));
            }
        })
        .detach();
    }

    fn render_layer(
        &self,
        layer: &Layer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let content = div()
            .occlude()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .child(layer.view.clone());
        let content: AnyElement = match layer.place {
            Place::At(position) => anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.))
                .child(content)
                .into_any_element(),
            Place::Middle | Place::Top => content.into_any_element(),
        };
        div()
            .id("overlay")
            .w(window.viewport_size().width)
            .h(window.viewport_size().height)
            .occlude()
            .track_focus(&layer.focus)
            .on_key_down({
                let within = layer.focus.clone();
                move |event, window, cx| {
                    if focus::step(event, Some(&within), window, cx) {
                        cx.stop_propagation();
                    }
                }
            })
            .map(|view| match layer.place {
                Place::At(_) => view,
                Place::Middle => view
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme(window).scrim),
                Place::Top => view
                    .flex()
                    .items_start()
                    .justify_center()
                    .pt(window.viewport_size().height * 0.15)
                    .bg(theme(window).scrim),
            })
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.close(window, cx);
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.is_top(window, cx) {
                    cx.stop_propagation();
                    this.close(window, cx);
                }
            }))
            // What is behind doesn't change while this is open.
            .on_action(|_: &NewNote, _, _| {})
            .on_action(|_: &Search, _, _| {})
            .on_action(|_: &ToggleSidebar, _, _| {})
            .on_action(|_: &ToggleChat, _, _| {})
            .child(content)
    }

    fn render_notice(
        &self,
        notice: &Notice,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = theme(window);
        floating(window)
            .id("notice")
            .a11y_status(notice.text.clone(), notice.failed)
            .occlude()
            .absolute()
            .right_4()
            .bottom_4()
            .max_w(px(360.))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .text_size(TEXT)
            .font_weight(MEDIUM)
            .when(notice.failed, |view| view.text_color(colors.danger))
            .child(div().min_w_0().child(notice.text.clone()))
            .children(
                notice
                    .actions
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(at, (label, run))| {
                        text_button(
                            match at {
                                0 => "notice-action".into(),
                                _ => SharedString::from(format!("notice-action-{at}")),
                            },
                            label,
                            window,
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.notice = None;
                                cx.notify();
                                let run = run.clone();
                                window.defer(cx, move |window, cx| run(window, cx));
                            },
                        ))
                    }),
            )
    }
}

/// Whether the work ended well. What went wrong goes to the log.
pub async fn succeeded(work: tokio::task::JoinHandle<anyhow::Result<()>>) -> bool {
    match work.await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            tracing::error!(%error, "could not write a change");
            false
        }
        Err(error) => {
            tracing::error!(%error, "writing a change stopped");
            false
        }
    }
}

/// Over the place of the notices, for as long as a recording waits for it.
fn render_banner(banner: Banner, window: &Window) -> Stateful<Div> {
    floating(window)
        .id("banner")
        .debug_selector(|| "banner".into())
        .a11y_status(format!("{}. {}", banner.title, banner.text), false)
        .occlude()
        .absolute()
        .right_4()
        .bottom(px(72.))
        .w(px(360.))
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .text_size(TEXT)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(div().font_weight(MEDIUM).child(banner.title))
                .child(
                    div()
                        .text_color(theme(window).text_muted)
                        .child(banner.text),
                ),
        )
        .child(
            text_button("banner-action", banner.action, window)
                .flex_shrink_0()
                .on_click(|_, _, cx| {
                    if let Some(calls) = calls(cx) {
                        calls.update(cx, |calls, cx| calls.press_banner(cx));
                    }
                }),
        )
}

/// What a coding agent asks to be shown, until the person answers.
fn render_request(request: &Request, window: &Window) -> Stateful<Div> {
    let id = request.id.clone();
    let answer = move |answer: fn(&mut Agents, String, &mut Context<Agents>), id: String| {
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(agents) = agents(cx) {
                agents.update(cx, |agents, cx| answer(agents, id.clone(), cx));
            }
        }
    };
    floating(window)
        .id("annotation-request")
        .debug_selector(|| "annotation-request".into())
        .a11y_status(format!("{}. {}", asker(request), request.message), false)
        .occlude()
        .absolute()
        .right_4()
        .bottom(px(136.))
        .w(px(360.))
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_2()
        .text_size(TEXT)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(div().font_weight(MEDIUM).child(asker(request)))
                .child(
                    div()
                        .text_color(theme(window).text_muted)
                        .line_clamp(4)
                        .child(SharedString::from(&request.message)),
                ),
        )
        .child(
            text_button("annotation-request-record", tr("Record"), window)
                .flex_shrink_0()
                .on_click(answer(|agents, _, cx| agents.show_it(cx), id.clone())),
        )
        .child(
            icon_button(
                "annotation-request-close",
                tr("Close"),
                "Cancel01Icon",
                window,
            )
            .on_click(answer(Agents::decline, id)),
        )
}

impl Render for Overlays {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = self
            .layer
            .as_ref()
            .map(|layer| self.render_layer(layer, window, cx));
        let notice = self
            .notice
            .as_ref()
            .map(|notice| self.render_notice(notice, window, cx));
        let banner = calls(cx).and_then(|calls| calls.read(cx).banner().cloned());
        let banner = banner.map(|banner| render_banner(banner, window));
        let request = agents(cx).and_then(|agents| agents.read(cx).asked().cloned());
        let request = request.map(|request| render_request(&request, window));
        let size = window.viewport_size();
        div()
            .absolute()
            .children(request.map(|request| {
                deferred(
                    anchored()
                        .position(Point::default())
                        .child(div().w(size.width).h(size.height).relative().child(request)),
                )
                .with_priority(1)
            }))
            .children(banner.map(|banner| {
                deferred(
                    anchored()
                        .position(Point::default())
                        .child(div().w(size.width).h(size.height).relative().child(banner)),
                )
                .with_priority(1)
            }))
            .children(notice.map(|notice| {
                deferred(
                    anchored()
                        .position(Point::default())
                        .child(div().w(size.width).h(size.height).relative().child(notice)),
                )
                .with_priority(1)
            }))
            .children(layer.map(|layer| {
                deferred(anchored().position(Point::default()).child(layer)).with_priority(2)
            }))
    }
}
