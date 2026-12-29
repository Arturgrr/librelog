use gpui::{Context, Entity, Render, SharedString, Window, div, prelude::*};

use super::kit::{self, Fetching};
use crate::{
    i18n::{fill, tr},
    meaning::{Meaning, SETTING, meaning},
    models::save,
    providers::{self, Providers},
    ui::{
        a11y::Accessible as _,
        components::TEXT,
        theme::{MEDIUM, theme},
    },
    views::page::page_title,
};

/// The small models with one job. Only the ones that this app uses are here.
pub struct OtherModelsPage {
    providers: Entity<Providers>,
    meaning: Option<Entity<Meaning>>,
    /// The model of meaning is still here after deleting it was asked.
    kept: bool,
}

impl OtherModelsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        cx.observe(&providers, |_, _, cx| cx.notify()).detach();
        let meaning = meaning(cx);
        if let Some(meaning) = &meaning {
            cx.observe(meaning, |_, _, cx| cx.notify()).detach();
        }
        Self {
            providers,
            meaning,
            kept: false,
        }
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

    fn render_meaning(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let entity = self.meaning.clone()?;
        let colors = theme(window);
        let on = self.providers.read(cx).settings(cx).is_on(SETTING);
        let meaning = entity.read(cx);
        let status = meaning.status().cloned();
        let model = meaning.index().model();
        let about = fill(
            tr("Downloads {0} ({size}) when turned on."),
            "0",
            model.display_name,
        );
        let about = fill(about, "size", &kit::size(model.size_bytes()));
        let title = tr("Search by meaning");
        let switch = kit::switch(SETTING, title.clone(), on, window).on_click({
            let entity = entity.clone();
            move |_, _, cx| entity.update(cx, |it, cx| it.turn(!on, cx))
        });
        let missing = status.as_ref().is_some_and(|it| !it.downloaded);
        let (percent, failure) = (meaning.percent(), meaning.failure().cloned());
        let has_failed = failure.is_some();
        let state = status.as_ref().filter(|_| on).map(|status| {
            let index = status.index;
            let of = |text| {
                let text = fill(text, "0", &index.indexed_meetings.to_string());
                fill(text, "1", &index.total_meetings.to_string())
            };
            let row = div().flex().items_center().gap_3();
            if let Some(done) = percent {
                return row.child(kit::fetching(
                    "meaning-progress".into(),
                    Fetching {
                        label: fill(tr("Downloading {label}"), "label", model.display_name),
                        done,
                    },
                    window,
                ));
            }
            let text = match failure {
                Some(why) => fill(
                    tr("Couldn’t download the model: {failure}"),
                    "failure",
                    &why,
                ),
                None if missing => tr("The model isn’t downloaded yet."),
                None if status.indexing => of(tr("Indexing meetings… {0} of {1}")),
                None => of(tr("{0} of {1} meetings indexed")),
            };
            row.child(
                kit::small(text.clone(), window)
                    .id("meaning-status")
                    .debug_selector(|| "meaning-status".into())
                    .a11y_status(text, has_failed)
                    .min_w_0()
                    .flex_1(),
            )
            .when(missing, |view| {
                let label = if has_failed {
                    tr("Try again")
                } else {
                    tr("Download")
                };
                view.child(
                    kit::small_button("meaning-download", label, window).on_click({
                        let entity = entity.clone();
                        move |_, _, cx| entity.update(cx, |it, cx| it.download(cx))
                    }),
                )
            })
        });
        // The model of the current app isn't of this one to delete.
        let can_delete = status.is_some_and(|it| it.downloaded && !it.shared);
        let delete = can_delete.then(|| {
            kit::small_button("meaning-delete", tr("Delete model and index"), window)
                .aria_label(tr("Delete the search by meaning model and index"))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let deleted = entity.update(cx, |it, cx| it.delete(cx));
                    cx.spawn(async move |this, cx| {
                        let deleted = deleted.await;
                        let _ = this.update(cx, |this, cx| {
                            this.kept = !deleted;
                            cx.notify();
                        });
                    })
                    .detach();
                }))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(gpui::px(16.))
                                .font_weight(MEDIUM)
                                .child(title.clone()),
                        )
                        .child(kit::small(
                            tr("Find meetings by what they were about, even without the exact words, in the search bar and the chat. A model runs on your computer to index your notes, summaries and transcripts; nothing is sent anywhere. Sensitive meetings are never indexed."),
                            window,
                        )),
                )
                .child(kit::setting_row(title, Some(about), false, switch, window))
                .children(state)
                .children(delete.map(|button| div().flex().child(button)))
                .when(self.kept, |view| {
                    view.child(
                        div()
                            .text_color(colors.danger)
                            .child(tr("Could not delete the model and index.")),
                    )
                }),
        )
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
            .children(self.render_meaning(window, cx))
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
