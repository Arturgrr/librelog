//! The choice of one model, among the ones that are ready.

use std::rc::Rc;

use gpui::{App, Context, Entity, Render, SharedString, Window, div, prelude::*};

use super::kit;
use crate::{
    i18n::tr,
    models::{self, For, Model, Models, choose_speech, save},
    providers::{
        self, Kind, Providers, Writes, choose_text, chosen_model, provider, text_model_name,
    },
    store::{Settings, is_cleanup_only, transcribes},
    subscriptions::{LOCAL_CLI, LOCAL_CLI_MODELS},
    views::{
        model_names::model_name,
        overlays::{Anchor, Overlays},
        picker::{Choice, Mark, Picker},
    },
};

/// What a model is chosen for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picks {
    Speech(For),
    /// Transcribes when the chosen one fails.
    SpeechFallback,
    Text(Writes),
}

impl Picks {
    fn kind(self) -> Kind {
        match self {
            Self::Speech(_) | Self::SpeechFallback => Kind::Speech,
            Self::Text(_) => Kind::Text,
        }
    }

    fn setting(self) -> &'static str {
        match self {
            Self::Speech(whose) => models::choice_of(whose),
            Self::SpeechFallback => "stt_fallback",
            Self::Text(whose) => whose.setting(),
        }
    }

    /// What having no choice means, where there can be none.
    fn unset(self) -> Option<SharedString> {
        match self {
            Self::Speech(For::Notes) | Self::Text(Writes::Notes | Writes::Recap) => None,
            Self::Speech(_) => Some(tr("Same as notes")),
            Self::Text(Writes::Cleanup) => Some(tr("Same as your AI model")),
            Self::Text(Writes::Assistant) => Some(tr("Same as summaries")),
            Self::SpeechFallback | Self::Text(Writes::Fallback) => Some(tr("None")),
        }
    }

    fn title(self) -> SharedString {
        match self {
            Self::Speech(_) => tr("Transcription model"),
            Self::SpeechFallback => tr("Fallback model"),
            Self::Text(Writes::Notes) => tr("Summary model"),
            Self::Text(Writes::Cleanup) => tr("Cleanup model"),
            Self::Text(Writes::Fallback) => tr("Fallback summary model"),
            Self::Text(Writes::Assistant) => tr("Assistant model"),
            Self::Text(Writes::Recap) => tr("Model that writes recaps"),
        }
    }

    fn about(self) -> Option<SharedString> {
        Some(match self {
            Self::Speech(For::Notes) => tr(
                "Used for meetings and files you transcribe. Dictation and Show can have their own.",
            ),
            Self::Speech(For::Dictation) => return None,
            Self::Speech(For::Annotate) => tr(
                "Writes down what you say while you show something. It can be different from the one for notes.",
            ),
            Self::SpeechFallback => tr(
                "When a transcription fails, Librelog tries it again with this model and tells you.",
            ),
            Self::Text(Writes::Notes) => tr("Writes summaries, titles, chapters and suggestions."),
            Self::Text(Writes::Cleanup) => tr(
                "A fast model just for cleaning up dictation, from the providers you set up in Intelligence. Edits by voice still use your selected AI model.",
            ),
            Self::Text(Writes::Assistant) => {
                tr("Answers in the chat. It can be different from the one that writes summaries.")
            }
            Self::Text(Writes::Recap) => tr("From the providers you set up in Intelligence."),
            Self::Text(Writes::Fallback) => tr(
                "When the summary model fails, this one writes the summary and the title, and the note says so.",
            ),
        })
    }

    fn choose(self, provider: &str, model: &str, cx: &mut App) {
        match self {
            Self::Speech(whose) => {
                choose_speech(provider, model, whose, cx);
                let models = models::models(cx);
                models.update(cx, |models, cx| models.keep_choice(true, cx));
            }
            Self::SpeechFallback => save(
                vec![
                    ("stt_fallback_provider".into(), provider.into()),
                    ("stt_fallback_model".into(), model.into()),
                ],
                cx,
            ),
            Self::Text(whose) => choose_text(provider, model, whose, cx),
        }
    }
}

/// How a model that transcribes is called.
pub fn speech_name(
    settings: &Settings,
    provider: &str,
    model: &str,
    models: &Models,
) -> SharedString {
    if provider == "local_file" {
        let path = settings.text("local_stt_model_path");
        let name = path.rsplit(['/', '\\']).find(|part| !part.is_empty());
        return name.unwrap_or(model_name(model)).to_owned().into();
    }
    if let Some(local) = provider_is_local(provider)
        .then(|| serde_json::from_value(model.into()).ok())
        .flatten()
    {
        return models.display_name(&Model::Speech(local));
    }
    model_name(model).to_owned().into()
}

fn provider_is_local(id: &str) -> bool {
    provider(Kind::Speech, id).is_some_and(|provider| provider.is_on_device())
}

/// How a command-line tool that cleans up dictations is called.
pub fn cli_name(model: &str) -> SharedString {
    match model {
        "claude/haiku" => tr("Claude Code, Haiku (claude -p)"),
        "claude" => tr("Claude Code (claude -p)"),
        "codex" => tr("Codex (codex exec)"),
        other => other.to_owned().into(),
    }
}

struct Offer {
    provider: String,
    model: String,
    label: String,
}

/// The models that can transcribe a recording once, in a language or else in the
/// ones of the settings: the provider, the model and what it is called.
pub fn speech_offers(
    providers: &Providers,
    models: &Models,
    language: Option<&str>,
    cx: &App,
) -> Vec<(String, String, SharedString)> {
    let settings = providers.settings(cx);
    let offers = offers(Picks::Speech(For::Notes), providers, &settings, models);
    offers
        .into_iter()
        .filter(|it| transcribes(&settings, &it.provider, &it.model, language))
        .map(|it| (it.provider, it.model, it.label.into()))
        .collect()
}

/// The models that can write a summary, as `speech_offers`.
pub fn text_offers(
    providers: &Providers,
    models: &Models,
    cx: &App,
) -> Vec<(String, String, SharedString)> {
    let settings = providers.settings(cx);
    offers(Picks::Text(Writes::Notes), providers, &settings, models)
        .into_iter()
        .map(|it| (it.provider, it.model, it.label.into()))
        .collect()
}

fn offers(picks: Picks, providers: &Providers, settings: &Settings, models: &Models) -> Vec<Offer> {
    let kind = picks.kind();
    let mut offers = Vec::new();
    let mut offer = |provider: &str, model: &str, label: String| {
        offers.push(Offer {
            provider: provider.to_owned(),
            model: model.to_owned(),
            label,
        });
    };
    let catalog = models.catalog();
    if kind == Kind::Speech {
        let here = catalog.speech.iter().filter(|entry| entry.downloaded);
        for entry in here {
            let (provider, model) = Model::Speech(entry.info.key.clone()).names();
            offer(provider, &model, entry.info.display_name.clone());
        }
        // The file is the one of the notes.
        let file = !settings.text("local_stt_model_path").is_empty();
        if file && picks == Picks::Speech(For::Notes) {
            let name = speech_name(settings, "local_file", "local-file", models);
            offer("local_file", "local-file", name.into());
        }
    } else {
        let here = catalog.text.iter().filter(|entry| entry.info.downloaded);
        for entry in here {
            let (provider, model) = Model::Text(entry.info.id).names();
            if picks == Picks::Text(Writes::Cleanup) || !is_cleanup_only(&model) {
                offer(provider, &model, entry.info.display_name.clone());
            }
        }
    }
    for (provider, list) in providers.choices(kind) {
        for model in list {
            let label = match kind {
                Kind::Speech => format!("{} · {}", provider.name, model_name(&model)),
                Kind::Text => format!("{} · {}", text_model_name(&model), provider.name),
            };
            offer(provider.id, &model, label);
        }
    }
    if picks == Picks::SpeechFallback {
        let main = chosen_model(settings, "current_stt");
        offers.retain(|it| {
            !main
                .as_ref()
                .is_some_and(|main| (&it.provider, &it.model) == (&main.0, &main.1))
        });
    }
    if picks == Picks::Text(Writes::Cleanup) {
        for model in LOCAL_CLI_MODELS {
            offers.push(Offer {
                provider: LOCAL_CLI.to_owned(),
                model: model.to_owned(),
                label: format!("{} · {}", cli_name(model), tr("Command-line tool")),
            });
        }
    }
    // The chosen one shows even while its provider isn't connected.
    if let Some((provider, model)) = chosen_model(settings, picks.setting())
        && !offers
            .iter()
            .any(|it| it.provider == provider && it.model == model)
    {
        let label = match kind {
            Kind::Speech => speech_name(settings, &provider, &model, models).to_string(),
            Kind::Text if provider == LOCAL_CLI => cli_name(&model).into(),
            Kind::Text => text_model_name(&model),
        };
        let chosen = Offer {
            provider,
            model,
            label,
        };
        offers.insert(0, chosen);
    }
    offers
}

/// A row that chooses a model. It has a menu of its own, so it goes in any page.
pub struct ModelChoice {
    picks: Picks,
    providers: Entity<Providers>,
    models: Entity<Models>,
    overlays: Entity<Overlays>,
    anchor: Anchor,
    _shown: Option<Rc<()>>,
}

impl ModelChoice {
    pub fn new(picks: Picks, cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        let models = models::models(cx);
        cx.observe(&providers, |_, _, cx| cx.notify()).detach();
        cx.observe(&models, |_, _, cx| cx.notify()).detach();
        let shown = (picks.kind() == Kind::Text)
            .then(|| providers.update(cx, |providers, cx| providers.show(cx)));
        Self {
            picks,
            providers,
            models,
            overlays: cx.new(|_| Overlays::default()),
            anchor: Anchor::default(),
            _shown: shown,
        }
    }

    fn value(&self, cx: &App) -> SharedString {
        let settings = self.providers.read(cx).settings(cx);
        match chosen_model(&settings, self.picks.setting()) {
            Some((provider, model)) => match self.picks.kind() {
                Kind::Speech => speech_name(&settings, &provider, &model, self.models.read(cx)),
                Kind::Text if provider == LOCAL_CLI => cli_name(&model),
                Kind::Text => text_model_name(&model).into(),
            },
            None => self.picks.unset().unwrap_or_else(|| tr("Choose a model")),
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (picks, providers, models) = (self.picks, self.providers.clone(), self.models.clone());
        let choices = move |query: &str, cx: &App| {
            let providers = providers.read(cx);
            let settings = providers.settings(cx);
            let chosen = chosen_model(&settings, picks.setting());
            let mark = |on: bool| if on { Mark::Chosen } else { Mark::None };
            let unset = picks.unset().map(|label| Choice {
                key: String::new(),
                label,
                mark: mark(chosen.is_none()),
                ..Default::default()
            });
            let offers = offers(picks, providers, &settings, models.read(cx));
            let chosen_one = |it: &Offer| {
                chosen
                    .as_ref()
                    .is_some_and(|chosen| (&chosen.0, &chosen.1) == (&it.provider, &it.model))
            };
            let offers = offers.into_iter().filter(|it| {
                picks.kind() != Kind::Speech
                    || chosen_one(it)
                    || transcribes(&settings, &it.provider, &it.model, None)
            });
            let offers = offers.map(|it| {
                let on = chosen
                    .as_ref()
                    .is_some_and(|chosen| (&chosen.0, &chosen.1) == (&it.provider, &it.model));
                Choice {
                    key: format!("{}\n{}", it.provider, it.model),
                    label: it.label.into(),
                    mark: mark(on),
                    ..Default::default()
                }
            });
            unset
                .into_iter()
                .chain(offers)
                .filter(|choice| kit::matches(query, &[&choice.label]))
                .collect()
        };
        let pick = move |key: &str, _: &mut Window, cx: &mut App| {
            let (provider, model) = key.split_once('\n').unwrap_or_default();
            picks.choose(provider, model, cx);
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search providers or models"),
                tr("No models available."),
                choices,
                pick,
                cx,
            )
        });
        let place = self.anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(place, picker, window, cx);
        });
    }
}

impl Render for ModelChoice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.picks.title();
        let button = kit::select_button(
            SharedString::from(format!("choose-{}", self.picks.setting())),
            title.clone(),
            self.value(cx),
            window,
        )
        .child(self.anchor.track())
        .on_click(cx.listener(|this, _, window, cx| this.open(window, cx)));
        div()
            .child(kit::setting_row(
                title,
                self.picks.about(),
                true,
                button,
                window,
            ))
            .child(self.overlays.clone())
    }
}
