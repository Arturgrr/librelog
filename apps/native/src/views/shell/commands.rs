//! The search over everything, and the palette of what the app can do.

use std::{rc::Rc, time::Duration};

use gpui::{App, Context, KeyDownEvent, SharedString, Window, prelude::*};

use super::{KEPT_RECENT, MAX_RECENT, Screen, Shell, shows_captures};
use crate::{
    chapters,
    dictation::dictation,
    flags, float,
    i18n::{fill, tr},
    preferences::preferences,
    recorder::{Phase, recorder},
    screen_history::screen_history,
    sharing,
    store::Store,
    views::{
        overlays::Action,
        palette::{Offer, Offers, Palette},
        settings::{
            self, Listed, listed_pages, listed_row, listed_rows, listed_shortcuts, opens_palette,
        },
    },
};

/// The switches that the palette turns, by their rows.
const TOGGLES: [(&str, &str); 7] = [
    ("dictation_enabled", "enable-dictation"),
    ("dictation_live_preview", "live-preview"),
    ("auto_summary", "auto-summary"),
    (chapters::SETTING, "live-chapters"),
    (float::SHOWN, "floating-bar"),
    (
        "hide_windows_from_screen_share",
        "hide-windows-from-screen-share",
    ),
    ("privacy_mode", "privacy-mode"),
];

/// Notes opened one after another are kept at once.
const REMEMBER_AFTER: Duration = Duration::from_millis(300);

pub(super) fn recent(cx: &App) -> Vec<String> {
    flags::get::<String>(cx.global::<Store>().profile(), flags::RECENT)
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn on(action: impl Fn(&mut Window, &mut App) + 'static) -> Action {
    Rc::new(action)
}

fn both(one: &SharedString, other: &SharedString) -> SharedString {
    format!("{one} {other}").into()
}

/// What is on, what records and where each setting is, turned into actions.
fn of_the_settings(cx: &App) -> Vec<Offer> {
    let settings = preferences(cx).read(cx).settings();
    let toggles = TOGGLES.iter().filter_map(|(key, id)| {
        if *key == "hide_windows_from_screen_share" && !sharing::AVAILABLE {
            return None;
        }
        let row = listed_row(id)?;
        let is_on = settings.is_on(key);
        let label = if is_on {
            tr("Turn off: {title}")
        } else {
            tr("Turn on: {title}")
        };
        Some(Offer {
            label: fill(label, "title", &row.title),
            words: both(&row.words, &tr("toggle setting")),
            hint: Some(row.page),
            icon: "Settings02Icon",
            run: on(move |_, cx| {
                preferences(cx).update(cx, |it, cx| it.set([(*key, (!is_on).into())], cx));
            }),
        })
    });
    let shortcuts = listed_shortcuts().map(|row| Offer {
        label: fill(tr("Change shortcut: {0}"), "0", &row.title),
        words: both(&row.words, &tr("keyboard shortcut hotkey keys")),
        hint: Some(row.page),
        icon: "Key01Icon",
        run: on(move |_, cx| settings::record_shortcut(row.id, cx)),
    });
    toggles.chain(shortcuts).collect()
}

fn dictate(cx: &App) -> Offer {
    let is_on = preferences(cx)
        .read(cx)
        .settings()
        .is_on("dictation_enabled");
    let (label, words, run) = if !is_on {
        (
            tr("Turn on dictation"),
            tr("dictation voice typing enable"),
            on(|_, cx| {
                settings::open_settings(settings::Page::Dictation, Some("enable-dictation"), cx);
            }),
        )
    } else {
        let label = if dictation(cx).read(cx).status().capture.is_some() {
            tr("Stop dictation")
        } else {
            tr("Start dictation")
        };
        (
            label,
            tr("dictation voice typing speak"),
            on(|_, cx| dictation(cx).update(cx, |dictation, cx| dictation.toggle(cx))),
        )
    };
    Offer {
        label,
        words,
        hint: None,
        icon: "Mic01Icon",
        run,
    }
}

impl Shell {
    pub(super) fn remember_recent(&mut self, id: String, cx: &mut Context<Self>) {
        self.recent.retain(|other| *other != id);
        self.recent.insert(0, id);
        self.recent.truncate(KEPT_RECENT);
        let recent = self.recent.clone();
        let profile = cx.global::<Store>().profile().to_owned();
        self.keeping_recent = cx.background_spawn({
            let timer = cx.background_executor().timer(REMEMBER_AFTER);
            async move {
                timer.await;
                let kept = serde_json::to_string(&recent)
                    .map_err(Into::into)
                    .and_then(|text| flags::set(&profile, flags::RECENT, text));
                if let Err(error) = kept {
                    tracing::warn!(%error, "could not remember the last notes");
                }
            }
        });
    }

    /// The shortcut of the palette, which the settings can change.
    pub(super) fn palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held {
            return;
        }
        let settings = preferences(cx).read(cx).settings();
        let writes = !self.focus.is_focused(window);
        if opens_palette(&settings, &event.keystroke, window.modifiers(), writes) {
            cx.stop_propagation();
            self.search(true, window, cx);
        }
    }

    fn offer(
        &self,
        label: SharedString,
        icon: &'static str,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Offer {
        let shell = cx.weak_entity();
        Offer {
            label,
            words: SharedString::default(),
            hint: None,
            icon,
            run: on(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| run(shell, window, cx));
            }),
        }
    }

    fn actions(&self, cx: &mut Context<Self>) -> Vec<Offer> {
        let mut actions = Vec::new();
        let meets = match recorder(cx).read(cx).phase() {
            Phase::Recording => Some(self.offer(
                tr("Stop meeting"),
                "RadioButtonIcon",
                |_, _, cx| recorder(cx).update(cx, |recorder, cx| recorder.stop(cx)),
                cx,
            )),
            Phase::Idle | Phase::Starting => {
                Some(self.offer(tr("Start meeting"), "RadioButtonIcon", Self::record, cx))
            }
            Phase::Saving => None,
        };
        actions.extend(meets.map(|offer| Offer {
            words: tr("record recording listen call meeting"),
            ..offer
        }));
        actions.push(dictate(cx));
        let note = self.offer(
            tr("New note"),
            "PlusIcon",
            |shell, window, cx| shell.new_note(false, window, cx),
            cx,
        );
        actions.push(Offer {
            words: tr("create note blank"),
            ..note
        });
        let chat = self.offer(tr("Open chat"), "MessageCircleIcon", Self::open_chat, cx);
        actions.push(Offer {
            words: tr("chat ask assistant AI question"),
            ..chat
        });
        let help = self.offer(
            tr("Ask how to use Librelog"),
            "BookOpenTextIcon",
            |shell, window, cx| shell.chat.update(cx, |chat, cx| chat.ask_help(window, cx)),
            cx,
        );
        actions.push(Offer {
            words: tr("help how do I documentation support question"),
            ..help
        });
        actions.push(Offer {
            label: tr("Run diagnostics"),
            words: tr("doctor check problem troubleshoot microphone model disk gpu"),
            hint: None,
            icon: "StethoscopeIcon",
            run: on(|_, cx| settings::open_settings(settings::Page::Diagnostics, None, cx)),
        });
        actions.extend(of_the_settings(cx));
        actions
    }

    /// The screens, and then each page of the settings, with how many these are.
    fn places(&self, cx: &mut Context<Self>) -> (Vec<Offer>, usize) {
        let mut screens = vec![
            (tr("Tasks"), "ListChecksIcon", Screen::Tasks),
            (tr("Notes"), "NoteIcon", Screen::Notes),
            (tr("Dictations"), "Mic01Icon", Screen::Dictations),
        ];
        if shows_captures() {
            screens.push((tr("Captures"), "Camera01Icon", Screen::Captures));
        }
        screens.extend([
            (tr("Contacts"), "UsersIcon", Screen::Contacts),
            (tr("Note templates"), "FileTextIcon", Screen::Templates),
            (tr("Automations"), "ZapIcon", Screen::Automations),
        ]);
        if screen_history(cx).is_some() {
            screens.push((tr("Screen memory"), "Clock01Icon", Screen::Memory));
        }
        screens.extend([
            (tr("Insights"), "ChartLineData01Icon", Screen::Insights),
            (tr("Trash"), "TrashIcon", Screen::Trash),
            (tr("Settings"), "Settings02Icon", Screen::Settings),
        ]);
        let mut places: Vec<_> = screens
            .into_iter()
            .map(|(label, icon, screen)| {
                self.offer(
                    label,
                    icon,
                    move |shell, _, cx| shell.show(screen.clone(), cx),
                    cx,
                )
            })
            .collect();
        let screens = places.len();
        places.extend(listed_pages().map(|(page, group, name, icon)| Offer {
            label: name,
            words: both(&group, &tr("Settings")),
            hint: Some(tr("Settings")),
            icon,
            run: on(move |_, cx| settings::open_settings(page, None, cx)),
        }));
        let pages = places.len() - screens;
        (places, pages)
    }

    /// Finds a note, a folder, a screen or a setting from anywhere. With
    /// `commands`, what the app can do comes first.
    pub(super) fn search(&mut self, commands: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (screens, pages) = self.places(cx);
        let rows = |row: Listed| Offer {
            label: row.title,
            words: row.words,
            hint: Some(row.page),
            icon: "Settings02Icon",
            run: on(move |_, cx| {
                settings::open_settings(settings::Page::General, Some(row.id), cx);
            }),
        };
        let (notes, folders, moments) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let offers = Offers {
            commands,
            actions: self.actions(cx),
            screens,
            pages,
            settings: listed_rows().map(rows).collect(),
            recent: self.recent.iter().take(MAX_RECENT).cloned().collect(),
            open_note: Rc::new(move |id, window, cx| {
                let _ = notes.update(cx, |shell, cx| {
                    shell.show(Screen::Notes, cx);
                    shell.go_to_note(id, window, cx);
                });
            }),
            open_moment: Rc::new(move |id, ms, window, cx| {
                let _ = moments.update(cx, |shell, cx| {
                    shell.show(Screen::Notes, cx);
                    shell.go_to_note(id, window, cx);
                    if let Some(note) = &shell.note {
                        note.update(cx, |note, cx| note.show_moment(ms, cx));
                    }
                });
            }),
            open_folder: Rc::new(move |path, _, cx| {
                let _ = folders.update(cx, |shell, cx| shell.show_folder(path, cx));
            }),
        };
        let library = self.library.clone();
        let palette = cx.new(|cx| Palette::new(library, offers, cx));
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at_top(palette, window, cx);
        });
    }
}
