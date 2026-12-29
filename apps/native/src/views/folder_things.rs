//! What a folder has besides notes and tasks: its files, and the captures and
//! dictations that were put in it.

use std::path::PathBuf;

use gpui::{
    Context, Div, Entity, EventEmitter, PathPromptOptions, Render, SharedString, Subscription,
    Task, Window, div, prelude::*, px,
};

use super::{
    captures::{date_of, item_id, title_of, type_of},
    overlays::{Overlays, succeeded},
};
use crate::{
    capture::{CaptureNews, Item, captures},
    i18n::{day, fill, time_text, tr},
    library::Live,
    store::{self, Dictation, Material, Store, is_under},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, empty_state, folder_line, icon, icon_button},
        theme::{MEDIUM, radius, theme},
    },
};

/// How much of a dictation or a narration a row draws.
const SHOWN: usize = 160;

/// Rows with a line between them.
fn card(rows: Vec<impl IntoElement>, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(radius::LG)
        .border_1()
        .border_color(colors.border_base)
        .children(rows.into_iter().enumerate().map(|(at, row)| {
            div()
                .when(at > 0, |view| {
                    view.border_t_1().border_color(colors.border_muted)
                })
                .child(row)
        }))
}

/// The files that the AI reads when it summarizes the notes of the folder.
pub struct Materials {
    path: String,
    overlays: Entity<Overlays>,
    kept: Entity<Live<Vec<Material>>>,
    work: Option<Task<()>>,
    _kept: Subscription,
}

impl Materials {
    pub fn new(path: String, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let of = path.clone();
        let kept = Live::new(
            &["folder_attachments"],
            move |db| {
                let of = of.clone();
                Box::pin(async move { store::folder_materials(&db, &of).await })
            },
            cx,
        );
        Self {
            path,
            overlays,
            _kept: cx.observe(&kept, |_, _, cx| cx.notify()),
            kept,
            work: None,
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let file = match chosen.await {
                Ok(Ok(files)) => files.and_then(|files| files.into_iter().next()),
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask for a file");
                    None
                }
                Err(_) => None,
            };
            if let Some(file) = file {
                let _ = this.update(cx, |this, cx| this.add(file, cx));
            }
        })
        .detach();
    }

    pub(super) fn add(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        let store = cx.global::<Store>();
        let (files, path) = (store.files(), self.path.clone());
        let work =
            store.spawn(|db| async move { store::add_material(&db, &files, &path, &file).await });
        self.wait(work, tr("Could not add the file."), cx);
    }

    fn remove(&mut self, relative_path: String, cx: &mut Context<Self>) {
        let store = cx.global::<Store>();
        let (files, path) = (store.files(), self.path.clone());
        let work = store.spawn(|db| async move {
            store::remove_material(&db, &files, &path, &relative_path).await
        });
        self.wait(work, tr("Could not remove the file."), cx);
    }

    fn wait(
        &mut self,
        work: tokio::task::JoinHandle<anyhow::Result<()>>,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.work = Some(cx.spawn(async move |this, cx| {
            let done = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                if !done {
                    this.overlays
                        .update(cx, |overlays, cx| overlays.say_failed(failed, cx));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for Materials {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let busy = self.work.is_some();
        let kept = self.kept.read(cx).value();
        let rows: Vec<_> = kept
            .iter()
            .enumerate()
            .map(|(at, material)| {
                let place = material.relative_path.clone();
                let remove = fill(tr("Remove {0}"), "0", &material.filename);
                div()
                    .py(px(6.))
                    .pl(px(14.))
                    .pr_2()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(TEXT)
                    .child(icon("File01Icon", px(16.), colors.icon_muted))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(material.filename.clone()),
                    )
                    .child(
                        icon_button(
                            SharedString::from(format!("material-remove-{at}")),
                            remove,
                            "XIcon",
                            window,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.work.is_none() {
                                this.remove(place.clone(), cx);
                            }
                        })),
                    )
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_3()
            .child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(tr(
                        "The AI consults these files when it summarizes the folder's notes.",
                    )),
            )
            .when(!rows.is_empty(), |view| view.child(card(rows, window)))
            .child(
                button("material-add", tr("Add file"), "PlusIcon", window)
                    .debug_selector(|| "material-add".into())
                    .when(busy, |view| view.opacity(0.5))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.work.is_none() {
                            this.choose(cx);
                        }
                    })),
            )
    }
}

pub enum FiledEvent {
    OpenCapture(String),
    OpenDictation(String),
}

type Filed = (
    std::collections::HashMap<String, Vec<String>>,
    Vec<(Dictation, Vec<String>)>,
);

/// The captures and dictations in a folder or its subfolders, the newest first.
pub struct FiledItems {
    path: String,
    filed: Entity<Live<Filed>>,
    items: Vec<Item>,
    loading: Task<()>,
    _changes: [Subscription; 2],
}

impl EventEmitter<FiledEvent> for FiledItems {}

struct Row {
    id: String,
    title: SharedString,
    kind: SharedString,
    at: chrono::DateTime<chrono::Local>,
    folders: Vec<String>,
    is_dictation: bool,
}

impl FiledItems {
    pub fn new(path: String, cx: &mut Context<Self>) -> Self {
        let of = path.clone();
        let filed = Live::new(
            &["item_folders", "dictation_history"],
            move |db| {
                let of = of.clone();
                Box::pin(async move {
                    let captures = store::capture_folders(&db).await?;
                    Ok((captures, store::dictations_in(&db, &of).await?))
                })
            },
            cx,
        );
        let changes = [
            cx.observe(&filed, |_, _, cx| cx.notify()),
            cx.subscribe(&captures(cx), |this, _, event, cx| {
                if matches!(event, CaptureNews::Changed { .. }) {
                    this.load(cx);
                }
            }),
        ];
        let mut this = Self {
            path,
            filed,
            items: Vec::new(),
            loading: Task::ready(()),
            _changes: changes,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let listed = captures(cx).read(cx).list(cx);
        self.loading = cx.spawn(async move |this, cx| {
            let listed = listed.await;
            let _ = this.update(cx, |this, cx| {
                match listed {
                    Ok(items) => this.items = items,
                    Err(error) => tracing::warn!(%error, "could not list the captures"),
                }
                cx.notify();
            });
        });
    }

    fn rows(&self, cx: &gpui::App) -> Vec<Row> {
        let filed = self.filed.read(cx).value();
        let (folders, dictations) = &*filed;
        let captures = self.items.iter().filter_map(|item| {
            let folders = folders.get(item_id(item))?;
            let here = folders.iter().any(|path| is_under(path, &self.path));
            here.then(|| Row {
                id: item_id(item).to_owned(),
                title: title_of(item),
                kind: type_of(item),
                at: date_of(item),
                folders: folders.clone(),
                is_dictation: false,
            })
        });
        let dictations = dictations.iter().map(|(entry, folders)| Row {
            id: entry.id.clone(),
            title: entry.shown_text().to_owned().into(),
            kind: tr("Dictation"),
            at: chrono::DateTime::parse_from_rfc3339(&entry.created_at)
                .map(|at| at.with_timezone(&chrono::Local))
                .unwrap_or_default(),
            folders: folders.clone(),
            is_dictation: true,
        });
        let mut rows: Vec<_> = captures.chain(dictations).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.at));
        rows
    }
}

impl Render for FiledItems {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let rows: Vec<_> = self
            .rows(cx)
            .into_iter()
            .map(|mut row| {
                row.folders.retain(|path| *path != self.path);
                let start: String = row.title.chars().take(SHOWN).collect();
                let start = start.replace('\n', " ");
                let date = format!(
                    "{} {}",
                    day(row.at.date_naive(), false),
                    time_text(row.at.time())
                );
                let (id, is_dictation) = (row.id.clone(), row.is_dictation);
                div()
                    .id(SharedString::from(format!("filed-{id}")))
                    .debug_selector(|| format!("filed-{id}"))
                    .a11y_button(start.clone())
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_size(TEXT)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(if is_dictation {
                            FiledEvent::OpenDictation(id.clone())
                        } else {
                            FiledEvent::OpenCapture(id.clone())
                        });
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().truncate().font_weight(MEDIUM).child(start))
                            .children(folder_line(&row.folders, colors)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(format!("{}, {date}", row.kind)),
                    )
            })
            .collect();
        if rows.is_empty() {
            return empty_state(
                "Camera01Icon",
                tr("No capture or dictation in this folder"),
                None,
                window,
            );
        }
        card(rows, window)
    }
}
