use std::path::PathBuf;

use gpui::{
    App, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    PathPromptOptions, Render, SharedString, Window, div, prelude::*, px,
};

use super::{
    overlays::{Anchor, Overlays},
    picker::{Choice, Mark, Picker},
    settings::ai::{matches, select_button, speech_offers},
};
use crate::{
    i18n::{language_name, tr},
    importer::is_recording,
    models::models,
    preferences::preferences,
    providers::providers,
    store::{self, SpeechChoice, Store, spoken_codes},
    transcriber::{AudioFile, Hearing, transcriber},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, primary_button, text_button},
        theme::{MEDIUM, theme},
    },
};

/// The languages that most models transcribe.
const LANGUAGES: &[&str] = &[
    "ar", "be", "bg", "bn", "bs", "ca", "cs", "da", "de", "el", "en", "es", "et", "fa", "fi", "fr",
    "he", "hi", "hr", "hu", "id", "it", "ja", "kn", "ko", "lt", "lv", "mk", "mr", "ms", "nl", "no",
    "pl", "pt", "ro", "ru", "sk", "sl", "sr", "sv", "ta", "te", "th", "tl", "tr", "uk", "ur", "vi",
    "zh",
];

#[derive(Clone, Copy, PartialEq)]
pub enum Source {
    /// The recording that the note has.
    Kept,
    /// A file that is chosen next.
    File,
    /// The recording of a dictation, whose id stands in place of the note's.
    Dictation,
}

/// Asks the model and the language of one transcription.
pub struct TranscribeOptions {
    note: String,
    source: Source,
    choice: SpeechChoice,
    model_name: Option<SharedString>,
    overlays: Entity<Overlays>,
    models: Anchor,
    languages: Anchor,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for TranscribeOptions {}

impl Focusable for TranscribeOptions {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TranscribeOptions {
    pub fn new(note: String, source: Source, cx: &mut Context<Self>) -> Self {
        Self {
            note,
            source,
            choice: SpeechChoice::default(),
            model_name: None,
            overlays: cx.new(|_| Overlays::default()),
            models: Anchor::default(),
            languages: Anchor::default(),
            focus: cx.focus_handle(),
        }
    }

    fn pick_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (chosen, language) = (self.choice.model.clone(), self.choice.language.clone());
        let known = providers(cx);
        let choices = move |query: &str, cx: &App| {
            let mark = |on: bool| if on { Mark::Chosen } else { Mark::None };
            let own = Choice {
                key: String::new(),
                label: tr("The model in Settings"),
                mark: mark(chosen.is_none()),
                ..Default::default()
            };
            let offers =
                speech_offers(known.read(cx), models(cx).read(cx), language.as_deref(), cx);
            let offers = offers.into_iter().map(|(provider, model, label)| Choice {
                mark: mark(
                    chosen
                        .as_ref()
                        .is_some_and(|chosen| (&chosen.0, &chosen.1) == (&provider, &model)),
                ),
                key: format!("{provider}\n{model}"),
                label,
                ..Default::default()
            });
            std::iter::once(own)
                .chain(offers)
                .filter(|choice| matches(query, &[&choice.label]))
                .collect()
        };
        let view = cx.weak_entity();
        let pick = move |key: &str, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.choice.model = key
                    .split_once('\n')
                    .map(|(provider, model)| (provider.to_owned(), model.to_owned()));
                this.model_name = None;
                if let Some((provider, model)) = &this.choice.model {
                    let known = providers(cx);
                    let offers = speech_offers(known.read(cx), models(cx).read(cx), None, cx);
                    this.model_name = offers
                        .into_iter()
                        .find(|offer| (&offer.0, &offer.1) == (provider, model))
                        .map(|offer| offer.2);
                }
                cx.notify();
            });
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search providers or models"),
                tr("No installed or selected transcription model supports this language."),
                choices,
                pick,
                cx,
            )
        });
        let place = self.models.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(place, picker, window, cx);
        });
    }

    fn pick_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.choice.language.clone();
        let codes = spoken_codes(&preferences(cx).read(cx).settings());
        let choices = language_choices(codes, chosen.unwrap_or_default(), tr("Your languages"));
        let view = cx.weak_entity();
        let pick = move |key: &str, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.choice.language = (!key.is_empty()).then(|| key.to_owned());
                // The chosen model may not know it.
                if let Some((provider, model)) = &this.choice.model {
                    let known = providers(cx);
                    let offers = speech_offers(
                        known.read(cx),
                        models(cx).read(cx),
                        this.choice.language.as_deref(),
                        cx,
                    );
                    if !offers
                        .iter()
                        .any(|offer| (&offer.0, &offer.1) == (provider, model))
                    {
                        (this.choice.model, this.model_name) = (None, None);
                    }
                }
                cx.notify();
            });
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search languages"),
                tr("No results found."),
                choices,
                pick,
                cx,
            )
        });
        let place = self.languages.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(place, picker, window, cx);
        });
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        let (note, choice) = (self.note.clone(), self.choice.clone());
        cx.emit(DismissEvent);
        match self.source {
            Source::Kept => {
                let hearing = Hearing {
                    choice,
                    ..Hearing::default()
                };
                transcriber(cx).update(cx, |transcriber, cx| transcriber.hear(note, hearing, cx));
            }
            Source::Dictation => transcriber(cx).update(cx, |transcriber, cx| {
                transcriber.transcribe_dictation(note, choice, cx);
            }),
            Source::File => {
                let picked = cx.prompt_for_paths(one_file(tr("Upload Audio")));
                cx.spawn(async move |_, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else {
                        return;
                    };
                    if let Some(path) = paths.into_iter().next().filter(|path| is_recording(path)) {
                        cx.update(|cx| add_recording(note, path, choice, cx));
                    }
                })
                .detach();
            }
        }
    }
}

/// The languages to choose from: `none` for no choice, `first` and all the others.
pub fn language_choices(
    first: Vec<String>,
    chosen: String,
    none: SharedString,
) -> impl Fn(&str, &App) -> Vec<Choice> + 'static {
    let mut codes = first;
    for code in LANGUAGES {
        if !codes.iter().any(|known| known == code) {
            codes.push((*code).into());
        }
    }
    move |query, _| {
        let own = (String::new(), none.clone());
        let names = codes.iter().map(|code| (code.clone(), language_name(code)));
        std::iter::once(own)
            .chain(names)
            .filter(|(_, name)| matches(query, &[name]))
            .map(|(code, label)| Choice {
                mark: if code == chosen {
                    Mark::Chosen
                } else {
                    Mark::None
                },
                key: code,
                label,
                ..Default::default()
            })
            .collect()
    }
}

/// A control of a dialog under what it is called.
pub fn labelled(label: SharedString, control: impl IntoElement, window: &Window) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(TEXT_XS)
                .text_color(theme(window).text_muted)
                .child(label),
        )
        .child(control)
}

fn one_file(prompt: SharedString) -> PathPromptOptions {
    PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(prompt),
    }
}

/// Makes a file the recording of a note that has none, and transcribes it.
pub fn add_recording(note: String, path: PathBuf, choice: SpeechChoice, cx: &mut App) {
    let hearing = Hearing {
        file: Some(AudioFile {
            path,
            dates_note: true,
        }),
        choice,
        ..Hearing::default()
    };
    transcriber(cx).update(cx, |transcriber, cx| transcriber.hear(note, hearing, cx));
}

/// Adds the transcript that a chosen file of subtitles has.
pub fn upload_transcript(note: String, overlays: Entity<Overlays>, cx: &mut App) {
    let picked = cx.prompt_for_paths(one_file(tr("Upload Transcript")));
    let store = cx.global::<Store>().clone();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let of = note.clone();
        let added =
            store.spawn(move |db| async move { store::import_subtitles(&db, &of, path).await });
        let added = added.await;
        cx.update(|cx| match added {
            Ok(Ok(true)) => {
                transcriber(cx).update(cx, |transcriber, cx| transcriber.arrived(note, cx));
            }
            failed => {
                tracing::error!(?failed, "could not read a transcript");
                overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not add this attachment."), cx);
                });
            }
        });
    })
    .detach();
}

impl Render for TranscribeOptions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let (title, about, go) = match self.source {
            Source::Kept => (
                tr("Re-transcribe"),
                tr(
                    "Transcribe this recording again, with another model or language if you like. Your settings stay as they are.",
                ),
                tr("Re-transcribe"),
            ),
            Source::Dictation => (
                tr("Transcribe again"),
                tr(
                    "Transcribe this recording again, with another model or language if you like. Your settings stay as they are.",
                ),
                tr("Transcribe again"),
            ),
            Source::File => (
                tr("Upload audio"),
                tr(
                    "Choose the model and language for this recording. Your settings stay as they are.",
                ),
                tr("Choose file…"),
            ),
        };
        let model = self
            .model_name
            .clone()
            .unwrap_or_else(|| tr("The model in Settings"));
        let language = self
            .choice
            .language
            .as_deref()
            .map_or_else(|| tr("Your languages"), language_name);
        floating(window)
            .id("transcribe-options")
            .debug_selector(|| "transcribe-options".into())
            .a11y_dialog(title.clone())
            .track_focus(&self.focus)
            .w(px(420.))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(MEDIUM).child(title))
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted)
                            .child(about),
                    ),
            )
            .child(labelled(
                tr("Model to transcribe with"),
                select_button(
                    "transcribe-model",
                    tr("Model to transcribe with"),
                    model,
                    window,
                )
                .child(self.models.track())
                .on_click(cx.listener(|this, _, window, cx| this.pick_model(window, cx))),
                window,
            ))
            .child(labelled(
                tr("Language to transcribe in"),
                select_button(
                    "transcribe-language",
                    tr("Language to transcribe in"),
                    language,
                    window,
                )
                .child(self.languages.track())
                .on_click(cx.listener(|this, _, window, cx| this.pick_language(window, cx))),
                window,
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        text_button("transcribe-cancel", tr("Cancel"), window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        primary_button("transcribe-go", go, window)
                            .debug_selector(|| "transcribe-go".into())
                            .on_click(cx.listener(|this, _, _, cx| this.go(cx))),
                    ),
            )
            .child(self.overlays.clone())
    }
}
