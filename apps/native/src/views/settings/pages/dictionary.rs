mod attempt;
mod csv;
mod files;
mod heard;
mod packs;

use std::{collections::HashSet, rc::Rc};

use anlg_meeting_import::ImportedVocabulary;
use gpui::{AnyElement, App, Context, Entity, Global, SharedString, div, prelude::*, px};
use serde_json::{Value, json};

use super::super::{
    Content, Page, SettingsView,
    form::{FieldLook, Form, chosen, set, set_all},
    open_settings,
};
use crate::{
    dictation::{dictation, is_installed},
    i18n::{fill, plural, tr, tr_in},
    library::Live,
    store::{Settings, Store, settle_suggestion, suggested_terms},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon, icon_button, text_button},
        controls::switch,
        theme::{MEDIUM, radius, theme},
    },
};

#[cfg(test)]
pub use self::attempt::{Teach, attempt, open_lesson};
pub use self::{
    attempt::{Attempt, try_cleanup},
    files::Of,
};

const LONGEST_TERM: usize = 64;
const MOST_TERMS: usize = 500;
const MOST_SPELLINGS: usize = 16;
const MOST_REPLACEMENTS: usize = 100;
const MOST_TAUGHT_WORDS: usize = 6;
const LONGEST_PHRASE: usize = 100;
const LONGEST_TEXT: usize = 2_000;

/// What the page keeps while it is open.
#[derive(Default)]
pub struct Kept {
    files: files::Files,
    pasted: packs::Pasted,
    uses: Option<Entity<Live<heard::Uses>>>,
    meetings: heard::Meetings,
}

#[derive(Clone, Debug, PartialEq)]
struct Term {
    term: String,
    misheard: Vec<String>,
    on: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Replacement {
    from: String,
    to: String,
}

pub fn page(form: &mut Form) -> Content {
    let suggested = suggestions(form);
    let mut body = vec![
        terms_list(form),
        packs::packs(form),
        strength(form),
        fuzzy(form),
        form.switch(
            "dictionary-meetings",
            tr("Fix misheard spellings in meetings"),
            "personalization_dictionary_meetings",
            Some(tr("Meetings always hear these terms. This also spells each term exactly as written here, misheard spellings and close matches included, in the transcript saved after a meeting, a re-transcription or an imported recording, and in the meeting's summary.")),
        ),
    ];
    body.extend(suggested);
    body.push(heard::of_meetings(form));
    body.push(replacements_list(form));
    Content::new(tr("Dictionary"), body)
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// What commas separate, each once.
fn split(text: &str, shortest: usize) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for part in text.split([',', '\n']).map(tidy) {
        if part.chars().count() >= shortest && !parts.iter().any(|other| same(other, &part)) {
            parts.push(part);
        }
    }
    parts
}

/// Each spelling once, never the term itself, within the bounds.
fn clean(term: &str, spellings: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for spelling in spellings {
        let spelling = tidy(&spelling);
        if !spelling.is_empty()
            && spelling.chars().count() <= LONGEST_TERM
            && !same(&spelling, term)
            && !kept.iter().any(|other| same(other, &spelling))
            && kept.len() < MOST_SPELLINGS
        {
            kept.push(spelling);
        }
    }
    kept
}

/// The terms in the order they were added, with the ones turned off at the end.
fn terms(settings: &Settings) -> Vec<Term> {
    let read = |key: &str| -> Vec<(String, Vec<String>)> {
        settings
            .list(key)
            .into_iter()
            .filter_map(|entry| match entry {
                Value::String(term) => Some((tidy(&term), Vec::new())),
                entry => {
                    let misheard = entry["soundsLike"].as_array();
                    let misheard = misheard
                        .into_iter()
                        .flatten()
                        .filter_map(|it| Some(it.as_str()?.to_owned()))
                        .collect();
                    Some((tidy(entry["term"].as_str()?), misheard))
                }
            })
            .filter(|(term, _)| term.chars().count() > 1)
            .collect()
    };
    let on = read("personalization_dictionary_terms");
    let spelled = read("personalization_dictionary_sounds_like");
    let off = read("personalization_dictionary_disabled");
    let mut list: Vec<Term> = Vec::new();
    for (term, _) in &on {
        if !list.iter().any(|other| same(&other.term, term)) {
            let misheard = on
                .iter()
                .chain(&spelled)
                .filter(|(other, _)| same(other, term))
                .flat_map(|(_, misheard)| misheard.clone());
            list.push(Term {
                misheard: clean(term, misheard),
                term: term.clone(),
                on: true,
            });
        }
    }
    for (term, misheard) in off {
        if !list.iter().any(|other| same(&other.term, &term)) {
            list.push(Term {
                misheard: clean(&term, misheard),
                term,
                on: false,
            });
        }
    }
    list
}

fn store_terms(terms: &[Term], cx: &mut App) {
    set_all(stored(terms), cx);
}

/// The settings that hold the terms.
fn stored(terms: &[Term]) -> [(&'static str, Value); 3] {
    let whole = |term: &Term| json!({ "term": term.term, "soundsLike": term.misheard });
    let on = || terms.iter().filter(|term| term.on);
    let names: Vec<_> = on().map(|term| &term.term).collect();
    let spelled: Vec<_> = on()
        .filter(|term| !term.misheard.is_empty())
        .map(whole)
        .collect();
    let off: Vec<_> = terms.iter().filter(|term| !term.on).map(whole).collect();
    [
        ("personalization_dictionary_terms", json!(names)),
        ("personalization_dictionary_sounds_like", json!(spelled)),
        ("personalization_dictionary_disabled", json!(off)),
    ]
    .map(|(key, value)| (key, value.to_string().into()))
}

/// The settings with more terms in them, and how many were new and how many
/// there are, for who adds them outside this page.
pub fn with_more_terms(
    settings: &Settings,
    new: &[String],
    misheard: &[String],
) -> ([(&'static str, Value); 3], usize, usize) {
    let list = terms(settings);
    let before = list.len();
    let misheard = if new.len() == 1 {
        misheard.join(", ")
    } else {
        String::new()
    };
    let mut next = with_terms(list, &new.join(", "), &misheard);
    next.truncate(MOST_TERMS.max(before));
    (stored(&next), next.len() - before, next.len())
}

/// The setting with one more replacement, and whether it took the place of
/// another. None when there is no room.
pub fn with_replacement(
    settings: &Settings,
    from: &str,
    to: &str,
) -> Option<((&'static str, Value), bool)> {
    let mut list = replacements(settings);
    let new = Replacement {
        from: from.trim().to_owned(),
        to: to.trim().to_owned(),
    };
    let known = list.iter().position(|entry| same(&entry.from, &new.from));
    let replaced = known.is_some();
    match known {
        Some(index) => list[index] = new,
        None if list.len() >= MOST_REPLACEMENTS => return None,
        None => list.push(new),
    }
    let list: Vec<_> = list
        .iter()
        .map(|entry| json!({ "from": entry.from, "to": entry.to }))
        .collect();
    let value = json!(list).to_string().into();
    Some((("personalization_dictionary_replacements", value), replaced))
}

/// A term for the page to show ready to be added.
struct Offered(String);

impl Global for Offered {}

/// One short line of the selected text is worth a term, or nothing is.
fn term_of(selected: &str) -> String {
    let text = selected.trim();
    let term = tidy(text);
    if text.contains(['\n', '\r']) || term.chars().count() > LONGEST_TERM {
        return String::new();
    }
    term
}

/// Opens the Dictionary with the selected text where a new term is typed.
pub fn add_to_dictionary(selected: &str, cx: &mut App) {
    cx.set_global(Offered(term_of(selected)));
    open_settings(Page::Dictionary, None, cx);
}

/// Why the typed terms and spellings can't be kept, if they can't. `editing` is
/// the term that they take the place of.
fn term_problem(
    list: &[Term],
    term: &str,
    misheard: &str,
    editing: Option<&str>,
) -> Option<SharedString> {
    let (terms, spellings) = (split(term, 2), split(misheard, 1));
    let too_long = |text: &String| text.chars().count() > LONGEST_TERM;
    if terms.iter().chain(&spellings).any(too_long) {
        return Some(tr("Terms and spellings can be at most 64 characters."));
    }
    if editing.is_none() && terms.len() > 1 && !spellings.is_empty() {
        return Some(tr("Add misheard spellings to one term at a time."));
    }
    let known = |term: &String| list.iter().find(|other| same(&other.term, term));
    let new = terms.iter().filter(|term| known(term).is_none()).count();
    if editing.is_none() && list.len() + new > MOST_TERMS {
        return Some(tr("You can keep up to 500 terms."));
    }
    let mut all = match (editing, &terms[..]) {
        (None, [term]) => known(term)
            .map(|it| it.misheard.clone())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    for spelling in spellings {
        if !all.iter().any(|other| same(other, &spelling)) {
            all.push(spelling);
        }
    }
    (all.len() > MOST_SPELLINGS).then(|| tr("A term can have up to 16 misheard spellings."))
}

/// The list with what was typed added to it.
fn with_terms(mut list: Vec<Term>, term: &str, misheard: &str) -> Vec<Term> {
    let spellings = split(misheard, 1);
    for term in split(term, 2) {
        match list.iter_mut().find(|other| same(&other.term, &term)) {
            Some(known) => {
                let all = known.misheard.drain(..).chain(spellings.clone());
                known.misheard = clean(&term, all.collect::<Vec<_>>());
            }
            None => list.push(Term {
                misheard: clean(&term, spellings.clone()),
                term,
                on: true,
            }),
        }
    }
    list
}

fn add_term(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let (term, misheard) = (view.typed_in("term", cx), view.typed_in("misheard", cx));
    let list = terms(&chosen(cx));
    if term_problem(&list, &term, &misheard, None).is_some() {
        return;
    }
    let next = with_terms(list.clone(), &term, &misheard);
    if next != list {
        store_terms(&next, cx);
        view.empty_field("term", cx);
        view.empty_field("misheard", cx);
    }
}

fn save_term(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(old) = view.kept.word.clone() else {
        return;
    };
    let (term, misheard) = (
        tidy(&view.typed_in("edited-term", cx)),
        view.typed_in("edited-misheard", cx),
    );
    let mut list = terms(&chosen(cx));
    let taken = list
        .iter()
        .any(|other| other.term != old && same(&other.term, &term));
    if term.chars().count() < 2
        || taken
        || term_problem(&[], &term, &misheard, Some(&old)).is_some()
    {
        return;
    }
    if let Some(entry) = list.iter_mut().find(|entry| entry.term == old) {
        entry.misheard = clean(&term, split(&misheard, 1));
        entry.term = term;
        store_terms(&list, cx);
    }
    stop_editing(view, cx);
}

/// What the speech model writes for a term, to keep as misheard: not the term
/// itself, nor a whole sentence.
fn taught_spelling(term: &str, heard: &str) -> Option<String> {
    let spelling = heard.trim_matches(|letter: char| !letter.is_alphanumeric());
    let short = spelling.split_whitespace().count() <= MOST_TAUGHT_WORDS
        && spelling.chars().count() <= LONGEST_TERM;
    (!spelling.is_empty() && !same(spelling, term.trim()) && short).then(|| spelling.to_owned())
}

/// Keeps what was heard when a term was said as a misheard spelling of it. Says
/// how that went.
pub fn learn_spelling(term: &str, heard: &str, cx: &mut App) -> Result<SharedString, SharedString> {
    let mut list = terms(&chosen(cx));
    let of_term = |text| fill(text, "0", term);
    let Some(entry) = list.iter_mut().find(|entry| entry.term == term) else {
        return Err(tr("Could not save the changes. Try again."));
    };
    let Some(spelling) = taught_spelling(term, heard) else {
        return Ok(of_term(tr(
            "Your speech model already writes {0} correctly",
        )));
    };
    let both = |text| fill(fill(text, "spelling", &spelling), "0", term);
    if entry.misheard.iter().any(|known| same(known, &spelling)) {
        return Ok(both(tr("{spelling} is already a misheard spelling of {0}")));
    }
    let known = entry.misheard.clone();
    let next = clean(term, known.iter().cloned().chain([spelling.clone()]));
    if next.len() == known.len() {
        return Err(of_term(tr("{0} can't hold another misheard spelling")));
    }
    entry.misheard = next;
    store_terms(&list, cx);
    Ok(both(tr("{spelling} will now be written as {0}")))
}

/// What another app was taught that the Dictionary lacks.
#[derive(Debug, Default, PartialEq)]
pub struct Taught {
    pub terms: Vec<String>,
    /// Each phrase with what is written for it.
    pub replacements: Vec<(String, String)>,
    pub already_here: usize,
    pub skipped: usize,
}

/// The other app never changes what is already here, turned off or not. Of its
/// own doubles, the first counts.
fn lacks(terms: &[Term], replacements: &[Replacement], found: &ImportedVocabulary) -> Taught {
    let mut taught = Taught::default();
    let mut known: HashSet<String> = terms.iter().map(|it| it.term.to_lowercase()).collect();
    let mut seen = HashSet::new();
    for term in found.terms.iter().map(|term| tidy(term)) {
        let key = term.to_lowercase();
        if term.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        let fits = (2..=LONGEST_TERM).contains(&term.chars().count());
        if known.contains(&key) {
            taught.already_here += 1;
        } else if !fits || known.len() >= MOST_TERMS {
            taught.skipped += 1;
        } else {
            known.insert(key);
            taught.terms.push(term);
        }
    }
    let key = |phrase: &str| tidy(phrase).to_lowercase();
    let mut known: HashSet<String> = replacements.iter().map(|it| key(&it.from)).collect();
    let mut seen = HashSet::new();
    for entry in &found.replacements {
        let (from, to) = (entry.shortcut.trim(), entry.phrase.trim());
        if !seen.insert(key(from)) {
            continue;
        }
        let fits = !from.is_empty()
            && !to.is_empty()
            && from.chars().count() <= LONGEST_PHRASE
            && to.chars().count() <= LONGEST_TEXT;
        if known.contains(&key(from)) {
            taught.already_here += 1;
        } else if !fits || known.len() >= MOST_REPLACEMENTS {
            taught.skipped += 1;
        } else {
            known.insert(key(from));
            taught.replacements.push((from.to_owned(), to.to_owned()));
        }
    }
    taught
}

pub fn lacks_of(found: &ImportedVocabulary, cx: &App) -> Taught {
    let settings = chosen(cx);
    lacks(&terms(&settings), &replacements(&settings), found)
}

/// Adds what the Dictionary lacks, and says how much that was.
pub fn learn_from(found: &ImportedVocabulary, cx: &mut App) -> usize {
    let settings = chosen(cx);
    let (mut terms, mut replacements) = (terms(&settings), replacements(&settings));
    let taught = lacks(&terms, &replacements, found);
    let count = taught.terms.len() + taught.replacements.len();
    if !taught.terms.is_empty() {
        terms.extend(taught.terms.into_iter().map(|term| Term {
            term,
            misheard: Vec::new(),
            on: true,
        }));
        store_terms(&terms, cx);
    }
    if !taught.replacements.is_empty() {
        let new = taught.replacements.into_iter();
        replacements.extend(new.map(|(from, to)| Replacement { from, to }));
        store_replacements(&replacements, cx);
    }
    count
}

fn settle(term: String, cx: &App) {
    cx.global::<Store>().spawn(|db| async move {
        if let Err(error) = settle_suggestion(&db, &term).await {
            tracing::error!(%error, "a suggested term could not be settled");
        }
    });
}

/// The terms that the person's own corrections taught, until they are taken or not.
fn suggestions(form: &mut Form) -> Option<AnyElement> {
    let suggested = suggested_terms(&form.settings);
    if suggested.is_empty() {
        return None;
    }
    let rows = suggested
        .into_iter()
        .map(|term| {
            let (added, dismissed) = (term.clone(), term.clone());
            let add = text_button(
                SharedString::from(format!("add-suggested-{term}")),
                tr("Add"),
                form.window,
            )
            .aria_label(fill(tr("Add {term}"), "term", &term))
            .on_click(move |_, _, cx| {
                let list = terms(&chosen(cx));
                if term_problem(&list, &added, "", None).is_none() {
                    store_terms(&with_terms(list, &added, ""), cx);
                    settle(added.clone(), cx);
                }
            });
            let dismiss = text_button(
                SharedString::from(format!("dismiss-suggested-{term}")),
                tr("Dismiss"),
                form.window,
            )
            .aria_label(fill(tr("Dismiss {term}"), "term", &term))
            .on_click(move |_, _, cx| settle(dismissed.clone(), cx));
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(TEXT)
                .child(div().min_w_0().flex_1().child(term))
                .child(add)
                .child(dismiss)
                .into_any_element()
        })
        .collect();
    Some(form.section(
        tr("Suggested from your corrections"),
        Some(tr(
            "Words you fixed after dictating. Add them so dictation spells them right next time.",
        )),
        rows,
    ))
}

fn stop_editing(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    view.kept.word = None;
    for id in [
        "edited-term",
        "edited-misheard",
        "edited-phrase",
        "edited-text",
    ] {
        view.fields.remove(id);
    }
    cx.notify();
}

/// The two fields and the button that add to a list.
fn adder(
    form: &mut Form,
    id: &'static str,
    fields: [AnyElement; 2],
    problem: Option<SharedString>,
    add: fn(&mut SettingsView, &mut Context<SettingsView>),
) -> AnyElement {
    let [one, other] = fields;
    let button = text_button(id, tr("Add"), form.window)
        .on_click(form.cx.listener(move |view, _, _, cx| add(view, cx)));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .child(div().flex_1().min_w_0().child(one))
                .child(div().flex_1().min_w_0().child(other))
                .child(button),
        )
        .children(problem.map(|text| problem_line(form, id, text)))
        .into_any_element()
}

fn problem_line(form: &Form, id: &str, text: SharedString) -> AnyElement {
    div()
        .id(SharedString::from(format!("{id}-problem")))
        .a11y_status(text.clone(), true)
        .text_size(TEXT_XS)
        .text_color(theme(form.window).danger)
        .child(text)
        .into_any_element()
}

fn terms_list(form: &mut Form) -> AnyElement {
    let list = terms(&form.settings);
    let term = form.view.typed_in("term", form.cx);
    let misheard = form.view.typed_in("misheard", form.cx);
    let problem = term_problem(&list, &term, &misheard, None);
    let spelled = tr("Spell as");
    let heard = tr("Misheard as (optional)");
    let field = form.entry(
        "term",
        "",
        FieldLook::new(
            spelled.clone(),
            tr("Add names, jargon, or product terms to prefer"),
        ),
        add_term,
    );
    if form.cx.try_global::<Offered>().is_some() {
        let Offered(term) = form.cx.remove_global();
        form.view.type_in("term", term, form.window, form.cx);
    }
    let term_field = form.labelled_field(spelled, None, field);
    let field = form.entry(
        "misheard",
        "",
        FieldLook::new(heard.clone(), tr("Spellings, separated by commas")),
        add_term,
    );
    let misheard_field = form.labelled_field(heard, None, field);
    let add = adder(
        form,
        "add-term",
        [term_field, misheard_field],
        problem,
        add_term,
    );
    let sought = split(&term, 2);
    let shown: Vec<_> = list
        .iter()
        .filter(|entry| {
            let key = entry.term.to_lowercase();
            sought.is_empty()
                || sought.iter().any(|part| {
                    let part = part.to_lowercase();
                    key.contains(&part) || part.contains(&key)
                })
        })
        .collect();
    let colors = theme(form.window);
    let content = if list.is_empty() {
        div()
            .py_8()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .text_color(colors.text_muted)
            .child(icon("BookOpen01Icon", px(24.), colors.icon_muted).mb_1())
            .child(
                div()
                    .text_size(TEXT)
                    .font_weight(MEDIUM)
                    .text_color(colors.text_base)
                    .child(tr("Your dictionary is empty")),
            )
            .child(tr(
                "Tip: Add teammate names, acronyms, company jargon, and product terms.",
            ))
            .into_any_element()
    } else if shown.is_empty() {
        div()
            .py_4()
            .text_color(colors.text_muted)
            .child(tr("No match"))
            .into_any_element()
    } else {
        let uses = heard::uses(form);
        let rows: Vec<_> = shown
            .into_iter()
            .map(|entry| term_row(form, entry, &uses))
            .collect();
        div()
            .id("terms")
            .max_h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    };
    let more = div()
        .flex()
        .flex_col()
        .gap_2()
        .children(heard::notice(form, &list))
        .child(files::actions(form, Of::Terms, list.len()))
        .child(packs::many(form));
    let view = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(add)
        .child(content)
        .child(more);
    form.found("dictionary-terms", view)
}

fn small_button(
    form: &mut Form,
    id: String,
    label: SharedString,
    icon: &'static str,
    run: impl Fn(&mut SettingsView, &mut Context<SettingsView>) + 'static,
) -> AnyElement {
    icon_button(SharedString::from(id), label, icon, form.window)
        .on_click(form.cx.listener(move |view, _, _, cx| run(view, cx)))
        .into_any_element()
}

fn line(form: &Form) -> gpui::Div {
    div()
        .min_h(px(36.))
        .px_2()
        .py_1()
        .flex()
        .items_center()
        .gap_3()
        .rounded(radius::SM)
        .text_size(TEXT)
        .hover(|view| view.bg(theme(form.window).overlay_hover))
}

fn term_row(form: &mut Form, entry: &Term, uses: &Rc<heard::Uses>) -> AnyElement {
    let term = entry.term.clone();
    if form.view.kept.word.as_ref() == Some(&term) {
        let (typed, misheard) = (
            form.view.typed_in("edited-term", form.cx),
            form.view.typed_in("edited-misheard", form.cx),
        );
        let problem = term_problem(&[], &typed, &misheard, Some(&term));
        let one = form.entry(
            "edited-term",
            &entry.term,
            FieldLook::new(fill(tr("Edit: {term}"), "term", &term), ""),
            save_term,
        );
        let other = form.entry(
            "edited-misheard",
            &entry.misheard.join(", "),
            FieldLook::new(fill(tr("Misheard as: {term}"), "term", &term), ""),
            save_term,
        );
        return edited(form, one, other, problem, save_term);
    }
    let name = fill(tr("Use {term}"), "term", &term);
    let (toggled, removed, changed) = (term.clone(), term.clone(), term.clone());
    let on = entry.on;
    let turn = switch(
        SharedString::from(format!("use-{term}")),
        name,
        on,
        true,
        form.window,
    )
    .on_click(move |_, _, cx| {
        let mut list = terms(&chosen(cx));
        if let Some(entry) = list.iter_mut().find(|entry| entry.term == toggled) {
            entry.on = !on;
        }
        store_terms(&list, cx);
    });
    let edit = small_button(
        form,
        format!("edit-{term}"),
        fill(tr("Edit: {term}"), "term", &term),
        "PencilEdit01Icon",
        move |view, cx| {
            stop_editing(view, cx);
            view.kept.word = Some(changed.clone());
        },
    );
    let remove = small_button(
        form,
        format!("remove-{term}"),
        fill(tr("Remove {term}"), "term", &term),
        "TrashIcon",
        move |_, cx| {
            let mut list = terms(&chosen(cx));
            list.retain(|entry| entry.term != removed);
            store_terms(&list, cx);
        },
    );
    let teaching = is_installed(form.cx)
        && dictation(form.cx).read(form.cx).teaching().as_ref() == Some(&term);
    let taught = term.clone();
    let teach = is_installed(form.cx).then(|| {
        icon_button(
            SharedString::from(format!("teach-{term}")),
            fill(tr("Teach pronunciation: {term}"), "term", &term),
            "Mic01Icon",
            form.window,
        )
        .when(teaching, |view| view.bg(theme(form.window).layer_2))
        .on_click(form.cx.listener(move |_, _, _, cx| {
            let term = (!teaching).then(|| taught.clone());
            dictation(cx).update(cx, |dictation, cx| dictation.teach(term, cx));
            cx.notify();
        }))
    });
    let now = teaching.then(|| {
        div()
            .id("teaching")
            .flex_none()
            .a11y_status(tr("Dictate the term now"), false)
            .text_size(TEXT_XS)
            .child(tr("Dictate the term now"))
    });
    line(form)
        .child(turn)
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(!on, |view| view.opacity(0.5))
                .child(term),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(TEXT_XS)
                .text_color(theme(form.window).text_muted)
                .child(entry.misheard.join(", ")),
        )
        .children(now)
        .children(uses.get(&entry.term.to_lowercase()).map(|uses| {
            div()
                .flex_none()
                .text_size(TEXT_XS)
                .text_color(theme(form.window).text_muted)
                .child(plural(
                    tr("{uses, plural, one {# use} other {# uses}}"),
                    *uses,
                ))
        }))
        .children(teach)
        .child(edit)
        .child(remove)
        .into_any_element()
}

/// Two fields in the place of what they change.
fn edited(
    form: &mut Form,
    one: impl IntoElement,
    other: impl IntoElement,
    problem: Option<SharedString>,
    save: fn(&mut SettingsView, &mut Context<SettingsView>),
) -> AnyElement {
    let keep = small_button(form, "keep-word".into(), tr("Save"), "CheckIcon", save);
    let leave = small_button(
        form,
        "leave-word".into(),
        tr("Cancel"),
        "XIcon",
        stop_editing,
    );
    div()
        .py_1()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(one))
                .child(div().flex_1().min_w_0().child(other))
                .child(keep)
                .child(leave),
        )
        .children(problem.map(|text| problem_line(form, "edited", text)))
        .into_any_element()
}

fn strength(form: &mut Form) -> AnyElement {
    form.choice(
        "dictionary-strength",
        "personalization_dictionary_strength",
        Some(tr("How strongly speech-to-text leans on these terms. Stronger catches more of them, but may write a term where you said a similar word.")),
        vec![
            ("off", tr_in("dictionary strength", "Off")),
            ("light", tr_in("dictionary strength", "Light")),
            ("normal", tr_in("dictionary strength", "Normal")),
            ("strong", tr_in("dictionary strength", "Strong")),
        ],
    )
}

fn fuzzy(form: &mut Form) -> AnyElement {
    form.choice(
        "dictionary-close-matches",
        "personalization_dictionary_fuzzy",
        Some(tr("Writes a word your dictation spelled a little differently, or that sounds like a term, as the term, such as \"Kubernetis\" for \"Kubernetes\". Higher catches more, but may change a word you meant. Short terms and numbers are left alone.")),
        vec![
            ("off", tr_in("dictionary close matches", "Off")),
            ("low", tr_in("dictionary close matches", "Low")),
            ("medium", tr_in("dictionary close matches", "Medium")),
            ("high", tr_in("dictionary close matches", "High")),
        ],
    )
}

fn replacements(settings: &Settings) -> Vec<Replacement> {
    settings
        .list("personalization_dictionary_replacements")
        .into_iter()
        .filter_map(|entry| {
            Some(Replacement {
                from: entry["from"].as_str()?.to_owned(),
                to: entry["to"].as_str()?.to_owned(),
            })
        })
        .collect()
}

fn store_replacements(list: &[Replacement], cx: &mut App) {
    let list: Vec<_> = list
        .iter()
        .map(|entry| json!({ "from": entry.from, "to": entry.to }))
        .collect();
    set(
        "personalization_dictionary_replacements",
        json!(list).to_string(),
        cx,
    );
}

fn replacement_problem(
    list: &[Replacement],
    from: &str,
    to: &str,
    editing: Option<&str>,
) -> Option<SharedString> {
    let taken = list
        .iter()
        .any(|entry| Some(&*entry.from) != editing && same(entry.from.trim(), from.trim()));
    if !from.trim().is_empty() && taken {
        Some(tr("There is already a replacement for this phrase."))
    } else if from.trim().chars().count() > LONGEST_PHRASE {
        Some(tr("The phrase can be at most 100 characters."))
    } else if to.trim().chars().count() > LONGEST_TEXT {
        Some(tr("The text to write can be at most 2,000 characters."))
    } else if editing.is_none() && list.len() >= MOST_REPLACEMENTS {
        Some(tr("You can keep up to 100 replacements."))
    } else {
        None
    }
}

fn add_replacement(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let (from, to) = (view.typed_in("phrase", cx), view.typed_in("written", cx));
    let mut list = replacements(&chosen(cx));
    if from.is_empty() || to.is_empty() || replacement_problem(&list, &from, &to, None).is_some() {
        return;
    }
    list.push(Replacement { from, to });
    store_replacements(&list, cx);
    view.empty_field("phrase", cx);
    view.empty_field("written", cx);
}

fn save_replacement(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(old) = view
        .kept
        .word
        .as_ref()
        .and_then(|word| word.strip_prefix(PHRASE))
    else {
        return;
    };
    let (from, to) = (
        view.typed_in("edited-phrase", cx),
        view.typed_in("edited-text", cx),
    );
    let mut list = replacements(&chosen(cx));
    if from.is_empty()
        || to.is_empty()
        || replacement_problem(&list, &from, &to, Some(old)).is_some()
    {
        return;
    }
    if let Some(entry) = list.iter_mut().find(|entry| entry.from == old) {
        *entry = Replacement { from, to };
        store_replacements(&list, cx);
    }
    stop_editing(view, cx);
}

/// Sets a phrase being changed apart from a term. No term has a line break.
const PHRASE: &str = "\n";

fn replacements_list(form: &mut Form) -> AnyElement {
    let list = replacements(&form.settings);
    let from = form.view.typed_in("phrase", form.cx);
    let to = form.view.typed_in("written", form.cx);
    let problem =
        replacement_problem(&list, &from, &to, None).filter(|_| !from.is_empty() || !to.is_empty());
    let one = form.entry(
        "phrase",
        "",
        FieldLook::new(tr("When I say"), tr("When I say")),
        add_replacement,
    );
    let other = form.entry(
        "written",
        "",
        FieldLook::new(tr("Write"), tr("Write")),
        add_replacement,
    );
    let add = adder(
        form,
        "add-replacement",
        [one.into_any_element(), other.into_any_element()],
        problem,
        add_replacement,
    );
    let mut rows = vec![add];
    rows.extend(list.iter().map(|entry| replacement_row(form, &list, entry)));
    let files = files::actions(form, Of::Replacements, list.len());
    let list = div().flex().flex_col().gap_2().children(rows).child(files);
    let text = format!(
        "{} {}",
        tr(
            "When dictation hears a phrase, it writes your text instead, like \"my email\" for your address."
        ),
        tr(
            "The text can hold {date}, {time}, {weekday} and {newline}, filled in when you dictate."
        )
    );
    let row = form.found("dictionary-replacements", list);
    form.section(tr("Replacements"), Some(text.into()), vec![row])
}

fn replacement_row(form: &mut Form, list: &[Replacement], entry: &Replacement) -> AnyElement {
    let from = entry.from.clone();
    let word = format!("{PHRASE}{from}");
    if form.view.kept.word.as_ref() == Some(&word) {
        let (typed, text) = (
            form.view.typed_in("edited-phrase", form.cx),
            form.view.typed_in("edited-text", form.cx),
        );
        let problem = replacement_problem(list, &typed, &text, Some(&from));
        let one = form.entry(
            "edited-phrase",
            &from,
            FieldLook::new(tr("When I say"), ""),
            save_replacement,
        );
        let other = form.entry(
            "edited-text",
            &entry.to,
            FieldLook::new(tr("Write"), ""),
            save_replacement,
        );
        return edited(form, one, other, problem, save_replacement);
    }
    let colors = theme(form.window);
    let edit = small_button(
        form,
        format!("edit-phrase-{from}"),
        fill(tr("Edit replacement: {from}"), "from", &from),
        "PencilEdit01Icon",
        move |view, cx| {
            stop_editing(view, cx);
            view.kept.word = Some(word.clone());
        },
    );
    let removed = from.clone();
    let remove = small_button(
        form,
        format!("remove-phrase-{from}"),
        fill(tr("Remove replacement: {from}"), "from", &from),
        "TrashIcon",
        move |_, cx| {
            let mut list = replacements(&chosen(cx));
            list.retain(|entry| entry.from != removed);
            store_replacements(&list, cx);
        },
    );
    line(form)
        .child(div().max_w(gpui::relative(0.4)).truncate().child(from))
        .child(icon("ArrowRight01Icon", px(14.), colors.icon_muted))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(colors.text_muted)
                .child(entry.to.replace('\n', " ")),
        )
        .child(edit)
        .child(remove)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use anlg_meeting_import::TextReplacement;

    use super::*;

    #[test]
    fn a_term_is_added_once_and_keeps_its_spellings() {
        let list = with_terms(Vec::new(), "Kubernetes,  Arturgrr ", "");
        assert_eq!(list.len(), 2);
        let list = with_terms(
            list,
            "kubernetes",
            "cooper netties, Kubernetes, cooper netties",
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].misheard, ["cooper netties"]);
        assert!(term_problem(&list, "one, two", "three", None).is_some());
        assert!(term_problem(&list, &"a".repeat(65), "", None).is_some());
        assert!(term_problem(&list, "one", "three", None).is_none());
    }

    #[test]
    fn only_a_short_line_is_offered_as_a_term() {
        assert_eq!(term_of("  Ana   Lima "), "Ana Lima");
        assert_eq!(term_of("one\ntwo"), "");
        assert_eq!(term_of(&"a".repeat(65)), "");
    }

    #[test]
    fn what_is_heard_for_a_term_is_a_misheard_spelling() {
        let heard = |heard| taught_spelling("Kubernetes", heard);
        assert_eq!(heard("Cooper netties.").as_deref(), Some("Cooper netties"));
        assert_eq!(heard("kubernetes!"), None);
        assert_eq!(heard("well I would say that it is this"), None);
        assert_eq!(heard("..."), None);
    }

    #[test]
    fn another_app_adds_only_what_is_missing() {
        let terms = with_terms(Vec::new(), "Kubernetes", "");
        let replacements = [Replacement {
            from: "my email".into(),
            to: "me@example.com".into(),
        }];
        let one = |shortcut: &str, phrase: &str| TextReplacement {
            shortcut: shortcut.into(),
            phrase: phrase.into(),
        };
        let found = ImportedVocabulary {
            terms: ["kubernetes", "Ana  Prado", "ana prado", "x"]
                .map(str::to_owned)
                .into(),
            replacements: vec![
                one("My Email", "other@example.com"),
                one("omw", "on my way"),
                one("omw", "again"),
                one("empty", " "),
            ],
        };
        assert_eq!(
            lacks(&terms, &replacements, &found),
            Taught {
                terms: vec!["Ana Prado".into()],
                replacements: vec![("omw".into(), "on my way".into())],
                already_here: 2,
                skipped: 2,
            }
        );
    }

    #[test]
    fn a_phrase_is_replaced_by_one_text() {
        let list = [Replacement {
            from: "my email".into(),
            to: "me@example.com".into(),
        }];
        assert!(replacement_problem(&list, "My Email ", "x", None).is_some());
        assert!(replacement_problem(&list, "My Email", "x", Some("my email")).is_none());
        assert!(replacement_problem(&list, "other", "x", None).is_none());
    }
}
