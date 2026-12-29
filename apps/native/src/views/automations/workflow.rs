//! An automation that the person makes: when it runs, and what it does then.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use anlg_automation_runtime::ScheduleFrequency;
use chrono::{Days, NaiveDate, NaiveTime};
use gpui::{
    AnyElement, App, Context, Div, Entity, EventEmitter, Render, SharedString, Subscription, Task,
    Window, div, prelude::*, px,
};

use super::{RemoveAsked, kit, put};
use crate::{
    i18n::{fill, tr, whole_weekday_name},
    library::{Library, Live},
    store::{
        self, Action, Conditions, NoteTypes, Period, Step, Store, Templates, Trigger, Workflow,
        create_folder, is_time, save_workflow,
    },
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, icon, icon_button, text_button},
        controls::select_button,
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
    },
    views::{
        menu::MenuItem,
        note_filing::{self, NEW},
        overlays::{Anchor, Overlays, succeeded},
        picker::{FolderChoices, Picker, folder_choices},
        saver::Saver,
        settings::select,
        task_list::folder_chip,
    },
};

const FIELD: f32 = 320.;
const TRIGGERS: [Trigger; 5] = [
    Trigger::NoteEnhanced,
    Trigger::MeetingCompleted,
    Trigger::SpeakersNamed,
    Trigger::Tagged,
    Trigger::Schedule,
];

fn trigger_name(trigger: Trigger) -> SharedString {
    match trigger {
        Trigger::NoteEnhanced => tr("After the meeting summary is ready"),
        Trigger::MeetingCompleted => tr("After the meeting ends"),
        Trigger::SpeakersNamed => tr("After every speaker is named"),
        Trigger::Tagged => tr("When a note is put in a folder"),
        Trigger::Schedule => tr("On a schedule"),
    }
}

fn step_name(action: &Action) -> SharedString {
    match action {
        Action::MarkdownExport { .. } => tr("Export the meeting as Markdown"),
        Action::SummaryTemplate { .. } => tr("Use a summary template"),
        Action::RegenerateSummary => tr("Regenerate the summary"),
        Action::MoveToFolder { .. } => tr("Move the note to a folder"),
        Action::MeetingDigest { .. } => tr("Write a digest of recent meetings"),
    }
}

/// What a step can be, as it is before the person sets it up.
fn new_actions() -> [Action; 5] {
    [
        Action::MarkdownExport {
            directory: String::new(),
            options: None,
        },
        Action::SummaryTemplate {
            template_id: String::new(),
        },
        Action::RegenerateSummary,
        Action::MoveToFolder {
            folder_path: String::new(),
        },
        Action::MeetingDigest {
            period: Period::default(),
            folder_path: String::new(),
        },
    ]
}

pub fn workflow_title(workflow: &Workflow) -> SharedString {
    match workflow.title.trim() {
        "" => tr("Untitled automation"),
        title => title.to_owned().into(),
    }
}

/// `9:30` as `09:30`.
fn typed_time(text: &str) -> Option<String> {
    let time = NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()?;
    Some(time.format("%H:%M").to_string()).filter(|text| is_time(text))
}

/// The automation, stored as it is changed.
pub struct WorkflowPage {
    workflow: Workflow,
    list: Entity<Live<Vec<Workflow>>>,
    /// What the header says, which the conversation can give.
    title: SharedString,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    templates: Entity<Live<Templates>>,
    types: Entity<Live<NoteTypes>>,
    time: Entity<TextInput>,
    /// The names of the files, by the step that writes them.
    filenames: HashMap<String, (Entity<TextInput>, Subscription)>,
    anchors: RefCell<HashMap<SharedString, Anchor>>,
    /// Something was typed that is not on its way to the database.
    unsaved: bool,
    saver: Saver,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<RemoveAsked> for WorkflowPage {}

impl WorkflowPage {
    pub fn new(
        workflow: Workflow,
        list: Entity<Live<Vec<Workflow>>>,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let templates = Live::new(
            &["templates"],
            |db| Box::pin(async move { store::load_templates(&db).await }),
            cx,
        );
        let types = Live::new(
            &["note_types"],
            |db| Box::pin(async move { store::load_note_types(&db, None).await }),
            cx,
        );
        let time = cx.new(|cx| {
            let mut input = TextInput::new("17:00", cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Time"));
            input.set_text(workflow.schedule.time.clone(), cx);
            input
        });
        let subscriptions = [
            cx.observe(&list, |this, _, cx| this.follow(cx)),
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.observe(&templates, |_, _, cx| cx.notify()),
            cx.observe(&types, |_, _, cx| cx.notify()),
            cx.subscribe(&time, |this, input, event, cx| {
                let typed = typed_time(&input.read(cx).buffer.text);
                match event {
                    InputEvent::Changed => {
                        if let Some(time) = typed {
                            this.workflow.schedule.time = time;
                            this.typed(cx);
                        }
                    }
                    InputEvent::Submitted => {
                        put(&input, &this.workflow.schedule.time, cx);
                        this.store(cx);
                    }
                    InputEvent::Rejected => {}
                }
                cx.notify();
            }),
        ];
        let mut page = Self {
            title: workflow_title(&workflow),
            workflow,
            list,
            library,
            overlays,
            templates,
            types,
            time,
            filenames: HashMap::new(),
            anchors: RefCell::default(),
            unsaved: false,
            saver: Saver::default(),
            _subscriptions: subscriptions,
        };
        page.show_filenames(cx);
        page
    }

    pub fn id(&self) -> &str {
        &self.workflow.id
    }

    pub fn set_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
        if self.title != title {
            self.title = title;
            cx.notify();
        }
    }

    /// Shows what changed elsewhere, unless there is something here to store.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let list = self.list.read(cx);
        let read_at = list.read_at();
        let found = list.value().iter().find(|it| it.id == self.id()).cloned();
        let Some(found) = found else {
            return;
        };
        if self.unsaved || self.saver.is_ahead_of(read_at) {
            self.workflow.last_run = found.last_run;
        } else if self.workflow != found {
            put(&self.time, &found.schedule.time, cx);
            self.workflow = found;
            self.show_filenames(cx);
        }
        cx.notify();
    }

    /// Makes the fields of the steps that write files, and puts in them what
    /// changed elsewhere.
    fn show_filenames(&mut self, cx: &mut Context<Self>) {
        let names: HashMap<_, _> = self
            .workflow
            .steps
            .iter()
            .filter_map(|step| match &step.action {
                Action::MarkdownExport { options, .. } => {
                    let options = options.clone().unwrap_or_default();
                    Some((step.id.clone(), options.filename))
                }
                _ => None,
            })
            .collect();
        self.filenames.retain(|step, _| names.contains_key(step));
        for (step, name) in names {
            if let Some((input, _)) = self.filenames.get(&step) {
                put(input, &name, cx);
                continue;
            }
            let input = kit::filename_input(&name, cx);
            let of = step.clone();
            let typed = cx.subscribe(&input, move |this, input, event, cx| match event {
                InputEvent::Changed => {
                    let name = input.read(cx).buffer.text.clone();
                    this.change_step(&of, |action| {
                        if let Action::MarkdownExport { options, .. } = action {
                            options.get_or_insert_default().filename = name;
                        }
                    });
                    this.typed(cx);
                }
                InputEvent::Submitted => this.store(cx),
                InputEvent::Rejected => {}
            });
            self.filenames.insert(step, (input, typed));
        }
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.unsaved = true;
        self.saver.after_typing(cx, |this, cx| this.store(cx));
    }

    fn change_step(&mut self, step: &str, change: impl FnOnce(&mut Action)) {
        if let Some(step) = self.workflow.steps.iter_mut().find(|it| it.id == step) {
            change(&mut step.action);
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Workflow), cx: &mut Context<Self>) {
        change(&mut self.workflow);
        self.show_filenames(cx);
        self.store(cx);
        cx.notify();
    }

    fn store(&mut self, cx: &mut Context<Self>) {
        self.unsaved = true;
        if let Some(save) = self.save(cx) {
            save.detach();
        }
    }

    /// Stores what was changed since the last time. The page can be gone when it
    /// ends.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if !std::mem::take(&mut self.unsaved) {
            return None;
        }
        self.workflow.enabled &= self.workflow.is_ready();
        let next = self.workflow.clone();
        let work = self
            .saver
            .write(|db| async move { save_workflow(&db, next).await }, cx);
        let overlays = self.overlays.clone();
        Some(cx.spawn(async move |this, cx| {
            let stored = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                this.list.update(cx, Live::reload);
            });
            if !stored {
                overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not update the automation"), cx);
                });
            }
        }))
    }

    fn anchor(&self, id: &SharedString) -> Anchor {
        let mut anchors = self.anchors.borrow_mut();
        anchors.entry(id.clone()).or_default().clone()
    }

    /// A choice that changes the automation.
    #[allow(clippy::too_many_arguments)]
    fn render_select(
        &self,
        id: impl Into<SharedString>,
        label: SharedString,
        shown: SharedString,
        value: &str,
        options: Vec<(String, SharedString)>,
        change: impl Fn(&mut Workflow, &str) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let id = id.into();
        let page = cx.weak_entity();
        let pick = move |picked: &str, cx: &mut App| {
            let _ = page.update(cx, |page, cx| page.change(|it| change(it, picked), cx));
        };
        select(
            id.clone(),
            label,
            shown,
            value,
            options,
            Rc::new(pick),
            &self.anchor(&id),
            &self.overlays,
            window,
        )
        .w_full()
        .max_w(px(FIELD))
    }

    fn choose_type(&mut self, subtype: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (types, page, shown) = (self.types.clone(), cx.weak_entity(), cx.weak_entity());
        let placeholder = if subtype {
            tr("Search or create subtype")
        } else {
            tr("Search or create type")
        };
        let picker = cx.new(|cx| {
            Picker::new(
                placeholder,
                tr("Nothing here yet."),
                move |query, cx| {
                    let types = types.read(cx).value();
                    let chosen = shown
                        .read_with(cx, |page, _| page.workflow.conditions.clone())
                        .unwrap_or_default();
                    let kind = chosen.note_type_id.unwrap_or_default();
                    let sub = chosen.note_subtype_id.unwrap_or_default();
                    if subtype {
                        note_filing::choices(&types, &kind, &sub, query)
                    } else {
                        note_filing::choices(&types, "", &kind, query)
                    }
                },
                move |key, _, cx| {
                    let _ = page.update(cx, |page, cx| page.type_chosen(subtype, key, cx));
                },
                cx,
            )
        });
        let position = self.anchor(&type_field(subtype)).below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn type_chosen(&mut self, subtype: bool, key: &str, cx: &mut Context<Self>) {
        let kind = self.workflow.conditions.note_type_id.clone();
        if !subtype && Some(key) == kind.as_deref() {
            return;
        }
        let put = move |page: &mut Self, id: String, cx: &mut Context<Self>| {
            let id = Some(id).filter(|id| !id.is_empty());
            page.change(
                |it| {
                    // Another type has other subtypes.
                    if !subtype {
                        it.conditions = Conditions::default();
                        it.conditions.note_type_id = id;
                    } else if it.conditions.note_type_id == kind {
                        it.conditions.note_subtype_id = id;
                    }
                },
                cx,
            );
        };
        let Some(name) = key.strip_prefix(NEW).map(str::to_owned) else {
            put(self, key.to_owned(), cx);
            return;
        };
        let parent = self.workflow.conditions.note_type_id.clone();
        let parent = parent.filter(|_| subtype).unwrap_or_default();
        let said = fill(tr("Could not create \"{nextName}\"."), "nextName", &name);
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::create_note_type(&db, &parent, &name).await });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Ok(id)) => put(this, id, cx),
                failed => {
                    tracing::error!(?failed, "could not create a type of note");
                    this.overlays
                        .update(cx, |overlays, cx| overlays.say_failed(said, cx));
                }
            });
        })
        .detach();
    }

    /// The folder that a note is put in to start it.
    fn choose_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (library, page) = (self.library.clone(), cx.weak_entity());
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find or create a folder..."),
                tr("No folders yet."),
                move |query, cx| {
                    let options = FolderChoices {
                        can_create: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    let path = path.to_owned();
                    let _ = page.update(cx, |page, cx| page.tag_chosen(path, cx));
                },
                cx,
            )
        });
        let position = self.anchor(&"tag".into()).below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn tag_chosen(&mut self, path: String, cx: &mut Context<Self>) {
        if self.library.read(cx).contents().folders.contains(&path) {
            self.change(|it| it.tag = path, cx);
            return;
        }
        let store = cx.global::<Store>();
        let files = store.files();
        let work = store.spawn(|db| async move { create_folder(&db, &files, &path).await });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Ok(path)) => this.change(|it| it.tag = path, cx),
                failed => {
                    tracing::error!(?failed, "could not create a folder");
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not create the folder."), cx);
                    });
                }
            });
        })
        .detach();
    }

    fn open_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let trigger = self.workflow.trigger;
        let items = new_actions()
            .into_iter()
            .filter(|action| action.goes_with(trigger))
            .map(|action| {
                let page = cx.weak_entity();
                MenuItem::choice(step_name(&action), false, move |_, cx| {
                    let step = Step::new(action.clone());
                    let _ = page.update(cx, |page, cx| page.change(|it| it.steps.push(step), cx));
                })
            })
            .collect();
        let position = self.anchor(&"add".into()).below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn render_schedule(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let schedule = &self.workflow.schedule;
        let is_daily = schedule.frequency == ScheduleFrequency::Daily;
        let name = |daily| {
            if daily {
                tr("Every day")
            } else {
                tr("Every week")
            }
        };
        let often = [("daily", true), ("weekly", false)];
        let often = self.render_select(
            "frequency",
            tr("How often"),
            name(is_daily),
            if is_daily { "daily" } else { "weekly" },
            often.map(|(id, daily)| (id.into(), name(daily))).into(),
            |it, picked| {
                it.schedule.frequency = if picked == "daily" {
                    ScheduleFrequency::Daily
                } else {
                    ScheduleFrequency::Weekly
                };
            },
            window,
            cx,
        );
        let weekday = (!is_daily).then(|| {
            let days: Vec<_> = (0..7)
                .map(|day| (day.to_string(), SharedString::from(weekday(day))))
                .collect();
            self.render_select(
                "weekday",
                tr("Day of the week"),
                weekday(schedule.weekday).into(),
                &schedule.weekday.to_string(),
                days,
                |it, picked| it.schedule.weekday = picked.parse().unwrap_or_default(),
                window,
                cx,
            )
            .w(px(144.))
        });
        let is_wrong = typed_time(&self.time.read(cx).buffer.text).is_none();
        div()
            .mt_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(often.w(px(144.)))
            .children(weekday)
            .child(
                crate::ui::components::field(self.time.clone(), None, window)
                    .w(px(72.))
                    .when(is_wrong, |view| view.border_color(colors.danger)),
            )
            .child(
                kit::quiet(
                    tr("Runs while Librelog is open. If it was closed at that time, it runs when it opens again the same day."),
                    window,
                )
                .w_full(),
            )
    }

    fn render_tag(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let id = SharedString::from("tag");
        let folder = if self.workflow.tag.is_empty() {
            button(
                "workflow-tag",
                tr("Choose a folder"),
                "Folder01Icon",
                window,
            )
            .debug_selector(|| "workflow-tag".into())
            .relative()
            .child(self.anchor(&id).track())
            .on_click(cx.listener(|this, _, window, cx| this.choose_tag(window, cx)))
            .into_any_element()
        } else {
            let label = fill(tr("Remove {path}"), "path", &self.workflow.tag);
            let remove = cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                this.change(|it| it.tag.clear(), cx);
            });
            folder_chip(&self.workflow.tag, label, false, window, remove).into_any_element()
        };
        let text = tr("Its subfolders count too. Runs once per note, when the note goes in.");
        div()
            .mt_3()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(folder)
            .child(kit::quiet(text, window))
    }

    fn render_conditions(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let types = self.types.read(cx).value();
        let Conditions {
            note_type_id,
            note_subtype_id,
        } = &self.workflow.conditions;
        let kind = note_type_id.as_deref().and_then(|id| types.find(id));
        let sub = note_subtype_id.as_deref().and_then(|id| types.find(id));
        let missing = self.types.read(cx).loaded() && note_type_id.is_some() && kind.is_none();
        let field = |subtype: bool, cx: &mut Context<Self>| {
            let (label, nothing, chosen) = if subtype {
                (tr("Subtype"), tr("No subtype"), sub)
            } else {
                (tr("Type"), tr("No type"), kind)
            };
            let shown = chosen.map(|it| it.name.clone().into());
            let id = type_field(subtype);
            select_button(
                id.clone(),
                label,
                shown.clone().unwrap_or(nothing),
                shown.is_none(),
                window,
            )
            .w_full()
            .child(self.anchor(&id).track())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_type(subtype, window, cx);
            }))
        };
        let explained = if missing {
            kit::trouble(
                tr(
                    "The note type this automation applied to was deleted, so it matches no note. Choose another type or clear it.",
                ),
                window,
            )
        } else {
            let text = match (note_type_id, note_subtype_id) {
                (None, _) => tr("Every note. Choose a type to run only for those notes."),
                (_, None) => tr("Notes of this type, whatever their subtype."),
                _ => tr("Only notes of this subtype."),
            };
            kit::quiet(text, window)
        };
        div()
            .mt_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(kit::heading(tr("Applies to")))
            .child(
                div()
                    .w_full()
                    .max_w(px(FIELD))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(field(false, cx))
                    // One that is gone can be cleared too.
                    .when(kind.is_some(), |view| view.child(field(true, cx))),
            )
            .child(explained)
    }

    fn render_trigger(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let trigger = self.workflow.trigger;
        let options = TRIGGERS.map(|it| (format!("{it:?}"), trigger_name(it)));
        let choice = self.render_select(
            "trigger",
            tr("When this happens"),
            trigger_name(trigger),
            &format!("{trigger:?}"),
            options.into(),
            |it, picked| {
                let found = TRIGGERS.into_iter().find(|it| format!("{it:?}") == picked);
                it.trigger = found.unwrap_or(it.trigger);
            },
            window,
            cx,
        );
        let more = match trigger {
            Trigger::Schedule => Some(self.render_schedule(window, cx)),
            Trigger::Tagged => Some(self.render_tag(window, cx)),
            Trigger::SpeakersNamed => {
                let text = tr("Runs once per note, when you name its last unnamed speaker.");
                Some(kit::quiet(text, window).mt_2())
            }
            _ => None,
        };
        let content = div()
            .mt_3()
            .child(choice)
            .children(more)
            .child(self.render_conditions(window, cx));
        let title = div()
            .child(tr("When this happens"))
            .child(kit::badge(tr("Trigger"), window));
        kit::step_card(
            "1".into(),
            true,
            title,
            vec![content.into_any_element()],
            window,
        )
    }

    fn render_step(&self, at: usize, step: &Step, window: &Window, cx: &mut Context<Self>) -> Div {
        let fits = step.action.goes_with(self.workflow.trigger);
        let id = step.id.clone();
        let title = div()
            .w_full()
            .child(fill(tr("Then {0}"), "0", &(at + 1).to_string()))
            .child(kit::badge(tr("Action"), window))
            .when(!fits || !step.action.is_ready(), |view| {
                view.child(kit::badge(tr("Needs setup"), window))
            })
            .child(div().flex_1())
            .child(
                icon_button(
                    SharedString::from(format!("remove-step-{at}")),
                    tr("Remove step"),
                    "TrashIcon",
                    window,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(|it| it.steps.retain(|step| step.id != id), cx);
                })),
            );
        let content = div()
            .mt_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_size(TEXT_XS).child(step_name(&step.action)))
            .when(!fits, |view| {
                let text = tr("This action is not available for this trigger. Remove it or choose another trigger.");
                view.child(kit::trouble(text, window))
            })
            .child(self.render_config(at, step, window, cx));
        kit::step_card(
            "+".into(),
            false,
            title,
            vec![content.into_any_element()],
            window,
        )
    }

    fn render_config(
        &self,
        at: usize,
        step: &Step,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let folders = self.library.read(cx).contents();
        let folders = || {
            let folders = folders.folders.iter();
            folders.map(|path| (path.clone(), path.clone().into()))
        };
        let edit = |set: fn(&mut Action, &str)| {
            let id = step.id.clone();
            move |it: &mut Workflow, picked: &str| {
                if let Some(step) = it.steps.iter_mut().find(|it| it.id == id) {
                    set(&mut step.action, picked);
                }
            }
        };
        let view = div().flex().flex_col().gap_2();
        match &step.action {
            Action::MarkdownExport { directory, options } => {
                self.render_export(at, step, directory, options.as_ref(), window, cx)
            }
            Action::RegenerateSummary => view.child(kit::quiet(
                tr("Generates the note's summary again, for example so it uses the names you just gave the speakers."),
                window,
            )),
            Action::SummaryTemplate { template_id } => {
                let live = self.templates.read(cx);
                let (templates, loaded) = (live.value(), live.loaded());
                let name = |title: &str| match title.trim() {
                    "" => tr("Untitled template"),
                    title => title.to_owned().into(),
                };
                let list = templates.list.iter();
                let list: Vec<_> = list.map(|it| (it.id.clone(), name(&it.text.title))).collect();
                let found = list.iter().find(|(id, _)| id == template_id);
                let missing = loaded && !template_id.is_empty() && found.is_none();
                let shown = match found {
                    Some((_, name)) => name.clone(),
                    None if missing => tr("Deleted template"),
                    None => tr("Choose a template"),
                };
                let explained = if missing {
                    let text = tr("This template was deleted, so summaries fall back to the default template.");
                    kit::trouble(text, window)
                } else {
                    kit::quiet(
                        tr("Used whenever Librelog creates this note's summary. A template chosen in the note itself comes first, and a summary that already exists keeps its template when it is regenerated."),
                        window,
                    )
                };
                let change = edit(|action, picked| {
                    if let Action::SummaryTemplate { template_id } = action {
                        *template_id = picked.into();
                    }
                });
                let (id, label) = (format!("template-{at}"), tr("Choose a template"));
                view.child(self.render_select(id, label, shown, template_id, list, change, window, cx))
                    .child(explained)
            }
            Action::MoveToFolder { folder_path } => {
                let known: Vec<_> = folders().collect();
                let missing = !folder_path.is_empty()
                    && self.library.read(cx).loaded()
                    && !known.iter().any(|(path, _)| path == folder_path);
                let shown = if folder_path.is_empty() {
                    tr("Choose a folder")
                } else {
                    folder_path.clone().into()
                };
                let explained = if missing {
                    let text = tr("This folder no longer exists. Choose another one.");
                    Some(kit::trouble(text, window))
                } else {
                    known.is_empty().then(|| {
                        kit::quiet(tr("Create a folder in the sidebar first."), window)
                    })
                };
                let change = edit(|action, picked| {
                    if let Action::MoveToFolder { folder_path } = action {
                        *folder_path = picked.into();
                    }
                });
                let (id, label) = (format!("folder-{at}"), tr("Choose a folder"));
                view.child(self.render_select(id, label, shown, folder_path, known, change, window, cx))
                    .children(explained)
            }
            Action::MeetingDigest {
                period,
                folder_path,
            } => {
                let name = |period| match period {
                    Period::Week => tr("Weekly recap: the last 7 days"),
                    Period::Day => tr("Daily context pack: the last day"),
                };
                let periods = [("week", Period::Week), ("day", Period::Day)];
                let chosen = if *period == Period::Day { "day" } else { "week" };
                let change = edit(|action, picked| {
                    if let Action::MeetingDigest { period, .. } = action {
                        *period = if picked == "day" { Period::Day } else { Period::Week };
                    }
                });
                let periods = periods.map(|(id, period)| (id.into(), name(period))).into();
                let (id, label, shown) = (format!("period-{at}"), tr("Digest"), name(*period));
                let period =
                    self.render_select(id, label, shown, chosen, periods, change, window, cx);
                let change = edit(|action, picked| {
                    if let Action::MeetingDigest { folder_path, .. } = action {
                        *folder_path = picked.into();
                    }
                });
                let none = (String::new(), tr("No folder"));
                let shown = if folder_path.is_empty() {
                    tr("No folder")
                } else {
                    folder_path.clone().into()
                };
                let (id, label) = (format!("folder-{at}"), tr("Folder for the digest"));
                let folders = std::iter::once(none).chain(folders()).collect();
                let folder =
                    self.render_select(id, label, shown, folder_path, folders, change, window, cx);
                view.child(period).child(folder).child(kit::quiet(
                    tr("Your AI model reads the summaries and notes of the meetings in that period (sensitive and locked notes are left out) and writes a new note with highlights, decisions, commitments and open questions."),
                    window,
                ))
            }
        }
    }

    fn render_export(
        &self,
        at: usize,
        step: &Step,
        directory: &str,
        options: Option<&anlg_meeting_files::MarkdownExportOptions>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = step.id.clone();
        let choose = cx.listener(move |_, _: &gpui::ClickEvent, _, cx| {
            let id = id.clone();
            kit::choose_directory(cx, move |this: &mut Self, folder, cx| {
                this.set_directory(&id, folder, cx);
            });
        });
        let (page, id) = (cx.weak_entity(), step.id.clone());
        let change = move |next, cx: &mut App| {
            let _ = page.update(cx, |page: &mut Self, cx| {
                page.change_step(&id, |action| {
                    if let Action::MarkdownExport { options, .. } = action {
                        *options = Some(next);
                    }
                });
                page.change(|_| {}, cx);
            });
        };
        let options = options.cloned().unwrap_or_default();
        let name = self.filenames.get(&step.id).map(|(input, _)| input.clone());
        div()
            .child(kit::directory_row(
                format!("directory-{at}").into(),
                directory.trim(),
                choose,
                window,
            ))
            .children(name.map(|name| {
                let id = format!("step-{at}");
                kit::export_options(&id, &options, name, true, Rc::new(change), window)
            }))
    }

    /// Where a step writes its files.
    pub fn set_directory(&mut self, step: &str, folder: String, cx: &mut Context<Self>) {
        self.change_step(step, |action| {
            if let Action::MarkdownExport { directory, .. } = action {
                *directory = folder;
            }
        });
        self.change(|_| {}, cx);
    }

    fn render_add(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let id = SharedString::from("add");
        div()
            .p_4()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .rounded(px(12.))
            .border_1()
            .border_dashed()
            .border_color(colors.border_base)
            .bg(colors.muted.opacity(0.2))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(MEDIUM)
                            .child(tr("Add an action")),
                    )
                    .child(
                        kit::quiet(
                            tr("Stack another destination. Steps run top to bottom."),
                            window,
                        )
                        .mt_1(),
                    ),
            )
            .child(
                button("add-step", tr("Add step"), "PlusIcon", window)
                    .debug_selector(|| "add-step".into())
                    .flex_shrink_0()
                    .relative()
                    .child(self.anchor(&id).track())
                    .on_click(cx.listener(|this, _, window, cx| this.open_steps(window, cx))),
            )
    }
}

fn type_field(subtype: bool) -> SharedString {
    if subtype {
        "workflow-subtype".into()
    } else {
        "workflow-type".into()
    }
}

fn weekday(day: u32) -> String {
    // A Sunday, which is the day 0.
    let sunday = NaiveDate::from_ymd_opt(2026, 12, 20).expect("a day of the calendar");
    whole_weekday_name(sunday + Days::new(day.into()))
}

impl Render for WorkflowPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let ready = self.workflow.is_ready();
        let steps: Vec<AnyElement> = self
            .workflow
            .steps
            .iter()
            .enumerate()
            .flat_map(|(at, step)| [kit::then(window), self.render_step(at, step, window, cx)])
            .map(IntoElement::into_any_element)
            .collect();
        let title = div()
            .child(tr("Workflow"))
            .child(kit::state_badge(self.workflow.enabled, window));
        let last_run = self.workflow.last_run.as_ref();
        let last_run = last_run.map(|run| kit::last_run(run, window));
        let card = kit::card(window)
            .child(kit::card_header(
                title,
                tr("Add a trigger, then stack actions like Zapier."),
                Vec::new(),
                window,
            ))
            .child(
                div()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.render_trigger(window, cx))
                    .children(steps)
                    .child(kit::then(window))
                    .child(self.render_add(window, cx)),
            )
            .when(!ready || last_run.is_some(), |view| {
                let text = tr("Add at least one configured action before enabling.");
                view.child(
                    div()
                        .px_5()
                        .py_4()
                        .border_t_1()
                        .border_color(colors.border_muted)
                        .when(!ready, |view| view.child(kit::quiet(text, window)))
                        .children(last_run),
                )
            });
        let switch = if self.workflow.enabled {
            text_button("automation-disable", tr("Disable"), window)
                .on_click(cx.listener(|this, _, _, cx| this.change(|it| it.enabled = false, cx)))
        } else {
            kit::ready_button(
                kit::enable_button(window),
                (!ready).then(|| tr("Add and configure at least one action first.")),
                cx.listener(|this, _, _, cx| this.change(|it| it.enabled = true, cx)),
            )
        };
        let more =
            kit::more_button(window).on_click(cx.listener(|_, event: &gpui::ClickEvent, _, cx| {
                cx.emit(RemoveAsked(event.position()))
            }));
        kit::page(
            icon("ZapIcon", px(16.), colors.icon_base),
            self.title.clone(),
            div().flex().items_center().gap_2().child(switch).child(more),
            vec![
                kit::quiet(
                    tr("Add a trigger and actions. Chat on the right can help you refine the workflow."),
                    window,
                )
                .text_size(px(14.))
                .line_height(px(22.))
                .into_any_element(),
                card.into_any_element(),
            ],
        )
        .debug_selector(|| "workflow-page".into())
        .id("workflow-page")
        .a11y_group(gpui::Role::Group, self.title.clone())
    }
}
