use std::sync::Arc;

use chrono::Local;
use gpui::{
    Context, DismissEvent, EventEmitter, FocusHandle, Focusable, Render, RenderImage, SharedString,
    Task, Window, div, img, prelude::*, px,
};

use super::{count, dictated::duration};
use crate::{
    dictation::copy_picture,
    i18n::{fill, long_date, number, tr},
    insights::{Activity, Card, CardSection, Dictated},
    store::Store,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, floating, icon_button},
        theme::{MEDIUM, radius, theme},
    },
};

pub fn card(meetings: &Activity, spoken: &Dictated) -> Card {
    let figure = |label: SharedString, value: String| (label.to_string(), value);
    let date = long_date(Local::now().date_naive());
    Card {
        title: tr("My Librelog insights").into(),
        subtitle: fill(tr("All time, as of {0}"), "0", &date).into(),
        sections: vec![
            CardSection {
                heading: tr("Meetings").into(),
                metrics: vec![
                    figure(tr("Conversations"), count(meetings.conversations)),
                    figure(tr("Hours transcribed"), number(meetings.hours, 1)),
                    figure(tr("Active days"), count(meetings.active_days)),
                    figure(tr("Weekly streak"), count(meetings.streak)),
                ],
            },
            CardSection {
                heading: tr("Dictation").into(),
                metrics: vec![
                    figure(tr("Words"), count(spoken.words)),
                    figure(tr("Dictations"), count(spoken.dictations)),
                    figure(tr("Time saved"), duration(spoken.saved_ms)),
                    figure(
                        tr("Words per minute"),
                        spoken
                            .words_per_minute
                            .map_or_else(|| "—".into(), |speed| number(speed.into(), 0)),
                    ),
                ],
            },
        ],
        footer: tr("Transcribed on my own computer with Librelog").into(),
    }
}

/// The card, to copy as a picture or save as a file.
pub struct ShareCard {
    card: Arc<Card>,
    picture: Option<Arc<RenderImage>>,
    copied: bool,
    saved: bool,
    problem: Option<SharedString>,
    focus: FocusHandle,
    _drawing: Task<()>,
}

impl EventEmitter<DismissEvent> for ShareCard {}

impl Focusable for ShareCard {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ShareCard {
    pub fn new(card: Card, cx: &mut Context<Self>) -> Self {
        let card = Arc::new(card);
        let drawn = card.clone();
        let drawn = cx.background_spawn(async move { drawn.picture() });
        Self {
            card,
            picture: None,
            copied: false,
            saved: false,
            problem: None,
            focus: cx.focus_handle(),
            _drawing: cx.spawn(async move |this, cx| match drawn.await {
                Ok(mut picture) => {
                    // GPUI wants the blue first.
                    for pixel in picture.pixels_mut() {
                        pixel.0.swap(0, 2);
                    }
                    let _ = this.update(cx, |this, cx| {
                        let frame = image::Frame::new(picture);
                        this.picture = Some(Arc::new(RenderImage::new(vec![frame])));
                        cx.notify();
                    });
                }
                Err(error) => tracing::error!(%error, "could not draw the card"),
            }),
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let card = self.card.clone();
        let done = cx.background_spawn(async move { copy_picture(card.picture()?) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                this.copied = done.is_ok();
                this.problem = done.err().map(|error| {
                    tracing::warn!(%error, "could not copy the card");
                    tr("Could not copy the image. Save it as a file instead.")
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let folder = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some("librelog-insights.svg"));
        let card = self.card.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let work = cx.update(|cx| {
                cx.global::<Store>()
                    .spawn(move |_| async move { tokio::fs::write(path, card.svg()).await })
            });
            let done = matches!(work.await, Ok(Ok(())));
            let _ = this.update(cx, |this, cx| {
                this.saved = done;
                this.problem = (!done).then(|| tr("Could not save the card. Please try again."));
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ShareCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let mark = |done, usual| if done { "CheckIcon" } else { usual };
        floating(window)
            .id("share-card")
            .a11y_dialog(tr("Share your insights"))
            .track_focus(&self.focus)
            .w(px(640.))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .line_height(px(24.))
                                    .font_weight(MEDIUM)
                                    .child(tr("Share your insights")),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .line_height(px(20.))
                                    .text_color(colors.text_muted)
                                    .child(tr("The card shows only totals: no titles, names, apps or text. It stays on this computer unless you copy or save it.")),
                            ),
                    )
                    .child(
                        icon_button("share-close", tr("Close"), "XIcon", window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(
                div()
                    .id("share-preview")
                    .debug_selector(|| "share-preview".into())
                    .role(gpui::Role::Image)
                    .aria_label(tr("Insights card preview"))
                    .h(px(315.))
                    .rounded(radius::XL)
                    .children(self.picture.clone().map(|picture| img(picture).size_full())),
            )
            .children(self.problem.clone().map(|problem| {
                div()
                    .id("share-problem")
                    .a11y_status(problem.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(problem)
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button(
                            "share-save",
                            tr("Save as SVG"),
                            mark(self.saved, "Download01Icon"),
                            window,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(
                        button(
                            "share-copy",
                            tr("Copy image"),
                            mark(self.copied, "CopyIcon"),
                            window,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    ),
            )
    }
}
