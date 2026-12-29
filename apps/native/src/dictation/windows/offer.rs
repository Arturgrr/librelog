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

pub struct Offer {
    dictation: Entity<Dictation>,
    title: SharedString,
    about: Option<SharedString>,
    button: SharedString,
    deed: Deed,
    _goes: Task<()>,
}

impl Offer {
    pub fn new(
        dictation: Entity<Dictation>,
        title: SharedString,
        about: Option<SharedString>,
        button: SharedString,
        deed: Deed,
        cx: &mut Context<Self>,
    ) -> Self {
        let goes = matches!(deed, Deed::Run(_));
        Self {
            dictation,
            title,
            about,
            button,
            deed,
            _goes: if goes {
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(ANSWERED_WITHIN).await;
                    cx.update(|cx| close(|open| &mut open.offer, cx));
                })
            } else {
                Task::ready(())
            },
        }
    }

    fn answer(&mut self, takes: bool, cx: &mut Context<Self>) {
        let deed = self.deed.clone();
        self.dictation.update(cx, |dictation, _| {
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
        let no = text_button("offer-no", tr("Not now"), window)
            .on_click(cx.listener(|this, _, _, cx| this.answer(false, cx)));
        let yes = primary_button("offer-yes", self.button.clone(), window)
            .debug_selector(|| "offer-yes".into())
            .on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)));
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
            .child(div().flex().justify_end().gap_2().child(no).child(yes))
    }
}
