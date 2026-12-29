mod compare;
mod speed;

use std::{collections::HashMap, path::PathBuf, rc::Rc};

use anlg_local_stt_engine::{
    CustomSttModelFormat, CustomSttModelInfo, FoundSttModel, GgufModel, LocalModel, SttDeviceKind,
    TimestampGranularity,
};
use gpui::{
    AnyElement, App, Context, Div, Entity, Focusable as _, PathPromptOptions, Render, SharedString,
    Stateful, Subscription, Task, Window, div, prelude::*, px,
};
use serde_json::json;

use self::speed::SpeedTest;
use super::{
    choice::{ModelChoice, Picks, speech_name},
    connection::ConnectionForm,
    kit::{self, Card, Fetching, Group, Health, Light, ModelCard, ProviderRow, ShellParts},
};
use crate::{
    i18n::{fill, plural, tr},
    models::{self, For, Model, Models, SpeechEntry, choice_of, choose_speech, pick, save},
    providers::{
        self, Kind, Provider, Providers, ProvidersEvent, Setup, chosen_model, is_checked_later,
        provider, speech_of, usual_model,
    },
    recorder::{self, recorder},
    store::{Settings, only_recordings, reaches_speech, spoken_codes, unknown_languages},
    transcriber::transcriber,
    ui::{
        a11y::Accessible,
        components::{TEXT, chip, field, icon, icon_button, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
        tooltip::tooltip,
    },
    views::{
        dialog::Dialog,
        menu::MenuItem,
        overlays::{Anchor, Overlays},
    },
};

const LOCAL_FILE: &str = "local-file";
/// The ones that their provider still takes and calls old.
const OLD: &[(&str, &str)] = &[
    ("openai", "gpt-4o-transcribe-diarize"),
    ("openai", "whisper-1"),
];
/// Servers of the person's own.
const SELF_HOSTED: &[&str] = &["custom", "litellm", "nvidia", "openai_compatible"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Here,
    Cloud,
    SelfHosted,
}

fn place_of(provider: &Provider) -> Place {
    if provider.is_on_device() {
        Place::Here
    } else if SELF_HOSTED.contains(&provider.id) {
        Place::SelfHosted
    } else {
        Place::Cloud
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Sort {
    #[default]
    Best,
    Name,
    Size,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Filters {
    place: Option<Place>,
    live: Option<bool>,
    here: bool,
    my_languages: bool,
    sort: Sort,
}

/// Why a model is the one to begin with.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Best {
    Memory,
    Languages,
    Cpu,
}

#[derive(Clone)]
struct Row {
    id: String,
    name: SharedString,
    here: bool,
    live: bool,
    best: Option<Best>,
    local: Option<SpeechEntry>,
    /// The languages that it can't transcribe, or that together it can't.
    unknown: Option<Vec<String>>,
}

#[derive(Clone)]
struct Entry {
    provider: &'static Provider,
    setup: Setup,
    rows: Vec<Row>,
}

/// What is typed for the provider that is shown.
struct Detail {
    provider: &'static str,
    connection: Option<Entity<ConnectionForm>>,
    model: Option<Entity<TextInput>>,
    _typed: Vec<Subscription>,
}

/// Which models turn speech into text, for notes, dictation and Show.
pub struct TranscriptionPage {
    /// Without its title and what is not of a first choice.
    embedded: bool,
    providers: Entity<Providers>,
    models: Entity<Models>,
    overlays: Entity<Overlays>,
    fallback: Entity<ModelChoice>,
    search: Entity<TextInput>,
    whose: For,
    filters: Filters,
    focused: Option<&'static str>,
    /// The long group is whole.
    all: bool,
    detail: Option<Detail>,
    entries: Vec<Entry>,
    languages: Vec<String>,
    /// The last model that was used of each provider.
    used: HashMap<String, String>,
    found: Option<Vec<FoundSttModel>>,
    finding: Task<()>,
    /// The file that is being checked, or loaded.
    adopting: Option<PathBuf>,
    file: Option<CustomSttModelInfo>,
    engine: Anchor,
    unload: Anchor,
    speed: SpeedTest,
    _shown: Rc<()>,
}

impl TranscriptionPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        let models = models::models(cx);
        let search = kit::search_input(cx);
        cx.observe(&providers, |this: &mut Self, _, cx| this.read(cx))
            .detach();
        cx.observe(&models, |this: &mut Self, _, cx| this.read(cx))
            .detach();
        cx.subscribe(&providers, Self::heard).detach();
        cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let shown = providers.update(cx, |providers, cx| providers.show(cx));
        let mut page = Self {
            embedded: false,
            _shown: shown,
            providers,
            models,
            overlays: cx.new(|_| Overlays::default()),
            fallback: cx.new(|cx| ModelChoice::new(Picks::SpeechFallback, cx)),
            search,
            whose: For::Notes,
            filters: Filters::default(),
            focused: None,
            all: false,
            detail: None,
            entries: Vec::new(),
            languages: Vec::new(),
            used: HashMap::new(),
            found: None,
            finding: Task::ready(()),
            adopting: None,
            file: None,
            engine: Anchor::default(),
            unload: Anchor::default(),
            speed: SpeedTest::default(),
        };
        page.read(cx);
        page
    }

    pub fn embedded(self) -> Self {
        Self {
            embedded: true,
            ..self
        }
    }

    fn settings(&self, cx: &App) -> Rc<Settings> {
        self.providers.read(cx).settings(cx)
    }

    /// Puts together what there is to choose from.
    fn read(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings(cx);
        for whose in [For::Notes, For::Dictation, For::Annotate] {
            if let Some((provider, model)) = chosen_model(&settings, choice_of(whose)) {
                self.used.insert(provider, model);
            }
        }
        self.languages = spoken_codes(&settings);
        let (providers, models) = (self.providers.read(cx), self.models.read(cx));
        let ready = providers.loaded(cx) && models.loaded();
        let entries = Kind::Speech.providers().iter().filter_map(|provider| {
            let rows = self.rows(provider, &settings, providers, models);
            let shown = if provider.is_on_device() {
                !rows.is_empty()
            } else {
                reaches_speech(provider.id)
            };
            (ready && shown).then(|| Entry {
                provider,
                setup: providers.setup(Kind::Speech, provider),
                rows,
            })
        });
        self.entries = entries.collect();
        let chosen = speech_of(&settings, self.whose).0;
        if let Some((id, _)) = chosen
            && let Some(provider) = provider(Kind::Speech, &id)
        {
            self.providers.update(cx, |providers, cx| {
                providers.look(Kind::Speech, provider, cx);
            });
        }
        self.read_file(&settings, cx);
        cx.notify();
    }

    fn rows(
        &self,
        provider: &'static Provider,
        settings: &Settings,
        providers: &Providers,
        models: &Models,
    ) -> Vec<Row> {
        let row = |id: &str, here: bool| {
            let live = !only_recordings(provider.id, id);
            Row {
                name: speech_name(settings, provider.id, id, models),
                here,
                live,
                best: None,
                local: None,
                unknown: unknown_languages(settings, provider.id, id, live),
                id: id.to_owned(),
            }
        };
        if provider.id == "local_file" {
            // The file is the one of the notes.
            let shown = self.whose == For::Notes && anlg_local_stt_engine::runs_model_files();
            let path = settings.text("local_stt_model_path");
            return shown
                .then(|| row(LOCAL_FILE, !path.is_empty()))
                .into_iter()
                .collect();
        }
        if provider.is_on_device() {
            let catalog = models.catalog();
            let local = catalog
                .speech
                .iter()
                .filter(|entry| Model::Speech(entry.info.key.clone()).names().0 == provider.id);
            let mut rows: Vec<_> = local
                .map(|entry| {
                    let id = Model::Speech(entry.info.key.clone()).names().1;
                    Row {
                        local: Some(entry.clone()),
                        ..row(&id, entry.downloaded)
                    }
                })
                .collect();
            if provider.id == "gguf" {
                self.rank(&mut rows, models);
            } else {
                let needs: Vec<_> = rows
                    .iter()
                    .filter_map(|row| {
                        let info = &row.local.as_ref()?.info;
                        Some((&*row.id, info.recommended_memory_bytes))
                    })
                    .collect();
                let runtime = catalog.text_runtime.as_ref();
                let memory = runtime.map_or(0, |runtime| runtime.total_memory_bytes);
                let best = pick::for_memory(&needs, memory);
                for row in &mut rows {
                    if best.as_ref() == Some(&row.id) {
                        row.best = Some(Best::Memory);
                    }
                }
                rows.sort_by_key(|row| row.best.is_none());
            }
            return rows;
        }
        if provider.takes_any_model() {
            let used = self.used.get(provider.id).map_or("", String::as_str);
            return vec![row(used, true)];
        }
        if provider.models.is_empty() {
            let connection = providers.connection(Kind::Speech, provider.id);
            let listed = connection.and_then(|it| it.models.clone());
            let listed = listed.iter().flat_map(|models| models.iter());
            return listed.map(|model| row(&model.id, true)).collect();
        }
        provider.models.iter().map(|id| row(id, true)).collect()
    }

    fn known(&self, rows: &[Row]) -> Vec<pick::Known> {
        rows.iter()
            .filter_map(|row| Some(pick::Known::of(&row.local.as_ref()?.info)))
            .collect()
    }

    fn rank(&self, rows: &mut [Row], models: &Models) {
        let cpu = models.on_cpu();
        let ranking = pick::rank(&self.known(rows), &self.languages, cpu);
        for row in rows.iter_mut() {
            if ranking.recommended.as_ref() == Some(&row.id) {
                row.best = Some(if cpu { Best::Cpu } else { Best::Languages });
            }
        }
        rows.sort_by_key(|row| ranking.order.iter().position(|id| *id == row.id));
    }

    fn heard(&mut self, _: Entity<Providers>, event: &ProvidersEvent, cx: &mut Context<Self>) {
        let ProvidersEvent::Connected(Kind::Speech, id) = *event else {
            return;
        };
        let settings = self.settings(cx);
        if chosen_model(&settings, "current_stt").is_some_and(|(provider, _)| provider == id) {
            return;
        }
        let Some((provider, model)) = provider(Kind::Speech, id).zip(usual_model(id)) else {
            return;
        };
        if chosen_model(&settings, "current_stt").is_none() {
            // Nothing is in the way of the first one.
            choose_speech(id, model, For::Notes, cx);
            return;
        }
        let question = fill(
            tr("Set {providerName} as the current provider?"),
            "providerName",
            provider.name,
        );
        let text = format!("{}. {question}", tr("API key saved"));
        let run = Rc::new(move |_: &mut Window, cx: &mut App| {
            choose_speech(id, model, For::Notes, cx);
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.say(text.into(), Some((tr("Set as current"), run)), cx);
        });
    }

    fn choose(&mut self, provider: &str, model: &str, cx: &mut Context<Self>) {
        choose_speech(provider, model, self.whose, cx);
        self.models
            .update(cx, |models, cx| models.keep_choice(true, cx));
    }

    fn visible(&self, cx: &App) -> Vec<Entry> {
        let query = self.search.read(cx).buffer.text.trim().to_owned();
        let filters = &self.filters;
        let entries = self.entries.iter().filter_map(|entry| {
            let place = place_of(entry.provider);
            if filters.place.is_some_and(|wanted| wanted != place) {
                return None;
            }
            let named = kit::matches(&query, &[entry.provider.name, entry.provider.id]);
            let mut rows: Vec<_> = entry
                .rows
                .iter()
                .filter(|row| {
                    (named || kit::matches(&query, &[&row.id, &row.name]))
                        && filters.live.is_none_or(|live| live == row.live)
                        && (!filters.my_languages || row.unknown.is_none())
                        && (!filters.here || place == Place::Here && row.here)
                })
                .cloned()
                .collect();
            let size = |row: &Row| {
                let local = row.local.as_ref();
                local.and_then(|it| it.info.size_bytes).unwrap_or(u64::MAX)
            };
            match filters.sort {
                Sort::Best => {}
                Sort::Name => rows.sort_by_key(|row| row.name.to_lowercase()),
                Sort::Size => rows.sort_by_key(|row| (size(row), row.name.to_lowercase())),
            }
            let unfiltered = filters.live.is_none() && !filters.my_languages && !filters.here;
            let empty = named && entry.rows.is_empty() && unfiltered;
            (!rows.is_empty() || empty).then(|| Entry {
                rows,
                ..entry.clone()
            })
        });
        entries.collect()
    }

    fn is_filtering(&self, cx: &App) -> bool {
        !self.search.read(cx).buffer.text.trim().is_empty()
            || Filters {
                sort: Sort::Best,
                ..self.filters.clone()
            } != Filters::default()
    }

    /// Something records or transcribes, which uses the models.
    fn is_busy(&self, cx: &App) -> bool {
        recorder(cx).read(cx).phase() != recorder::Phase::Idle
            || transcriber(cx).read(cx).is_working()
    }

    fn provider_row(
        &self,
        entry: &Entry,
        in_use: Option<&str>,
        focused: Option<&str>,
        settings: &Settings,
    ) -> ProviderRow {
        let provider = entry.provider;
        // Not the ones that are filtered out.
        let whole = self.entries.iter().find(|it| it.provider.id == provider.id);
        let rows = whole.map_or(&*entry.rows, |whole| &whole.rows);
        let count = rows.len();
        let models = || {
            plural(
                tr("{modelCount, plural, one {# model} other {# models}}"),
                count,
            )
        };
        let about = match (entry.setup, provider.id) {
            (Setup::Checking, _) => tr("Checking…"),
            (Setup::Rejected, _) => tr("Key rejected"),
            (Setup::Unsure, _) => tr("Not verified"),
            (Setup::Missing { address, key }, _) => missing(address, key),
            (_, "apple_speech") => tr("Built into macOS"),
            (_, "local_file") => match rows.first() {
                Some(row) if !settings.text("local_stt_model_path").is_empty() => row.name.clone(),
                _ => tr("A .bin or .gguf file from your disk"),
            },
            (_, "soniqo" | "gguf") => {
                let here = rows.iter().filter(|row| row.here).count().to_string();
                let text = tr(
                    "{modelCount, plural, one {# model} other {# models}} · {downloadedCount} downloaded",
                );
                let after = text.rsplit_once("}} ").map_or("", |(_, after)| after);
                let after = fill(after.to_owned().into(), "downloadedCount", &here);
                format!("{} {after}", plural(text.clone(), count)).into()
            }
            _ if provider.takes_any_model() => tr("Uses the model ID you enter"),
            _ => models(),
        };
        let (light, label) = match entry.setup {
            Setup::Ready | Setup::Unsure if in_use == Some(provider.id) => (Light::InUse, None),
            Setup::Ready | Setup::Unsure => (
                Light::Connected,
                Some(if place_of(provider) == Place::Here {
                    tr("Available")
                } else if is_checked_later(Kind::Speech, provider.id) {
                    tr("Saved")
                } else {
                    tr("Connected")
                }),
            ),
            Setup::Checking => (Light::Checking, None),
            Setup::Rejected => (Light::Failed, None),
            Setup::Stopped | Setup::Missing { .. } => (Light::Off, None),
        };
        ProviderRow {
            provider,
            about,
            light,
            label,
            focused: focused == Some(provider.id),
        }
    }

    fn cards(&self, settings: &Settings, window: &Window, cx: &mut Context<Self>) -> Div {
        let models = self.models.read(cx);
        let functions = [
            (For::Notes, "for-notes", tr("Notes and meetings")),
            (For::Dictation, "for-dictation", tr("Dictation")),
            (For::Annotate, "for-annotate", tr("Show")),
        ];
        let (chosen, own) = speech_of(settings, self.whose);
        let differs = functions
            .iter()
            .any(|(whose, ..)| speech_of(settings, *whose).0 != chosen);
        let active = functions.iter().find(|(whose, ..)| *whose == self.whose);
        let label = active
            .map(|(_, _, label)| label.clone())
            .unwrap_or_default();
        let cards: Vec<_> = functions
            .into_iter()
            .map(|(whose, id, label)| {
                let (used, own) = speech_of(settings, whose);
                let from = used
                    .as_ref()
                    .and_then(|used| provider(Kind::Speech, &used.0));
                let card = Card {
                    id,
                    label,
                    art: from.map(|provider| provider.art),
                    model: used.map(|used| speech_name(settings, &used.0, &used.1, models)),
                    of: from.map(|provider| {
                        if own {
                            provider.name.into()
                        } else {
                            tr("same as notes")
                        }
                    }),
                    on: whose == self.whose,
                };
                (whose, card)
            })
            .collect();
        let cards = cards.into_iter().map(|(whose, card)| {
            kit::card(card, window).on_click(cx.listener(move |this, _, _, cx| {
                this.whose = whose;
                this.focused = None;
                this.read(cx);
            }))
        });
        let cards: Vec<_> = cards.collect();
        let everywhere = chosen.filter(|_| differs).map(|(provider, model)| {
            let label = fill(tr("Use the {label} model everywhere"), "label", &label);
            kit::quiet_button("use-everywhere", label, None, window).on_click(cx.listener(
                move |_, _, _, cx| {
                    let of = ["current_stt", "dictation_stt", "annotate_stt"];
                    let values = [(&*provider, &*model), ("", ""), ("", "")];
                    let settings = of.into_iter().zip(values).flat_map(|(of, value)| {
                        [
                            (format!("{of}_provider"), json!(value.0)),
                            (format!("{of}_model"), json!(value.1)),
                        ]
                    });
                    save(settings.collect(), cx);
                },
            ))
        });
        let whose = self.whose;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(kit::section(
                tr("In use. Click a function and choose its model below."),
                everywhere.map(IntoElement::into_any_element),
                window,
            ))
            .child(div().flex().flex_wrap().gap_2().children(cards))
            .when(own && whose != For::Notes, |view| {
                view.child(
                    div().flex().child(
                        kit::quiet_button(
                            "same-as-notes",
                            tr("Use the same model as notes"),
                            None,
                            window,
                        )
                        .on_click(move |_, _, cx| choose_speech("", "", whose, cx)),
                    ),
                )
            })
    }

    fn health(&self, chosen: Option<&(String, String)>, settings: &Settings, cx: &App) -> Health {
        let Some((id, model)) = chosen else {
            return Health::Info(tr("Choose a transcription model to start listening."));
        };
        let Some(provider) = provider(Kind::Speech, id) else {
            return Health::Bad(tr("Selected model is no longer available."));
        };
        if id == "local_file" {
            return if settings.text("local_stt_model_path").is_empty() {
                Health::Bad(tr("Choose a local transcription model file."))
            } else {
                Health::Good(tr("Ready"))
            };
        }
        if provider.is_on_device() {
            let models = self.models.read(cx);
            let local: Option<LocalModel> = serde_json::from_value(json!(model)).ok();
            let local = local.map(Model::Speech);
            let offered = self.entries.iter().any(|entry| {
                entry.provider.id == id && entry.rows.iter().any(|row| row.id == *model)
            });
            return match local {
                _ if !models.loaded() => Health::Asking(tr("Checking…")),
                Some(local) if models.is_here(&local) => Health::Good(tr("Ready")),
                Some(_) if offered => Health::Bad(tr("Selected model is not downloaded.")),
                _ => Health::Bad(tr("Selected model is no longer available.")),
            };
        }
        match self.providers.read(cx).setup(Kind::Speech, provider) {
            Setup::Ready if is_checked_later(Kind::Speech, id) => {
                Health::Info(tr("Credentials will be checked when transcription starts."))
            }
            Setup::Ready => Health::Good(tr("Ready")),
            Setup::Unsure => Health::Info(tr("Not verified")),
            Setup::Checking => Health::Asking(tr("Checking the connection…")),
            Setup::Rejected => Health::Bad(tr("Key rejected")),
            Setup::Stopped | Setup::Missing { .. } => Health::Bad(tr("Provider not configured.")),
        }
    }

    fn in_use(&self, settings: &Settings, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let chosen = speech_of(settings, self.whose).0;
        let health = self.health(chosen.as_ref(), settings, cx);
        let failed = matches!(health, Health::Bad(_));
        let models = self.models.read(cx);
        let live = chosen
            .as_ref()
            .map(|(id, model)| !only_recordings(id, model));
        let warning = chosen.as_ref().filter(|_| !failed).and_then(|(id, model)| {
            let live = live.unwrap_or_default();
            let unknown = unknown_languages(settings, id, model, live)?;
            let name = speech_name(settings, id, model, models);
            let text = if unknown.is_empty() {
                tr("{model} can't transcribe all selected languages together. Try another model or use fewer spoken languages.")
            } else {
                fill(
                    tr("{model} can't transcribe {0}. Try another model or change your spoken languages."),
                    "0",
                    &kit::language_list(&unknown),
                )
            };
            Some(fill(text, "model", &name))
        });
        let coming = self.entries.iter().flat_map(|entry| &entry.rows).find_map(|row| {
            let model = Model::Speech(row.local.as_ref()?.info.key.clone());
            if !models.is_wanted(&model, self.whose) {
                return None;
            }
            let done = models.progress(&model)?;
            let text = if done == 0 {
                tr("Switching to {pendingLabel} when its download finishes.")
            } else {
                fill(
                    tr("Switching to {pendingLabel} when its download finishes ({pendingPercent})."),
                    "pendingPercent",
                    &format!("{done}%"),
                )
            };
            Some(fill(text, "pendingLabel", &row.name))
        });
        let languages = if self.languages.is_empty() {
            tr("No spoken languages set")
        } else {
            kit::language_list(&self.languages).into()
        };
        let old = chosen
            .as_ref()
            .is_some_and(|(id, model)| OLD.contains(&(&**id, &**model)));
        kit::in_use_bar(window)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_5()
                    .gap_y_3()
                    .children(live.map(|live| {
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(kit::mode_tag("mode-in-use", live, window))
                            .when(old, |view| {
                                view.child(kit::tag(tr("Deprecated"), false, window))
                            })
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(colors.text_muted)
                            .child(icon("GlobeIcon", px(14.), colors.icon_muted))
                            .child(languages),
                    )
                    .child(kit::health(health, window)),
            )
            .children(coming.map(|text| kit::notice(text, None, window)))
            .children(warning.map(|text| kit::notice(text, None, window)))
    }

    fn run_options(&self, settings: &Settings, window: &Window, cx: &mut Context<Self>) -> Div {
        let toggle = |setting: &'static str, title: SharedString, about: SharedString| {
            let on = settings.is_on(setting);
            let switch = kit::switch(setting, title.clone(), on, window)
                .on_click(move |_, _, cx| save(vec![(setting.into(), (!on).into())], cx));
            kit::setting_row(title, Some(about), false, switch, window)
        };
        let gguf = self.entries.iter().find(|it| it.provider.id == "gguf");
        let picks = gguf.map(|gguf| {
            let missing = settings
                .is_on("stt_auto_model_per_language")
                .then(|| self.missing_best(gguf, window, cx))
                .flatten();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(toggle(
                    "stt_auto_model_per_language",
                    tr("Best model for each language"),
                    tr("Switches to the most accurate downloaded model for the languages you speak, before you record or dictate. Choosing a model yourself turns this off."),
                ))
                .children(missing)
        });
        let here = speech_of(settings, self.whose)
            .0
            .and_then(|(id, _)| provider(Kind::Speech, &id))
            .is_some_and(|provider| provider.is_on_device());
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.fallback.clone())
            .children(picks)
            .when(here, |view| {
                let title = tr("Unload the model");
                let chosen = settings.text("local_model_unload");
                let label = unload_label(&chosen);
                let button = kit::select_button("unload", title.clone(), label, window)
                    .child(self.unload.track())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let items = UNLOADS.iter().map(|value| {
                            MenuItem::choice(
                                unload_label(value),
                                *value == chosen,
                                move |_, cx| {
                                    save(
                                        vec![("local_model_unload".into(), json!(value))],
                                        cx,
                                    );
                                },
                            )
                        });
                        let (items, place) = (items.collect(), this.unload.below());
                        this.overlays.update(cx, |overlays, cx| {
                            overlays.open_menu(items, place, window, cx);
                        });
                    }));
                view.child(kit::setting_row(
                    title,
                    Some(tr("Keeping it loaded makes the next transcription start sooner but holds on to memory.")),
                    true,
                    button,
                    window,
                ))
                .child(toggle(
                    "local_model_prewarm",
                    tr("Load the model when Librelog opens"),
                    tr("So the first dictation or meeting does not wait for it."),
                ))
                .child(toggle(
                    "local_stt_speed_test",
                    tr("Speed test"),
                    tr("Experimental. Times the downloaded models on your latest dictation and suggests the one that keeps up on this computer."),
                ))
            })
    }

    /// The best model for the languages, when it is not here to be chosen.
    fn missing_best(&self, gguf: &Entry, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let models = self.models.read(cx);
        let best = gguf.rows.iter().find(|row| row.best.is_some())?;
        let info = &best.local.as_ref()?.info;
        let model = Model::Speech(info.key.clone());
        if best.here || models.progress(&model).is_some() {
            return None;
        }
        let text = fill(
            fill(
                tr("{0} is the best one for {1}, but it isn't downloaded."),
                "1",
                &kit::language_list(&self.languages),
            ),
            "0",
            &best.name,
        );
        let label = match info.size_bytes {
            Some(bytes) => fill(tr("Download · {size}"), "size", &kit::size(bytes)),
            None => tr("Download"),
        };
        let whose = self.whose;
        let button = kit::small_button("download-best", label, window).on_click(cx.listener(
            move |this, _, _, cx| {
                let model = model.clone();
                this.models
                    .update(cx, |models, cx| models.download(model, whose, cx));
            },
        ));
        Some(kit::notice(text, Some(button.into_any_element()), window))
    }

    fn chips(&self, count: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let filters = &self.filters;
        let mut chips: Vec<AnyElement> = Vec::new();
        {
            let mut add = |id: &'static str,
                           label: SharedString,
                           on: bool,
                           change: Rc<dyn Fn(&mut Filters)>| {
                let chip = chip(id, label, on, window)
                    .debug_selector(|| id.into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        change(&mut this.filters);
                        cx.notify();
                    }));
                chips.push(chip.into_any_element());
            };
            for (id, label, place) in [
                ("filter-all", tr("All"), None),
                ("filter-here", tr("On this computer"), Some(Place::Here)),
                ("filter-cloud", tr("Cloud"), Some(Place::Cloud)),
                ("filter-own", tr("Self-hosted"), Some(Place::SelfHosted)),
            ] {
                let on = filters.place == place;
                add(id, label, on, Rc::new(move |it| it.place = place));
            }
            for (id, label, live) in [
                ("filter-live", tr("Live"), true),
                ("filter-after", tr("After recording"), false),
            ] {
                let on = filters.live == Some(live);
                let next = (!on).then_some(live);
                add(id, label, on, Rc::new(move |it| it.live = next));
            }
            add(
                "filter-downloaded",
                tr("Downloaded only"),
                filters.here,
                Rc::new(|it| it.here = !it.here),
            );
            for (id, label, sort) in [
                ("sort-best", tr("Recommended"), Sort::Best),
                ("sort-name", tr("Name"), Sort::Name),
                ("sort-size", tr("Size"), Sort::Size),
            ] {
                let on = filters.sort == sort;
                add(id, label, on, Rc::new(move |it| it.sort = sort));
            }
            if !self.languages.is_empty() {
                let list = kit::language_list(&self.languages);
                add(
                    "filter-languages",
                    fill(tr("Transcribes {0}"), "0", &list),
                    filters.my_languages,
                    Rc::new(|it| it.my_languages = !it.my_languages),
                );
            }
        }
        let mut row = div().flex().flex_wrap().items_center().gap_2();
        for (at, chip) in chips.into_iter().enumerate() {
            if matches!(at, 4 | 6 | 7 | 10) {
                row = row.child(kit::divider(window));
            }
            row = row.child(chip);
        }
        row.child(div().flex_1()).child(kit::faint(
            plural(
                tr("{visibleModelCount, plural, one {# model} other {# models}}"),
                count,
            ),
            window,
        ))
    }

    /// Has the fields of the provider that is shown.
    fn show_detail(
        &mut self,
        provider: &'static Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .detail
            .as_ref()
            .is_some_and(|detail| detail.provider == provider.id)
        {
            return;
        }
        let connection = (!provider.is_on_device())
            .then(|| cx.new(|cx| ConnectionForm::new(Kind::Speech, provider, cx)));
        let mut typed = Vec::new();
        let takes_model = provider.takes_any_model() || provider.id == "litellm";
        let model = takes_model.then(|| {
            let used = self.used.get(provider.id).cloned().unwrap_or_default();
            let input = cx.new(|cx| {
                let hint = tr("Enter a model identifier");
                let mut input = TextInput::new(hint, cx)
                    .inline()
                    .text_size(TEXT)
                    .label(tr("Model ID"));
                input.set_text(used, cx);
                input
            });
            typed.push(cx.subscribe(&input, move |this, _, event, cx| {
                if matches!(event, InputEvent::Submitted) {
                    this.use_typed(provider, cx);
                }
            }));
            let focus = input.focus_handle(cx);
            typed.push(cx.on_blur(&focus, window, move |this, _, cx| {
                this.use_typed(provider, cx);
            }));
            input
        });
        self.detail = Some(Detail {
            provider: provider.id,
            connection,
            model,
            _typed: typed,
        });
        if matches!(provider.id, "gguf" | "local_file") {
            self.find(cx);
        }
    }

    fn use_typed(&mut self, provider: &'static Provider, cx: &mut Context<Self>) {
        let ready = self
            .providers
            .read(cx)
            .setup(Kind::Speech, provider)
            .is_usable();
        let typed = self.detail.as_ref().and_then(|detail| {
            let text = &detail.model.as_ref()?.read(cx).buffer.text;
            Some(text.trim().to_owned())
        });
        let Some(typed) = typed.filter(|typed| ready && !typed.is_empty()) else {
            return;
        };
        let chosen = speech_of(&self.settings(cx), self.whose).0;
        if chosen.is_none_or(|chosen| chosen != (provider.id.to_owned(), typed.clone())) {
            self.choose(provider.id, &typed, cx);
        }
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        if self.found.is_some() {
            return;
        }
        self.found = Some(Vec::new());
        let Some(computer) = self.models.read(cx).computer() else {
            return;
        };
        let found = computer.found();
        self.finding = cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                this.found = Some(found);
                cx.notify();
            });
        });
    }

    fn render_detail(
        &self,
        entry: &Entry,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider = entry.provider;
        let chosen = speech_of(settings, self.whose).0;
        let chosen = chosen.filter(|chosen| chosen.0 == provider.id);
        let chosen = chosen.as_ref().map(|chosen| &*chosen.1);
        let detail = self.detail.as_ref();
        let usable = entry.setup.is_usable();
        let runs_files = matches!(provider.id, "gguf" | "local_file");
        let connection = detail.and_then(|detail| detail.connection.clone());
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(kit::detail_header(provider, window))
            .children(connection.map(|form| {
                kit::section(tr("Connection"), None, window).child(form)
            }))
            .when(provider.id == "gguf" && usable, |view| {
                view.children(self.render_compare(entry, chosen, window))
            })
            .child(self.render_models(entry, chosen, settings, window, cx))
            .when(runs_files, |view| {
                view.children(self.render_found(provider, window, cx))
                    .children(self.render_engine(settings, window, cx))
            })
            .when(
                provider.id == "gguf" && usable && settings.is_on("local_stt_speed_test"),
                |view| view.child(self.render_speed(entry, chosen, window, cx)),
            )
            .when(usable, |view| {
                view.child(kit::faint(
                    tr("Live shows text while the meeting happens. After recording transcribes once the recording ends."),
                    window,
                ))
            })
    }

    fn render_models(
        &self,
        entry: &Entry,
        chosen: Option<&str>,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider = entry.provider;
        let usable = entry.setup.is_usable();
        let title = tr("Models");
        let view = kit::section(title.clone(), None, window).when(!usable, |view| {
            view.child(kit::small(
                if entry.setup == Setup::Checking {
                    tr("Checking the connection…")
                } else {
                    tr("Finish the connection above to use these models.")
                },
                window,
            ))
        });
        if provider.id == "local_file" {
            return view.child(self.render_file(entry, chosen, settings, window, cx));
        }
        let typed = self.detail.as_ref().and_then(|detail| detail.model.clone());
        let list = model_list(title);
        let rows: Vec<_> = if provider.takes_any_model() {
            Vec::new()
        } else {
            let rows = entry.rows.iter();
            rows.map(|row| self.render_row(provider, row, chosen, usable, window, cx))
                .collect()
        };
        let connection = self
            .providers
            .read(cx)
            .connection(Kind::Speech, provider.id);
        let problem = connection.and_then(|it| it.list_problem.clone());
        let nothing = provider.id == "litellm"
            && usable
            && problem.is_none()
            && connection
                .is_some_and(|it| it.models.as_ref().is_some_and(|models| models.is_empty()));
        let imprecise = entry.rows.iter().any(|row| {
            let info = row.local.as_ref().map(|local| &local.info);
            info.and_then(|info| info.timestamps.as_ref())
                .is_some_and(|timing| !matches!(timing, TimestampGranularity::Word))
        });
        view.when(!rows.is_empty(), |view| view.child(list.children(rows)))
            .children(problem.map(|why| {
                kit::trouble(
                    "list-problem",
                    fill(tr("Couldn’t load the model list: {0}"), "0", &why),
                    window,
                )
            }))
            .when(nothing, |view| {
                view.child(kit::small(
                    tr("The proxy listed no transcription models. Set their mode to audio_transcription, or enter a model ID."),
                    window,
                ))
            })
            .children(typed.filter(|_| usable).map(|input| {
                let named = &input.read(cx).buffer.text;
                let current = chosen.is_some_and(|chosen| chosen == named.trim());
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(kit::small(tr("Model ID"), window).text_color(theme(window).text_base))
                    .child(field(input.clone(), None, window))
                    .child(kit::faint(
                        if current {
                            tr("In use. Changes apply when you press Enter or leave the field.")
                        } else {
                            tr("Press Enter to use this model ID.")
                        },
                        window,
                    ))
            }))
            .when(imprecise, |view| {
                view.child(kit::faint(
                    tr("Models without word timing make speaker separation after meetings less precise."),
                    window,
                ))
            })
    }

    fn render_row(
        &self,
        provider: &'static Provider,
        row: &Row,
        chosen: Option<&str>,
        usable: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = |part: &str| SharedString::from(format!("{part}-{}", row.id));
        let mut tags = vec![kit::mode_tag(id("mode"), row.live, window).into_any_element()];
        if OLD.contains(&(provider.id, &*row.id)) {
            tags.push(kit::tag(tr("Deprecated"), false, window).into_any_element());
        }
        tags.extend(row.best.map(|best| {
            match best {
                Best::Memory => kit::tag(tr("Best for this Mac"), true, window).into_any_element(),
                Best::Languages => {
                    kit::tag(tr("Best for your languages"), true, window).into_any_element()
                }
                Best::Cpu => kit::hinted(
                    kit::tag(tr("Fast without a GPU"), true, window),
                    id("best"),
                    tr("This computer transcribes on its CPU, so a lighter model keeps up better."),
                )
                .into_any_element(),
            }
        }));
        let info = row.local.as_ref().map(|local| local.info.clone());
        let model = info.as_ref().map(|info| Model::Speech(info.key.clone()));
        let mut details: Vec<AnyElement> = Vec::new();
        let facts = info.as_ref().filter(|info| !info.languages.is_empty());
        if let Some(info) = facts {
            details.push(self.facts(info, row, window).into_any_element());
        }
        if facts.is_none() || row.unknown.is_some() {
            details.extend(
                self.language_line(row, window)
                    .map(IntoElement::into_any_element),
            );
        }
        let models = self.models.read(cx);
        if model.as_ref().is_some_and(|model| {
            models.progress(model).is_some() && models.is_wanted(model, self.whose)
        }) {
            details.push(
                kit::small(
                    tr("Librelog switches to this model when the download finishes."),
                    window,
                )
                .into_any_element(),
            );
        }
        let aside = row.local.as_ref().map(|local| {
            self.render_actions(local, &row.name, chosen == Some(&*row.id), window, cx)
        });
        let footer = info.as_ref().and_then(|info| {
            let license = info.license.as_ref()?;
            Some(
                kit::license(
                    &row.id,
                    &license.name,
                    &license.url,
                    info.source_url.as_deref(),
                    license.attribution.as_deref(),
                    window,
                )
                .into_any_element(),
            )
        });
        let card = ModelCard {
            id: id("model"),
            name: row.name.clone(),
            chosen: chosen == Some(&*row.id),
            enabled: usable && row.here,
            compact: false,
            tags,
            about: info
                .filter(|info| !info.description.is_empty())
                .map(|info| info.description.clone().into()),
            details,
        };
        let model = row.id.clone();
        let choose = cx.listener(move |this, _, _, cx| this.choose(provider.id, &model, cx));
        kit::model_card(card, aside, footer, choose, window)
    }

    fn facts(&self, info: &anlg_local_stt_engine::SttModelInfo, row: &Row, window: &Window) -> Div {
        let colors = theme(window);
        let covered = !self.languages.is_empty() && row.unknown.is_none();
        let mut facts = vec![if info.languages.iter().any(|code| code == "*") {
            tr("Multilingual")
        } else {
            plural(
                tr("{0, plural, one {# language} other {# languages}}"),
                info.languages.len(),
            )
        }];
        facts.extend(info.timestamps.as_ref().map(|timing| match timing {
            TimestampGranularity::Word => tr("Word timing"),
            TimestampGranularity::Segment => tr("Segment timing"),
            _ => tr("No timing"),
        }));
        if info.lighter {
            facts.push(tr("Lighter version for this computer"));
        }
        let facts = facts.join(" · ");
        kit::small("", window)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .when(covered, |view| {
                view.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_weight(MEDIUM)
                        .text_color(colors.text_base)
                        .child(icon("CheckIcon", px(14.), colors.icon_base))
                        .child(kit::language_list(&self.languages)),
                )
                .child("·")
            })
            .child(facts)
    }

    fn language_line(&self, row: &Row, window: &Window) -> Option<Div> {
        let colors = theme(window);
        if self.languages.is_empty() || row.id.is_empty() {
            return None;
        }
        let (name, text) = match &row.unknown {
            None => (
                "CheckIcon",
                fill(
                    tr("Transcribes {0}"),
                    "0",
                    &kit::language_list(&self.languages),
                ),
            ),
            Some(unknown) if unknown.is_empty() => (
                "TriangleAlertIcon",
                tr("Can’t transcribe all your languages together."),
            ),
            // It only has the languages that were added to the system.
            Some(unknown) if row.id == "apple-speech" => (
                "TriangleAlertIcon",
                fill(
                    tr("Add {0} in System Settings › General › Language & Region to use it."),
                    "0",
                    &kit::language_list(unknown),
                ),
            ),
            Some(unknown) => (
                "TriangleAlertIcon",
                fill(
                    tr("Can’t transcribe {0}."),
                    "0",
                    &kit::language_list(unknown),
                ),
            ),
        };
        Some(
            kit::small("", window)
                .flex()
                .items_start()
                .gap(px(6.))
                .when(row.unknown.is_none(), |view| {
                    view.text_color(colors.text_base)
                })
                .child(icon(name, px(14.), colors.icon_muted).mt(px(1.)))
                .child(div().min_w_0().child(text)),
        )
    }

    fn render_actions(
        &self,
        entry: &SpeechEntry,
        label: &SharedString,
        chosen: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let whose = self.whose;
        let busy = chosen && self.is_busy(cx);
        actions(
            Offered {
                model: Model::Speech(entry.info.key.clone()),
                label: label.clone(),
                bytes: entry.info.size_bytes,
                here: entry.downloaded,
                // The one of macOS, and the ones that Soniqo keeps itself.
                fixed: entry.shared || !matches!(entry.info.key, LocalModel::Gguf(_)),
                shared: entry.shared,
                busy,
                fits: true,
                about_delete: tr(
                    "The model files are removed from this computer. You can download them again later.",
                ),
            },
            whose,
            &self.models,
            &self.overlays,
            window,
            cx,
        )
    }

    /// Looks at the file that was chosen.
    fn read_file(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        let path = settings.text("local_stt_model_path");
        if self.file.as_ref().map_or("", |file| &file.path) == path {
            return;
        }
        self.file = None;
        let Some(computer) = self.models.read(cx).computer().filter(|_| !path.is_empty()) else {
            return;
        };
        let read = computer.inspect(path.clone().into());
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(file) = read
                    && this.settings(cx).text("local_stt_model_path") == path
                {
                    // As the settings have it, to know which one was read.
                    this.file = Some(CustomSttModelInfo { path, ..file });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Asks for a file that has a model.
    fn ask_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let file = match chosen.await {
                Ok(Ok(files)) => files.and_then(|files| files.into_iter().next()),
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask for a model");
                    None
                }
                Err(_) => None,
            };
            if let Some(file) = file {
                let _ = this.update(cx, |this, cx| {
                    this.use_file(file, tr("Could not use the selected model"), cx);
                });
            }
        })
        .detach();
    }

    fn use_file(&mut self, file: PathBuf, failed: SharedString, cx: &mut Context<Self>) {
        let Some(computer) = self.models.read(cx).computer() else {
            return;
        };
        self.adopting = Some(file.clone());
        cx.notify();
        let read = computer.inspect(file);
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                this.adopting = None;
                match read {
                    Ok(file) => {
                        save(
                            vec![
                                ("current_stt_provider".into(), "local_file".into()),
                                ("current_stt_model".into(), LOCAL_FILE.into()),
                                ("local_stt_model_path".into(), file.path.into()),
                            ],
                            cx,
                        );
                    }
                    Err(why) => this.say_failed(&failed, &why, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn say_failed(&self, what: &str, why: &str, cx: &mut Context<Self>) {
        let text = format!("{what}: {why}");
        self.overlays
            .update(cx, |overlays, cx| overlays.say_failed(text.into(), cx));
    }

    fn render_file(
        &self,
        entry: &Entry,
        chosen: Option<&str>,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let row = entry.rows.first().filter(|row| row.here);
        let facts = self.file.as_ref().map(|file| {
            format!(
                "{} · {} · {}",
                kit::size(file.size_bytes).trim_start_matches('~'),
                format_name(&file.format),
                tr("After recording")
            )
        });
        let has_file = !settings.text("local_stt_model_path").is_empty();
        let name = match (&self.adopting, row) {
            (Some(_), _) => tr("Loading…"),
            (None, Some(row)) => row.name.clone(),
            (None, None) => tr("Choose a .bin or .gguf model"),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(row.map(|row| self.render_row(entry.provider, row, chosen, true, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        text_button("choose-file", name, window)
                            .justify_start()
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(|this, _, window, cx| this.ask_file(window, cx)))
                            .children(
                                facts.map(|facts| kit::small(facts, window).ml_2().flex_shrink_0()),
                            ),
                    )
                    .when(has_file, |view| {
                        view.child(
                            icon_button("clear-file", tr("Clear selected model"), "XIcon", window)
                                .text_color(colors.text_muted)
                                .on_click(|_, _, cx| {
                                    save(vec![("local_stt_model_path".into(), "".into())], cx);
                                }),
                        )
                    }),
            )
    }

    fn render_found(
        &self,
        provider: &Provider,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let known = provider.id == "gguf";
        let found: Vec<_> = self
            .found
            .iter()
            .flatten()
            .filter(|file| file.model.is_some() == known)
            .cloned()
            .collect();
        if found.is_empty() || !known && self.whose != For::Notes {
            return None;
        }
        let rows = found.into_iter().enumerate().map(|(at, file)| {
            let models = self.models.read(cx);
            let model = file.model.map(gguf);
            let name = model.as_ref().map_or_else(
                || file.file_name.clone().into(),
                |model| models.display_name(model),
            );
            let here = model.as_ref().is_some_and(|model| models.is_here(model));
            let facts = format!(
                "{} · {} · {}",
                file.repository,
                kit::size(file.size_bytes),
                format_name(&file.format)
            );
            let adopting = self.adopting.as_deref() == Some(file.path.as_ref());
            let action = if here {
                kit::small(tr("Already downloaded"), window).into_any_element()
            } else if adopting {
                let text = if known {
                    tr("Checking…")
                } else {
                    tr("Loading…")
                };
                kit::status(("adopting", at), text, window).into_any_element()
            } else {
                let label = if known {
                    tr("Use without downloading")
                } else {
                    tr("Use this file")
                };
                kit::small_button(("use-found", at), label, window)
                    .on_click(cx.listener(move |this, _, _, cx| this.adopt(file.clone(), cx)))
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().min_w_0().truncate().child(name))
                                .when(!known, |view| {
                                    view.child(kit::hinted(
                                        kit::tag(tr("Not verified"), false, window),
                                        ("not-verified", at),
                                        tr("Librelog has no checksum for this file."),
                                    ))
                                }),
                        )
                        .child(kit::figures(facts.into(), window).truncate()),
                )
                .child(action)
        });
        let rows: Vec<_> = rows.collect();
        Some(
            kit::section(tr("Found on this computer"), None, window)
                .children(rows)
                .child(kit::faint(
                    if known {
                        tr("From the Hugging Face cache. Librelog checks each file against the one it downloads before adding it to its models, so nothing is downloaded again.")
                    } else {
                        tr("From the Hugging Face cache. Librelog uses these files where they are and cannot check them; use only files you trust.")
                    },
                    window,
                )),
        )
    }

    /// Uses a file that another program downloaded.
    fn adopt(&mut self, file: FoundSttModel, cx: &mut Context<Self>) {
        let failed = tr("Could not use the model file");
        let Some(model) = file.model else {
            return self.use_file(file.path.into(), failed, cx);
        };
        let Some(computer) = self.models.read(cx).computer() else {
            return;
        };
        self.adopting = Some(file.path.clone().into());
        cx.notify();
        let adopted = computer.adopt(file);
        cx.spawn(async move |this, cx| {
            let adopted = adopted.await;
            let _ = this.update(cx, |this, cx| {
                this.adopting = None;
                match adopted {
                    Ok(()) => {
                        this.models.update(cx, |models, cx| models.reload(cx));
                        let (provider, name) = gguf(model).names();
                        this.choose(provider, &name, cx);
                    }
                    Err(why) => this.say_failed(&failed, &why, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the models run on, where there is a choice.
    fn render_engine(
        &self,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let catalog = self.models.read(cx).catalog();
        let gpus: Vec<_> = catalog
            .devices
            .iter()
            .filter(|device| device.kind == SttDeviceKind::Gpu)
            .collect();
        if gpus.is_empty() {
            return None;
        }
        let several = gpus.len() > 1;
        let mut options = vec![
            ("auto".to_owned(), tr("Auto")),
            (
                "gpu".to_owned(),
                if several { tr("Best GPU") } else { tr("GPU") },
            ),
        ];
        if several {
            let named = gpus.iter();
            options.extend(named.map(|gpu| (format!("gpu:{}", gpu.id), gpu.name.clone().into())));
        }
        options.push(("cpu".to_owned(), tr("CPU")));
        let chosen = settings.text("local_stt_device");
        // One that is gone stands for the best of the others.
        let missing = if chosen.starts_with("gpu:") {
            "gpu"
        } else {
            "auto"
        };
        let (chosen, label) = options
            .iter()
            .find(|(value, _)| *value == chosen)
            .or_else(|| options.iter().find(|(value, _)| value == missing))
            .cloned()?;
        let failed = (chosen == "auto")
            .then(|| gpus.iter().find(|gpu| gpu.failed))
            .flatten()
            .map(|gpu| gpu.name.clone());
        let title = tr("Speech engine");
        let button = kit::select_button("speech-engine", title.clone(), label, window)
            .child(self.engine.track())
            .on_click(cx.listener(move |this, _, window, cx| {
                let items = options.iter().map(|(value, label)| {
                    let next = value.clone();
                    MenuItem::choice(label.clone(), *value == chosen, move |_, cx| {
                        save(vec![("local_stt_device".into(), json!(next))], cx);
                    })
                });
                let (items, place) = (items.collect(), this.engine.below());
                this.overlays.update(cx, |overlays, cx| {
                    overlays.open_menu(items, place, window, cx);
                });
            }));
        let devices = catalog.devices.iter().map(|device| {
            let mut text = format!("{} · {}", device.name, device.backend);
            if device.failed {
                text = format!("{text} · {}", tr("set aside after a failure"));
            }
            kit::faint(text, window)
        });
        Some(
            kit::section(title, None, window)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(if several { 224. } else { 112. }))
                                .child(button),
                        )
                        .child(
                            kit::small(
                                tr("Auto uses a GPU that works and falls back to the CPU. Changes apply the next time the model loads."),
                                window,
                            )
                            .min_w(px(160.))
                            .flex_1(),
                        ),
                )
                .child(div().flex().flex_col().children(devices))
                .children(failed.map(|name| {
                    let text = tr("Auto uses the CPU because {setAsideName} stopped responding.");
                    kit::notice(
                        fill(text, "setAsideName", &name),
                        Some(
                            kit::small_button("try-gpu", tr("Try GPU again"), window)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.models
                                        .update(cx, |models, cx| models.try_gpus_again(cx));
                                }))
                                .into_any_element(),
                        ),
                        window,
                    )
                })),
        )
    }
}

/// The models to choose one of.
pub(super) fn model_list(label: SharedString) -> Stateful<Div> {
    div()
        .id("model-list")
        .a11y_group(gpui::Role::RadioGroup, label)
        .flex()
        .flex_col()
        .gap(px(6.))
}

fn gguf(model: GgufModel) -> Model {
    Model::Speech(LocalModel::Gguf(model))
}

fn format_name(format: &CustomSttModelFormat) -> &'static str {
    match format {
        CustomSttModelFormat::Ggml => "GGML",
        CustomSttModelFormat::Gguf => "GGUF",
    }
}

pub(super) fn missing(address: bool, key: bool) -> SharedString {
    match (address, key) {
        (true, true) => tr("Needs an address and a key"),
        (true, false) => tr("Needs a server address"),
        _ => tr("No key"),
    }
}

const UNLOADS: &[&str] = &["immediately", "1m", "5m", "15m", "60m", "never"];

fn unload_label(value: &str) -> SharedString {
    match value {
        "immediately" => tr("Right after each use"),
        "1m" => tr("After 1 minute idle"),
        "15m" => tr("After 15 minutes idle"),
        "60m" => tr("After 1 hour idle"),
        "never" => tr("Never"),
        _ => tr("After 5 minutes idle"),
    }
}

/// A model of this computer, for the buttons beside it.
pub(super) struct Offered {
    pub model: Model,
    pub label: SharedString,
    pub bytes: Option<u64>,
    pub here: bool,
    /// This app doesn't delete it.
    pub fixed: bool,
    pub shared: bool,
    /// Something uses it now.
    pub busy: bool,
    pub fits: bool,
    pub about_delete: SharedString,
}

/// What can be done with a model: download it, stop that, or delete it.
pub(super) fn actions<T: 'static>(
    of: Offered,
    whose: For,
    models: &Entity<Models>,
    overlays: &Entity<Overlays>,
    window: &Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let name = of.model.names().1;
    let id = |part: &str| SharedString::from(format!("{part}-{name}"));
    let known = models.read(cx);
    let failure = known.failure(&of.model).cloned();
    let progress = known.progress(&of.model);
    let size = of.bytes.map(kit::size);
    let failure_line = failure.clone().map(|why| {
        kit::trouble(id("failure"), why, window)
            .max_w(px(192.))
            .into_any_element()
    });
    let column = div().flex().flex_col().items_end().gap_2();
    if let Some(done) = progress {
        let (models, model) = (models.clone(), of.model.clone());
        let fetching = Fetching {
            label: fill(tr("Downloading {label}"), "label", &of.label),
            done,
        };
        return column
            .child(kit::fetching(id("progress"), fetching, window))
            .child(
                kit::quiet_button(id("cancel"), tr("Cancel download"), None, window).on_click(
                    move |_, _, cx| {
                        models.update(cx, |models, cx| models.cancel(model.clone(), cx));
                    },
                ),
            )
            .into_any_element();
    }
    if !of.here {
        let (models, model) = (models.clone(), of.model.clone());
        let label = if failure.is_some() {
            tr("Resume download")
        } else {
            tr("Download")
        };
        let button = kit::small_button(id("download"), label, window).aria_label(fill(
            tr("Download {label}"),
            "label",
            &of.label,
        ));
        return column
            .children(size.map(|size| kit::figures(size.into(), window)))
            .child(if of.fits {
                button.on_click(move |_, _, cx| {
                    models.update(cx, |models, cx| models.download(model.clone(), whose, cx));
                })
            } else {
                kit::off(button)
            })
            .children(failure_line)
            .into_any_element();
    }
    let state = match size {
        Some(size) => fill(tr("{sizeLabel} · downloaded"), "sizeLabel", &size),
        None => tr("Downloaded"),
    };
    let delete = (!of.fixed).then(|| {
        let button = kit::quiet_button(id("delete"), tr("Delete"), Some("TrashIcon"), window)
            .aria_label(fill(tr("Delete {label}"), "label", &of.label));
        if of.busy {
            return kit::off(button).tooltip(tooltip(
                tr("In use by a recording or dictation. Delete it once it finishes."),
                None,
            ));
        }
        let (models, model) = (models.clone(), of.model.clone());
        let (overlays, label, about) = (overlays.clone(), of.label.clone(), of.about_delete);
        button.on_click(move |_, window, cx| {
            let (models, model) = (models.clone(), model.clone());
            let run = Rc::new(move |_: String, _: &mut Window, cx: &mut App| {
                models.update(cx, |models, cx| models.delete(model.clone(), cx));
                Task::ready(Ok(()))
            });
            let dialog = cx.new(|cx| {
                Dialog::new(
                    fill(tr("Delete {label}?"), "label", &label),
                    about.clone(),
                    tr("Delete model"),
                    run,
                    cx,
                )
                .danger()
            });
            overlays.update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
        })
    });
    column
        .child(kit::figures(state, window))
        .children(delete)
        .when(of.shared, |view| {
            view.child(
                kit::faint(tr("From the Librelog you already use"), window)
                    .max_w(px(192.))
                    .text_right(),
            )
        })
        .children(failure_line)
        .into_any_element()
}

impl Render for TranscriptionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings(cx);
        let chosen = speech_of(&settings, self.whose).0;
        let in_use = chosen.as_ref().map(|chosen| &*chosen.0);
        let visible = self.visible(cx);
        let find = |id: Option<&str>| visible.iter().find(|entry| Some(entry.provider.id) == id);
        let focused = find(self.focused)
            .or_else(|| find(in_use))
            .or_else(|| visible.first())
            .cloned();
        if let Some(focused) = &focused {
            self.show_detail(focused.provider, window, cx);
        }
        let shown = focused.as_ref().map(|entry| entry.provider.id);
        let filtering = self.is_filtering(cx);
        let count = visible.iter().map(|entry| entry.rows.len()).sum();
        let groups = [
            (Place::Here, tr("On this computer")),
            (Place::Cloud, tr("Cloud · your key")),
            (Place::SelfHosted, tr("Self-hosted")),
        ];
        let groups = groups.into_iter().filter_map(|(place, title)| {
            let rows: Vec<_> = visible
                .iter()
                .filter(|entry| place_of(entry.provider) == place)
                .map(|entry| self.provider_row(entry, in_use, shown, &settings))
                .collect();
            (!rows.is_empty()).then_some(Group {
                title,
                rows,
                long: place == Place::Cloud,
            })
        });
        let groups = groups.collect();
        let page = cx.weak_entity();
        let focus = {
            let page = page.clone();
            Rc::new(move |id: &'static str, _: &mut Window, cx: &mut App| {
                let _ = page.update(cx, |page, cx| {
                    page.focused = Some(id);
                    cx.notify();
                });
            })
        };
        let toggle = Rc::new(move |_: &mut Window, cx: &mut App| {
            let _ = page.update(cx, |page, cx| {
                page.all = !page.all;
                cx.notify();
            });
        });
        let loaded = !self.entries.is_empty();
        let list = if visible.is_empty() && loaded {
            kit::nothing_found(
                window,
                cx.listener(|this, _, _, cx| {
                    this.filters = Filters::default();
                    this.search
                        .update(cx, |search, cx| search.set_text(String::new(), cx));
                    cx.notify();
                }),
            )
            .into_any_element()
        } else {
            kit::provider_list(
                tr("Transcription providers"),
                groups,
                (!filtering).then_some(self.all),
                focus,
                toggle,
                window,
            )
            .into_any_element()
        };
        let detail = focused.map_or_else(
            || div().into_any_element(),
            |entry| {
                self.render_detail(&entry, &settings, window, cx)
                    .into_any_element()
            },
        );
        let in_use = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.cards(&settings, window, cx))
            .child(self.in_use(&settings, window, cx))
            .child(self.run_options(&settings, window, cx));
        let parts = ShellParts {
            title: tr("Transcription"),
            subtitle: tr("Where and how speech becomes text, for notes, dictation and Show."),
            search: field(self.search.clone(), Some("Search01Icon"), window).into_any_element(),
            in_use: in_use.into_any_element(),
            filters: self.chips(count, window, cx).into_any_element(),
            list,
            detail,
        };
        let shell = if self.embedded {
            kit::embedded
        } else {
            kit::shell
        };
        shell("transcription", parts, window).child(self.overlays.clone())
    }
}
