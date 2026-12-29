use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    SharedString, Window, div, prelude::*, px,
};

use super::overlays::Action;
use crate::ui::{
    a11y::Accessible,
    components::{TEXT, floating, icon, small_label},
    theme::{radius, theme},
};

#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
    icon: Option<&'static str>,
    /// Whether it is the one in use, for a choice between a few.
    chosen: bool,
    danger: bool,
    /// It is listed and can't be chosen.
    off: bool,
    /// The first of a group, after a line.
    apart: bool,
    /// What the items from this one on are about.
    heading: Option<SharedString>,
    run: Action,
}

impl MenuItem {
    pub fn new(
        icon: &'static str,
        label: SharedString,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label,
            icon: Some(icon),
            chosen: false,
            danger: false,
            off: false,
            apart: false,
            heading: None,
            run: std::rc::Rc::new(run),
        }
    }

    /// One of a few values to choose from.
    pub fn choice(
        label: SharedString,
        chosen: bool,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            icon: None,
            chosen,
            ..Self::new("", label, run)
        }
    }

    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn apart(mut self) -> Self {
        self.apart = true;
        self
    }

    pub fn under(mut self, heading: SharedString) -> Self {
        self.heading = Some(heading);
        self
    }
}

/// The menu of a right click.
pub struct Menu {
    items: Vec<MenuItem>,
    selected: Option<usize>,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for Menu {}

impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Menu {
    pub fn new(items: Vec<MenuItem>, cx: &mut Context<Self>) -> Self {
        Self {
            items,
            selected: None,
            focus: cx.focus_handle(),
        }
    }

    fn run(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.items[index].off {
            return;
        }
        let run = self.items[index].run.clone();
        cx.emit(DismissEvent);
        // After the menu is gone and the focus is back where it was.
        window.defer(cx, move |window, cx| run(window, cx));
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.items.len();
        match (event.keystroke.key.as_str(), self.selected) {
            ("down", selected) => self.selected = Some(selected.map_or(0, |at| (at + 1) % len)),
            ("up", selected) => {
                self.selected = Some(selected.map_or(len - 1, |at| (at + len - 1) % len));
            }
            ("enter" | "space", Some(at)) => self.run(at, window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let items = self.items.iter().enumerate().map(|(index, item)| {
            let (text, image) = if item.danger {
                (colors.danger, colors.danger)
            } else {
                (colors.text_base, colors.icon_muted)
            };
            div()
                .when(item.apart, |view| {
                    view.mt_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(colors.border_muted)
                })
                .children(
                    item.heading
                        .clone()
                        .map(|heading| small_label(heading, window).px_2()),
                )
                .child(
                    div()
                        .id(("menu-item", index))
                        .debug_selector(move || format!("menu-{index}"))
                        .a11y_menu_item(item.label.clone())
                        .h_7()
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(radius::SM)
                        .cursor_pointer()
                        .text_color(text)
                        .when(item.off, |view| view.opacity(0.5).cursor_default())
                        .when(self.selected == Some(index), |view| {
                            view.bg(colors.overlay_hover)
                        })
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.selected != Some(index) {
                                this.selected = Some(index);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run(index, window, cx);
                        }))
                        .children(item.icon.map(|name| icon(name, px(14.), image)))
                        .child(div().flex_1().child(item.label.clone()))
                        .when(item.chosen, |view| {
                            view.child(icon("CheckIcon", px(14.), colors.icon_base))
                        }),
                )
        });
        floating(window)
            .id("menu")
            .role(gpui::Role::Menu)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .min_w(px(180.))
            .p_1()
            .text_size(TEXT)
            .children(items)
    }
}
