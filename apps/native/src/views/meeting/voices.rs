use std::{collections::HashMap, time::Duration};

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, SharedString,
    Task, Window, div, prelude::*, px,
};

use super::MeetingView;
use crate::{
    audio::Player,
    i18n::{fill, plural, tr},
    store::{self, Reach, Spoke, Store, Voice, speaker_label},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, icon, icon_button, primary_button, text_button},
        theme::{MEDIUM, theme},
    },
    views::speaker_picker::SpeakerPicker,
    voiceprints,
};

const SAMPLE: Duration = Duration::from_secs(6);

impl MeetingView {
    pub fn has_voices(&self) -> bool {
        self.transcript
            .turns
            .iter()
            .any(|turn| turn.speaker.is_some())
    }

    pub fn assign_speakers(&self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| Voices {
            note: self.note.clone(),
            voices: self.transcript.voices(),
            chosen: HashMap::new(),
            picking: None,
            work: None,
            error: None,
            player: self.player.clone(),
            sample: Task::ready(()),
            focus: cx.focus_handle(),
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }
}

/// Who each voice of the transcript is, all in one place.
struct Voices {
    note: String,
    voices: Vec<Voice>,
    chosen: HashMap<usize, (Spoke, SharedString)>,
    /// The voice whose person is being chosen.
    picking: Option<(usize, Entity<SpeakerPicker>)>,
    work: Option<Task<()>>,
    error: Option<SharedString>,
    player: Option<Entity<Player>>,
    sample: Task<()>,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for Voices {}

impl Focusable for Voices {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A voice that was named in part has a row for each name, and only its words
/// can change without taking the others' names.
fn reach(voices: &[Voice], index: usize) -> Reach {
    let part = &voices[index].part;
    let same = |other: &&Voice| {
        other.part.transcript == part.transcript
            && other.part.key.channel == part.key.channel
            && other.part.key.speaker_index == part.key.speaker_index
    };
    if part.key.speaker_index.is_some() && voices.iter().filter(same).count() == 1 {
        Reach::Voice
    } else {
        Reach::Words
    }
}

impl Voices {
    fn play(&mut self, start: i64, cx: &mut Context<Self>) {
        let Some(player) = &self.player else {
            return;
        };
        let place = Duration::from_millis(start.max(0) as u64);
        player.update(cx, |player, cx| player.play_from(place, cx));
        let player = player.downgrade();
        self.sample = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SAMPLE).await;
            let _ = player.update(cx, Player::pause);
        });
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        if self.picking.take_if(|(open, _)| *open == index).is_some() {
            cx.notify();
            return;
        }
        let view = cx.weak_entity();
        let picker = cx.new(|cx| {
            SpeakerPicker::new(
                &self.note,
                false,
                move |who, name, _, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.chosen.insert(index, (who, name));
                        view.picking = None;
                        window.focus(&view.focus, cx);
                        cx.notify();
                    });
                },
                cx,
            )
            .inside()
        });
        window.focus(&picker.focus_handle(cx), cx);
        self.picking = Some((index, picker));
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.work.is_some() || self.chosen.is_empty() {
            return;
        }
        self.error = None;
        let mut steps: Vec<_> = self
            .chosen
            .iter()
            .filter(|(index, (who, _))| {
                let now = &self.voices[**index].part.key.speaker_human_id;
                !matches!(who, Spoke::Known(id) if Some(id) == now.as_ref())
            })
            .map(|(index, (who, _))| {
                let voice = self.voices[*index].clone();
                (*index, voice, who.clone(), reach(&self.voices, *index))
            })
            .collect();
        steps.sort_by_key(|(index, ..)| *index);
        let (note, known) = (self.note.clone(), voiceprints::voices(cx));
        let work = cx.global::<Store>().spawn(move |db| async move {
            for (_, voice, who, reach) in steps {
                let named = async {
                    let human = store::speaker_contact(&db, &note, who).await?;
                    let parts = [voice.part];
                    store::name_voice(&db, &note, &parts, &human, reach, false).await?;
                    if let (Some(known), Reach::Voice) = (&known, reach) {
                        let [part] = &parts;
                        voiceprints::remember(known, &part.transcript, &part.key, &human).await;
                    }
                    anyhow::Ok(())
                };
                if let Err(error) = named.await {
                    tracing::error!(%error, "could not name a voice");
                    return Some(voice.label);
                }
            }
            None
        });
        self.work = Some(cx.spawn(async move |this, cx| {
            let failed = work.await.unwrap_or_else(|_| Some(String::new()));
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                match failed {
                    None => cx.emit(DismissEvent),
                    Some(label) => {
                        this.error = Some(fill(
                            tr("Could not assign {failedLabel}. Speakers listed before it were saved; try again to finish."),
                            "failedLabel",
                            &speaker_label(&label),
                        ));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn render_voice(
        &self,
        index: usize,
        recording: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let voice = &self.voices[index];
        let label = speaker_label(&voice.label);
        let named = voice.part.key.speaker_human_id.is_some();
        let person = match self.chosen.get(&index) {
            Some((_, name)) => Some(name.clone()),
            None => named.then(|| label.clone()),
        };
        let mut about = String::new();
        if let Some(number) = recording {
            let recording = fill(
                tr("Recording {transcriptNumber}"),
                "transcriptNumber",
                &number.to_string(),
            );
            about = format!("{recording} · ");
        }
        about.push_str(&plural(
            tr("{0, plural, one {# word} other {# words}}"),
            voice.words,
        ));
        let play = voice.start.filter(|_| self.player.is_some()).map(|start| {
            icon_button(
                ("voice-play", index),
                fill(tr("Play {0}'s voice"), "0", &label),
                "PlayIcon",
                window,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.play(start, cx)))
        });
        let choose = match &person {
            Some(name) => fill(
                fill(tr("Person for {0}: {personName}"), "0", &label),
                "personName",
                name,
            ),
            None => fill(tr("Choose a person for {0}"), "0", &label),
        };
        div()
            .py(px(10.))
            .when(index > 0, |view| {
                view.border_t_1().border_color(colors.border_weak)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(TEXT)
                                            .font_weight(MEDIUM)
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(colors.text_muted)
                                            .child(about),
                                    ),
                            )
                            .when(!voice.sample.is_empty(), |view| {
                                view.child(
                                    div()
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .text_color(colors.text_muted)
                                        .child(format!("“{}”", voice.sample)),
                                )
                            }),
                    )
                    .children(play)
                    .child(if voice.is_self {
                        div()
                            .w(px(144.))
                            .px_2()
                            .text_color(colors.text_muted)
                            .child(tr("You"))
                            .into_any_element()
                    } else {
                        text_button(
                            ("voice-person", index),
                            person.clone().unwrap_or_else(|| tr("Choose person")),
                            window,
                        )
                        .aria_label(choose)
                        .w(px(144.))
                        .gap_1()
                        .text_size(TEXT_XS)
                        .when(person.is_none(), |view| view.text_color(colors.text_muted))
                        .child(icon("ArrowDown01Icon", px(12.), colors.icon_muted))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick(index, window, cx);
                        }))
                        .into_any_element()
                    }),
            )
            .children(
                self.picking
                    .as_ref()
                    .filter(|(open, _)| *open == index)
                    .map(|(_, picker)| div().pt_2().child(picker.clone())),
            )
    }
}

impl Render for Voices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let mut recordings: Vec<&str> = Vec::new();
        for voice in &self.voices {
            if !recordings.contains(&voice.part.transcript.as_str()) {
                recordings.push(&voice.part.transcript);
            }
        }
        let number = |voice: &Voice| {
            let at = recordings
                .iter()
                .position(|id| *id == voice.part.transcript)?;
            (recordings.len() > 1).then_some(at + 1)
        };
        let named = self
            .voices
            .iter()
            .all(|voice| voice.is_self || voice.part.key.speaker_human_id.is_some());
        let about = if named {
            tr("Every speaker has a person. You can still change who they are.")
        } else {
            tr(
                "Choose a person for each speaker. All of that speaker's lines will be marked as them.",
            )
        };
        let rows: Vec<_> = (0..self.voices.len())
            .map(|index| self.render_voice(index, number(&self.voices[index]), window, cx))
            .collect();
        let busy = self.work.is_some();
        let nothing = rows.is_empty();
        floating(window)
            .id("voices")
            .debug_selector(|| "voices".into())
            .a11y_dialog(tr("Assign speakers"))
            .track_focus(&self.focus)
            .w(px(480.))
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT_XS)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(TEXT)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(tr("Assign speakers")),
                    )
                    .child(div().text_color(colors.text_muted).child(about)),
            )
            .child(if nothing {
                div()
                    .py_6()
                    .text_center()
                    .text_color(colors.text_muted)
                    .child(tr("This transcript has no speakers to assign."))
                    .into_any_element()
            } else {
                div()
                    .id("voice-list")
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            })
            .children(self.error.clone().map(|error| {
                div()
                    .id("voices-error")
                    .a11y_status(error.clone(), true)
                    .text_color(colors.danger)
                    .child(error)
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        text_button("voices-cancel", tr("Cancel"), window)
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.work.is_none() {
                                    cx.emit(DismissEvent);
                                }
                            })),
                    )
                    .child(
                        primary_button(
                            "voices-apply",
                            if busy { tr("Applying…") } else { tr("Apply") },
                            window,
                        )
                        .flex_1()
                        .when(busy || self.chosen.is_empty(), |view| view.opacity(0.5))
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                    ),
            )
    }
}
