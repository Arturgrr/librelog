//! The cards in the corner of the screen on Linux, the newest nearest to it.
//! The engine owns them; this shows them and says what was pressed.

use std::{path::Path, rc::Rc};

use anlg_capture_engine::{CaptureCard, CaptureCards};
use gpui::{
    BoxShadow, Context, Div, Entity, IntoElement, Render, SharedString, Window, black, div, img,
    linear_color_stop, linear_gradient, point, prelude::*, px, rgb, svg, white,
};

use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        pictures::{Pictures, Shown},
        theme::{SANS, radius},
        tooltip::tooltip,
    },
};

/// In points, as the current app has them.
pub const WIDTH: f32 = 288.;
const HEIGHT: f32 = 176.;
const GAP: f32 = 12.;
/// `neutral-900` of the current app.
const DARK: u32 = 0x171717;

fn shadow(dark: f32, down: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color: black().opacity(dark),
        offset: point(px(0.), px(down)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

pub fn stack_height(cards: usize) -> f32 {
    let cards = cards as f32;
    cards * HEIGHT + (cards - 1.).max(0.) * GAP
}

/// What the person did with a card, by its id.
pub enum Act {
    Press(String, &'static str),
    Hover(String, bool),
}

pub type Tell = Rc<dyn Fn(Act)>;

pub struct Cards {
    stack: CaptureCards,
    pictures: Entity<Pictures>,
    tell: Tell,
}

impl Cards {
    pub fn new(stack: CaptureCards, tell: Tell, cx: &mut Context<Self>) -> Self {
        let pictures = cx.new(|_| Pictures::new(WIDTH as u32 * 2));
        cx.observe(&pictures, |_, _, cx| cx.notify()).detach();
        Self {
            stack,
            pictures,
            tell,
        }
    }

    /// An edited capture comes again, with another picture in the same file.
    pub fn follow(&mut self, stack: CaptureCards, cx: &mut Context<Self>) {
        self.pictures.update(cx, |pictures, cx| {
            pictures.keep(
                |path| {
                    let shown = |card: &CaptureCard| Path::new(&card.thumbnail_path) == path;
                    stack.cards.iter().any(shown)
                },
                cx,
            );
            pictures.renew(cx);
        });
        self.stack = stack;
        cx.notify();
    }

    fn render_card(&self, card: &CaptureCard, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let labels = &self.stack.labels;
        let screenshot = card.kind == "screenshot";
        let picture = (!card.thumbnail_path.is_empty()).then(|| {
            let path = Path::new(&card.thumbnail_path);
            self.pictures
                .update(cx, |pictures, cx| pictures.get(path, cx))
        });
        let picture = match picture {
            Some(Shown::Picture(picture)) => Some(picture),
            _ => None,
        };
        let mut buttons = vec![("copy", &labels.copy, "CopyIcon", false)];
        buttons.push(if card.saved {
            ("save", &labels.show, "FolderOpenIcon", false)
        } else {
            ("save", &labels.save, "Download01Icon", false)
        });
        if screenshot {
            buttons.push(("edit", &labels.edit, "PencilEdit01Icon", false));
        }
        if card.attach {
            let label = if card.attached {
                &labels.attached
            } else {
                &labels.attach
            };
            buttons.push(("attach", label, "PinIcon", card.attached));
        }
        buttons.push(("close", &labels.close, "XIcon", false));
        let buttons = buttons.into_iter().map(|(action, label, icon, pressed)| {
            self.render_button(&card.id, action, label.clone().into(), icon, pressed)
        });
        let group: SharedString = card.id.clone().into();
        let (opened, tell) = (card.id.clone(), self.tell.clone());
        let (hovered, told) = (card.id.clone(), self.tell.clone());
        let bottom = px(12.);
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .h(px(HEIGHT))
            .w_full()
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(bottom)
            .bg(rgb(DARK))
            .shadow(vec![
                shadow(0.2, 0., 0., 1.),
                shadow(0.1, 10., 15., -3.),
                shadow(0.1, 4., 6., -4.),
            ])
            .on_hover(move |over, _, _| told(Act::Hover(hovered.clone(), *over)))
            .child(
                div()
                    .id("open")
                    .a11y_button(if screenshot {
                        labels.edit.clone().into()
                    } else {
                        tr("Open")
                    })
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .children(picture.map(|picture| {
                        img(picture)
                            .size_full()
                            .rounded(bottom)
                            .object_fit(gpui::ObjectFit::Contain)
                    }))
                    .when(!screenshot && card.kind != "annotation", |view| {
                        view.child(
                            svg()
                                .absolute()
                                .path("icons/PlayIcon.svg")
                                .size_8()
                                .text_color(white().opacity(0.9)),
                        )
                    })
                    .on_click(move |_, _, _| {
                        let action = if screenshot { "edit" } else { "open" };
                        tell(Act::Press(opened.clone(), action));
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .flex()
                    .justify_end()
                    .gap_1()
                    .p_2()
                    .rounded_b(bottom)
                    .bg(linear_gradient(
                        0.,
                        linear_color_stop(black().opacity(0.6), 0.),
                        linear_color_stop(black().opacity(0.), 1.),
                    ))
                    .opacity(0.)
                    .group_hover(group, |view| view.opacity(1.))
                    .children(buttons),
            )
    }

    fn render_button(
        &self,
        id: &str,
        action: &'static str,
        label: SharedString,
        icon: &'static str,
        pressed: bool,
    ) -> impl IntoElement + use<> {
        let (id, tell) = (id.to_owned(), self.tell.clone());
        let selector = format!("card-{action}");
        div()
            .debug_selector(|| selector)
            .id(action)
            .map(|view| {
                if action == "attach" {
                    view.a11y_switch(label.clone(), pressed)
                } else {
                    view.a11y_button(label.clone())
                }
            })
            .tooltip(tooltip(label, None))
            .size_8()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::MD)
            .cursor_pointer()
            .map(|view: gpui::Stateful<Div>| {
                if pressed {
                    view.bg(white())
                } else {
                    view.bg(white().opacity(0.15))
                        .hover(|view| view.bg(white().opacity(0.3)))
                }
            })
            .child(
                svg()
                    .path(SharedString::from(format!("icons/{icon}.svg")))
                    .size_4()
                    .text_color(if pressed { rgb(DARK).into() } else { white() }),
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                tell(Act::Press(id.clone(), action));
            })
    }
}

impl Render for Cards {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards: Vec<_> = self
            .stack
            .cards
            .iter()
            .map(|card| self.render_card(card, cx).into_any_element())
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col_reverse()
            .gap(px(GAP))
            .font_family(SANS)
            .children(cards)
    }
}
