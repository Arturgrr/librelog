use gpui::{
    AnyElement, App, Context, Div, Entity, Render, SharedString, Window, div, prelude::*, px,
};

use super::kit;
use crate::{
    i18n::tr,
    providers::{self, Connection, Kind, Provider, Providers, ProvidersEvent},
    ui::{
        components::{TEXT, TEXT_XS, field, icon},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
    },
};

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
        };
        form.providers
            .update(cx, |providers, cx| providers.look(kind, provider, cx));
        form.fill(cx);
        form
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
            kit::small_button("reset-provider", tr("Reset"), window).on_click(cx.listener(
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
