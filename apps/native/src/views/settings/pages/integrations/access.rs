//! What one agent may read and do.

use std::collections::BTreeSet;

use anlg_agent_access::{AgentConnection, AgentScope, UpdateAgentConnection};
use gpui::{
    AnyElement, App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
};

use super::{agents, off};
use crate::{
    i18n::{fill, tr},
    store::Store,
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, field, floating, icon_button, primary_button, segment, segments,
            text_button,
        },
        controls::switch,
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
    views::settings::{SettingsView, index::fold},
};

/// The folders offered while one is typed.
const OFFERED: usize = 6;

#[derive(Clone, Copy, PartialEq)]
enum Meetings {
    Some,
    All,
    None,
}

/// The folders there are, and those that some tags became.
#[derive(Default)]
struct Folders {
    all: Vec<String>,
    of_tags: Vec<(String, String)>,
}

pub struct AccessDialog {
    id: String,
    name: SharedString,
    scope: AgentScope,
    meetings: Meetings,
    folders: Folders,
    folder: Entity<TextInput>,
    settings: Entity<SettingsView>,
    focus: FocusHandle,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for AccessDialog {}

impl Focusable for AccessDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

async fn read_folders(db: &anlg_db_core::Db) -> Result<Folders, sqlx::Error> {
    let all = sqlx::query_scalar(
        "SELECT path FROM folders WHERE deleted_at IS NULL AND path <> '' ORDER BY path",
    );
    let of_tags = sqlx::query_as(
        "SELECT name, folder_path FROM tags
         WHERE deleted_at IS NULL AND folder_path IS NOT NULL ORDER BY folder_path",
    );
    Ok(Folders {
        all: all.fetch_all(db.pool()).await?,
        of_tags: of_tags.fetch_all(db.pool()).await?,
    })
}

impl AccessDialog {
    pub fn new(
        agent: &AgentConnection,
        settings: Entity<SettingsView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let scope = agent.scope.clone().unwrap_or_default();
        let given = &scope.meetings;
        let meetings = if given.all_meetings {
            Meetings::All
        } else if given.folders.is_empty() && given.tags.is_empty() && scope.annotations {
            Meetings::None
        } else {
            Meetings::Some
        };
        let folder = cx.new(|cx| {
            TextInput::new(tr("Add a folder…"), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Add a folder…"))
        });
        let typed = cx.subscribe(&folder, |this, folder, event, cx| match event {
            InputEvent::Submitted => {
                let typed = folder.read(cx).buffer.text.clone();
                this.add(&typed, cx);
            }
            _ => cx.notify(),
        });
        let read = cx
            .global::<Store>()
            .spawn(|db| async move { read_folders(&db).await });
        cx.spawn(async move |this, cx| match read.await {
            Ok(Ok(folders)) => {
                let _ = this.update(cx, |this, cx| {
                    this.folders = folders;
                    cx.notify();
                });
            }
            failed => tracing::error!(error = ?failed.err(), "the folders were not read"),
        })
        .detach();
        Self {
            id: agent.id.clone(),
            name: agent.name.clone().into(),
            scope,
            meetings,
            folders: Folders::default(),
            folder,
            settings,
            focus: cx.focus_handle(),
            _typed: typed,
        }
    }

    fn choose(&mut self, meetings: Meetings, cx: &mut Context<Self>) {
        self.meetings = meetings;
        let given = &mut self.scope.meetings;
        given.all_meetings = meetings == Meetings::All;
        if meetings != Meetings::Some {
            given.folders.clear();
            given.whole_folders.clear();
            given.tags.clear();
        }
        if meetings == Meetings::None {
            self.scope.write_notes = false;
        }
        cx.notify();
    }

    fn add(&mut self, folder: &str, cx: &mut Context<Self>) {
        let folder = folder.trim().trim_matches('/').to_owned();
        let given = &mut self.scope.meetings;
        if !folder.is_empty() {
            for list in [&mut given.folders, &mut given.whole_folders] {
                if !list.contains(&folder) {
                    list.push(folder.clone());
                }
            }
        }
        self.folder
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        cx.notify();
    }

    /// Chosen before a folder could include every note filed in it.
    fn earlier(&self) -> Vec<String> {
        let given = &self.scope.meetings;
        let folders = given.folders.iter();
        folders
            .filter(|folder| !given.whole_folders.contains(folder))
            .cloned()
            .collect()
    }

    fn folders_of(&self, tag: &str) -> Vec<String> {
        let tag = tag.trim().to_lowercase();
        let tags = self.folders.of_tags.iter();
        tags.filter(|(name, _)| name.trim().to_lowercase() == tag)
            .map(|(_, folder)| folder.clone())
            .collect()
    }

    fn widen(&mut self, cx: &mut Context<Self>) {
        let tags = std::mem::take(&mut self.scope.meetings.tags);
        let mut folders = self.scope.meetings.folders.clone();
        let mut kept = Vec::new();
        for tag in tags {
            let of_tag = self.folders_of(&tag);
            if of_tag.is_empty() {
                kept.push(tag);
            }
            folders.extend(of_tag);
        }
        let mut seen = BTreeSet::new();
        folders.retain(|folder| seen.insert(folder.clone()));
        let given = &mut self.scope.meetings;
        given.whole_folders.clone_from(&folders);
        given.folders = folders;
        given.tags = kept;
        cx.notify();
    }

    /// Every agent must say what it reads.
    fn complete(&self) -> bool {
        let given = &self.scope.meetings;
        given.all_meetings
            || !given.folders.is_empty()
            || !given.tags.is_empty()
            || self.scope.annotations
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        // Enter in the field of the folder doesn't come here, so what is in it counts.
        let typed = self.folder.read(cx).buffer.text.clone();
        if self.meetings == Meetings::Some && !typed.trim().is_empty() {
            self.add(&typed, cx);
        }
        if !self.complete() {
            return;
        }
        let change = UpdateAgentConnection {
            scope: Some(self.scope.clone()),
            ..UpdateAgentConnection::default()
        };
        let id = self.id.clone();
        self.settings
            .update(cx, |_, cx| agents::change(id, change, cx));
        cx.emit(DismissEvent);
    }

    fn pills(
        &self,
        names: Vec<(SharedString, String)>,
        remove: fn(&mut Self, &str),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let colors = theme(window);
        let there = !names.is_empty();
        let pills: Vec<_> =
            names
                .into_iter()
                .map(|(shown, name)| {
                    let label = fill(tr("Remove {name}"), "name", &shown);
                    let id = SharedString::from(format!("take-out-{shown}"));
                    div()
                        .max_w_full()
                        .pl_2()
                        .pr(px(2.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(radius::SM)
                        .bg(colors.surface_raised_base)
                        .text_size(TEXT_XS)
                        .child(div().min_w_0().truncate().child(shown))
                        .child(icon_button(id, label, "XIcon", window).size_5().on_click(
                            cx.listener(move |this, _, _, cx| {
                                remove(this, &name);
                                cx.notify();
                            }),
                        ))
                })
                .collect();
        there.then(|| div().flex().flex_wrap().gap_1().children(pills))
    }

    fn render_folders(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let given = self.scope.meetings.clone();
        let whole = given.whole_folders.iter();
        let whole = whole.map(|it| (it.clone().into(), it.clone())).collect();
        let whole = self.pills(
            whole,
            |this, name| {
                let given = &mut this.scope.meetings;
                given.folders.retain(|it| it != name);
                given.whole_folders.retain(|it| it != name);
            },
            window,
            cx,
        );
        let typed = fold(self.folder.read(cx).buffer.text.trim());
        let offered: Vec<_> = self
            .folders
            .all
            .iter()
            .filter(|it| !typed.is_empty() && fold(it).contains(&typed))
            .filter(|it| !given.whole_folders.contains(it))
            .take(OFFERED)
            .map(|folder| {
                let name = folder.clone();
                div()
                    .id(SharedString::from(format!("offered-{folder}")))
                    .debug_selector(|| format!("offered-{name}"))
                    .a11y_button(folder.clone())
                    .px_2()
                    .py_1()
                    .rounded(radius::SM)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .child(div().truncate().child(folder.replace('/', " / ")))
                    .on_click(cx.listener({
                        let folder = folder.clone();
                        move |this, _, _, cx| this.add(&folder, cx)
                    }))
            })
            .collect();
        let earlier = self.earlier();
        let before = (!earlier.is_empty() || !given.tags.is_empty()).then(|| {
            let can_widen =
                !earlier.is_empty() || given.tags.iter().any(|it| !self.folders_of(it).is_empty());
            let tags = given.tags.iter().map(|tag| format!("#{tag}"));
            let names = earlier.iter().cloned().chain(tags);
            let names = names.map(|it| (it.clone().into(), it)).collect();
            let pills = self.pills(
                names,
                |this, name| {
                    let given = &mut this.scope.meetings;
                    match name.strip_prefix('#') {
                        Some(tag) if given.tags.iter().any(|it| it == tag) => {
                            given.tags.retain(|it| it != tag);
                        }
                        _ => given.folders.retain(|it| it != name),
                    }
                },
                window,
                cx,
            );
            let widen = can_widen.then(|| {
                text_button("widen-folders", tr("Include every note in these folders"), window)
                    .on_click(cx.listener(|this, _, _, cx| this.widen(cx)))
            });
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(6.))
                .children(pills)
                .child(note(tr("Chosen before tags became folders. The agent still reads only what it could then, so some notes in them stay out."), window))
                .children(widen)
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(note(tr("Folders, with their subfolders"), window))
                    .children(whole)
                    .child(
                        div()
                            .debug_selector(|| "field-agent-folder".into())
                            .child(field(self.folder.clone(), None, window)),
                    )
                    .children(offered),
            )
            .children(before)
            .into_any_element()
    }

    fn render_switch(
        &self,
        id: &'static str,
        (title, text): (SharedString, SharedString),
        (on, enabled): (bool, bool),
        turn: fn(&mut AgentScope, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let control = switch(id, title.clone(), on, enabled, window).when(enabled, |view| {
            view.on_click(cx.listener(move |this, _, _, cx| {
                turn(&mut this.scope, !on);
                cx.notify();
            }))
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(strong(title))
                    .child(note(text, window)),
            )
            .child(control)
    }
}

fn strong(text: SharedString) -> gpui::Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(MEDIUM)
        .child(text)
}

fn note(text: SharedString, window: &Window) -> gpui::Div {
    div()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(window).text_muted)
        .child(text)
}

impl Render for AccessDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let title = fill(tr("What {name} can access"), "name", &self.name);
        let kinds = [
            ("agent-some", tr("Folders"), Meetings::Some),
            ("agent-all", tr("All"), Meetings::All),
            ("agent-none", tr("None"), Meetings::None),
        ]
        .map(|(id, label, meetings)| {
            segment(id, label, self.meetings == meetings, window)
                .debug_selector(|| id.into())
                .on_click(cx.listener(move |this, _, _, cx| this.choose(meetings, cx)))
        });
        let kinds = segments(tr("Meetings and notes"), window).children(kinds);
        let folders = (self.meetings == Meetings::Some).then(|| self.render_folders(window, cx));
        let annotations = self.render_switch(
            "agent-annotations",
            (tr("Annotations"), tr("Your screen annotations with their video, frames and narration. It can reply to them and mark them resolved. Screenshots and recordings are shared only when you attach them to a meeting it reads.")),
            (self.scope.annotations, true),
            |scope, on| scope.annotations = on,
            window,
            cx,
        );
        let write = self.render_switch(
            "agent-writes",
            (tr("Create and edit notes"), tr("Also rename them, move them between folders and propose items in a live meeting. Only in the folders above. Every change is in the history, and changes to notes can be undone.")),
            (self.scope.write_notes, self.meetings != Meetings::None),
            |scope, on| scope.write_notes = on,
            window,
            cx,
        );
        let record = self.render_switch(
            "agent-records",
            (tr("Control the recording"), tr("Start, pause, resume and stop a meeting recording, which captures your microphone and the computer's sound. Librelog says when it does. Needs the local API below turned on.")),
            (self.scope.control_recording, true),
            |scope, on| scope.control_recording = on,
            window,
            cx,
        );
        let typed = !self.folder.read(cx).buffer.text.trim().is_empty();
        let can = self.complete() || (self.meetings == Meetings::Some && typed);
        let save = off(primary_button("save-access", tr("Save"), window), !can).when(can, |view| {
            view.on_click(cx.listener(|this, _, _, cx| this.save(cx)))
        });
        let cancel = text_button("cancel-access", tr("Cancel"), window)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        floating(window)
            .id("agent-access")
            .track_focus(&self.focus)
            .a11y_dialog(title.clone())
            .w(px(448.))
            .max_h(window.viewport_size().height * 0.85)
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_color(colors.text_base)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(strong(title))
                    .child(note(
                        tr("It never sees anything outside this choice, nor meetings marked sensitive."),
                        window,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(strong(tr("Meetings and notes")))
                    .child(div().flex().child(kinds))
                    .children(folders),
            )
            .child(annotations)
            .child(write)
            .child(record)
            .child(div().flex().justify_end().gap_2().child(cancel).child(save))
    }
}
