//! Import… and Export… for one of the lists. What a file changes is shown first,
//! and stored only when the person says so.

use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, PathPromptOptions, SharedString, div, prelude::*, px};

use super::{
    super::super::{
        SettingsView,
        form::{Form, chosen},
    },
    Replacement,
    csv::{self, NewTerm, Refusal, Summary},
    replacements, store_replacements, store_terms, terms,
};
use crate::{
    i18n::{fill, plural, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, primary_button, raise, text_button},
        theme::{radius, theme},
    },
    views::export::folder,
};

const MOST_SHOWN: usize = 8;

#[derive(Clone, Copy, PartialEq)]
pub enum Of {
    Terms,
    Replacements,
}

enum Read {
    Terms(Vec<NewTerm>),
    Replacements(Vec<Replacement>),
}

enum Step {
    Looked(Read, Summary),
    Refused(SharedString),
    Imported,
    Exported(usize),
}

/// How the last file of each list went.
#[derive(Default)]
pub struct Files([Option<Step>; 2]);

impl Files {
    fn of(&mut self, of: Of) -> &mut Option<Step> {
        &mut self.0[usize::from(of == Of::Replacements)]
    }
}

impl From<Refusal> for SharedString {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::TooLarge => tr("That file is larger than 4 MB."),
            Refusal::NotText => tr("That file isn't text."),
            Refusal::UnclosedQuote => tr("That file ends inside a quoted field."),
        }
    }
}

fn read(path: &Path, of: Of) -> Result<Read, SharedString> {
    let unread = |error: std::io::Error| {
        fill(
            tr("That file could not be read: {message}"),
            "message",
            &error.to_string(),
        )
    };
    if std::fs::metadata(path).map_err(unread)?.len() > csv::LARGEST_FILE {
        return Err(Refusal::TooLarge.into());
    }
    let text = csv::read(&std::fs::read(path).map_err(unread)?)?;
    Ok(match of {
        Of::Terms => Read::Terms(csv::terms(&text)?),
        Of::Replacements => Read::Replacements(csv::replacements(&text)?),
    })
}

pub fn choose(view: &mut SettingsView, of: Of, cx: &mut Context<SettingsView>) {
    *view.kept.dictionary.files.of(of) = None;
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |view, cx| {
        let Ok(Ok(Some(files))) = chosen.await else {
            return;
        };
        let Some(file) = files.into_iter().next() else {
            return;
        };
        let _ = view.update(cx, |view, cx| view.look_at_file(file, of, cx));
    })
    .detach();
    cx.notify();
}

impl SettingsView {
    pub(in crate::views::settings) fn look_at_file(
        &mut self,
        file: PathBuf,
        of: Of,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_spawn(async move { read(&file, of) });
        cx.spawn(async move |view, cx| {
            let found = work.await;
            let _ = view.update(cx, |view, cx| {
                let step = match found {
                    Ok(read) => {
                        let settings = chosen(cx);
                        let summary = match &read {
                            Read::Terms(new) => csv::merge_terms(terms(&settings), new).1,
                            Read::Replacements(new) => {
                                csv::merge_replacements(replacements(&settings), new).1
                            }
                        };
                        Step::Looked(read, summary)
                    }
                    Err(refused) => Step::Refused(refused),
                };
                *view.kept.dictionary.files.of(of) = Some(step);
                cx.notify();
            });
        })
        .detach();
    }
}

fn import(view: &mut SettingsView, of: Of, cx: &mut Context<SettingsView>) {
    let step = view.kept.dictionary.files.of(of);
    let Some(Step::Looked(read, _)) = step.replace(Step::Imported) else {
        return;
    };
    let settings = chosen(cx);
    match read {
        Read::Terms(new) => store_terms(&csv::merge_terms(terms(&settings), &new).0, cx),
        Read::Replacements(new) => {
            let (list, _) = csv::merge_replacements(replacements(&settings), &new);
            store_replacements(&list, cx);
        }
    }
    cx.notify();
}

fn export(view: &mut SettingsView, of: Of, cx: &mut Context<SettingsView>) {
    *view.kept.dictionary.files.of(of) = None;
    let settings = chosen(cx);
    let (name, text, count) = match of {
        Of::Terms => {
            let list = terms(&settings);
            let text = csv::write_terms(&list);
            ("librelog-dictionary.csv", text, list.len())
        }
        Of::Replacements => {
            let list = replacements(&settings);
            let text = csv::write_replacements(&list);
            ("librelog-replacements.csv", text, list.len())
        }
    };
    let chosen = cx.prompt_for_new_path(&folder(cx), Some(name));
    cx.spawn(async move |view, cx| {
        let Ok(Ok(Some(path))) = chosen.await else {
            return;
        };
        let written = cx
            .background_spawn(async move { std::fs::write(path, text) })
            .await;
        let _ = view.update(cx, |view, cx| {
            let step = match written {
                Ok(()) => Step::Exported(count),
                Err(error) => Step::Refused(fill(
                    tr("The file could not be saved: {message}"),
                    "message",
                    &error.to_string(),
                )),
            };
            *view.kept.dictionary.files.of(of) = Some(step);
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn said(form: &Form, text: SharedString, wrong: bool) -> AnyElement {
    let colors = theme(form.window);
    div()
        .id("dictionary-file-said")
        .debug_selector(|| "dictionary-file-said".into())
        .a11y_status(text.clone(), wrong)
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(if wrong {
            colors.danger
        } else {
            colors.text_muted
        })
        .child(text)
        .into_any_element()
}

pub fn actions(form: &mut Form, of: Of, count: usize) -> AnyElement {
    let (id, hint) = match of {
        Of::Terms => (
            "terms",
            Some(tr(
                "Import a CSV file, or the word list Dragon exports (TXT or XML).",
            )),
        ),
        Of::Replacements => ("replacements", None),
    };
    let name = |what: &str| SharedString::from(format!("{what}-{id}"));
    let bring = button(name("import"), tr("Import…"), "Upload01Icon", form.window)
        .on_click(form.cx.listener(move |view, _, _, cx| choose(view, of, cx)));
    let take = button(name("export"), tr("Export…"), "Download01Icon", form.window)
        .on_click(form.cx.listener(move |view, _, _, cx| export(view, of, cx)));
    let step = match form.view.kept.dictionary.files.of(of) {
        None => None,
        Some(Step::Refused(text)) => Some((text.clone(), true)),
        Some(Step::Imported) => Some((tr("Imported."), false)),
        Some(Step::Exported(count)) => {
            let text = match of {
                Of::Terms => tr("{0, plural, one {Exported # term.} other {Exported # terms.}}"),
                Of::Replacements => tr(
                    "{0, plural, one {Exported # replacement.} other {Exported # replacements.}}",
                ),
            };
            Some((plural(text, *count), false))
        }
        Some(Step::Looked(_, summary))
            if summary.added.is_empty() && summary.updated.is_empty() =>
        {
            let text = if summary.skipped > 0 {
                tr("Nothing in that file fits within the limits.")
            } else {
                tr("Nothing new in that file.")
            };
            Some((text, false))
        }
        Some(Step::Looked(_, summary)) => {
            let summary = summary.clone();
            return column(form, bring, Some(take), hint)
                .child(preview(form, of, &summary))
                .into_any_element();
        }
    };
    let step = step.map(|(text, wrong)| said(form, text, wrong));
    column(form, bring, (count > 0).then_some(take), hint)
        .children(step)
        .into_any_element()
}

fn column(
    form: &Form,
    bring: impl IntoElement,
    take: Option<impl IntoElement>,
    hint: Option<SharedString>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().flex().gap_2().child(bring).children(take))
        .children(hint.map(|text| form.note(text)))
}

fn preview(form: &mut Form, of: Of, summary: &Summary) -> AnyElement {
    let text = match of {
        Of::Terms => tr("New terms: {added}. Terms with new spellings: {updated}."),
        Of::Replacements => tr("New replacements: {added}. Changed replacements: {updated}."),
    };
    let text = fill(text, "added", &summary.added.len().to_string());
    let mut text = fill(text, "updated", &summary.updated.len().to_string()).to_string();
    if summary.skipped > 0 {
        let skipped = tr("Skipped for the limits: {skipped}.");
        text += &format!(
            " {}",
            fill(skipped, "skipped", &summary.skipped.to_string())
        );
    }
    let shown: Vec<_> = summary.added.iter().take(MOST_SHOWN).cloned().collect();
    let mut shown = SharedString::from(shown.join(", "));
    if summary.added.len() > MOST_SHOWN {
        shown = fill(tr("{shown}, and more"), "shown", &shown);
    }
    let agree = primary_button("import-file", tr("Import"), form.window)
        .on_click(form.cx.listener(move |view, _, _, cx| import(view, of, cx)));
    let leave = text_button("leave-file", tr("Cancel"), form.window).on_click(form.cx.listener(
        move |view, _, _, cx| {
            *view.kept.dictionary.files.of(of) = None;
            cx.notify();
        },
    ));
    let colors = theme(form.window);
    raise(div(), form.window)
        .id("import-preview")
        .debug_selector(|| "import-preview".into())
        .a11y_group(gpui::Role::Group, tr("Import preview"))
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(radius::LG)
        .bg(colors.surface_raised_base)
        .text_size(TEXT)
        .child(SharedString::from(text))
        .when(!shown.is_empty(), |view| {
            view.child(
                div()
                    .truncate()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(shown),
            )
        })
        .child(div().flex().gap_2().child(agree).child(leave))
        .into_any_element()
}
