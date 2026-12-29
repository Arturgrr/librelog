//! The automations: the ones that come with the app, the ones that the person
//! makes, and what the app writes about them from the meetings.

pub(super) mod kit;
mod overview;
mod starter;
mod workflow;

use std::collections::HashMap;

use gpui::{
    AnyElement, Context, Entity, EventEmitter, MouseButton, MouseDownEvent, Pixels, Point, Render,
    SharedString, Subscription, Task, Window, div, prelude::*, px,
};

use self::{
    overview::{OpenSource, OverviewPage},
    starter::{DRAFT, Starter, StarterPage},
    workflow::{WorkflowPage, workflow_title},
};
use super::{
    list_column::{list_column, list_header},
    menu::MenuItem,
    overlays::{Overlays, succeeded},
};
use crate::{
    assistant::{Topic, assistant},
    i18n::{ago, tr},
    library::{Library, Live},
    preferences::preferences,
    store::{
        self, Chat, SETTINGS_TABLES, Settings, Store, Workflow, change_workflows, delete_workflow,
        save_workflow, workflows,
    },
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_SMALL, TEXT_XS, field, icon, icon_button, small_label},
        input::TextInput,
        theme::{MEDIUM, radius, theme},
    },
};

const MOST_CHATS: usize = 200;

/// The menu of the page that is open was asked for there.
struct RemoveAsked(Point<Pixels>);

pub enum AutomationsViewEvent {
    OpenNote { note: String, ms: Option<i64> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
enum Shown {
    #[default]
    Overview,
    Starter(Starter),
    Workflow(String),
}

enum Page {
    Overview(Entity<OverviewPage>, #[allow(dead_code)] Subscription),
    Starter(Entity<StarterPage>, #[allow(dead_code)] Subscription),
    Workflow(Entity<WorkflowPage>, #[allow(dead_code)] Subscription),
}

pub struct AutomationsView {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    list: Entity<Live<Vec<Workflow>>>,
    /// The conversations about automations.
    chats: Entity<Live<Vec<Chat>>>,
    query: Entity<TextInput>,
    selected: Shown,
    page: Option<Page>,
    /// The conversation of each automation that had one while the app is open.
    talks: HashMap<Shown, (String, SharedString)>,
    /// The conversation that is being given to an automation.
    linked: Option<String>,
    /// The automation just made, which is not in the list yet.
    fresh: Option<String>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<AutomationsViewEvent> for AutomationsView {}

impl AutomationsView {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = Live::new(
            SETTINGS_TABLES,
            |db| Box::pin(async move { Ok(workflows(&Settings::load(&db).await?)) }),
            cx,
        );
        let chats = Live::new(
            &["chat_groups", "chat_messages"],
            |db| {
                Box::pin(async move {
                    let chats = store::load_chats(&db, Topic::Automations, MOST_CHATS).await?;
                    Ok(chats.recent)
                })
            },
            cx,
        );
        let query = cx.new(|cx| {
            TextInput::new(tr("Search automations..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search automations..."))
        });
        Self {
            _subscriptions: [
                cx.observe(&list, |_, _, cx| cx.notify()),
                cx.observe(&chats, |_, _, cx| cx.notify()),
                cx.observe(&query, |_, _, cx| cx.notify()),
                cx.observe(&assistant(cx), |this, _, cx| this.link(cx)),
            ],
            library,
            overlays,
            list,
            chats,
            query,
            selected: Shown::default(),
            page: None,
            talks: HashMap::new(),
            linked: None,
            fresh: None,
        }
    }

    pub fn save(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        match self.page.as_ref()? {
            Page::Overview(page, _) => {
                page.update(cx, |page, cx| page.save(cx));
                None
            }
            Page::Starter(..) => None,
            Page::Workflow(page, _) => page.update(cx, |page, cx| page.save(cx)),
        }
    }

    /// The conversation about an automation is kept with it.
    fn link(&mut self, cx: &mut Context<Self>) {
        let assistant = assistant(cx);
        let talk = assistant.read(cx).talk(Topic::Automations);
        if !talk.is_kept() {
            return;
        }
        let chat = talk.id.clone();
        match &self.selected {
            Shown::Overview => {}
            Shown::Starter(_) => {
                let title = talk.title.clone();
                self.talks.insert(self.selected.clone(), (chat, title));
            }
            Shown::Workflow(id) => {
                if self.linked.as_ref() == Some(&chat) {
                    return;
                }
                self.linked = Some(chat.clone());
                let id = id.clone();
                let title = talk.title.clone();
                self.talks
                    .insert(self.selected.clone(), (chat.clone(), title));
                let work = cx.global::<Store>().spawn(|db| async move {
                    change_workflows(&db, |list| {
                        for it in list.iter_mut().filter(|it| it.id == id) {
                            it.chat = Some(chat.clone());
                        }
                    })
                    .await
                });
                self.watch(work, tr("Could not update the automation"), cx);
            }
        }
    }

    fn watch(
        &self,
        work: tokio::task::JoinHandle<anyhow::Result<()>>,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.overlays
            .update(cx, |overlays, cx| overlays.watch(work, failed, cx));
    }

    fn select(&mut self, shown: Shown, cx: &mut Context<Self>) {
        if self.selected == shown {
            return;
        }
        let known = self.talks.get(&shown).cloned();
        let talk = known.or_else(|| {
            let Shown::Workflow(id) = &shown else {
                return None;
            };
            let list = self.list.read(cx).value();
            let chat = list.iter().find(|it| &it.id == id)?.chat.clone()?;
            let title = self.chat_title(&chat, cx);
            Some((chat, title))
        });
        self.go(shown, talk, cx);
    }

    fn go(&mut self, shown: Shown, talk: Option<(String, SharedString)>, cx: &mut Context<Self>) {
        self.selected = shown;
        self.linked = talk.as_ref().map(|(chat, _)| chat.clone());
        assistant(cx).update(cx, |assistant, cx| match talk {
            Some((chat, title)) => assistant.open(Topic::Automations, &chat, &title, cx),
            None => assistant.new_talk(Topic::Automations, cx),
        });
        cx.notify();
    }

    fn chat_title(&self, chat: &str, cx: &gpui::App) -> SharedString {
        let chats = self.chats.read(cx).value();
        let found = chats.iter().find(|it| it.id == chat);
        found.map(|it| it.title.clone().into()).unwrap_or_default()
    }

    /// Its own title, or the one of its conversation while it has none.
    fn title(&self, workflow: &Workflow, cx: &gpui::App) -> SharedString {
        let own = workflow.title.trim();
        if own.is_empty() || tr("Untitled automation") == own {
            let chat = workflow.chat.as_deref().unwrap_or_default();
            let title = self.chat_title(chat, cx);
            if !title.trim().is_empty() {
                return title;
            }
        }
        workflow_title(workflow)
    }

    /// Makes an automation, from a conversation that has none when there is one.
    fn create(&mut self, from: Option<Chat>, cx: &mut Context<Self>) {
        let mut workflow = Workflow::new(&tr("Untitled automation"));
        if let Some(chat) = from {
            if !chat.title.trim().is_empty() {
                workflow.title = chat.title;
            }
            workflow.chat = Some(chat.id);
        }
        let title = SharedString::from(workflow.title.clone());
        let talk = workflow.chat.clone().map(|chat| (chat, title));
        let id = workflow.id.clone();
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { save_workflow(&db, workflow).await });
        cx.spawn(async move |this, cx| {
            let stored = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                if stored {
                    this.fresh = Some(id.clone());
                    this.go(Shown::Workflow(id), talk, cx);
                } else {
                    this.say_failed(tr("Could not update the automation"), cx);
                }
            });
        })
        .detach();
    }

    fn say_failed(&self, text: SharedString, cx: &mut Context<Self>) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say_failed(text, cx));
    }

    /// Turns off one that comes with the app.
    fn remove(&mut self, starter: Starter, cx: &mut Context<Self>) {
        let is_draft = preferences(cx).read(cx).settings().text(DRAFT) == starter.id();
        let mut values = vec![(starter.enabled(), false.into())];
        if is_draft {
            values.push((DRAFT, "".into()));
        }
        preferences(cx).update(cx, |it, cx| it.set(values, cx));
        let shown = Shown::Starter(starter);
        self.talks.remove(&shown);
        if self.selected == shown {
            self.select(Shown::Overview, cx);
        }
        self.overlays.update(cx, |overlays, cx| {
            overlays.say(tr("Automation removed"), None, cx);
        });
    }

    fn delete(&mut self, line: Line, cx: &mut Context<Self>) {
        let work = cx.global::<Store>().spawn(|db| async move {
            match line {
                Line::Workflow(id) => delete_workflow(&db, &id).await.map(|()| Some(id)),
                Line::Chat(chat) => store::delete_chat(&db, &chat.id).await.map(|()| None),
            }
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(Ok(gone)) => {
                    if let Some(gone) = gone.map(Shown::Workflow) {
                        this.talks.remove(&gone);
                        if this.selected == gone {
                            this.page = None;
                            this.select(Shown::Overview, cx);
                        }
                    }
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say(tr("Automation deleted"), None, cx);
                    });
                }
                failed => {
                    tracing::error!(?failed, "could not delete an automation");
                    this.say_failed(tr("Could not delete the automation"), cx);
                }
            });
        })
        .detach();
    }

    fn open_menu(
        &self,
        items: Vec<MenuItem>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, at, window, cx);
        });
    }

    fn remove_item(&self, starter: Starter, label: SharedString, cx: &Context<Self>) -> MenuItem {
        let view = cx.weak_entity();
        MenuItem::new("TrashIcon", label, move |_, cx| {
            let _ = view.update(cx, |view, cx| view.remove(starter, cx));
        })
    }

    fn delete_item(&self, line: Line, label: SharedString, cx: &Context<Self>) -> MenuItem {
        let view = cx.weak_entity();
        MenuItem::new("TrashIcon", label, move |_, cx| {
            let line = line.clone();
            let _ = view.update(cx, |view, cx| view.delete(line, cx));
        })
        .danger()
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Shown::Workflow(id) = &self.selected {
            let list = self.list.read(cx);
            let (list, loaded) = (list.value(), list.loaded());
            let Some(workflow) = list.iter().find(|it| &it.id == id).cloned() else {
                if loaded && self.fresh.as_ref() != Some(id) {
                    self.page = None;
                    self.select(Shown::Overview, cx);
                }
                return None;
            };
            self.fresh = None;
            let title = self.title(&workflow, cx);
            if let Some(Page::Workflow(page, _)) = &self.page
                && page.read(cx).id() == workflow.id
            {
                page.update(cx, |page, cx| page.set_title(title, cx));
                return Some(page.clone().into_any_element());
            }
            self.leave(cx);
            let (list, library) = (self.list.clone(), self.library.clone());
            let overlays = self.overlays.clone();
            let page = cx.new(|cx| WorkflowPage::new(workflow, list, library, overlays, cx));
            page.update(cx, |page, cx| page.set_title(title, cx));
            let asked = cx.subscribe_in(&page, window, |this, page, asked, window, cx| {
                let RemoveAsked(at) = asked;
                let line = Line::Workflow(page.read(cx).id().to_owned());
                let item = this.delete_item(line, tr("Delete automation"), cx);
                this.open_menu(vec![item], *at, window, cx);
            });
            self.page = Some(Page::Workflow(page.clone(), asked));
            return Some(page.into_any_element());
        }
        match (&self.selected, &self.page) {
            (Shown::Overview, Some(Page::Overview(page, _))) => {
                return Some(page.clone().into_any_element());
            }
            (Shown::Starter(starter), Some(Page::Starter(page, _)))
                if page.read(cx).starter() == *starter =>
            {
                return Some(page.clone().into_any_element());
            }
            _ => {}
        }
        self.leave(cx);
        if let Shown::Starter(starter) = self.selected {
            let overlays = self.overlays.clone();
            let page = cx.new(|cx| StarterPage::new(starter, overlays, cx));
            let asked = cx.subscribe_in(&page, window, move |this, _, asked, window, cx| {
                let RemoveAsked(at) = asked;
                let item = this.remove_item(starter, tr("Remove automation"), cx);
                this.open_menu(vec![item], *at, window, cx);
            });
            self.page = Some(Page::Starter(page.clone(), asked));
            return Some(page.into_any_element());
        }
        let page = cx.new(OverviewPage::new);
        let asked = cx.subscribe(&page, |_, _, open: &OpenSource, cx| {
            let (note, ms) = (open.note.clone(), open.ms);
            cx.emit(AutomationsViewEvent::OpenNote { note, ms });
        });
        self.page = Some(Page::Overview(page.clone(), asked));
        Some(page.into_any_element())
    }

    fn leave(&self, cx: &mut Context<Self>) {
        if let Some(save) = self.save(cx) {
            save.detach();
        }
    }

    fn render_starter(
        &self,
        starter: Starter,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.selected == Shown::Starter(starter);
        let id = format!("automation-{}", starter.id());
        row(id, starter.title(), None, active, window)
            .child(
                div()
                    .size_4()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(kit::mark(16., window)),
            )
            .child(name(starter.title()))
            .on_click(cx.listener(move |this, _, _, cx| this.select(Shown::Starter(starter), cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.select(Shown::Starter(starter), cx);
                    let view = cx.weak_entity();
                    let edit = MenuItem::new("PencilIcon", tr("Edit"), move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.select(Shown::Starter(starter), cx);
                        });
                    });
                    let remove = this.remove_item(starter, tr("Remove"), cx).apart();
                    this.open_menu(vec![edit, remove], event.position, window, cx);
                }),
            )
            .into_any_element()
    }

    fn open_line(&mut self, line: Line, cx: &mut Context<Self>) {
        match line {
            Line::Workflow(id) => self.select(Shown::Workflow(id), cx),
            Line::Chat(chat) => self.create(Some(chat), cx),
        }
    }

    fn render_line(
        &self,
        line: Line,
        title: SharedString,
        detail: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let (id, active) = match &line {
            Line::Workflow(id) => (id, self.selected == Shown::Workflow(id.clone())),
            Line::Chat(chat) => (&chat.id, false),
        };
        let (opened, menu) = (line.clone(), line.clone());
        row(
            format!("automation-{id}"),
            title.clone(),
            Some(detail.clone()),
            active,
            window,
        )
        .child(icon("ZapIcon", px(16.), colors.icon_muted))
        .child(
            div().min_w_0().flex_1().child(name(title)).child(
                div()
                    .truncate()
                    .text_size(TEXT_SMALL)
                    .text_color(colors.text_muted)
                    .child(detail),
            ),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.open_line(opened.clone(), cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let (view, line) = (cx.weak_entity(), menu.clone());
                let edit = MenuItem::new("PencilIcon", tr("Edit"), move |_, cx| {
                    let line = line.clone();
                    let _ = view.update(cx, |view, cx| view.open_line(line, cx));
                });
                let delete = this.delete_item(menu.clone(), tr("Delete"), cx).apart();
                this.open_menu(vec![edit, delete], event.position, window, cx);
            }),
        )
        .into_any_element()
    }

    fn render_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let query = self.query.read(cx).buffer.text.trim().to_lowercase();
        let found = |text: &str| text.to_lowercase().contains(&query);
        let starters: Vec<_> = Starter::ALL
            .into_iter()
            .filter(|it| found(&it.title()) || found(&it.description()))
            .map(|it| self.render_starter(it, window, cx))
            .collect();
        let list = self.list.read(cx).value();
        let chats = self.chats.read(cx).value();
        let own = list.iter().map(|it| {
            let state = if it.enabled {
                tr("Enabled")
            } else {
                tr("Draft")
            };
            (Line::Workflow(it.id.clone()), self.title(it, cx), state)
        });
        let of_starters = |chat: &Chat| self.talks.values().any(|(id, _)| *id == chat.id);
        let alone = chats.iter().filter(|chat| {
            let has = |it: &Workflow| it.chat.as_ref() == Some(&chat.id);
            !list.iter().any(has) && self.linked.as_ref() != Some(&chat.id) && !of_starters(chat)
        });
        let alone = alone.map(|chat| {
            let title = match chat.title.trim() {
                "" => tr("Untitled automation"),
                title => title.to_owned().into(),
            };
            let at = chrono::DateTime::parse_from_rfc3339(&chat.created_at);
            let at = at.map(|at| ago(at.to_utc())).unwrap_or_default();
            (Line::Chat(chat.clone()), title, at)
        });
        let mine: Vec<_> = own
            .chain(alone)
            .filter(|(_, title, _)| found(title))
            .collect();
        let mine: Vec<_> = mine
            .into_iter()
            .map(|(line, title, detail)| self.render_line(line, title, detail, window, cx))
            .collect();
        let header = list_header(tr("Automations")).child(
            icon_button("automations-add", tr("New automation"), "PlusIcon", window)
                .on_click(cx.listener(|this, _, _, cx| this.create(None, cx))),
        );
        let is_empty = starters.is_empty() && mine.is_empty();
        let part = |title, rows: Vec<AnyElement>| {
            (!rows.is_empty()).then(|| {
                div()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(small_label(title, window))
                    .children(rows)
            })
        };
        list_column(cx)
            .child(header)
            .child(field(self.query.clone(), Some("Search01Icon"), window).flex_shrink_0())
            .child(
                div()
                    .id("automations-list")
                    .mt_2()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(part(tr("Get started"), starters))
                    .children(part(tr("My automations"), mine))
                    .when(is_empty, |view| {
                        view.child(
                            div()
                                .px_3()
                                .py_8()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_2()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(icon("ZapIcon", px(32.), colors.icon_faint))
                                .child(tr("No automations found")),
                        )
                    }),
            )
    }
}

/// An automation, or a conversation that asked for one and has none.
#[derive(Clone)]
enum Line {
    Workflow(String),
    Chat(Chat),
}

fn row(
    id: String,
    title: SharedString,
    detail: Option<SharedString>,
    active: bool,
    window: &Window,
) -> gpui::Stateful<gpui::Div> {
    let colors = theme(window);
    let label = match detail {
        Some(detail) => format!("{title}, {detail}").into(),
        None => title,
    };
    div()
        .debug_selector(|| id.clone())
        .id(SharedString::from(id))
        .a11y_option(label, active)
        .w_full()
        .px(px(10.))
        .py_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(radius::MD)
        .text_size(px(14.))
        .cursor_pointer()
        .map(|view| {
            if active {
                view.bg(colors.layer_2)
            } else {
                view.hover(|view| view.bg(colors.overlay_hover))
            }
        })
}

fn name(title: SharedString) -> gpui::Div {
    div()
        .min_w_0()
        .flex_1()
        .truncate()
        .font_weight(MEDIUM)
        .child(title)
}

fn put<V>(input: &Entity<TextInput>, text: &str, cx: &mut Context<V>) {
    if input.read(cx).buffer.text != text {
        input.update(cx, |input, cx| input.set_text(text.to_owned(), cx));
    }
}

impl Render for AutomationsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let page = self.page(window, cx);
        div()
            .size_full()
            .flex()
            .child(self.render_list(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(colors.bg_base)
                    .border_l_1()
                    .border_color(colors.border_muted)
                    .children(page),
            )
    }
}
