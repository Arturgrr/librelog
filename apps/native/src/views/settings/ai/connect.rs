//! The dialog that signs in to a subscription with the browser.

use std::{sync::Arc, time::Duration};

use anlg_llm_client::Work;
use gpui::{
    AnyElement, App, ClipboardItem, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, Render, SharedString, Task, Window, div, prelude::*, px,
};
use tokio::task::AbortHandle;

use super::kit;
use crate::{
    i18n::{fill, tr},
    providers::{self, Kind, Provider, Providers},
    subscriptions::{self, ByCode, Callback, Credential, Plan, Session, Web},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, floating, primary_button, text_button},
        input::{InputEvent, TextInput},
        theme::{MONO, radius, theme},
    },
};

/// How often the code that Claude shows is looked for among what was copied.
const LOOK: Duration = Duration::from_secs(1);

pub struct Connect {
    provider: &'static Provider,
    plan: Plan,
    providers: Entity<Providers>,
    web: Option<Web>,
    session: Option<Session>,
    code: Entity<TextInput>,
    /// The browser brings the code by itself.
    listening: bool,
    pasting: bool,
    finishing: bool,
    /// What was copied and didn't work.
    tried: Option<String>,
    error: Option<SharedString>,
    focus: FocusHandle,
    /// Stops what runs outside of the window once the dialog closes.
    outside: Vec<AbortHandle>,
    _starting: Task<()>,
    _waiting: Task<()>,
    finish: Task<()>,
}

impl EventEmitter<DismissEvent> for Connect {}

impl Focusable for Connect {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for Connect {
    fn drop(&mut self) {
        for work in &self.outside {
            work.abort();
        }
    }
}

impl Connect {
    pub fn new(provider: &'static Provider, plan: Plan, cx: &mut Context<Self>) -> Self {
        let hint = if plan == Plan::ChatGpt {
            tr("Paste the localhost redirect URL")
        } else {
            tr("Paste the authorization code")
        };
        let code = cx.new(|cx| {
            TextInput::new(hint.clone(), cx)
                .inline()
                .text_size(TEXT)
                .label(hint)
        });
        cx.subscribe(&code, |this: &mut Self, _, event, cx| {
            if matches!(event, InputEvent::Submitted) {
                this.finish_typed(cx);
            }
        })
        .detach();
        let mut dialog = Self {
            provider,
            plan,
            providers: providers::providers(cx),
            web: None,
            session: None,
            code,
            listening: false,
            pasting: false,
            finishing: false,
            tried: None,
            error: None,
            focus: cx.focus_handle(),
            outside: Vec::new(),
            _starting: Task::ready(()),
            _waiting: Task::ready(()),
            finish: Task::ready(()),
        };
        dialog.start(cx);
        dialog
    }

    /// Does something outside of the window that ends with it.
    fn outside<T: Send + 'static>(
        &mut self,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        cx: &App,
    ) -> Work<T> {
        let work = self.providers.read(cx).runtime().spawn(work);
        self.outside.retain(|work| !work.is_finished());
        self.outside.push(work.abort_handle());
        Box::pin(async move { work.await.unwrap_or_else(|error| Err(error.to_string())) })
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let web = match self.providers.read(cx).web(cx) {
            Ok(web) => web,
            Err(error) => {
                self.error = Some(error.to_string().into());
                return;
            }
        };
        self.web = Some(web.clone());
        let (plan, port) = (self.plan, subscriptions::world(cx).chatgpt_port);
        let started = self.outside(
            async move {
                let callback = if plan == Plan::ChatGpt {
                    let opened = Callback::open(port).await;
                    opened
                        .inspect_err(|error| tracing::info!(%error, "nothing to come back to"))
                        .ok()
                } else {
                    None
                };
                Ok((subscriptions::start(plan, &web).await?, callback))
            },
            cx,
        );
        self._starting = cx.spawn(async move |this, cx| {
            let started = started.await;
            let _ = this.update(cx, |this, cx| {
                match started {
                    Err(why) => this.error = Some(why.into()),
                    Ok((session, callback)) => this.wait(session, callback, cx),
                }
                cx.notify();
            });
        });
    }

    fn wait(&mut self, session: Session, callback: Option<Callback>, cx: &mut Context<Self>) {
        let address = match &session {
            Session::Code(by) => &by.address,
            Session::Device(by) => &by.address,
        };
        cx.open_url(address);
        self.session = Some(session.clone());
        self.listening = callback.is_some();
        self.pasting = !self.listening;
        match (session, callback) {
            (Session::Code(by), Some(callback)) => {
                let code = self.outside(async move { Ok(callback.code(&by).await) }, cx);
                self._waiting = cx.spawn(async move |this, cx| {
                    let code = code.await.ok().flatten();
                    let _ = this.update(cx, |this, cx| match code {
                        Some(code) => this.finish(code, cx),
                        None => {
                            this.listening = false;
                            this.pasting = true;
                            cx.notify();
                        }
                    });
                });
            }
            (Session::Code(by), None) if self.plan == Plan::Claude => {
                self._waiting = cx.spawn(async move |this, cx| {
                    while this
                        .update(cx, |this, cx| this.look_at_the_clipboard(&by, cx))
                        .is_ok()
                    {
                        cx.background_executor().timer(LOOK).await;
                    }
                });
            }
            (Session::Code(_), None) => {}
            (Session::Device(by), _) => {
                let (plan, by) = (self.plan, Arc::new(by));
                self._waiting = cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(by.every).await;
                        let by = by.clone();
                        let asked = this.update(cx, |this, cx| {
                            let web = this.web.clone()?;
                            let asked = async move { subscriptions::poll(plan, &by, &web).await };
                            Some(this.outside(asked, cx))
                        });
                        let Ok(Some(asked)) = asked else { return };
                        let credential = match asked.await {
                            Ok(None) => continue,
                            Ok(Some(credential)) => Ok(credential),
                            Err(why) => Err(why),
                        };
                        let _ = this.update(cx, |this, cx| this.keep(credential, cx));
                        return;
                    }
                });
            }
        }
    }

    /// The page of Claude shows a code to copy, which ends the sign-in without
    /// pasting it.
    fn look_at_the_clipboard(&mut self, session: &ByCode, cx: &mut Context<Self>) {
        if self.finishing {
            return;
        }
        let copied = cx.read_from_clipboard().and_then(|it| it.text());
        let copied = copied.filter(|text| session.is_ended_by(text));
        if let Some(code) = copied.filter(|text| self.tried.as_ref() != Some(text)) {
            self.tried = Some(code.clone());
            self.finish(code, cx);
        }
    }

    fn finish_typed(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx).buffer.text.clone();
        self.finish(code, cx);
    }

    fn finish(&mut self, code: String, cx: &mut Context<Self>) {
        let (Some(Session::Code(session)), Some(web)) = (self.session.clone(), self.web.clone())
        else {
            return;
        };
        if std::mem::replace(&mut self.finishing, true) {
            return;
        }
        self.error = None;
        let plan = self.plan;
        let asked = async move { subscriptions::finish(plan, &session, &code, &web).await };
        let asked = self.outside(asked, cx);
        self.finish = cx.spawn(async move |this, cx| {
            let credential = asked.await;
            let _ = this.update(cx, |this, cx| this.keep(credential, cx));
        });
        cx.notify();
    }

    fn keep(&mut self, credential: Result<Credential, String>, cx: &mut Context<Self>) {
        cx.notify();
        let credential = match credential {
            Ok(credential) => credential,
            Err(why) => {
                self.finishing = false;
                self.error = Some(why.into());
                return;
            }
        };
        self.finishing = true;
        let provider = self.provider;
        let saved = self.providers.update(cx, |providers, cx| {
            providers.signed_in(provider, &credential, cx)
        });
        // Goes on if the dialog is closed: the sign-in is done.
        cx.spawn(async move |this, cx| {
            saved.await;
            let _ = this.update(cx, |this, cx| {
                this.finishing = false;
                let providers = this.providers.read(cx);
                let connection = providers.connection(Kind::Text, provider.id);
                match connection.and_then(|it| it.problem.clone()) {
                    Some(problem) => this.error = Some(problem),
                    None => cx.emit(DismissEvent),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn about(&self) -> SharedString {
        match self.plan {
            Plan::Claude => tr(
                "Sign in with your Claude account. After you authorize, copy the code and we'll finish connecting.",
            ),
            Plan::ChatGpt if self.session.is_none() || self.listening => {
                tr("Sign in with ChatGPT Plus or Pro. We'll open Librelog and finish connecting.")
            }
            Plan::ChatGpt => tr(
                "Sign in with ChatGPT Plus or Pro, then paste the redirect URL from your browser.",
            ),
            Plan::Copilot => tr("Sign in with GitHub Copilot and enter the code below."),
            Plan::Grok => tr("Sign in with SuperGrok or X Premium+ and enter the code below."),
        }
    }

    fn device(&self, code: &str, window: &Window) -> AnyElement {
        let colors = theme(window);
        let copied = code.to_owned();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .debug_selector(|| "device-code".into())
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded(radius::LG)
                    .bg(colors.layer_2)
                    .child(
                        div()
                            .id("device-code")
                            .a11y_status(code.to_owned(), false)
                            .font_family(MONO)
                            .text_size(px(18.))
                            .line_height(px(28.))
                            .child(code.to_owned()),
                    )
                    .child(
                        kit::quiet_button("copy-code", tr("Copy"), Some("Copy01Icon"), window)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            }),
                    ),
            )
            .child(kit::small(tr("Waiting for authorization in your browser…"), window).text_left())
            .into_any_element()
    }
}

impl Render for Connect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let title = fill(tr("Connect {0}"), "0", self.provider.name);
        let by_code = matches!(self.session, Some(Session::Code(_)));
        let waits = by_code && (self.listening || self.plan == Plan::Claude);
        let state = if self.finishing {
            Some(tr("Finishing connection…"))
        } else if self.session.is_none() && self.error.is_none() {
            Some(tr("Opening sign-in…"))
        } else {
            waits.then(|| tr("Waiting for authorization in your browser…"))
        };
        let types = by_code && self.pasting;
        floating(window)
            .debug_selector(|| "connect".into())
            .id("connect")
            .a11y_dialog(title.clone())
            .track_focus(&self.focus)
            .w(px(400.))
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .line_height(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(self.about()),
            )
            .children(state.map(|text| kit::status("connect-state", text, window)))
            .when(by_code && self.listening && !self.pasting, |view| {
                let label = tr("Having trouble? Paste the redirect URL");
                view.child(
                    div().flex().child(
                        kit::small(label.clone(), window)
                            .id("paste-instead")
                            .debug_selector(|| "paste-instead".into())
                            .a11y_button(label)
                            .underline()
                            .cursor_pointer()
                            .hover(|view| view.text_color(colors.text_base))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.pasting = true;
                                cx.notify();
                            })),
                    ),
                )
            })
            .when(types, |view| {
                view.child(
                    field(self.code.clone(), None, window).debug_selector(|| "connect-code".into()),
                )
            })
            .children(match &self.session {
                Some(Session::Device(by)) => Some(self.device(&by.code, window)),
                _ => None,
            })
            .children(self.error.clone().map(|error| {
                div()
                    .id("connect-error")
                    .debug_selector(|| "connect-error".into())
                    .a11y_status(error.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(error)
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        text_button("connect-cancel", tr("Cancel"), window)
                            .flex_1()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .when(types, |view| {
                        let button = primary_button("connect-confirm", tr("Connect"), window);
                        view.child(if self.finishing {
                            kit::off(button).flex_1()
                        } else {
                            button
                                .flex_1()
                                .on_click(cx.listener(|this, _, _, cx| this.finish_typed(cx)))
                        })
                    }),
            )
    }
}
