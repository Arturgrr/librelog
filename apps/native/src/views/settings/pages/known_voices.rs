use anlg_known_voices::{KnownVoices, forget_known_voices, list_known_voices};
use gpui::{AnyElement, Entity, SharedString, div, prelude::*, px};

use super::super::{Page, SettingsView, form::Form, index, open_settings};
use crate::{
    i18n::{plural, tr},
    library::Live,
    store::{self, Store},
    ui::{
        components::{TEXT, TEXT_XS, danger_button, text_button},
        theme::{Theme, radius, theme},
    },
    voiceprints::voices,
};

#[derive(Default, PartialEq)]
pub struct Known {
    voices: KnownVoices,
    owner: String,
}

/// The people whose voices the meetings recognize.
#[derive(Default)]
pub struct Listed {
    known: Option<Entity<Live<Known>>>,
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
        return Some(form.toggle(id, key, Some(description)));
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
