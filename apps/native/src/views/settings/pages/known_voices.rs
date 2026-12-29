use anlg_known_voices::{KnownVoices, forget_known_voices, list_known_voices};
use gpui::{AnyElement, Context, Entity, SharedString, div, prelude::*, px};

use super::super::{
    Page, SettingsView, ThisComputer,
    form::{Form, chosen},
    index, open_settings,
};
use crate::{
    i18n::{fill, plural, tr},
    library::Live,
    store::{self, Store},
    ui::{
        components::{TEXT, TEXT_XS, danger_button, text_button},
        theme::{Theme, radius, theme},
    },
    voiceprints::{know_mine, voices},
};

#[derive(Default, PartialEq)]
pub struct Known {
    voices: KnownVoices,
    owner: String,
}

/// "Keep only my voice", tried on a short recording.
#[derive(Default)]
enum Trying {
    #[default]
    No,
    Listening,
    /// Whether it knew the voice, and how many seconds it silenced.
    Done(bool, f32),
    Failed,
}

/// The people whose voices the meetings recognize.
#[derive(Default)]
pub struct Listed {
    known: Option<Entity<Live<Known>>>,
    trying: Trying,
    /// Asks before it forgets them all.
    confirming: bool,
    failed: bool,
}

fn known(form: &mut Form) -> Option<std::rc::Rc<Known>> {
    let live = match &form.view.kept.voices.known {
        Some(known) => known.clone(),
        None => {
            let voices = voices(form.cx)?;
            let live = Live::new(
                &["voiceprint_candidates", "voiceprint_exemplars", "humans"],
                move |db| {
                    let voices = voices.clone();
                    Box::pin(async move {
                        Ok(Known {
                            voices: list_known_voices(&voices)
                                .await
                                .map_err(anyhow::Error::msg)?,
                            owner: store::owner(&db).await?,
                        })
                    })
                },
                form.cx,
            );
            form.cx.observe(&live, |_, _, cx| cx.notify()).detach();
            form.view.kept.voices.known.insert(live).clone()
        }
    };
    let live = live.read(form.cx);
    live.loaded().then(|| live.value())
}

/// "Keep only my voice". It needs the voice of the person, which meetings learn,
/// so without one the row says how to get it.
pub fn own_voice(
    form: &mut Form,
    id: &'static str,
    key: &'static str,
    description: SharedString,
) -> Option<AnyElement> {
    let known = known(form)?;
    if known
        .voices
        .people
        .iter()
        .any(|person| person.human_id == known.owner)
    {
        let toggle = form.toggle(id, key, Some(description));
        if !form.settings.is_on(key) || form.cx.try_global::<ThisComputer>().is_none() {
            return Some(toggle);
        }
        let attempt = try_it(form, id);
        let rows = div().flex().flex_col().gap_4().child(toggle);
        return Some(rows.child(attempt).into_any_element());
    }
    let open = text_button(
        SharedString::from(format!("open-voices-{id}")),
        tr("Open voices"),
        form.window,
    )
    .on_click(|_, _, cx| open_settings(Page::Notes, Some("remember-speakers"), cx));
    Some(form.named_row(
        id,
        index::title(id),
        Some(tr("Librelog doesn't know your voice yet. Turn on Remember speakers, then record a meeting with headphones on, or name yourself in a transcript.")),
        open,
    ))
}

fn try_it(form: &mut Form, id: &'static str) -> AnyElement {
    let trying = &form.view.kept.voices.trying;
    let listening = matches!(trying, Trying::Listening);
    let text = match trying {
        Trying::No => tr("Records eight seconds and plays them before and after."),
        Trying::Listening => tr(
            "Speak for four seconds, then let someone else speak for four. You hear the recording first, then what is kept.",
        ),
        Trying::Failed => tr("Librelog couldn't open the microphone."),
        Trying::Done(false, _) => tr(
            "Your voice wasn't recognized, so nothing was cut. Try closer to the microphone, or let more meetings learn your voice.",
        ),
        Trying::Done(true, silenced) if silenced.round() < 1. => {
            tr("Your voice was recognized and nothing was cut.")
        }
        Trying::Done(true, silenced) => fill(
            tr("Your voice was recognized. About {seconds} s of other sound was cut."),
            "seconds",
            &silenced.round().to_string(),
        ),
    };
    let name = SharedString::from(format!("try-{id}"));
    let start = text_button(name.clone(), tr("Preview"), form.window)
        .when(listening, |view| view.opacity(0.5))
        .on_click(form.cx.listener(|view, _, _, cx| view.try_own_voice(cx)));
    form.named_row(name, tr("Try it"), Some(text), start)
}

impl SettingsView {
    fn try_own_voice(&mut self, cx: &mut Context<Self>) {
        if matches!(self.kept.voices.trying, Trying::Listening) {
            return;
        }
        let (Some(voices), Some(computer)) = (voices(cx), cx.try_global::<ThisComputer>()) else {
            return;
        };
        let computer = computer.0.clone();
        let microphone = chosen(cx).text("microphone_device");
        let microphone = (!microphone.is_empty()).then_some(microphone);
        let work = cx.global::<Store>().spawn(move |db| async move {
            know_mine(&voices, &db).await;
            let gate = anlg_voiceprint::own_voice::gate();
            let gate = gate.ok_or_else(|| anyhow::anyhow!("the voice is not known"))?;
            computer.try_voice(microphone, gate).await
        });
        self.kept.voices.trying = Trying::Listening;
        cx.spawn(async move |view, cx| {
            let done = work.await;
            let _ = view.update(cx, |view, cx| {
                view.kept.voices.trying = match done {
                    Ok(Ok((known, silenced))) => Trying::Done(known, silenced),
                    failed => {
                        tracing::warn!(?failed, "the voice could not be tried");
                        Trying::Failed
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn forget(human: Option<String>, form: &mut gpui::Context<SettingsView>) {
    let Some(voices) = voices(form) else {
        return;
    };
    let work = form
        .global::<Store>()
        .spawn(move |_| async move { forget_known_voices(&voices, human).await });
    form.spawn(async move |view, cx| {
        let failed = !matches!(work.await, Ok(Ok(_)));
        let _ = view.update(cx, |view, cx| {
            view.kept.voices.confirming = false;
            view.kept.voices.failed = failed;
            cx.notify();
        });
    })
    .detach();
}

pub fn list(form: &mut Form) -> Option<AnyElement> {
    let known = known(form)?;
    let (people, unnamed) = (&known.voices.people, known.voices.unnamed_samples);
    if people.is_empty() && unnamed == 0 {
        return None;
    }
    let colors = theme(form.window);
    let small = |text: SharedString, color| {
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(color)
            .child(text)
    };
    let mut rows = div()
        .rounded(radius::LG)
        .bg(colors.surface_raised_base)
        .border_1()
        .border_color(colors.border_muted)
        .overflow_hidden();
    for (at, person) in people.iter().enumerate() {
        let name: SharedString = match person.name.trim() {
            "" if person.human_id == known.owner => tr("You"),
            "" => tr("Unnamed contact"),
            name => name.to_owned().into(),
        };
        let human = person.human_id.clone();
        let button = text_button(
            SharedString::from(format!("forget-voice-{human}")),
            tr("Forget"),
            form.window,
        )
        .debug_selector(|| format!("forget-voice-{at}"))
        .on_click(
            form.cx
                .listener(move |_, _, _, cx| forget(Some(human.clone()), cx)),
        );
        rows = rows.child(
            div()
                .min_h(px(48.))
                .py_3()
                .pl_4()
                .pr_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .when(at > 0, |view| {
                    view.border_t_1().border_color(colors.border_muted)
                })
                .child(
                    div()
                        .min_w_0()
                        .child(div().truncate().text_size(TEXT).child(name))
                        .child(small(
                            plural(
                                tr("{meetings, plural, one {Learned from # meeting} other {Learned from # meetings}}"),
                                person.meetings as usize,
                            ),
                            colors.text_muted,
                        )),
                )
                .child(button),
        );
    }
    let view = div()
        .flex()
        .flex_col()
        .gap_3()
        .when(!people.is_empty(), |view| view.child(rows))
        .when(unnamed > 0, |view| {
            view.child(small(
                plural(
                    tr("{unnamed, plural, one {# voice sample waits for its speaker to be named. Unnamed samples are deleted after 45 days.} other {# voice samples wait for their speakers to be named. Unnamed samples are deleted after 45 days.}}"),
                    unnamed as usize,
                ),
                colors.text_muted,
            ))
        })
        .child(all(form, colors));
    Some(form.section(
        tr("Known voices"),
        Some(tr("Meetings recognize these people by their voiceprints. Forget one to delete it from this device; names already in transcripts stay.")),
        vec![view.into_any_element()],
    ))
}

fn all(form: &mut Form, colors: Theme) -> AnyElement {
    let listed = &form.view.kept.voices;
    let (confirming, failed) = (listed.confirming, listed.failed);
    let ask = |confirming: bool| {
        move |view: &mut SettingsView,
              _: &gpui::ClickEvent,
              _: &mut gpui::Window,
              cx: &mut gpui::Context<SettingsView>| {
            view.kept.voices.confirming = confirming;
            cx.notify();
        }
    };
    let buttons = if confirming {
        vec![
            danger_button("forget-voices", tr("Forget all voices"), form.window)
                .debug_selector(|| "forget-voices".into())
                .on_click(form.cx.listener(|_, _, _, cx| forget(None, cx))),
            text_button("keep-voices", tr("Cancel"), form.window)
                .on_click(form.cx.listener(ask(false))),
        ]
    } else {
        vec![
            text_button("ask-forget-voices", tr("Forget all voices…"), form.window)
                .debug_selector(|| "ask-forget-voices".into())
                .on_click(form.cx.listener(ask(true))),
        ]
    };
    let small = |text: SharedString, color| {
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(color)
            .child(text)
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().gap_2().children(buttons))
        .when(confirming, |view| {
            view.child(small(
                tr("This deletes every voiceprint and unnamed voice sample on this device. Turn off Remember speakers to stop learning new ones."),
                colors.text_muted,
            ))
        })
        .when(failed, |view| {
            view.child(small(
                tr("The voices could not be forgotten. Try again."),
                colors.danger,
            ))
        })
        .into_any_element()
}
