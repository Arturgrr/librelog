use gpui::{Context, Entity, Render, SharedString, Window, div, prelude::*};

use super::kit;
use crate::{
    i18n::tr,
    models::save,
    providers::{self, Providers},
    ui::{
        components::TEXT,
        theme::{MEDIUM, theme},
    },
    views::page::page_title,
};

/// The small models with one job. Only the ones that this app uses are here.
pub struct OtherModelsPage {
    providers: Entity<Providers>,
}

impl OtherModelsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        cx.observe(&providers, |_, _, cx| cx.notify()).detach();
        Self { providers }
    }

    fn toggle(
        &self,
        setting: &'static str,
        title: SharedString,
        about: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let on = self.providers.read(cx).settings(cx).is_on(setting);
        let switch = kit::switch(setting, title.clone(), on, window)
            .on_click(move |_, _, cx| save(vec![(setting.into(), (!on).into())], cx));
        kit::setting_row(title, Some(about), false, switch, window)
    }
}

impl Render for OtherModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        div()
            .id("other-models")
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .text_size(TEXT)
            .line_height(gpui::px(20.))
            .text_color(colors.text_base)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(page_title(tr("Other models")))
                    .child(div().text_color(colors.text_muted).child(tr(
                        "Small models with one job each. They run on this computer.",
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(gpui::px(16.))
                            .font_weight(MEDIUM)
                            .child(tr("Telling voices apart")),
                    )
                    .child(self.toggle(
                        "meeting_live_diarization",
                        tr("Separate voices live (experimental)"),
                        tr("While a meeting records with an on-device model, tell apart the people in the call, or around your microphone when there is no call, as they speak. Uses more of your computer, and stops on its own if it can't keep up."),
                        window,
                        cx,
                    )),
            )
            .child(self.toggle(
                "meeting_noise_cleanup",
                tr("Reduce noise before transcribing"),
                tr("Cuts steady noise, such as a fan or an air conditioner, from what the transcription hears. The recording keeps the original sound. Leave it off in a quiet room, where it can take away quiet words."),
                window,
                cx,
            ))
    }
}
