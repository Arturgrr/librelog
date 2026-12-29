//! The coding agents that work inside the app, and the form of a new one.

mod terminal;

use std::path::Path;
use std::rc::Rc;

use gpui::{
    AnyElement, Context, Entity, Focusable as _, PathPromptOptions, Render, SharedString,
    Subscription, Window, div, prelude::*, px, rgb,
};

pub use self::terminal::{TerminalView, bind_keys};
use super::{
    dialog::Dialog,
    menu::MenuItem,
    overlays::{Anchor, Overlays},
    page::page_title,
};
use crate::{
    coding_agent::{self, AGENT, CodingAgent, CodingAgents, FOLDER, News, RunningAgent, name},
    i18n::{fill, tr},
    preferences::preferences,
    store::Settings,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon_button, primary_button, text_button, title_or_untitled},
        controls::select_button,
        input::{InputEvent, TextInput},
        theme::{MEDIUM, is_dark, radius, theme},
    },
};

pub struct CodingAgentPage {
    agents: Entity<CodingAgents>,
    overlays: Entity<Overlays>,
    task: Entity<TextInput>,
    /// None until it was looked for.
    installed: Option<Vec<CodingAgent>>,
    terminal: Option<(String, Entity<TerminalView>)>,
    kinds: Anchor,
    _changes: Vec<Subscription>,
}

pub fn folder_name(path: &str) -> SharedString {
    let name = Path::new(path).file_name();
    name.map_or_else(|| path.to_owned(), |it| it.to_string_lossy().into_owned())
        .into()
}

impl CodingAgentPage {
    pub fn new(overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let agents = coding_agent::coding_agents(cx);
        agents.update(cx, |it, cx| it.set_open(false, cx));
        let task = cx.new(|cx| {
            let hint = tr("What should it do? Leave empty to talk to it in its terminal.");
            let mut input = TextInput::new(hint, cx)
                .multiline()
                .rows(6, Some(16))
                .text_size(TEXT)
                .label(tr("Task"));
            input.set_text(agents.read(cx).draft.task.clone(), cx);
            input
        });
        let changes = vec![
            cx.observe(&agents, |_, _, cx| cx.notify()),
            cx.observe(&preferences(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&agents, |this, agents, _: &News, cx| {
                let text = agents.read(cx).draft.task.clone();
                this.task.update(cx, |task, cx| task.set_text(text, cx));
            }),
            cx.subscribe(&task, |this, task, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    let text = task.read(cx).buffer.text.clone();
                    this.agents.update(cx, |it, _| it.draft.task = text);
                }
            }),
        ];
        Self {
            agents,
            overlays,
            task,
            installed: None,
            terminal: None,
            kinds: Anchor::default(),
            _changes: changes,
        }
    }

    pub fn enter(&mut self, cx: &mut Context<Self>) {
        self.agents.update(cx, |it, cx| it.set_open(true, cx));
        let outside = self.agents.read(cx).outside();
        let found = cx.background_spawn(async move { outside.installed() });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                this.installed = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.agents.update(cx, |it, cx| it.set_open(false, cx));
        self.terminal = None;
    }

    /// The terminal of the agent that is shown, with the focus when it is new.
    fn terminal(
        &mut self,
        shown: Option<&Entity<RunningAgent>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        let Some(shown) = shown else {
            self.terminal = None;
            return None;
        };
        let id = shown.read(cx).id.clone();
        if let Some((open, terminal)) = &self.terminal
            && *open == id
        {
            return Some(terminal.clone());
        }
        let terminal = cx.new(|cx| TerminalView::new(shown.clone(), window, cx));
        let focus = terminal.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        self.terminal = Some((id, terminal.clone()));
        Some(terminal)
    }

    fn close(&self, agent: &Entity<RunningAgent>, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name, ended) = {
            let it = agent.read(cx);
            (it.id.clone(), name(it.agent), it.exited.is_some())
        };
        if ended {
            self.agents.update(cx, |it, cx| it.close(&id, cx));
            return;
        }
        let agents = self.agents.clone();
        let dialog = cx.new(|cx| {
            Dialog::new(
                fill(tr("End {name}?"), "name", name),
                fill(
                    tr("{name} and everything it started stop now."),
                    "name",
                    name,
                ),
                tr("End"),
                Rc::new(move |_, _, cx| {
                    agents.update(cx, |it, cx| it.close(&id, cx));
                    gpui::Task::ready(Ok(()))
                }),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn run(&mut self, agent: CodingAgent, folder: String, cx: &mut Context<Self>) {
        let started = self.agents.update(cx, |it, cx| it.run(agent, folder, cx));
        cx.spawn(async move |this, cx| {
            if let Err(error) = started.await {
                let _ = this.update(cx, |this, cx| {
                    this.overlays
                        .update(cx, |overlays, cx| overlays.say_failed(error, cx));
                });
            }
        })
        .detach();
    }

    fn choose_folder(cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Choose the folder the agent works in")),
        });
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            if let Some(path) = paths.first() {
                let path = path.to_string_lossy().into_owned();
                cx.update(|cx| keep(FOLDER, path, cx));
            }
        })
        .detach();
    }

    fn render_running(
        &self,
        shown: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let small = |text: SharedString| div().text_size(TEXT_XS).child(text);
        let waits = if is_dark(window) { 0xfbbf24 } else { 0xb45309 };
        let tabs = self.agents.read(cx).running.clone().into_iter();
        let tabs: Vec<_> = tabs
            .enumerate()
            .map(|(index, agent)| {
                let it = agent.read(cx);
                let (id, name) = (it.id.clone(), name(it.agent));
                let (is_shown, waiting, ended) =
                    (Some(&*id) == shown, it.waiting, it.exited.is_some());
                let label = SharedString::from(format!("{name} · {}", folder_name(&it.folder)));
                div()
                    .flex()
                    .items_center()
                    .rounded(radius::MD)
                    .when(is_shown, |view| view.bg(colors.overlay_pressed))
                    .child(
                        div()
                            .id(("agent", index))
                            .debug_selector(|| format!("agent-{index}"))
                            .a11y_button(label.clone())
                            .aria_selected(is_shown)
                            .h_7()
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(radius::MD)
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .cursor_pointer()
                            .hover(|view| view.bg(colors.overlay_hover))
                            .child(label)
                            .when(waiting, |view| {
                                view.child(small(tr("Waiting for you")).text_color(rgb(waits)))
                            })
                            .when(ended, |view| {
                                view.child(small(tr("Ended")).text_color(colors.text_muted))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let id = Some(id.clone());
                                this.agents.update(cx, |it, cx| it.select(id, cx));
                            })),
                    )
                    .child(
                        icon_button(
                            SharedString::from(format!("close-agent-{index}")),
                            fill(tr("Close {name}"), "name", name),
                            "Cancel01Icon",
                            window,
                        )
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.close(&agent, window, cx)),
                        ),
                    )
            })
            .collect();
        let new = icon_button("new-agent", tr("New agent"), "PlusIcon", window).on_click(
            cx.listener(|this, _, _, cx| this.agents.update(cx, |it, cx| it.select(None, cx))),
        );
        div()
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(tabs)
            .child(new)
            .into_any_element()
    }

    fn render_new(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let settings = preferences(cx).read(cx).settings();
        let folder = settings.text(FOLDER);
        let installed = self.installed.as_deref().unwrap_or_default();
        let agent = usual(&settings, installed);
        let (note, starting) = {
            let agents = self.agents.read(cx);
            (agents.draft.note.clone(), agents.is_starting())
        };
        let muted = |text: SharedString| {
            div()
                .text_size(TEXT)
                .line_height(px(20.))
                .text_color(colors.text_muted)
                .child(text)
        };
        let meeting = note.as_ref().map(|(_, title)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .rounded(radius::MD)
                .px_3()
                .py_2()
                .bg(colors.overlay_hover)
                .text_size(TEXT)
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .gap_1()
                        .child(div().flex_shrink_0().child(tr("With the meeting")))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(MEDIUM)
                                .child(title_or_untitled(title)),
                        ),
                )
                .child(
                    icon_button(
                        "leave-meeting-out",
                        tr("Leave the meeting out"),
                        "Cancel01Icon",
                        window,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.agents.update(cx, |it, cx| {
                            it.draft.note = None;
                            cx.notify();
                        });
                    })),
                )
        });
        let choices = installed.to_vec();
        let kinds = select_button(
            "agent-kind",
            tr("Agent"),
            agent.map_or_else(|| tr("Agent"), |it| name(it).into()),
            agent.is_none(),
            window,
        )
        .when(choices.is_empty(), |view| {
            view.opacity(0.5).cursor_default()
        })
        .when(!choices.is_empty(), |view| {
            view.on_click(cx.listener(move |this, _, window, cx| {
                let items = choices.iter().map(|&it| {
                    MenuItem::choice(name(it).into(), Some(it) == agent, move |_, cx| {
                        keep(AGENT, coding_agent::id(it).to_owned(), cx);
                    })
                });
                let (items, below) = (items.collect(), this.kinds.below());
                this.overlays
                    .update(cx, |it, cx| it.open_menu(items, below, window, cx));
            }))
        })
        .child(self.kinds.track());
        let chosen = if folder.is_empty() {
            tr("Choose folder…")
        } else {
            folder_name(&folder)
        };
        let ready = agent.filter(|_| !folder.is_empty() && !starting);
        let run = primary_button("run-agent", tr("Run"), window).map(|view| match ready {
            Some(agent) => {
                let folder = folder.clone();
                view.on_click(cx.listener(move |this, _, _, cx| {
                    this.run(agent, folder.clone(), cx);
                }))
            }
            None => view.opacity(0.5).cursor_default(),
        });
        let form = div()
            .w_full()
            .max_w(px(672.))
            .flex()
            .flex_col()
            .gap_4()
            .child(page_title(tr("Coding agent")))
            .child(muted(tr("Runs the agent installed on this computer, with your own account. It asks here before it changes files, unless you already allowed that in its own settings; commands that only read may run without asking. It stops when Librelog quits.")))
            .when(
                self.installed.as_ref().is_some_and(Vec::is_empty),
                |view| {
                    view.child(muted(tr("No agent found. Install Claude Code, Codex or OpenCode, then open this page again.")).text_color(colors.text_base))
                },
            )
            .children(meeting)
            .child(self.task.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(160.)).child(kinds))
                    .child(
                        text_button("agent-folder", chosen, window)
                            .max_w(px(288.))
                            .on_click(cx.listener(|_, _, _, cx| Self::choose_folder(cx))),
                    )
                    .child(run.ml_auto()),
            )
            .when(note.is_some(), |view| {
                view.child(
                    muted(tr("The agent sends its provider the meeting's notes and transcript, as it does with the files it reads."))
                        .text_size(TEXT_XS)
                        .line_height(px(16.)),
                )
            });
        div()
            .id("new-agent-form")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .items_start()
            .justify_center()
            .child(form)
            .into_any_element()
    }
}

/// The agent chosen last, or the first there is.
fn usual(settings: &Settings, installed: &[CodingAgent]) -> Option<CodingAgent> {
    let chosen = settings.text(AGENT);
    let mut found = installed.iter().copied();
    found
        .find(|it| coding_agent::id(*it) == chosen)
        .or_else(|| installed.first().copied())
}

fn keep(key: &'static str, value: String, cx: &mut gpui::App) {
    let value = [(key, value.into())];
    preferences(cx).update(cx, |it, cx| it.set(value, cx));
}

impl Render for CodingAgentPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.agents.read(cx).shown(cx);
        let terminal = self.terminal(shown.as_ref(), window, cx);
        let id = shown.map(|it| it.read(cx).id.clone());
        let has_some = !self.agents.read(cx).running.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .when(has_some, |view| {
                view.child(self.render_running(id.as_deref(), window, cx))
            })
            .child(match terminal {
                Some(terminal) => div()
                    .flex_1()
                    .min_h_0()
                    .rounded(radius::LG)
                    .bg(rgb(0x16181c))
                    .p_2()
                    .child(terminal)
                    .into_any_element(),
                None => self.render_new(window, cx),
            })
    }
}
