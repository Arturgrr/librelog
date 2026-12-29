//! What can be done with the folders and the notes of the lists: their menus,
//! the questions they ask, and what is dragged onto a folder.

use std::rc::Rc;

use gpui::{
    App, Context, Pixels, Point, Render, SharedString, Task, WeakEntity, Window, div, prelude::*,
    px,
};

use super::{
    Shell,
    dialog::{Confirm, Dialog},
    menu::MenuItem,
    overlays::succeeded,
    picker::{FolderChoices, Picker, folder_choices},
};
use crate::{
    i18n::{fill, plural, tr, tr_in},
    lock::{self, Locks},
    recorder::recorder,
    retention::forget_recording,
    store::{self, NoteItem, Store, folder_counts, folders, is_under},
    ui::{
        components::{TEXT, floating, icon, title_or_untitled},
        theme::theme,
    },
};

fn sensitive_failed() -> SharedString {
    tr("Could not change whether this meeting is sensitive.")
}

fn set_sensitive(
    id: String,
    sensitive: bool,
    cx: &App,
) -> tokio::task::JoinHandle<anyhow::Result<()>> {
    cx.global::<Store>()
        .spawn(move |db| async move { store::set_note_sensitive(&db, &id, sensitive).await })
}

/// A folder being dragged in the sidebar.
#[derive(Clone)]
pub struct FolderDrag(pub String);

/// A note being dragged from the list.
#[derive(Clone)]
pub struct NoteDrag {
    pub id: String,
    pub title: SharedString,
}

/// What follows the pointer while something is dragged.
pub struct Dragged {
    pub icon: &'static str,
    pub label: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        floating(window)
            .h_7()
            .max_w(px(220.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .text_size(TEXT)
            .child(icon(self.icon, px(14.), theme(window).icon_muted))
            .child(div().min_w_0().truncate().child(self.label.clone()))
    }
}

type FolderAct = fn(&mut Shell, &str, &mut Window, &mut Context<Shell>);

fn shell_action(
    shell: &WeakEntity<Shell>,
    run: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let shell = shell.clone();
    move |window, cx| {
        let _ = shell.update(cx, |this, cx| run(this, window, cx));
    }
}

pub(super) fn valid_name(text: &str) -> Result<String, SharedString> {
    folders::typed_path(text)
        .filter(|name| !name.contains('/'))
        .ok_or_else(|| tr("Enter a valid folder name."))
}

impl Shell {
    fn open_menu(
        &self,
        items: Vec<MenuItem>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    pub(super) fn folder_menu(
        &self,
        path: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.folder_items(
            path,
            [
                ("PlusIcon", tr("New subfolder…"), Self::ask_new_folder),
                ("PencilEdit01Icon", tr("Rename…"), Self::ask_rename_folder),
                ("Folder01Icon", tr("Move to…"), Self::ask_move_folder),
                ("TrashIcon", tr("Delete…"), Self::ask_delete_folder),
            ],
            cx,
        );
        self.open_menu(items, position, window, cx);
    }

    /// The menu of the folder's own page.
    pub(super) fn folder_page_menu(
        &self,
        path: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.folder_items(
            path,
            [
                ("PencilEdit01Icon", tr("Edit folder"), Self::edit_folder),
                ("PlusIcon", tr("New subfolder"), Self::ask_new_folder),
                ("Folder01Icon", tr("Move folder"), Self::ask_move_folder),
                ("TrashIcon", tr("Delete folder"), Self::ask_delete_folder),
            ],
            cx,
        );
        self.open_menu(items, position, window, cx);
    }

    /// The last of them deletes the folder.
    fn folder_items(
        &self,
        path: &str,
        items: [(&'static str, SharedString, FolderAct); 4],
        cx: &mut Context<Self>,
    ) -> Vec<MenuItem> {
        let shell = cx.weak_entity();
        let last = items.len() - 1;
        items
            .into_iter()
            .enumerate()
            .map(|(at, (icon, label, run))| {
                let path = path.to_owned();
                let item = MenuItem::new(
                    icon,
                    label,
                    shell_action(&shell, move |this, window, cx| run(this, &path, window, cx)),
                );
                if at == last {
                    item.danger().apart()
                } else {
                    item
                }
            })
            .collect()
    }

    pub(super) fn note_menu(
        &self,
        note: &NoteItem,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (shell, filed) = (cx.weak_entity(), note.id.clone());
        let mut items = vec![MenuItem::new(
            "Folder01Icon",
            tr("Folders"),
            shell_action(&shell, move |this, window, cx| {
                this.choose_note_folders(&filed, position, window, cx);
            }),
        )];
        items.extend(self.keep_items(note, cx));
        self.open_menu(items, position, window, cx);
    }

    /// The menu of the open note, after what the note offers itself.
    pub(super) fn open_note_more(
        &self,
        id: &str,
        mut items: Vec<MenuItem>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contents = self.library.read(cx).contents();
        if let Some(note) = contents.notes.iter().find(|note| note.id == id) {
            let mut kept = self.keep_items(note, cx).into_iter();
            items.extend(kept.next().map(MenuItem::apart));
            items.extend(kept);
        }
        self.open_menu(items, position, window, cx);
    }

    /// Who sees a note, and whether it stays.
    fn keep_items(&self, note: &NoteItem, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let (shell, deleted) = (cx.weak_entity(), note.clone());
        let mut items = Vec::new();
        if cx.global::<Locks>().available() {
            let (id, lock) = (note.id.clone(), !note.locked);
            let (image, label) = if lock {
                ("LockPasswordIcon", tr("Lock Note"))
            } else {
                ("LockKeyholeOpenIcon", tr("Unlock Note"))
            };
            items.push(MenuItem::new(
                image,
                label,
                shell_action(&shell, move |this, _, cx| this.lock_note(&id, lock, cx)),
            ));
        }
        let (id, mark) = (note.id.clone(), !note.sensitive);
        let (image, label) = if mark {
            ("Shield01Icon", tr("Mark Sensitive"))
        } else {
            ("ShieldCheckIcon", tr("Unmark Sensitive"))
        };
        items.push(MenuItem::new(
            image,
            label,
            shell_action(&shell, move |this, window, cx| {
                if mark {
                    this.ask_sensitive(id.clone(), window, cx);
                } else {
                    let work = set_sensitive(id.clone(), false, cx);
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.watch(work, sensitive_failed(), cx);
                    });
                }
            }),
        ));
        items.push(
            MenuItem::new(
                "TrashIcon",
                tr("Delete Note"),
                shell_action(&shell, move |this, _, cx| {
                    this.trash_note(&deleted.id, &deleted.title, cx);
                }),
            )
            .danger()
            .apart(),
        );
        items
    }

    fn ask_sensitive(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let overlays = self.overlays.clone();
        let run: Confirm = Rc::new(move |_, _, cx| {
            let (work, id) = (set_sensitive(id.clone(), true, cx), id.clone());
            let overlays = overlays.clone();
            cx.spawn(async move |cx| {
                if !succeeded(work).await {
                    return Err(sensitive_failed());
                }
                let now = cx.update(|cx| forget_recording(id, cx));
                if !now {
                    overlays.update(cx, |overlays, cx| {
                        let text = tr("The recording is deleted once this meeting stops.");
                        overlays.say(text, None, cx);
                    });
                }
                Ok(())
            })
        });
        let dialog = cx.new(|cx| {
            Dialog::new(
                tr("Mark this meeting sensitive?"),
                tr("Agents, the Librelog CLI and MCP won't see this meeting, and its recording is deleted now and not kept from now on. Its notes and transcript stay."),
                tr("Mark sensitive"),
                run,
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn lock_note(&mut self, id: &str, lock: bool, cx: &mut Context<Self>) {
        let confirmed = lock::confirm_change(id.to_owned(), lock, cx);
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            if !confirmed.await {
                return;
            }
            let Ok(saved) = this.update(cx, |this, cx| {
                this.note
                    .clone()
                    .filter(|note| note.read(cx).id() == id && note.read(cx).unsaved(cx))
                    .map(|note| note.update(cx, |note, cx| note.save(cx)))
            }) else {
                return;
            };
            let saved = match saved {
                Some(saved) => saved.await,
                None => true,
            };
            let done = saved && {
                let work = cx.update(|cx| {
                    cx.global::<Store>().spawn(move |db| async move {
                        store::set_note_locked(&db, &id, lock).await
                    })
                });
                succeeded(work).await
            };
            if !done {
                let _ = this.update(cx, |this, cx| {
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not save the note."), cx);
                    });
                });
            }
        })
        .detach();
    }

    /// The folders a note is in, to put it in more or take it out.
    pub(super) fn choose_note_folders(
        &self,
        note_id: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.library.clone();
        let chosen = {
            let (library, id) = (library.clone(), note_id.to_owned());
            move |cx: &App| {
                let contents = library.read(cx).contents();
                contents
                    .notes
                    .iter()
                    .find(|note| note.id == id)
                    .map(|note| note.folders.clone())
                    .unwrap_or_default()
            }
        };
        let (id, overlays, now_in) = (note_id.to_owned(), self.overlays.clone(), chosen.clone());
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find or create a folder..."),
                tr("No folders yet."),
                move |query, cx| {
                    let options = FolderChoices {
                        chosen: &chosen(cx),
                        can_create: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    let leave = now_in(cx).iter().any(|folder| folder == path);
                    let (id, path) = (id.clone(), path.to_owned());
                    let work = cx.global::<Store>().spawn(move |db| async move {
                        if leave {
                            store::remove_note_folder(&db, &id, &path).await
                        } else {
                            store::add_note_folder(&db, &id, &path).await
                        }
                    });
                    overlays.update(cx, |overlays, cx| {
                        overlays.watch(work, tr("Could not put the note in the folder."), cx);
                    });
                },
                cx,
            )
            .several()
            .hint(tr("Use / to make a subfolder, like project/checkout."))
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    pub(super) fn move_note(&self, note_id: &str, path: &str, cx: &mut Context<Self>) {
        let (id, to) = (note_id.to_owned(), path.to_owned());
        let work = cx.global::<Store>().spawn(move |db| async move {
            {
                store::move_note(&db, &id, &to).await?;
                store::folders::tell_filed(&db, &id);
                Ok(())
            }
        });
        let said = fill(tr("Note moved to {path}"), "path", path);
        let overlays = self.overlays.clone();
        cx.spawn(async move |_, cx| {
            let moved = succeeded(work).await;
            overlays.update(cx, |overlays, cx| {
                if moved {
                    overlays.say(said, None, cx);
                } else {
                    overlays.say_failed(tr("Could not move the note."), cx);
                }
            });
        })
        .detach();
    }

    /// Moves the note to the Trash, once what was written in it is stored.
    pub(super) fn trash_note(&mut self, id: &str, title: &str, cx: &mut Context<Self>) {
        let open = self
            .note
            .clone()
            .filter(|note| note.read(cx).id() == id && note.read(cx).unsaved(cx));
        let saved = match open {
            Some(note) => note.update(cx, |note, cx| note.save(cx)),
            None => Task::ready(true),
        };
        let recorder = recorder(cx);
        let recorded = if recorder.read(cx).holds(id) {
            recorder.update(cx, |recorder, cx| recorder.finish(cx))
        } else {
            Task::ready(())
        };
        let said = fill(
            tr("{title} moved to Trash"),
            "title",
            &title_or_untitled(title),
        );
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            recorded.await;
            let gone = id.clone();
            let deleted = saved.await && {
                let work = cx.update(|cx| {
                    cx.global::<Store>()
                        .spawn(move |db| async move { store::trash_note(&db, &gone).await })
                });
                succeeded(work).await
            };
            let _ = this.update(cx, |this, cx| {
                if !deleted {
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not delete the note."), cx);
                    });
                    return;
                }
                if this
                    .note
                    .as_ref()
                    .is_some_and(|note| note.read(cx).id() == id)
                {
                    this.close_note(cx);
                }
                let overlays = this.overlays.clone();
                let undo = Rc::new(move |_: &mut Window, cx: &mut App| {
                    let id = id.clone();
                    let work = cx
                        .global::<Store>()
                        .spawn(move |db| async move { store::restore_note(&db, &id).await });
                    overlays.update(cx, |overlays, cx| {
                        overlays.watch(work, tr("Could not restore the note."), cx);
                    });
                });
                this.overlays.update(cx, |overlays, cx| {
                    overlays.say(said, Some((tr("Undo"), undo)), cx);
                });
            });
        })
        .detach();
    }

    fn ask_name(
        &self,
        title: SharedString,
        confirm: SharedString,
        value: &str,
        run: Confirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog =
            cx.new(|cx| Dialog::name(title, tr("Folder name"), value, confirm, run, window, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    /// Asks for the name of a folder to make in `parent`, or on the top level
    /// when that is empty.
    pub(super) fn ask_new_folder(
        &mut self,
        parent: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = if parent.is_empty() {
            tr("New folder")
        } else {
            fill(tr("New folder in {0}"), "0", folders::name(parent))
        };
        let (shell, parent) = (cx.weak_entity(), parent.to_owned());
        let run = move |text: String, _: &mut Window, cx: &mut App| {
            let path = match valid_name(&text) {
                Ok(name) => folders::inside(&parent, &name),
                Err(error) => return Task::ready(Err(error)),
            };
            let store = cx.global::<Store>();
            let files = store.files();
            let work =
                store.spawn(|db| async move { store::create_folder(&db, &files, &path).await });
            let shell = shell.clone();
            cx.spawn(async move |cx| match work.await {
                Ok(Ok(path)) => {
                    let _ = shell.update(cx, |this, cx| this.show_folder(path, cx));
                    Ok(())
                }
                failed => {
                    tracing::error!(?failed, "could not create a folder");
                    Err(tr("Could not save the folder."))
                }
            })
        };
        self.ask_name(title, tr("Create"), "", Rc::new(run), window, cx);
    }

    pub(super) fn ask_rename_folder(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (shell, from) = (cx.weak_entity(), path.to_owned());
        let run = move |text: String, window: &mut Window, cx: &mut App| {
            let to = match valid_name(&text) {
                Ok(name) => folders::inside(folders::parent(&from), &name),
                Err(error) => return Task::ready(Err(error)),
            };
            if to == from {
                return Task::ready(Ok(()));
            }
            shell
                .update(cx, |this, cx| {
                    if this.asks_to_join(&from, &to, window, cx) {
                        return Task::ready(Ok(()));
                    }
                    let moved = this.start_move(&from, &to, false, cx);
                    cx.spawn(async move |_, _| {
                        moved
                            .await
                            .then_some(())
                            .ok_or(tr("Could not save the folder."))
                    })
                })
                .unwrap_or(Task::ready(Ok(())))
        };
        self.ask_name(
            tr("Rename folder"),
            tr("Rename"),
            folders::name(path),
            Rc::new(run),
            window,
            cx,
        );
    }

    pub(super) fn ask_move_folder(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (shell, library) = (cx.weak_entity(), self.library.clone());
        let (without, from) = (path.to_owned(), path.to_owned());
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find a folder..."),
                tr("No folder with this name."),
                move |query, cx| {
                    let parent = folders::parent(&without).to_owned();
                    let options = FolderChoices {
                        without: Some(&without),
                        first: Some((tr("Top level"), parent.is_empty())),
                        chosen: &[parent],
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |parent, window, cx| {
                    let _ = shell.update(cx, |this, cx| {
                        this.drop_folder(&from, parent, window, cx);
                    });
                },
                cx,
            )
            .titled(
                fill(tr("Move “{0}” to"), "0", folders::name(path)),
                tr("Its subfolders and everything in them go along."),
            )
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(picker, window, cx));
    }

    /// Moves a folder into `parent`, or to the top level when that is empty.
    pub(super) fn drop_folder(
        &mut self,
        from: &str,
        parent: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(to) = folders::drop_target(from, parent) else {
            return;
        };
        if self.asks_to_join(from, &to, window, cx) {
            return;
        }
        let moved = self.start_move(from, &to, false, cx);
        let overlays = self.overlays.clone();
        cx.spawn(async move |_, cx| {
            if !moved.await {
                overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not move the folder."), cx);
                });
            }
        })
        .detach();
    }

    /// When there already is a folder at `to`, asks whether to join the two.
    pub(super) fn asks_to_join(
        &self,
        from: &str,
        to: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let contents = self.library.read(cx).contents();
        let Some(to) = folders::in_the_way(&contents.folders, from, to) else {
            return false;
        };
        let (shell, from, to) = (cx.weak_entity(), from.to_owned(), to.to_owned());
        let title = fill(tr("There is already a folder “{to}”"), "to", &to);
        let question =
            tr("Join the two? Notes, tasks, materials and subfolders of “{from}” go to it.");
        let question = fill(question, "from", &from);
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            shell
                .update(cx, |this, cx| {
                    let moved = this.start_move(&from, &to, true, cx);
                    cx.spawn(async move |_, _| {
                        moved
                            .await
                            .then_some(())
                            .ok_or(tr("Could not join the folders."))
                    })
                })
                .unwrap_or(Task::ready(Ok(())))
        };
        let dialog =
            cx.new(|cx| Dialog::new(title, question, tr_in("folders", "Join"), Rc::new(run), cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
        true
    }

    /// Moves the folder, and what the screens say of it. Whether it worked.
    pub(super) fn start_move(
        &self,
        from: &str,
        to: &str,
        join: bool,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let store = cx.global::<Store>();
        let (files, from, to) = (store.files(), from.to_owned(), to.to_owned());
        let paths = (from.clone(), to.clone());
        let work = store.spawn(move |db| async move {
            store::move_folder(&db, &files, &from, &to, join).await
        });
        cx.spawn(async move |this, cx| {
            let moved = succeeded(work).await;
            if moved {
                let _ = this.update(cx, |this, cx| {
                    this.follow_folder(&paths.0, Some(&paths.1), cx);
                });
            }
            moved
        })
    }

    pub(super) fn ask_delete_folder(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contents = self.library.read(cx).contents();
        let notes = folder_counts(&contents.notes)
            .get(path)
            .copied()
            .unwrap_or(0);
        let subfolders = contents
            .folders
            .iter()
            .filter(|other| *other != path && is_under(other, path))
            .count();
        let left = if notes > 0 {
            plural(
                tr(
                    "{notes, plural, one {# note leaves the folder and stays in Librelog.} other {# notes leave the folder and stay in Librelog.}}",
                ),
                notes,
            )
        } else {
            tr("No note is deleted.")
        };
        let gone = if subfolders > 0 {
            plural(
                tr(
                    "{subfolders, plural, one {The folder, its # subfolder and their materials are deleted.} other {The folder, its # subfolders and their materials are deleted.}}",
                ),
                subfolders,
            )
        } else {
            tr("The folder and its materials are deleted.")
        };
        let question = format!("{left} {} {gone}", tr("Tasks stay too."));
        let title = fill(tr("Delete “{0}”?"), "0", folders::name(path));
        let (shell, path) = (cx.weak_entity(), path.to_owned());
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            let store = cx.global::<Store>();
            let (files, gone, path) = (store.files(), path.clone(), path.clone());
            let work = store
                .spawn(move |db| async move { store::delete_folder(&db, &files, &path).await });
            let shell = shell.clone();
            cx.spawn(async move |cx| {
                if !succeeded(work).await {
                    return Err(tr("Could not delete the folder."));
                }
                let _ = shell.update(cx, |this, cx| this.follow_folder(&gone, None, cx));
                Ok(())
            })
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                title,
                question.into(),
                tr("Delete folder"),
                Rc::new(run),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }
}
