use std::rc::Rc;

use anlg_notification_interface::stop_countdown_text;
use gpui::{
    BoxShadow, Context, Div, Entity, IntoElement, Render, SharedString, Stateful, Window, black,
    div, img, point, prelude::*, px, svg,
};

use super::{Answer, Notice, Notices, Shown};
use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::TEXT_XS,
        theme::{MEDIUM, SANS, theme},
    },
};

pub const WIDTH: f32 = 360.;
const HEIGHT: f32 = 64.;
const FOOTER: f32 = 28.;
const GAP: f32 = 10.;
/// Room for the shadow and the button that closes, around the cards.
pub const ROOM: f32 = 12.;

fn height(notice: &Notice) -> f32 {
    HEIGHT + if notice.footer.is_some() { FOOTER } else { 0. }
}

/// Nothing when there are no cards.
pub fn stack_height<'a>(notices: impl Iterator<Item = &'a Notice>) -> f32 {
    let heights: Vec<_> = notices.map(height).collect();
    if heights.is_empty() {
        return 0.;
    }
    heights.iter().sum::<f32>() + GAP * (heights.len() - 1) as f32 + ROOM * 2.
}

/// The cards, the newest first.
pub struct Cards(Entity<Notices>);

impl Cards {
    pub fn new(notices: Entity<Notices>, cx: &mut Context<Self>) -> Self {
        cx.observe(&notices, |_, _, cx| cx.notify()).detach();
        Self(notices)
    }

    fn button(
        &self,
        id: &'static str,
        label: SharedString,
        key: &str,
        answer: Answer,
    ) -> Stateful<Div> {
        let (notices, key) = (self.0.clone(), key.to_owned());
        div()
            .id(SharedString::from(format!("{id}-{key}")))
            .debug_selector(|| format!("notice-{id}"))
            .a11y_button(label)
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                notices.update(cx, |notices, cx| notices.answer(&key, answer, cx));
            })
    }

    fn render_card(&self, shown: &Shown, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let colors = theme(window);
        let notice = &shown.notice;
        let key = &notice.key;
        let now = cx.background_executor().now();
        let message = match (&shown.timer, notice.ends) {
            (Some(timer), true) => {
                stop_countdown_text(&notice.message, Some(timer.total()), timer.remaining(now))
                    .into()
            }
            _ => notice.message.clone(),
        };
        let icon = match &notice.icon {
            Some(icon) => img(icon.clone()).size(px(28.)).into_any_element(),
            None => img("pictures/app.png").size(px(28.)).into_any_element(),
        };
        let action = self
            .button("action", notice.action.clone(), key, Answer::Accepted)
            .flex_shrink_0()
            .max_w(px(140.))
            .h(px(28.))
            .px(px(11.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .text_size(px(14.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .map(|view| {
                if notice.ends {
                    view.bg(colors.danger).text_color(gpui::white())
                } else {
                    view.bg(colors.bg_button_neutral)
                }
            })
            .hover(|view| view.opacity(0.85))
            .child(div().truncate().child(notice.action.clone()));
        let text = div()
            .min_w_0()
            .flex_1()
            .child(
                div()
                    .truncate()
                    .text_size(px(14.))
                    .line_height(px(18.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(notice.title.clone()),
            )
            .when(!message.is_empty(), |view| {
                view.child(
                    div()
                        .line_clamp(2)
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(colors.text_muted)
                        .child(message),
                )
            });
        let footer = notice.footer.as_ref().map(|(question, label)| {
            div()
                .h(px(FOOTER))
                .px_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .border_t_1()
                .border_color(colors.border_muted)
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(div().min_w_0().truncate().child(question.clone()))
                .child(
                    self.button("footer", label.clone(), key, Answer::Footer)
                        .flex_shrink_0()
                        .font_weight(MEDIUM)
                        .hover(|view| view.text_color(colors.text_base))
                        .child(label.clone()),
                )
        });
        let close = self
            .button("close", tr("Close"), key, Answer::Dismissed)
            .absolute()
            .top(px(-6.))
            .left(px(-6.))
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(colors.bg_base)
            .border_1()
            .border_color(colors.border_muted)
            .opacity(0.)
            .group_hover(key.clone(), |view| view.opacity(1.))
            .child(
                svg()
                    .path("icons/XIcon.svg")
                    .size(px(10.))
                    .text_color(colors.icon_muted),
            );
        let (notices, over) = (Rc::new(self.0.clone()), key.clone());
        self.button("card", notice.title.clone(), key, Answer::Opened)
            .group(key.clone())
            .relative()
            .w(px(WIDTH))
            .h(px(height(notice)))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(11.))
            .border_1()
            .border_color(colors.border_muted)
            .bg(colors.bg_base)
            .text_color(colors.text_base)
            .shadow(vec![BoxShadow {
                color: black().opacity(0.22),
                offset: point(px(0.), px(2.)),
                blur_radius: px(ROOM),
                spread_radius: px(0.),
                inset: false,
            }])
            .on_hover(move |hovered, _, cx| {
                notices.update(cx, |notices, cx| notices.hover(&over, *hovered, cx));
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_shrink_0().child(icon))
                    .child(text)
                    .child(action),
            )
            .children(footer)
            .child(close)
    }
}

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notices = self.0.read(cx);
        let cards = notices.shown.iter().rev();
        let cards: Vec<_> = cards
            .map(|shown| self.render_card(shown, window, cx))
            .collect();
        div()
            .size_full()
            .p(px(ROOM))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .font_family(SANS)
            .children(cards)
    }
}
