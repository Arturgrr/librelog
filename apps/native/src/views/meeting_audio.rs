use gpui::{Context, Entity, Render, SharedString, Window, prelude::*};

use super::{
    overlays::{Anchor, Overlays},
    picker::{Choice, Mark, Picker},
    settings::ai::matches,
};
use crate::{
    i18n::tr,
    recorder::{recorder, source_key},
    ui::{
        components::{icon, icon_button},
        theme::theme,
    },
};
use anlg_audio::{SpeakerSourceKind, SpeakerSourceOption};

/// All the audio, the chosen source even when it can't be heard, the outputs
/// and the apps.
pub fn source_choices(
    found: &[SpeakerSourceOption],
    chosen: &str,
) -> Vec<(String, SharedString, &'static str)> {
    let mut choices = vec![(String::new(), tr("All computer audio"), "VolumeHighIcon")];
    if !chosen.is_empty() && !found.iter().any(|it| source_key(it) == chosen) {
        let (kind, name) = chosen.split_once(':').unwrap_or(("", chosen));
        let icon = icon_of(kind == "app");
        choices.push((chosen.to_owned(), name.to_owned().into(), icon));
    }
    for apps in [false, true] {
        let of_kind = found
            .iter()
            .filter(|it| (it.kind == SpeakerSourceKind::App) == apps);
        choices.extend(of_kind.map(|it| (source_key(it), it.name.clone().into(), icon_of(apps))));
    }
    choices
}

fn icon_of(app: bool) -> &'static str {
    if app { "BrowserIcon" } else { "HeadphonesIcon" }
}

/// Picks what one meeting records from the computer, before or while it records.
pub struct MeetingAudio {
    note: String,
    overlays: Entity<Overlays>,
    anchor: Anchor,
}

impl MeetingAudio {
    pub fn new(note: String, overlays: Entity<Overlays>) -> Self {
        Self {
            note,
            overlays,
            anchor: Anchor::default(),
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = recorder(cx).read(cx).sources(cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update_in(cx, |this, window, cx| this.show(&found, window, cx));
        })
        .detach();
    }

    fn show(&mut self, found: &[SpeakerSourceOption], window: &mut Window, cx: &mut Context<Self>) {
        let recorder = recorder(cx);
        let chosen = recorder.read(cx).source_of(&self.note, cx);
        let hint = if recorder.read(cx).misses_source() && recorder.read(cx).holds(&self.note) {
            tr("It can't be heard right now, so everything is being recorded.")
        } else {
            tr(
                "For this meeting only. Your microphone is recorded too. An app must be playing to be listed.",
            )
        };
        let listed = source_choices(found, &chosen);
        let choices = move |query: &str, _: &gpui::App| {
            let shown = listed.iter().filter(|(_, name, _)| matches(query, &[name]));
            shown
                .map(|(key, name, icon)| Choice {
                    key: key.clone(),
                    label: name.clone(),
                    icon: Some(icon),
                    mark: if *key == chosen {
                        Mark::Chosen
                    } else {
                        Mark::None
                    },
                    ..Default::default()
                })
                .collect()
        };
        let note = self.note.clone();
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Record from this computer"),
                tr("No results found."),
                choices,
                move |source, _, cx| {
                    let (note, source) = (note.clone(), source.to_owned());
                    recorder.update(cx, |recorder, cx| recorder.choose_source(note, source, cx));
                },
                cx,
            )
            .hint(hint)
        });
        let place = self.anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(place, picker, window, cx);
        });
    }
}

impl Render for MeetingAudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let recorder = recorder(cx).read(cx);
        let color = if recorder.holds(&self.note) && recorder.misses_source() {
            Some(colors.danger)
        } else if recorder.source_of(&self.note, cx).is_empty() {
            None
        } else {
            Some(colors.accent)
        };
        icon_button(
            "meeting-audio",
            tr("Meeting audio"),
            "VolumeHighIcon",
            window,
        )
        .relative()
        .when_some(color, |view, color| {
            view.child(
                gpui::div()
                    .absolute()
                    .child(icon("VolumeHighIcon", gpui::px(16.), color)),
            )
        })
        .child(self.anchor.track())
        .on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))
    }
}
