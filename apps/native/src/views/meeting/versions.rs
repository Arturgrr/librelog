use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, Window, div,
    prelude::*, px,
};

use super::MeetingView;
use crate::{
    i18n::tr,
    store::{self, Store, TranscriptVersion},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, danger_button, floating, text_button},
        theme::{MEDIUM, radius, theme},
    },
    views::{
        dialog::Dialog,
        dictation_page::written_date,
        overlays::{Overlays, succeeded},
    },
};

impl MeetingView {
    pub fn show_versions(&self, window: &mut Window, cx: &mut Context<Self>) {
        let versions = self.transcript.versions.clone();
        let overlays = self.overlays.clone();
        let dialog = cx.new(|cx| Versions {
            versions,
            overlays,
            busy: false,
            focus: cx.focus_handle(),
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    pub fn ask_clear(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (note, said) = (self.note.clone(), self.overlays.downgrade());
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            let (note, said) = (note.clone(), said.clone());
            let work = cx
                .global::<Store>()
                .spawn(move |db| async move { store::clear_transcript(&db, &note).await });
            cx.spawn(async move |cx| {
                if !succeeded(work).await {
                    return Err(tr("The transcript could not be cleared"));
                }
                let _ = said.update(cx, |overlays, cx| {
                    overlays.say(tr("It was kept in the transcript's versions."), None, cx);
                });
                Ok(())
            })
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                tr("Clear the whole transcript?"),
                tr(
                    "Every line of this note's transcript is removed. The recording stays, so you can transcribe it again, and the transcript is kept in its versions.",
                ),
                tr("Clear transcript"),
                std::rc::Rc::new(run),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }
}

/// The transcripts that a note had before, to go back to one.
struct Versions {
    versions: Vec<TranscriptVersion>,
    overlays: Entity<Overlays>,
    busy: bool,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for Versions {}

impl Focusable for Versions {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn about(version: &TranscriptVersion) -> String {
    let reason = match version.reason.as_str() {
        "retranscribed" => Some(tr("Before re-transcribing")),
        "cleared" => Some(tr("Cleared")),
        "replaced" => Some(tr("Before switching versions")),
        _ => None,
    };
    let model = match version.model.as_str() {
        "" => tr("Unknown model"),
        model => model.to_owned().into(),
    };
    let parts: Vec<_> = reason.into_iter().chain([model]).collect();
    parts.join(" · ")
}

impl Versions {
    fn restore(&mut self, id: String, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::restore_version(&db, &id).await });
        cx.spawn(async move |this, cx| {
            let restored = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.overlays.update(cx, |overlays, cx| {
                    if restored {
                        let text = tr("The transcript it replaced is now a version.");
                        overlays.say(text, None, cx);
                    } else {
                        overlays.say_failed(tr("Could not switch transcripts"), cx);
                    }
                });
                if restored {
                    cx.emit(DismissEvent);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_delete(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            let id = id.clone();
            let work = cx
                .global::<Store>()
                .spawn(move |db| async move { store::delete_version(&db, &id).await });
            cx.spawn(async move |_| match succeeded(work).await {
                true => Ok(()),
                false => Err(tr("Something went wrong")),
            })
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                tr("Delete this transcript version?"),
                tr("It cannot be brought back."),
                tr("Delete"),
                std::rc::Rc::new(run),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }
}

impl Render for Versions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let rows: Vec<_> = self
            .versions
            .iter()
            .enumerate()
            .map(|(index, version)| {
                let (one, other) = (version.id.clone(), version.id.clone());
                div()
                    .px_2()
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::MD)
                    .border_1()
                    .border_color(colors.border_weak)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(MEDIUM)
                                    .child(written_date(&version.created_at)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_color(colors.text_muted)
                                    .child(about(version)),
                            ),
                    )
                    .child(
                        text_button(("version-restore", index), tr("Switch to this"), window)
                            .text_size(TEXT_XS)
                            .when(self.busy, |view| view.opacity(0.5))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.busy {
                                    this.restore(one.clone(), cx);
                                }
                            })),
                    )
                    .child(
                        danger_button(("version-delete", index), tr("Delete"), window)
                            .text_size(TEXT_XS)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_delete(other.clone(), window, cx);
                            })),
                    )
            })
            .collect();
        floating(window)
            .id("versions")
            .debug_selector(|| "versions".into())
            .a11y_dialog(tr("Transcript versions"))
            .track_focus(&self.focus)
            .w(px(460.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(TEXT_XS)
            .child(
                div()
                    .text_size(TEXT)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(tr("Transcript versions")),
            )
            .child(div().text_color(colors.text_muted).child(tr(
                "Earlier transcripts of this note. Switching to one keeps the current transcript as a version.",
            )))
            .child(
                div()
                    .id("version-list")
                    .max_h(px(288.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows),
            )
    }
}
