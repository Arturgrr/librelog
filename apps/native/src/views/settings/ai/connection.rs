use gpui::{
    AnyElement, App, Context, Div, Entity, Render, SharedString, Window, div, prelude::*, px,
};

use super::{connect::Connect, kit};
use crate::{
    i18n::{fill, tr},
    providers::{self, Connection, Kind, Provider, Providers, ProvidersEvent},
    subscriptions::{Plan, Standing},
    ui::{
        components::{TEXT, TEXT_XS, field, icon, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
    },
    views::overlays::Overlays,
};

/// With the code and the link of the current app's text as Markdown.
fn plain(text: SharedString) -> SharedString {
    let install = "](https://antigravity.google/docs/getting-started)";
    let text = if text.contains("<1>") {
        text.replace("<0>", "[").replace("</0>", install)
    } else {
        text.replace("<0>", "`").replace("</0>", "`")
    };
    text.replace("<1>", "`").replace("</1>", "`").into()
}

/// The address and the key of a provider, saved as they are typed.
pub struct ConnectionForm {
    kind: Kind,
    provider: &'static Provider,
    providers: Entity<Providers>,
    address: Entity<TextInput>,
    key: Entity<TextInput>,
    /// The fields have something that is not saved.
    typed: bool,
    advanced: bool,
    /// Where the dialog that signs in opens.
    overlays: Option<Entity<Overlays>>,
}

impl ConnectionForm {
    pub fn new(kind: Kind, provider: &'static Provider, cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        let address = cx.new(|cx| {
            TextInput::new("", cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Base URL"))
        });
        let (label, hint) = if provider.needs_key(kind) {
            (tr("API key"), tr("Enter your API key"))
        } else {
            (
                tr("API key (optional)"),
                tr("Enter your API key (optional)"),
            )
        };
        let key = cx.new(|cx| {
            TextInput::new(hint, cx)
                .inline()
                .text_size(TEXT)
                .secret()
                .label(label)
        });
        for input in [&address, &key] {
            cx.subscribe(input, |this: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.type_in(cx);
                }
            })
            .detach();
        }
        cx.observe(&providers, |this: &mut Self, _, cx| this.fill(cx))
            .detach();
        cx.subscribe(&providers, |this: &mut Self, _, event, cx| {
            if matches!(event, ProvidersEvent::Saved(kind, id)
                if (*kind, *id) == (this.kind, this.provider.id))
            {
                this.typed = false;
                this.fill(cx);
            }
        })
        .detach();
        let mut form = Self {
            kind,
            provider,
            providers,
            address,
            key,
            typed: false,
            advanced: false,
            overlays: None,
        };
        form.providers
            .update(cx, |providers, cx| providers.look(kind, provider, cx));
        form.fill(cx);
        form
    }

    pub fn over(self, overlays: Entity<Overlays>) -> Self {
        Self {
            overlays: Some(overlays),
            ..self
        }
    }

    fn connect(&mut self, plan: Plan, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlays) = &self.overlays else {
            return;
        };
        let provider = self.provider;
        let dialog = cx.new(|cx| Connect::new(provider, plan, cx));
        overlays.update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    /// How a subscription is connected to.
    fn render_plan(&self, plan: Plan, window: &Window, cx: &mut Context<Self>) -> Div {
        let (kind, provider) = (self.kind, self.provider);
        let connection = self.providers.read(cx).connection(kind, provider.id);
        let saved = connection.is_some_and(|it| !it.key.is_empty());
        let problem = connection.and_then(|it| it.problem.clone());
        div()
            .flex()
            .flex_col()
            .gap_4()
            .map(|view| {
                if saved {
                    let text = tr("Connected with your existing subscription.");
                    return view.child(kit::small(text, window));
                }
                let label = fill(tr("Connect {displayName}"), "displayName", provider.name);
                view.child(
                    div()
                        .flex()
                        .child(text_button("connect-plan", label, window).on_click(
                            cx.listener(move |this, _, window, cx| this.connect(plan, window, cx)),
                        )),
                )
            })
            .children(problem.map(|text| kit::trouble("connection-problem", text, window)))
            .children(self.links(saved, window, cx))
    }

    /// How the tool that Google signs in with stands.
    fn render_program(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let provider = self.provider;
        let connection = self.providers.read(cx).connection(self.kind, provider.id);
        let standing = connection.and_then(|it| it.standing.clone());
        let checks = standing.is_none();
        let text = match standing {
            None => tr("Checking…"),
            Some(Err(why)) => why,
            Some(Ok(Standing::Ready)) => {
                tr("Signed in through Antigravity. Librelog never sees that sign-in.")
            }
            Some(Ok(Standing::SignedOut)) => plain(tr(
                "Antigravity is installed but not signed in. Run <0>agy login</0> in a terminal and sign in with the Google account that has your plan.",
            )),
            Some(Ok(Standing::NotInstalled)) => plain(tr(
                "Install <0>Google’s Antigravity command-line tool</0>, then run <1>agy login</1> in a terminal.",
            )),
            Some(Ok(Standing::Unavailable(why))) => why.text(),
        };
        let again = kit::small_button("check-again", tr("Check again"), window);
        let again = if checks {
            kit::off(again)
        } else {
            again.on_click(cx.listener(move |this, _, _, cx| {
                this.providers
                    .update(cx, |providers, cx| providers.check_again(provider, cx));
            }))
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_3()
            .child(kit::rich("program-standing", &text, window).text_size(TEXT_XS))
            .child(again)
    }

    fn saved(&self, connection: Option<&Connection>) -> (String, String) {
        let usual = self.provider.address(self.kind).unwrap_or_default();
        connection.map_or_else(
            || (usual.to_owned(), String::new()),
            |connection| {
                let address = match &*connection.address {
                    "" => usual,
                    address => address,
                };
                (address.to_owned(), connection.key.clone())
            },
        )
    }

    /// Shows what is saved once it changes.
    fn fill(&mut self, cx: &mut Context<Self>) {
        let (kind, provider) = (self.kind, self.provider);
        self.providers
            .update(cx, |providers, cx| providers.look(kind, provider, cx));
        let providers = self.providers.read(cx);
        let saved = self.saved(providers.connection(kind, provider.id));
        if !self.typed {
            for (input, text) in [(&self.address, saved.0), (&self.key, saved.1)] {
                if input.read(cx).buffer.text != text {
                    input.update(cx, |input, cx| input.set_text(text, cx));
                }
            }
        }
        cx.notify();
    }

    fn type_in(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).buffer.text.clone();
        let key = self.key.read(cx).buffer.text.clone();
        self.typed = true;
        let (kind, provider) = (self.kind, self.provider);
        self.providers.update(cx, |providers, cx| {
            providers.typed(kind, provider, address, key, cx);
        });
    }

    fn field(
        &self,
        id: &'static str,
        label: SharedString,
        input: &Entity<TextInput>,
        window: &Window,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_size(TEXT_XS).font_weight(MEDIUM).child(label))
            .child(field(input.clone(), None, window).debug_selector(|| id.into()))
    }

    fn links(&self, saved: bool, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.provider.links.is_empty() && !saved {
            return None;
        }
        let links = self
            .provider
            .links
            .iter()
            .enumerate()
            .map(|(at, (label, address))| {
                kit::link(("provider-link", at), label(), (*address).into(), window)
            });
        let reset = saved.then(|| {
            let label = if self.provider.plan().is_some() {
                tr("Disconnect")
            } else {
                tr("Reset")
            };
            kit::small_button("reset-provider", label, window).on_click(cx.listener(
                |this, _, _, cx| {
                    let (kind, provider) = (this.kind, this.provider);
                    this.providers
                        .update(cx, |providers, cx| providers.reset(kind, provider, cx));
                },
            ))
        });
        Some(
            kit::small("", window)
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_4()
                .gap_y_2()
                .children(links)
                .child(div().flex_1())
                .children(reset)
                .into_any_element(),
        )
    }
}

impl Render for ConnectionForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let (kind, provider) = (self.kind, self.provider);
        if let Some(plan) = provider.plan() {
            return self.render_plan(plan, window, cx);
        }
        if provider.answers_here() {
            return self.render_program(window, cx);
        }
        let state = |cx: &App| {
            let providers = self.providers.read(cx);
            let connection = providers.connection(kind, provider.id);
            connection.map_or((false, false, None), |it| {
                (it.is_saved(), it.saving, it.problem.clone())
            })
        };
        let (saved, saving, problem) = state(cx);
        let needs_address = provider.address(kind).is_none();
        let needs_key = provider.needs_key(kind);
        let address = || self.field("provider-address", tr("Base URL"), &self.address, window);
        let has_advanced = provider.id != "kimi_code" && (!needs_address || !needs_key);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .when(
                saved && providers::is_checked_later(kind, provider.id),
                |view| {
                    view.child(kit::small(
                        tr("Credentials will be checked when transcription starts."),
                        window,
                    ))
                },
            )
            .when(needs_address, |view| view.child(address()))
            .when(needs_key, |view| {
                view.child(self.field("provider-key", tr("API key"), &self.key, window))
            })
            .when(saving, |view| {
                view.child(kit::status(
                    "saving",
                    if needs_key {
                        tr("Checking the key…")
                    } else {
                        tr("Saving…")
                    },
                    window,
                ))
            })
            .children(problem.map(|text| kit::trouble("connection-problem", text, window)))
            .when(has_advanced, |view| {
                let arrow = if self.advanced {
                    "ArrowDown01Icon"
                } else {
                    "ArrowRight01Icon"
                };
                view.child(
                    kit::small("", window)
                        .id("advanced")
                        .debug_selector(|| "advanced".into())
                        .map(crate::ui::focus::stop)
                        .role(gpui::Role::Button)
                        .aria_label(tr("Advanced"))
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
                )
                .when(self.advanced, |view| {
                    view.when(!needs_address, |view| view.child(address()))
                        .when(!needs_key, |view| {
                            view.child(self.field(
                                "provider-key",
                                tr("API key (optional)"),
                                &self.key,
                                window,
                            ))
                        })
                })
            })
            .children(self.links(saved, window, cx))
    }
}
