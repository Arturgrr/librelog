//! What other dictation apps keep, added to the history and to the Dictionary.

use std::rc::Rc;

use anlg_meeting_import::{
    ImportedDictation, ImportedVocabulary, LocalApp, Stop, read_dictations, read_dictations_csv,
    read_vocabulary,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, PathPromptOptions, SharedString, Task, Window, div,
    prelude::*, px,
};

use super::{super::SettingsView, dictionary, imports::failed};
use crate::{
    i18n::{fill, plural, tr},
    store::{self, Blocked, DictationImport, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, text_button},
        theme::theme,
    },
    views::{dialog::Dialog, menu::MenuItem, settings::form::Form},
};

const VOICE_INK: &str = "VoiceInk";
/// Of the new words, the ones that the question names.
const MOST_SHOWN: usize = 12;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Dictations,
    Vocabulary,
    #[cfg(target_os = "macos")]
    TextReplacements,
}

/// What is being read, and how the last one ended.
#[derive(Default)]
pub struct Outside {
    work: Option<Task<()>>,
    ended: Option<(Kind, Result<SharedString, SharedString>)>,
}

/// The dictation apps that can be read on this system.
fn apps() -> Vec<(LocalApp, &'static str)> {
    let mut apps = Vec::new();
    if !cfg!(target_os = "linux") {
        apps.push((LocalApp::WisprFlow, "Wispr Flow"));
        apps.push((LocalApp::Superwhisper, "Superwhisper"));
    }
    if cfg!(target_os = "macos") {
        apps.push((LocalApp::VoiceInk, VOICE_INK));
    }
    apps.push((LocalApp::Handy, "Handy"));
    apps.push((LocalApp::OpenWhispr, "OpenWhispr"));
    apps
}

pub fn rows(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let button = import_from(form, Kind::Dictations);
    rows.push(form.row(
        "import-dictations",
        Some(tr("Adds the text of your dictations to the dictation history, without their audio. Librelog only reads the files these apps keep on this computer. VoiceInk can also export its history as a CSV file.")),
        button,
    ));
    rows.extend(ended(form, Kind::Dictations));
    let button = import_from(form, Kind::Vocabulary);
    rows.push(form.row(
        "import-vocabulary",
        Some(tr("Adds the words you taught another dictation app, its replacements and its snippets to your Dictionary. What is already there stays as it is.")),
        button,
    ));
    rows.extend(ended(form, Kind::Vocabulary));
    #[cfg(target_os = "macos")]
    {
        let busy = form.view.kept.outside.work.is_some();
        let button = text_button("import-macos", tr("Import…"), form.window)
            .when(busy, |view| view.opacity(0.4))
            .on_click(form.cx.listener(|view, _, window, cx| {
                let read = async {
                    let replacements = anlg_meeting_import::read_text_replacements().await?;
                    Ok(ImportedVocabulary {
                        replacements,
                        ..Default::default()
                    })
                };
                teach(view, Kind::TextReplacements, "macOS", read, window, cx);
            }));
        rows.push(form.row(
            "import-text-replacements",
            Some(tr("Adds the ones in System Settings → Keyboard to the replacements of your Dictionary. When you dictate the shortcut, its phrase is written.")),
            button,
        ));
        rows.extend(ended(form, Kind::TextReplacements));
    }
    rows
}

fn ended(form: &mut Form, kind: Kind) -> Option<AnyElement> {
    let (of, ended) = form.view.kept.outside.ended.clone()?;
    if of != kind {
        return None;
    }
    Some(match ended {
        Err(trouble) => failed("outside-trouble", trouble, form),
        Ok(text) => div()
            .id("outside-done")
            .a11y_status(text.clone(), false)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(theme(form.window).text_muted)
            .child(text)
            .into_any_element(),
    })
}

/// The apps to read from, behind one button.
fn import_from(form: &mut Form, kind: Kind) -> AnyElement {
    let id: SharedString = match kind {
        Kind::Dictations => "dictations-from".into(),
        _ => "vocabulary-from".into(),
    };
    let busy = form.view.kept.outside.work.is_some();
    let anchor = form.view.anchors.entry(id.clone()).or_default().clone();
    text_button(id, tr("Import from…"), form.window)
        .relative()
        .child(anchor.track())
        .when(busy, |view| view.opacity(0.4))
        .on_click(form.cx.listener(move |view, _, window, cx| {
            if view.kept.outside.work.is_some() {
                return;
            }
            let this = cx.weak_entity();
            let item = |name: SharedString, app: Option<(LocalApp, &'static str)>| {
                let this = this.clone();
                MenuItem::choice(name, false, move |window, cx| {
                    let _ = this.update(cx, |view, cx| match (kind, app) {
                        (Kind::Dictations, Some((app, name))) => {
                            let read = async move { read_dictations(app, &Stop::default()).await };
                            add_dictations(view, name, read, window, cx);
                        }
                        (Kind::Dictations, None) => choose_csv(window, cx),
                        (_, Some((app, name))) => {
                            teach(view, kind, name, read_vocabulary(app), window, cx);
                        }
                        (_, None) => {}
                    });
                })
            };
            let mut items: Vec<_> = apps()
                .into_iter()
                .map(|app| item(app.1.into(), Some(app)))
                .collect();
            if kind == Kind::Dictations {
                items.push(item(tr("CSV file from VoiceInk…"), None));
            }
            let at = anchor.below();
            view.overlays.update(cx, |overlays, cx| {
                overlays.open_menu(items, at, window, cx);
            });
        }))
        .into_any_element()
}

fn choose_csv(window: &mut Window, cx: &mut Context<SettingsView>) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("CSV file from VoiceInk…")),
    });
    cx.spawn_in(window, async move |view, cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = view.update_in(cx, |view, window, cx| {
            let read = async move {
                let found = read_dictations_csv(&path).await;
                found.map_err(Wrong::from)?.ok_or(Wrong::NoColumns)
            };
            add_dictations(view, VOICE_INK, read, window, cx);
        });
    })
    .detach();
}

/// Why nothing was read.
enum Wrong {
    Reading(anlg_meeting_import::Error),
    NoColumns,
}

impl From<anlg_meeting_import::Error> for Wrong {
    fn from(error: anlg_meeting_import::Error) -> Self {
        Self::Reading(error)
    }
}

impl Wrong {
    fn text(self) -> SharedString {
        use anlg_meeting_import::Error;
        let named = |text, name: &str| fill(text, "app", name);
        match self {
            Self::NoColumns => tr("This file has no columns with the original text and the date."),
            Self::Reading(Error::TooLarge) => tr("This file is too large."),
            Self::Reading(Error::Unsupported) => tr("This isn't a CSV file."),
            Self::Reading(Error::NotFound(app)) => {
                named(tr("Nothing from {app} was found on this computer."), app)
            }
            Self::Reading(Error::Changed(app)) => named(
                tr("This version of {app} keeps its history in a way Librelog can't read yet."),
                app,
            ),
            Self::Reading(error) => error.to_string().into(),
        }
    }
}

/// Reads something in the background and then asks about it.
fn read<T: Send + 'static, E: Into<Wrong> + Send + 'static>(
    view: &mut SettingsView,
    kind: Kind,
    work: impl Future<Output = Result<T, E>> + Send + 'static,
    then: impl FnOnce(T, &mut SettingsView, &mut Window, &mut Context<SettingsView>) + 'static,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    let store = cx.global::<Store>().clone();
    let work = store.spawn(move |_| work);
    view.kept.outside.ended = None;
    view.kept.outside.work = Some(cx.spawn_in(window, async move |view, cx| {
        let done = work.await;
        let _ = view.update_in(cx, |view, window, cx| {
            view.kept.outside.work = None;
            match done {
                Ok(Ok(found)) => then(found, view, window, cx),
                Ok(Err(wrong)) => {
                    view.kept.outside.ended = Some((kind, Err(wrong.into().text())));
                }
                Err(error) => {
                    view.kept.outside.ended = Some((kind, Err(error.to_string().into())));
                }
            }
            cx.notify();
        });
    }));
    cx.notify();
}

/// Tells what was found, and adds it once the person says so.
fn ask(
    view: &mut SettingsView,
    kind: Kind,
    (title, lines): (SharedString, Vec<SharedString>),
    count: usize,
    add: impl Fn(&mut App) -> Task<Result<SharedString, SharedString>> + 'static,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    let about = lines.join("\n");
    if count == 0 {
        // There is nothing to say yes to.
        let about = format!("{title}\n{about}");
        view.kept.outside.ended = Some((kind, Ok(about.into())));
        return;
    }
    let this = cx.weak_entity();
    let run = Rc::new(move |_: String, _: &mut Window, cx: &mut App| {
        let (work, this) = (add(cx), this.clone());
        cx.spawn(async move |cx| {
            let done = work.await?;
            let _ = this.update(cx, |view, cx| {
                view.kept.outside.ended = Some((kind, Ok(done)));
                cx.notify();
            });
            Ok(())
        })
    });
    let confirm = fill(tr("Import {count}"), "count", &count.to_string());
    let dialog = cx.new(|cx| Dialog::new(title, about.into(), confirm, run, cx));
    view.overlays
        .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
}

fn told(plan: &DictationImport) -> Vec<SharedString> {
    let mut lines = vec![plural(
        tr("{0, plural, one {# dictation found.} other {# dictations found.}}"),
        plan.found,
    )];
    let why = [
        (
            plan.already_here,
            tr(
                "{0, plural, one {# is already in the history.} other {# are already in the history.}}",
            ),
        ),
        (
            plan.too_old,
            tr(
                "{0, plural, one {# is older than the history keeps. To bring it too, first change Keep dictations for.} other {# are older than the history keeps. To bring them too, first change Keep dictations for.}}",
            ),
        ),
        (
            plan.over_limit,
            tr(
                "{0, plural, one {# is past the number of dictations the history keeps.} other {# are past the number of dictations the history keeps.}}",
            ),
        ),
        (
            plan.excluded,
            tr(
                "{0, plural, one {# is from an app you keep out of the history.} other {# are from apps you keep out of the history.}}",
            ),
        ),
    ];
    let why = why.into_iter().filter(|(count, _)| *count > 0);
    lines.extend(why.map(|(count, text)| plural(text, count)));
    lines.extend(plan.blocked.map(|blocked| match blocked {
        Blocked::Off => tr("The dictation history is off. Turn it on first."),
        Blocked::Privacy => tr("Privacy Mode is on. Turn it off first."),
    }));
    lines
}

fn add_dictations<E: Into<Wrong> + Send + 'static>(
    view: &mut SettingsView,
    source: &'static str,
    found: impl Future<Output = Result<Vec<ImportedDictation>, E>> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    let kind = Kind::Dictations;
    let store = cx.global::<Store>().clone();
    let preview = store.clone();
    let then = move |found: Vec<ImportedDictation>,
                     view: &mut SettingsView,
                     window: &mut Window,
                     cx: &mut Context<SettingsView>| {
        let work = preview.spawn({
            let found = found.clone();
            |db| async move { store::preview_dictation_import(&db, found).await }
        });
        view.kept.outside.work = Some(cx.spawn_in(window, async move |view, cx| {
            let plan = work.await.map_err(anyhow::Error::from).flatten();
            let _ = view.update_in(cx, |view, window, cx| {
                view.kept.outside.work = None;
                cx.notify();
                let plan = match plan {
                    Ok(plan) => plan,
                    Err(error) => {
                        view.kept.outside.ended = Some((kind, Err(error.to_string().into())));
                        return;
                    }
                };
                let count = match plan.blocked {
                    Some(_) => 0,
                    None => plan.fresh.len(),
                };
                let title = fill(tr("Import dictations from {0}"), "0", source);
                let add = move |cx: &mut App| {
                    let found = found.clone();
                    let work = store.spawn(move |db| async move {
                        store::import_dictations(&db, found, source).await
                    });
                    cx.background_executor().spawn(async move {
                        let added = work.await.map_err(anyhow::Error::from).flatten();
                        let added = added.map_err(|error| SharedString::from(error.to_string()))?;
                        Ok(plural(
                            tr("{0, plural, one {# dictation added.} other {# dictations added.}}"),
                            added,
                        ))
                    })
                };
                ask(view, kind, (title, told(&plan)), count, add, window, cx);
            });
        }));
    };
    read(view, kind, found, then, window, cx);
}

/// The first of the new ones, for the person to know them.
fn named(title: SharedString, items: &[String]) -> Option<SharedString> {
    if items.is_empty() {
        return None;
    }
    let shown = items.iter().take(MOST_SHOWN).cloned().collect::<Vec<_>>();
    let mut text = format!("{title}: {}", shown.join(", "));
    let more = items.len().saturating_sub(MOST_SHOWN);
    if more > 0 {
        text += ", ";
        text += &fill(tr("and {more} more"), "more", &more.to_string());
    }
    Some(text.into())
}

fn teach(
    view: &mut SettingsView,
    kind: Kind,
    source: &'static str,
    found: impl Future<Output = Result<ImportedVocabulary, anlg_meeting_import::Error>> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    let then = move |found: ImportedVocabulary,
                     view: &mut SettingsView,
                     window: &mut Window,
                     cx: &mut Context<SettingsView>| {
        let taught = dictionary::lacks_of(&found, cx);
        let count = taught.terms.len() + taught.replacements.len();
        let mut lines = Vec::new();
        if count == 0 {
            lines.push(tr("There is nothing new to add."));
        }
        if taught.already_here > 0 {
            lines.push(plural(
                tr("{0, plural, one {# is already in the Dictionary and stays as it is.} other {# are already in the Dictionary and stay as they are.}}"),
                taught.already_here,
            ));
        }
        if taught.skipped > 0 {
            lines.push(plural(
                tr("{0, plural, one {# doesn't fit within the Dictionary's limits.} other {# don't fit within the Dictionary's limits.}}"),
                taught.skipped,
            ));
        }
        lines.extend(named(tr("New words"), &taught.terms));
        let written = |(from, to): &(String, String)| format!("{from} → {to}");
        let phrases: Vec<_> = taught.replacements.iter().map(written).collect();
        lines.extend(named(tr("New replacements"), &phrases));
        let title = fill(tr("Import from {0}"), "0", source);
        let add = move |cx: &mut App| {
            let added = dictionary::learn_from(&found, cx);
            Task::ready(Ok(plural(
                tr(
                    "{0, plural, one {# entry added to the Dictionary.} other {# entries added to the Dictionary.}}",
                ),
                added,
            )))
        };
        ask(view, kind, (title, lines), count, add, window, cx);
    };
    read(view, kind, found, then, window, cx);
}
