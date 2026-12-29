use std::time::Duration;

use gpui::{Context, Entity, FontWeight, SharedString, Task, Window, div, prelude::*};

use super::{close, page};
use crate::{
    dictation::{Dictation, actions::Deed},
    i18n::tr,
    ui::{
        components::{primary_button, text_button},
        theme::theme,
    },
};

/// One about an app is about what was just said. The others stay.
const ANSWERED_WITHIN: Duration = Duration::from_secs(15);
const TOLD_FOR: Duration = Duration::from_secs(8);

pub struct Offer {
    dictation: Entity<Dictation>,
    title: SharedString,
    about: Option<SharedString>,
    asks: Option<(SharedString, Deed)>,
    _goes: Task<()>,
}

impl Offer {
    pub fn new(
        dictation: Entity<Dictation>,
        title: SharedString,
        about: Option<SharedString>,
        asks: Option<(SharedString, Deed)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let goes = match &asks {
            None => Some(TOLD_FOR),
            Some((_, Deed::Run(_))) => Some(ANSWERED_WITHIN),
            Some(_) => None,
        };
        Self {
            dictation,
            title,
            about,
            asks,
            _goes: if let Some(after) = goes {
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(after).await;
                    cx.update(|cx| close(|open| &mut open.offer, cx));
                })
            } else {
                Task::ready(())
            },
        }
    }

    fn answer(&mut self, takes: bool, cx: &mut Context<Self>) {
        let asked = self.asks.as_ref().map(|(_, deed)| deed.clone());
        self.dictation.update(cx, |dictation, _| {
            let Some(deed) = asked else {
                return;
            };
            if takes {
                dictation.accept(deed);
            } else {
                dictation.refuse(&deed);
            }
        });
        close(|open| &mut open.offer, cx);
    }
}

impl Render for Offer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let no = if self.asks.is_some() {
            tr("Not now")
        } else {
            tr("Close")
        };
        let no = text_button("offer-no", no, window)
            .on_click(cx.listener(|this, _, _, cx| this.answer(false, cx)));
        let yes = self.asks.as_ref().map(|(button, _)| {
            primary_button("offer-yes", button.clone(), window)
                .debug_selector(|| "offer-yes".into())
                .on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)))
        });
        page(window)
            .border_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.title.clone()),
                    )
                    .children(
                        self.about.clone().map(|about| {
                            div().truncate().text_color(colors.text_muted).child(about)
                        }),
                    ),
            )
            .child(div().flex().justify_end().gap_2().child(no).children(yes))
    }
}
