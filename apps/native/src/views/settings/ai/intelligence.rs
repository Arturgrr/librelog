mod pull;

use std::rc::Rc;

use anlg_local_llm::{Fit, LlmModel, ServerState, UnavailableReason};
use gpui::{
    AnyElement, App, Context, Div, Entity, Render, SharedString, Task, Window, div, prelude::*, px,
};
use serde_json::json;

use super::{
    choice::{ModelChoice, Picks, cli_name},
    connection::ConnectionForm,
    kit::{self, Card, Group, Health, Light, ModelCard, ProviderRow, ShellParts},
    limits::LimitsForm,
    transcription::{Offered, actions, missing, model_list},
};
use crate::{
    i18n::{fill, plural, tr},
    models::{self, For, Model, Models, TextEntry, save},
    providers::{
        self, Kind, Listed, Provider, Providers, ProvidersEvent, Reason, Setup, Writes,
        choose_text, provider, sees_by_name, text_model_name, text_of,
    },
    store::{Settings, is_cleanup_only},
    subscriptions::{ANTIGRAVITY, APPLE, LOCAL_CLI, Standing},
    ui::{
        a11y::Accessible,
        components::{TEXT, chip, field, icon, segment, segments, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
    },
    views::overlays::Overlays,
};

/// The ones that take a key, each with the plan of the same company.
const TWINS: &[(&str, &str)] = &[
    ("openai", "chatgpt"),
    ("anthropic", "claude"),
    ("xai", "grok"),
    ("moonshot", "kimi_code"),
];

const MAC: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Here,
    Subscription,
    Key,
    Custom,
}

fn place_of(provider: &Provider) -> Place {
    match provider.id {
        "apple_foundation" | "builtin" | "ollama" | "lmstudio" | "unsloth" => Place::Here,
        "antigravity" | "kimi_code" => Place::Subscription,
        _ if provider.plan().is_some() => Place::Subscription,
        "custom" => Place::Custom,
        _ => Place::Key,
    }
}

/// The models of a provider that match what is looked for.
struct Entry {
    provider: &'static Provider,
    setup: Setup,
    models: Vec<Listed>,
    /// How many there are in all, once they were listed.
    all: Option<usize>,
    failed: bool,
}

/// Whether the model in use answers.
struct Greeting {
    /// What was asked, to ask again once it changes.
    of: (String, String, String),
    answer: Option<Result<(), SharedString>>,
    _asking: Task<()>,
}

/// What is typed for the provider that is shown.
struct Detail {
    provider: &'static str,
    connection: Option<Entity<ConnectionForm>>,
    model: Entity<TextInput>,
}

/// Which models write, for notes and dictation.
pub struct IntelligencePage {
    /// Without its title and what is not of a first choice.
    embedded: bool,
    providers: Entity<Providers>,
    models: Entity<Models>,
    overlays: Entity<Overlays>,
    fallback: Entity<ModelChoice>,
    search: Entity<TextInput>,
    whose: Writes,
    place: Option<Place>,
    reads_images: bool,
    focused: Option<&'static str>,
    /// The long group is whole.
    all: bool,
    ignored: bool,
    detail: Option<Detail>,
    limits: Option<((String, String), Entity<LimitsForm>)>,
    advanced: bool,
    greeting: Option<Greeting>,
    /// Was just connected, and waits for its models to be the one in use.
    connected: Option<&'static str>,
    /// The name of a model for Ollama to download.
    pulling: Entity<TextInput>,
    _shown: Rc<()>,
}

impl IntelligencePage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        let search = kit::search_input(cx);
        cx.observe(&providers, |this: &mut Self, _, cx| this.follow(cx))
            .detach();
        cx.observe(&models::models(cx), |_, _, cx| cx.notify())
            .detach();
        cx.subscribe(&providers, Self::heard).detach();
        cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let shown = providers.update(cx, |providers, cx| providers.show(cx));
        let pulling = cx.new(|cx| {
            TextInput::new(tr("Model name, like qwen3:4b"), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Ollama model name"))
        });
        cx.subscribe(&pulling, |this, input, event, cx| {
            if matches!(event, InputEvent::Submitted) {
                let typed = input.read(cx).buffer.text.clone();
                this.pull(&typed, cx);
            }
        })
        .detach();
        let mut page = Self {
            embedded: false,
            providers,
            models: models::models(cx),
            overlays: cx.new(|_| Overlays::default()),
            fallback: cx.new(|cx| ModelChoice::new(Picks::Text(Writes::Fallback), cx)),
            search,
            whose: Writes::Notes,
            place: None,
            reads_images: false,
            focused: None,
            all: false,
            ignored: false,
            detail: None,
            limits: None,
            advanced: false,
            greeting: None,
            connected: None,
            pulling,
            _shown: shown,
        };
        page.follow(cx);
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

    /// Asks the model in use for a word when it, or how it is reached, changes.
    fn follow(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.offer(cx);
        let settings = self.settings(cx);
        let chosen = text_of(&settings, self.whose).0;
        let chosen = chosen.and_then(|(id, model)| Some((provider(Kind::Text, &id)?, model)));
        let Some((provider, model)) = chosen.filter(|(provider, _)| !provider.is_on_device())
        else {
            self.greeting = None;
            return;
        };
        self.providers.update(cx, |providers, cx| {
            providers.look(Kind::Text, provider, cx);
        });
        let providers = self.providers.read(cx);
        let connection = providers.connection(Kind::Text, provider.id);
        let Some(connection) = connection.filter(|it| it.is_known() && it.setup.is_usable()) else {
            self.greeting = None;
            return;
        };
        let reached = format!("{}\n{}", connection.address, connection.key);
        let of = (provider.id.to_owned(), model, reached);
        if self.greeting.as_ref().is_some_and(|it| it.of == of) {
            return;
        }
        let asked = providers.greet((of.0.clone(), of.1.clone()), cx);
        let asking = cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let answer = answer.unwrap_or_else(|error| Err(error.to_string().into()));
            let _ = this.update(cx, |this, cx| {
                if let Some(greeting) = &mut this.greeting {
                    greeting.answer = Some(answer);
                    cx.notify();
                }
            });
        });
        self.greeting = Some(Greeting {
            of,
            answer: None,
            _asking: asking,
        });
    }

    fn heard(&mut self, _: Entity<Providers>, event: &ProvidersEvent, cx: &mut Context<Self>) {
        let ProvidersEvent::Connected(Kind::Text, id) = *event else {
            return;
        };
        self.connected = Some(id);
        self.offer(cx);
    }

    /// Uses the provider that was just connected, or asks whether to.
    fn offer(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.connected else { return };
        let providers = self.providers.read(cx);
        let connection = providers.connection(Kind::Text, id);
        let listed = connection.and_then(|it| it.models.clone());
        let Some((listed, provider)) = listed.zip(provider(Kind::Text, id)) else {
            return;
        };
        self.connected = None;
        let chosen = text_of(&self.settings(cx), Writes::Notes).0;
        if chosen.as_ref().is_some_and(|(provider, _)| provider == id) {
            return;
        }
        let Some(model) = listed.iter().find(|model| model.reasons.is_empty()) else {
            return;
        };
        let model = model.id.clone();
        if chosen.is_none() {
            // Nothing is in the way of the first one.
            choose_text(id, &model, Writes::Notes, cx);
            return;
        }
        let question = fill(
            tr("Set {providerName} as the current provider?"),
            "providerName",
            provider.name,
        );
        let text = format!("{}. {question}", tr("API key saved"));
        let run = Rc::new(move |_: &mut Window, cx: &mut App| {
            choose_text(id, &model, Writes::Notes, cx);
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.say(text.into(), Some((tr("Set as current"), run)), cx);
        });
    }

    fn choose(&mut self, provider: &str, model: &str, cx: &mut Context<Self>) {
        choose_text(provider, model, self.whose, cx);
        self.models
            .update(cx, |models, cx| models.keep_choice(false, cx));
    }

    /// The models that run here and can write for what is being chosen.
    fn here(&self, cx: &App) -> Vec<Listed> {
        let catalog = self.models.read(cx).catalog();
        let here = catalog
            .text
            .iter()
            .filter(|entry| entry.info.downloaded && entry.info.admission.fit != Fit::TooLarge);
        let ids = here.map(|entry| Model::Text(entry.info.id).names().1);
        ids.filter(|id| !is_cleanup_only(id))
            .map(|id| Listed {
                id,
                reads_images: false,
                reasons: Vec::new(),
            })
            .collect()
    }

    fn visible(&self, cx: &App) -> Vec<Entry> {
        let query = self.search.read(cx).buffer.text.trim().to_owned();
        let providers = self.providers.read(cx);
        let models = self.models.read(cx);
        if !providers.loaded(cx) || !models.loaded() {
            return Vec::new();
        }
        let runs =
            models.catalog().text_runtime.as_ref().is_some_and(|it| {
                it.available || it.reason == Some(UnavailableReason::MissingBinary)
            });
        let entries = Kind::Text.providers().iter().filter_map(|provider| {
            let builtin = provider.id == "builtin";
            let place = place_of(provider);
            let placed = self.place.is_none_or(|wanted| {
                wanted == place || wanted == Place::Key && place == Place::Custom
            });
            // Only macOS has it.
            let nowhere = provider.id == APPLE && !MAC;
            if !placed || nowhere || builtin && !runs {
                return None;
            }
            let connection = providers.connection(Kind::Text, provider.id);
            let listed: Option<Vec<_>> = if builtin {
                Some(self.here(cx))
            } else {
                let listed = connection.and_then(|it| it.models.clone());
                listed.map(|models| {
                    let good = models.iter().filter(|model| model.reasons.is_empty());
                    good.cloned().collect()
                })
            };
            let named = kit::matches(&query, &[provider.name, provider.id]);
            let all = listed.as_ref().map(Vec::len);
            let models: Vec<_> = listed
                .into_iter()
                .flatten()
                .filter(|model| {
                    (named || kit::matches(&query, &[&model.id, &text_model_name(&model.id)]))
                        && (!self.reads_images || model.reads_images)
                })
                .collect();
            (!models.is_empty() || named && !self.reads_images).then(|| Entry {
                provider,
                setup: providers.setup(Kind::Text, provider),
                models,
                all,
                failed: connection.is_some_and(|it| it.list_problem.is_some()),
            })
        });
        entries.collect()
    }

    fn is_filtering(&self, cx: &App) -> bool {
        !self.search.read(cx).buffer.text.trim().is_empty()
            || self.place.is_some()
            || self.reads_images
    }

    fn provider_row(
        &self,
        entry: &Entry,
        in_use: Option<&str>,
        focused: Option<&str>,
        cx: &App,
    ) -> ProviderRow {
        let provider = entry.provider;
        let builtin = provider.id == "builtin";
        let catalog = self.models.read(cx).catalog();
        let stopped = entry.setup == Setup::Stopped
            || builtin && !catalog.text_runtime.as_ref().is_some_and(|it| it.available);
        let about = match entry.setup {
            _ if stopped && builtin => tr("Not available in this version"),
            Setup::Stopped if provider.id == APPLE => tr("Not available on this Mac"),
            Setup::Stopped if provider.id == ANTIGRAVITY => tr("Not signed in"),
            Setup::Stopped => tr("Server stopped"),
            Setup::Checking => tr("Checking…"),
            Setup::Rejected => tr("Key rejected"),
            Setup::Missing { .. } if place_of(provider) == Place::Subscription => {
                tr("Not signed in")
            }
            Setup::Missing { address, key } => missing(address, key),
            Setup::Unsure | Setup::Ready => match entry.all {
                _ if entry.failed => tr("Couldn’t load models"),
                Some(0) if builtin => tr("Download a model to start"),
                Some(count) => plural(tr("{0, plural, one {# model} other {# models}}"), count),
                None if provider.id == APPLE => tr("Built into macOS"),
                None => tr("Loading models…"),
            },
        };
        let (light, label) = match entry.setup {
            _ if stopped => (Light::Off, None),
            Setup::Ready | Setup::Unsure if in_use == Some(provider.id) => (Light::InUse, None),
            Setup::Ready | Setup::Unsure => (
                Light::Connected,
                Some(if place_of(provider) == Place::Here {
                    tr("Available")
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
        let functions = [
            (Writes::Notes, "for-notes", tr("Summaries and titles")),
            (Writes::Cleanup, "for-cleanup", tr("Dictation cleanup")),
        ];
        let cards = functions.into_iter().map(|(whose, id, label)| {
            let (used, own) = text_of(settings, whose);
            let from = used.as_ref().and_then(|used| provider(Kind::Text, &used.0));
            let tool = used.as_ref().is_some_and(|used| used.0 == LOCAL_CLI);
            let card = Card {
                id,
                label,
                art: from.map(|provider| provider.art),
                model: used.map(|used| match tool {
                    true => cli_name(&used.1),
                    false => text_model_name(&used.1).into(),
                }),
                of: if tool {
                    Some(tr("Command-line tool"))
                } else if own {
                    from.map(|provider| provider.name.into())
                } else {
                    Some(tr("same as summaries"))
                },
                on: whose == self.whose,
            };
            kit::card(card, window).on_click(cx.listener(move |this, _, _, cx| {
                this.whose = whose;
                this.focused = None;
                this.follow(cx);
            }))
        });
        let cards: Vec<_> = cards.collect();
        let own = self.whose == Writes::Cleanup && text_of(settings, self.whose).1;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(kit::section(
                tr("In use. Click a function and choose its model below."),
                None,
                window,
            ))
            .child(div().flex().flex_wrap().gap_2().children(cards))
            .when(own, |view| {
                view.child(
                    div().flex().child(
                        kit::quiet_button(
                            "same-as-summaries",
                            tr("Use the same model as summaries"),
                            None,
                            window,
                        )
                        .on_click(|_, _, cx| choose_text("", "", Writes::Cleanup, cx)),
                    ),
                )
            })
    }

    fn health(&self, chosen: Option<&(String, String)>, cx: &App) -> Option<Health> {
        let Some((id, model)) = chosen else {
            return Some(Health::Info(tr(
                "Choose a language model for summaries and chat.",
            )));
        };
        let Some(provider) = provider(Kind::Text, id) else {
            return Some(Health::Bad(tr("Provider not configured.")));
        };
        if provider.is_on_device() {
            let models = self.models.read(cx);
            let local: Option<LlmModel> = serde_json::from_value(json!(model)).ok();
            let here = local.is_some_and(|local| models.is_here(&Model::Text(local)));
            return Some(match here {
                _ if !models.loaded() => Health::Asking(tr("Checking…")),
                true => Health::Good(tr("Ready")),
                false => Health::Bad(tr("Selected model is not downloaded.")),
            });
        }
        if let Some(greeting) = &self.greeting {
            return Some(match &greeting.answer {
                None => Health::Asking(tr("Checking the connection…")),
                Some(Ok(())) => Health::Good(tr("Connection verified")),
                Some(Err(why)) => Health::Bad(fill(tr("Connection failed: {0}"), "0", why)),
            });
        }
        Some(match self.providers.read(cx).setup(Kind::Text, provider) {
            Setup::Rejected => Health::Bad(tr("Key rejected")),
            Setup::Stopped => Health::Bad(tr("Server stopped")),
            Setup::Missing { .. } => Health::Bad(tr("Provider not configured.")),
            _ => Health::Asking(tr("Checking the connection…")),
        })
    }

    fn in_use(&self, settings: &Settings, window: &Window, cx: &App) -> Div {
        let chosen = text_of(settings, self.whose).0;
        let sees = chosen.as_ref().is_some_and(|(id, model)| {
            let connection = self.providers.read(cx).connection(Kind::Text, id);
            let listed = connection.and_then(|it| it.models.clone());
            let listed = listed.and_then(|models| {
                let model = models.iter().find(|it| it.id == *model)?;
                Some(model.reads_images)
            });
            listed.unwrap_or_else(|| id != "builtin" && sees_by_name(model))
        });
        let effort = chosen
            .as_ref()
            .filter(|(id, model)| self.whose == Writes::Notes && takes_effort(id, model))
            .and_then(|_| match &*settings.text("current_llm_reasoning_effort") {
                "low" => Some(tr("Low reasoning")),
                "medium" => Some(tr("Medium reasoning")),
                "high" => Some(tr("High reasoning")),
                _ => None,
            });
        kit::in_use_bar(window).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_5()
                .gap_y_3()
                .when(sees || effort.is_some(), |view| {
                    view.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .when(sees, |view| {
                                view.child(kit::tag(tr("Reads images"), false, window))
                            })
                            .children(effort.map(|effort| kit::tag(effort, false, window))),
                    )
                    .child(div().flex_1())
                })
                .children(
                    self.health(chosen.as_ref(), cx)
                        .map(|health| kit::health(health, window)),
                ),
        )
    }

    fn chips(&self, count: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let places = [
            ("filter-all", tr("All"), None),
            ("filter-here", tr("On this computer"), Some(Place::Here)),
            (
                "filter-subscription",
                tr("Subscription"),
                Some(Place::Subscription),
            ),
            ("filter-key", tr("API key"), Some(Place::Key)),
        ];
        let places = places.into_iter().map(|(id, label, place)| {
            chip(id, label, self.place == place, window)
                .debug_selector(|| id.into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.place = place;
                    cx.notify();
                }))
        });
        let places: Vec<_> = places.collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(places)
            .child(kit::divider(window))
            .child(
                chip(
                    "filter-images",
                    tr("Reads images"),
                    self.reads_images,
                    window,
                )
                .debug_selector(|| "filter-images".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reads_images = !this.reads_images;
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .when(count > 0, |view| {
                view.child(kit::faint(
                    plural(
                        tr("{visibleModelCount, plural, one {# model} other {# models}}"),
                        count,
                    ),
                    window,
                ))
            })
    }

    /// Has the fields of the provider that is shown.
    fn show_detail(&mut self, provider: &'static Provider, cx: &mut Context<Self>) {
        let shown = self.detail.as_ref().map(|detail| detail.provider);
        if shown == Some(provider.id) {
            return;
        }
        let connection = (!provider.is_on_device()).then(|| {
            let overlays = self.overlays.clone();
            cx.new(|cx| ConnectionForm::new(Kind::Text, provider, cx).over(overlays))
        });
        let hint = tr("Exact model ID, as the provider names it");
        let model = cx.new(|cx| {
            TextInput::new(hint, cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Use a model that isn’t listed"))
        });
        cx.subscribe(&model, move |this, _, event, cx| {
            if matches!(event, InputEvent::Submitted) {
                this.use_typed(provider, cx);
            }
        })
        .detach();
        self.ignored = false;
        self.detail = Some(Detail {
            provider: provider.id,
            connection,
            model,
        });
    }

    fn use_typed(&mut self, provider: &'static Provider, cx: &mut Context<Self>) {
        let Some(detail) = &self.detail else { return };
        let typed = detail.model.read(cx).buffer.text.trim().to_owned();
        if !typed.is_empty() {
            detail
                .model
                .clone()
                .update(cx, |input, cx| input.set_text(String::new(), cx));
            self.choose(provider.id, &typed, cx);
        }
    }

    /// Has the limits of the model in use.
    fn show_limits(&mut self, chosen: Option<(String, String)>, cx: &mut Context<Self>) {
        if self.limits.as_ref().map(|(of, _)| of) != chosen.as_ref() {
            self.limits = chosen.map(|chosen| {
                let form = cx.new(|cx| LimitsForm::new(&chosen.0, &chosen.1, cx));
                (chosen, form)
            });
        }
    }

    fn render_detail(
        &self,
        entry: &Entry,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider = entry.provider;
        let chosen = text_of(settings, self.whose).0;
        let chosen = chosen.filter(|chosen| chosen.0 == provider.id);
        let chosen = chosen.as_ref().map(|chosen| &*chosen.1);
        let detail = self.detail.as_ref();
        let connection = detail.and_then(|detail| detail.connection.clone());
        let effort =
            chosen.filter(|model| self.whose == Writes::Notes && takes_effort(provider.id, model));
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                kit::detail_header(provider, window)
                    .when_some(self.render_twin(provider, window, cx), |view, twin| {
                        view.flex_wrap().child(twin)
                    }),
            )
            .children(
                connection
                    .filter(|_| provider.id != APPLE)
                    .map(|form| kit::section(tr("Connection"), None, window).child(form)),
            )
            .when(provider.id == "ollama", |view| {
                view.child(self.render_pull(window, cx))
            })
            .map(|view| {
                if provider.id == "builtin" {
                    view.child(self.render_builtin(chosen, settings, window, cx))
                } else {
                    view.child(self.render_models(entry, chosen, window, cx))
                }
            })
            .children(effort.map(|_| self.render_effort(settings, window)))
            .children(
                chosen
                    .and(self.limits.as_ref())
                    .map(|(_, form)| self.render_limits(form, window, cx)),
            )
    }

    /// The other way to use the models of the same company.
    fn render_twin(
        &self,
        provider: &'static Provider,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let twin = TWINS.iter().find_map(|(key, plan)| match provider.id {
            id if id == *key => Some(*plan),
            id if id == *plan => Some(*key),
            _ => None,
        })?;
        let twin = self::provider(Kind::Text, twin)?;
        let (question, action) = if place_of(provider) == Place::Subscription {
            (tr("Prefer to pay per use?"), tr("Use a {twinName} API key"))
        } else {
            (tr("Have a {twinName} plan?"), tr("Sign in with {twinName}"))
        };
        let action = fill(action, "twinName", twin.name);
        Some(
            kit::faint("", window)
                .w_full()
                .pl(px(52.))
                .flex()
                .flex_wrap()
                .gap_1()
                .child(fill(question, "twinName", twin.name))
                .child(
                    div()
                        .id("twin")
                        .debug_selector(|| "twin".into())
                        .a11y_button(action.clone())
                        .cursor_pointer()
                        .text_color(theme(window).text_base)
                        .hover(|view| view.underline())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.focused = Some(twin.id);
                            cx.notify();
                        }))
                        .child(action),
                ),
        )
    }

    fn render_models(
        &self,
        entry: &Entry,
        chosen: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider = entry.provider;
        let connection = self.providers.read(cx).connection(Kind::Text, provider.id);
        let connection = connection.filter(|_| entry.setup.is_usable());
        let title = tr("Models");
        let Some(connection) = connection else {
            let why = match entry.setup {
                Setup::Checking => tr("Checking the connection…"),
                Setup::Rejected => tr("The key was rejected. Check it above."),
                Setup::Stopped if provider.id == APPLE => {
                    let connection = self.providers.read(cx).connection(Kind::Text, APPLE);
                    match connection.and_then(|it| it.standing.clone()) {
                        Some(Ok(Standing::Unavailable(why))) => why.text(),
                        _ => tr("Apple Foundation Models is not available."),
                    }
                }
                Setup::Missing { .. } if place_of(provider) == Place::Subscription => {
                    tr("Sign in to see the models in your plan.")
                }
                Setup::Stopped => fill(
                    tr("Start {providerName} to see its models."),
                    "providerName",
                    provider.name,
                ),
                _ => tr("Finish the connection above to see the models."),
            };
            return kit::section(title, None, window).child(kit::small(why, window));
        };
        let refresh = kit::quiet_button("refresh-list", tr("Refresh list"), None, window);
        let refresh = if connection.listing {
            kit::off(refresh)
        } else {
            refresh.on_click(cx.listener(move |this, _, _, cx| {
                this.providers
                    .update(cx, |providers, cx| providers.list(Kind::Text, provider, cx));
            }))
        };
        let view = kit::section(title.clone(), Some(refresh.into_any_element()), window);
        let (listed, problem) = (connection.models.clone(), connection.list_problem.clone());
        if listed.is_none() && problem.is_none() {
            return view.child(kit::status("loading-models", tr("Loading models…"), window));
        }
        let whole = listed.is_some();
        let listed = listed.unwrap_or_default();
        let ignored: Vec<_> = listed
            .iter()
            .filter(|model| !model.reasons.is_empty())
            .cloned()
            .collect();
        let unlisted = chosen
            .filter(|chosen| whole && !listed.iter().any(|model| model.id == **chosen))
            .map(|id| Listed {
                id: id.to_owned(),
                reads_images: sees_by_name(id),
                reasons: Vec::new(),
            });
        let rows = unlisted
            .iter()
            .map(|model| (model, true))
            .chain(entry.models.iter().map(|model| (model, false)))
            .chain(
                ignored
                    .iter()
                    .filter(|_| self.ignored)
                    .map(|model| (model, false)),
            );
        let rows: Vec<_> = rows
            .map(|(model, unlisted)| self.render_row(provider, model, unlisted, chosen, window, cx))
            .collect();
        let filtering = self.is_filtering(cx);
        let total = listed.len() - ignored.len();
        let nothing = if filtering && total > 0 {
            tr("No models match your search and filters.")
        } else if !ignored.is_empty() {
            tr("No models ready to use. Show ignored models to pick one anyway.")
        } else {
            tr("No models available.")
        };
        view.children(problem.map(|why| {
            kit::trouble(
                "list-problem",
                fill(tr("Couldn’t load the model list: {0}"), "0", &why),
                window,
            )
        }))
        .map(|view| {
            if rows.is_empty() {
                view.child(kit::small(nothing, window))
            } else {
                view.child(
                    model_list(title)
                        .max_h(px(440.))
                        .overflow_y_scroll()
                        .children(rows),
                )
            }
        })
        .when(filtering && total > entry.models.len(), |view| {
            let text = tr("Showing {0} of {1} models.");
            let text = fill(text, "0", &entry.models.len().to_string());
            view.child(kit::faint(fill(text, "1", &total.to_string()), window))
        })
        .when(!ignored.is_empty(), |view| {
            let label = tr("Show ignored models");
            view.child(
                kit::small("", window)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        kit::switch("show-ignored", label.clone(), self.ignored, window).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.ignored = !this.ignored;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(label)
                    .child(kit::figures(ignored.len().to_string().into(), window)),
            )
        })
        .children(self.detail.as_ref().map(|detail| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    kit::small(tr("Use a model that isn’t listed"), window)
                        .text_color(theme(window).text_base)
                        .font_weight(MEDIUM),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            field(detail.model.clone(), None, window)
                                .debug_selector(|| "unlisted".into())
                                .min_w_0()
                                .flex_1(),
                        )
                        .child(
                            text_button("use-model", tr("Use model"), window)
                                .flex_shrink_0()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.use_typed(provider, cx);
                                })),
                        ),
                )
        }))
    }

    fn render_row(
        &self,
        provider: &'static Provider,
        model: &Listed,
        unlisted: bool,
        chosen: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = text_model_name(&model.id);
        let mut tags = Vec::new();
        if model.reads_images {
            tags.push(kit::tag(tr("Reads images"), false, window).into_any_element());
        }
        if model.reasons.contains(&Reason::Old) {
            tags.push(kit::tag(tr("Deprecated"), false, window).into_any_element());
        }
        let about = if unlisted {
            Some(tr("Not in this provider’s list"))
        } else if model.reasons.is_empty() {
            None
        } else {
            let reasons = model.reasons.iter().map(|reason| reason.text());
            Some(reasons.collect::<Vec<_>>().join(" · ").into())
        };
        let details = (name != model.id)
            .then(|| kit::figures(model.id.clone().into(), window).into_any_element());
        let card = ModelCard {
            id: format!("model-{}", model.id).into(),
            name: name.into(),
            chosen: chosen == Some(&*model.id),
            enabled: true,
            compact: true,
            tags,
            about,
            details: details.into_iter().collect(),
        };
        let id = model.id.clone();
        let choose = cx.listener(move |this, _, _, cx| this.choose(provider.id, &id, cx));
        kit::model_card(card, None, None, choose, window)
    }

    fn render_effort(&self, settings: &Settings, window: &Window) -> Div {
        let title = tr("Reasoning effort");
        let chosen = settings.text("current_llm_reasoning_effort");
        let options = [
            ("default", tr("Default")),
            ("low", tr("Low")),
            ("medium", tr("Medium")),
            ("high", tr("High")),
        ];
        let known = options.iter().any(|(value, _)| *value == chosen);
        let options = options.into_iter().map(|(value, label)| {
            let on = value == chosen || !known && value == "default";
            segment(
                SharedString::from(format!("effort-{value}")),
                label,
                on,
                window,
            )
            .debug_selector(|| format!("effort-{value}"))
            .on_click(move |_, _, cx| {
                save(
                    vec![("current_llm_reasoning_effort".into(), json!(value))],
                    cx,
                );
            })
        });
        div()
            .pt_4()
            .border_t_1()
            .border_color(theme(window).border_base)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .min_w(px(224.))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().font_weight(MEDIUM).child(title.clone()))
                    .child(kit::faint(
                        tr("How much the model thinks before answering. Default leaves it to the provider."),
                        window,
                    )),
            )
            .child(segments(title, window).children(options))
    }

    fn render_limits(
        &self,
        form: &Entity<LimitsForm>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let arrow = if self.advanced {
            "ArrowDown01Icon"
        } else {
            "ArrowRight01Icon"
        };
        div()
            .pt_4()
            .border_t_1()
            .border_color(colors.border_base)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().child(
                    kit::small("", window)
                        .id("limits")
                        .debug_selector(|| "limits".into())
                        .a11y_button(tr("Advanced"))
                        .aria_expanded(self.advanced)
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .hover(|view| view.text_color(colors.text_base))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.advanced = !this.advanced;
                            cx.notify();
                        }))
                        .child(icon(arrow, px(12.), colors.icon_muted))
                        .child(tr("Advanced")),
                ),
            )
            .when(self.advanced, |view| view.child(form.clone()))
    }

    /// The models that this app runs.
    fn render_builtin(
        &self,
        chosen: Option<&str>,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let catalog = self.models.read(cx).catalog();
        let runtime = catalog.text_runtime.as_ref();
        let title = tr("Models");
        if !runtime.is_some_and(|runtime| runtime.available) {
            let missing =
                runtime.is_some_and(|it| it.reason == Some(UnavailableReason::MissingBinary));
            let why = if !missing {
                tr(
                    "Built-in models run in Librelog for Macs with Apple silicon, downloaded from its website. This version can’t run them.",
                )
            } else if MAC {
                tr(
                    "This build of Librelog doesn’t include the model server. The release for Macs with Apple silicon does.",
                )
            } else if cfg!(windows) {
                tr(
                    "This build of Librelog doesn’t include the model server. Run “cargo xtask prepare-llama-server” before building Librelog to add it.",
                )
            } else {
                tr(
                    "This build of Librelog doesn’t include the model server. The release for Linux on x86-64 does.",
                )
            };
            return kit::section(title, None, window).child(kit::small(why, window));
        }
        let rows = |cleanup: bool, chosen: Option<&str>, cx: &mut Context<Self>| {
            let entries = catalog.text.iter();
            let entries =
                entries.filter(|it| is_cleanup_only(&Model::Text(it.info.id).names().1) == cleanup);
            entries
                .map(|entry| self.render_here(entry, chosen, window, cx))
                .collect::<Vec<_>>()
        };
        let writes = rows(false, chosen, cx);
        let cleanup = text_of(settings, Writes::Cleanup).0;
        let cleanup = cleanup.filter(|(provider, _)| provider == "builtin");
        let cleans = rows(true, cleanup.as_ref().map(|(_, model)| &**model), cx);
        let faster = settings.is_on("local_llm_speculative");
        let label = tr("Faster answers with speculative decoding");
        let switch =
            kit::switch("speculative", label.clone(), faster, window).on_click(move |_, _, cx| {
                save(vec![("local_llm_speculative".into(), (!faster).into())], cx);
            });
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.render_server(window, cx))
            .child(kit::section(tr("Experimental"), None, window).child(kit::setting_row(
                label,
                Some(tr("Guesses the next words from the meeting or dictation the model is reading and checks them in one step. Cleanup and summaries that repeat their source get faster; the text is the same. The model reloads with the next summary or chat.")),
                false,
                switch,
                window,
            )))
            .child(
                kit::section(title, None, window)
                    .child(model_list(tr("Built-in models")).children(writes)),
            )
            .when(!cleans.is_empty(), |view| {
                view.child(
                    kit::section(tr("Dictation cleanup only"), None, window)
                        .child(kit::small(
                            tr("Small models trained to fix punctuation, fillers and self-corrections in dictation. They don’t write summaries or chat, and they don’t read your cleanup instructions. Choosing one changes only the cleanup model in Dictation settings."),
                            window,
                        ))
                        .child(model_list(tr("Dictation cleanup models")).children(cleans)),
                )
            })
    }

    fn render_server(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let models = self.models.read(cx);
        let name = |model: &str| {
            let known: Option<LlmModel> = serde_json::from_value(json!(model)).ok();
            known.map_or_else(
                || text_model_name(model).into(),
                |known| models.display_name(&Model::Text(known)),
            )
        };
        let state = models.server();
        let line: AnyElement = match state {
            ServerState::Stopped => kit::small(
                tr("Not running. It starts with the first summary or chat and stops after 5 idle minutes to free memory."),
                window,
            )
            .into_any_element(),
            ServerState::Starting { model } => kit::status(
                "server",
                fill(tr("Loading {name}…"), "name", &name(model)),
                window,
            )
            .into_any_element(),
            ServerState::Ready { model, context } => {
                let tokens = (f64::from(*context) / 1024.).round().to_string();
                let text = tr("{name} is running with {0}K tokens of context.");
                let text = fill(fill(text, "0", &tokens), "name", &name(model));
                kit::status("server", text, window).into_any_element()
            }
            ServerState::Failed {
                model,
                message,
                gave_up,
                ..
            } => {
                let text = if *gave_up {
                    let text = tr("{name} failed to start three times: {0}");
                    fill(fill(text, "name", &name(model)), "0", message)
                } else {
                    message.clone().into()
                };
                kit::trouble("server", text, window).into_any_element()
            }
        };
        let action = match state {
            ServerState::Ready { .. } => Some(tr("Stop")),
            ServerState::Failed { .. } => Some(tr("Try again")),
            _ => None,
        };
        let action = action.map(|label| {
            kit::quiet_button("stop-server", label, None, window).on_click(cx.listener(
                |this, _, _, cx| {
                    this.models.update(cx, |models, cx| models.stop_text(cx));
                },
            ))
        });
        kit::section(tr("Model server"), None, window).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().min_w_0().flex_1().child(line))
                .children(action),
        )
    }

    fn render_here(
        &self,
        entry: &TextEntry,
        chosen: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let info = entry.info.clone();
        let model = Model::Text(info.id);
        let id = model.names().1;
        let cleanup = is_cleanup_only(&id);
        let part = |part: &str| SharedString::from(format!("{part}-{id}"));
        let fits = info.admission.fit != Fit::TooLarge;
        let mut tags = Vec::new();
        if info.best {
            let text = if MAC {
                tr("Best for this Mac")
            } else {
                tr("Best for this computer")
            };
            tags.push(kit::tag(text, true, window).into_any_element());
        }
        let (fit, hint) = match info.admission.fit {
            Fit::Fits if MAC => (
                tr("Fits"),
                Some(tr("Uses at most half of this Mac’s memory.")),
            ),
            Fit::Fits => (
                tr("Fits"),
                Some(tr("Uses at most half of this computer’s memory.")),
            ),
            Fit::Tight => (
                tr("Tight"),
                Some(tr(
                    "Runs with a short context and leaves little memory for other apps.",
                )),
            ),
            Fit::TooLarge if MAC => (tr("Too large for this Mac"), None),
            Fit::TooLarge => (tr("Too large for this computer"), None),
        };
        let fit = kit::tag(fit, false, window);
        tags.push(match hint {
            Some(hint) => kit::hinted(fit, part("fit"), hint).into_any_element(),
            None => fit.into_any_element(),
        });
        let models = self.models.read(cx);
        let mut details = Vec::new();
        let room = match info.admission.context {
            Some(_) if cleanup => None,
            Some(context) => {
                let text = if MAC {
                    tr("Reads about {0} minutes of meeting at once on this Mac")
                } else {
                    tr("Reads about {0} minutes of meeting at once on this computer")
                };
                Some(fill(text, "0", &meeting_minutes(context).to_string()))
            }
            None => {
                let size = kit::size(info.admission.estimate_bytes);
                Some(fill(tr("Needs about {0} of memory."), "0", &size))
            }
        };
        details.extend(room.map(|text| kit::small(text, window).into_any_element()));
        if models.progress(&model).is_some() && models.is_wanted(&model, For::Notes) {
            details.push(
                kit::small(
                    tr("Librelog switches to this model when the download finishes."),
                    window,
                )
                .into_any_element(),
            );
        }
        let name: SharedString = info.display_name.clone().into();
        let aside = actions(
            Offered {
                model,
                label: name.clone(),
                bytes: Some(info.size_bytes),
                here: info.downloaded,
                fixed: entry.shared,
                shared: entry.shared,
                busy: false,
                fits,
                about_delete: tr(
                    "The model file is removed from this computer. You can download it again later.",
                ),
            },
            For::Notes,
            &self.models,
            &self.overlays,
            window,
            cx,
        );
        let footer = kit::license(
            &id,
            &info.license.name,
            &info.license.url,
            Some(&info.source_url),
            Some(&info.license.attribution)
                .filter(|text| !text.is_empty())
                .map(|x| &**x),
            window,
        );
        let card = ModelCard {
            id: part("model"),
            name,
            chosen: chosen == Some(&*id),
            enabled: info.downloaded && fits,
            compact: false,
            tags,
            about: Some(about(info.id)),
            details,
        };
        let choose = cx.listener(move |this, _, _, cx| {
            if cleanup {
                choose_text("builtin", &id, Writes::Cleanup, cx);
            } else {
                this.choose("builtin", &id, cx);
            }
        });
        kit::model_card(
            card,
            Some(aside),
            Some(footer.into_any_element()),
            choose,
            window,
        )
    }
}

/// About 150 spoken words a minute, plus room for the instructions and the
/// summary itself.
fn meeting_minutes(context: u32) -> u32 {
    context.saturating_sub(2048) / 200 / 5 * 5
}

/// Whether the model can be told how much to think.
fn takes_effort(provider: &str, model: &str) -> bool {
    match provider {
        "antigravity" | "apple_foundation" | "builtin" | "claude" => false,
        "google_generative_ai" => {
            let version = model
                .split_once("gemini-")
                .map_or("", |(_, version)| version);
            let mut parts = version.split(|letter: char| !letter.is_ascii_digit());
            let mut next = || parts.next().and_then(|part| part.parse::<u32>().ok());
            let (major, minor) = (next().unwrap_or(0), next().unwrap_or(0));
            major >= 3 || (major, minor) == (2, 5)
        }
        _ => true,
    }
}

fn about(model: LlmModel) -> SharedString {
    match model {
        LlmModel::Qwen3_4B if MAC => {
            tr("Qwen's 4-billion-parameter model: good summaries at a size most Macs can run.")
        }
        LlmModel::Qwen3_4B => {
            tr("Qwen's 4-billion-parameter model: good summaries at a size most computers can run.")
        }
        LlmModel::Qwen3_8B if MAC => tr(
            "Qwen's 8-billion-parameter model: better summaries, for Macs with 16 GB of memory or more.",
        ),
        LlmModel::Qwen3_8B => tr(
            "Qwen's 8-billion-parameter model: better summaries, for computers with 16 GB of memory or more.",
        ),
        LlmModel::Granite4Micro => {
            tr("IBM's 3-billion-parameter model, which fits longer meetings into less memory.")
        }
        LlmModel::Ministral3_8B => tr("Mistral AI's 8-billion-parameter multilingual model."),
        LlmModel::Ministral3_3B if MAC => {
            tr("Mistral AI's 3-billion-parameter multilingual model, for Macs with less memory.")
        }
        LlmModel::Ministral3_3B => tr(
            "Mistral AI's 3-billion-parameter multilingual model, for computers with less memory.",
        ),
        LlmModel::TextEdit0_8B => tr("OpenWhispr's smallest and fastest cleanup model."),
        LlmModel::TextEdit2B => tr("OpenWhispr's balanced cleanup model, the one to start with."),
        LlmModel::TextEdit4B => {
            tr("OpenWhispr's most accurate cleanup model, slower than the others.")
        }
    }
}

impl Render for IntelligencePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings(cx);
        let chosen = text_of(&settings, self.whose).0;
        let visible = self.visible(cx);
        let in_use = chosen.as_ref().map(|chosen| &*chosen.0);
        let find = |id: Option<&str>| visible.iter().find(|entry| Some(entry.provider.id) == id);
        let focused = find(self.focused)
            .or_else(|| find(in_use))
            .or_else(|| visible.first());
        if let Some(focused) = focused {
            self.show_detail(focused.provider, cx);
        }
        self.show_limits(chosen.clone(), cx);
        let shown = focused.map(|entry| entry.provider.id);
        let filtering = self.is_filtering(cx);
        let count = visible.iter().map(|entry| entry.models.len()).sum();
        let groups = [
            (Place::Here, tr("On this computer")),
            (Place::Subscription, tr("Subscriptions")),
            (Place::Key, tr("API key")),
            (Place::Custom, tr("Custom")),
        ];
        let groups = groups.into_iter().filter_map(|(place, title)| {
            let rows: Vec<_> = visible
                .iter()
                .filter(|entry| place_of(entry.provider) == place)
                .map(|entry| self.provider_row(entry, in_use, shown, cx))
                .collect();
            (!rows.is_empty()).then_some(Group {
                title,
                rows,
                long: place == Place::Key,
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
        let loaded = self.providers.read(cx).loaded(cx) && self.models.read(cx).loaded();
        let list = if visible.is_empty() && loaded {
            kit::nothing_found(
                window,
                cx.listener(|this, _, _, cx| {
                    this.place = None;
                    this.reads_images = false;
                    this.search
                        .update(cx, |search, cx| search.set_text(String::new(), cx));
                    cx.notify();
                }),
            )
            .into_any_element()
        } else {
            kit::provider_list(
                tr("Language model providers"),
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
                self.render_detail(entry, &settings, window, cx)
                    .into_any_element()
            },
        );
        let in_use = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.cards(&settings, window, cx))
            .child(self.in_use(&settings, window, cx))
            .when(self.whose == Writes::Notes, |view| {
                view.child(self.fallback.clone())
            });
        let parts = ShellParts {
            title: tr("Intelligence"),
            subtitle: tr("The models that write summaries and clean up dictation."),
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
        shell("intelligence", parts, window).child(self.overlays.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_models_that_think_take_an_effort() {
        assert!(takes_effort("openai", "gpt-5"));
        assert!(takes_effort("google_generative_ai", "gemini-3.8-flash"));
        assert!(takes_effort("google_generative_ai", "gemini-2.5-pro"));
        assert!(!takes_effort("google_generative_ai", "gemini-2.0-flash"));
        assert!(!takes_effort("google_generative_ai", "gemma"));
        assert!(!takes_effort("builtin", "qwen3-4b"));
    }

    #[test]
    fn a_context_is_told_in_minutes_of_meeting() {
        assert_eq!(meeting_minutes(1024), 0);
        assert_eq!(meeting_minutes(16_384), 70);
    }
}
