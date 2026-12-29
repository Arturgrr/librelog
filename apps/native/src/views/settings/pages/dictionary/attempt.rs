//! What dictation would type for a text, and what to teach it when that is not
//! what was wanted. Adapted from Hex, as in the current app.

use anlg_dictation_core::RefineReason;
use gpui::{AnyElement, Context, FocusHandle, SharedString, div, prelude::*, px};

use super::{
    super::super::{
        SettingsView,
        form::{FieldLook, Form, chosen},
    },
    LONGEST_PHRASE, Replacement, problem_line, replacement_problem, replacements,
    store_replacements, store_terms, term_problem, terms, tidy, with_terms,
};
use crate::{
    dictation::{Tried, Trouble, dictation, is_installed},
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, icon, primary_button, text_button},
        selection::Selection,
        theme::{MEDIUM, radius, theme},
    },
};

const FIELD: &str = "try-cleanup";

#[derive(Clone, Copy, PartialEq)]
pub enum Teach {
    Term,
    Fix,
}

#[derive(Default)]
pub struct Attempt {
    working: bool,
    said: String,
    done: Option<Result<Tried, SharedString>>,
    selection: Selection,
    focus: Option<FocusHandle>,
    teaching: Option<Teach>,
    taught: Option<Teach>,
}

pub fn attempt(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let said = view.typed_in(FIELD, cx);
    if view.kept.attempt.working || said.is_empty() {
        return;
    }
    let work = dictation(cx).read(cx).clean_up(said.clone());
    forget_fields(view);
    view.kept.attempt = Attempt {
        working: true,
        said,
        ..Default::default()
    };
    cx.spawn(async move |view, cx| {
        let done = work.await.map_err(|trouble| match trouble {
            Trouble::NothingHeard => tr("There's nothing to clean up."),
            Trouble::NothingToRewrite => {
                tr("There's nothing before your rewrite phrase to rewrite.")
            }
            trouble => trouble.text(),
        });
        let _ = view.update(cx, |view, cx| {
            view.kept.attempt.working = false;
            view.kept.attempt.done = Some(done);
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn why_raw(tried: &Tried) -> Option<SharedString> {
    if tried.notice.is_some() {
        return tried.notice.clone();
    }
    Some(match tried.raw? {
        RefineReason::TooShort => {
            tr("This is shorter than your limit, so dictation would type it without AI.")
        }
        RefineReason::TimedOut => fill(
            tr(
                "Your model didn't answer within {seconds} seconds, so dictation would type your words as you said them.",
            ),
            "seconds",
            &tried.deadline.as_secs().to_string(),
        ),
        RefineReason::NoModel => {
            tr("No AI model is available, so dictation would type your words as you said them.")
        }
        RefineReason::Failed => {
            tr("Your model failed, so dictation would type your words as you said them.")
        }
        _ => tr(
            "The model's reply changed what you said, so dictation would type your words as you said them.",
        ),
    })
}

pub fn try_cleanup(form: &mut Form) -> Option<AnyElement> {
    if !is_installed(form.cx) {
        return None;
    }
    let look = FieldLook::new(
        tr("Text to clean up"),
        tr("um so let's meet on Tuesday, no, actually Wednesday at three thirty"),
    );
    let field = form.entry(FIELD, "", look.rows(3), |_, _| {});
    let working = form.view.kept.attempt.working;
    let empty = form.view.typed_in(FIELD, form.cx).is_empty();
    let label = if working {
        tr("Cleaning up…")
    } else {
        tr("Clean up")
    };
    let start = text_button("clean-up-text", label, form.window)
        .when(working || empty, |view| view.opacity(0.5))
        .on_click(form.cx.listener(|view, _, _, cx| attempt(view, cx)));
    let mut view = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(MEDIUM)
                        .child(tr("Try it")),
                )
                .child(form.note(tr("Type or paste what you might say to see what dictation would type, with your spoken commands, replacements, model and instructions."))),
        )
        .child(field)
        .child(div().flex().child(start));
    match form.view.kept.attempt.done.clone() {
        None => {}
        Some(Err(text)) => {
            view = view.child(
                div()
                    .id("tried-wrong")
                    .a11y_status(text.clone(), false)
                    .child(form.note(text)),
            );
        }
        Some(Ok(tried)) => {
            view = view.child(result(form, tried)).child(fixes(form));
        }
    }
    Some(view.into_any_element())
}

fn result(form: &mut Form, tried: Tried) -> AnyElement {
    let short = tried.raw == Some(RefineReason::TooShort);
    let note = why_raw(&tried).map(|text| {
        if short {
            form.note(text)
        } else {
            problem_line(form, "tried", text)
        }
    });
    let cx = &mut *form.cx;
    let kept = &mut form.view.kept.attempt;
    let focus = kept.focus.get_or_insert_with(|| cx.focus_handle()).clone();
    let selection = kept.selection.clone();
    let colors = theme(form.window);
    let text = SharedString::from(tried.text);
    selection.begin();
    let area = div()
        .id("tried-text")
        .a11y_status(text.clone(), false)
        .px_3()
        .py_2()
        .rounded(radius::MD)
        .bg(colors.layer_2)
        .text_size(TEXT)
        .cursor_text()
        .child(selection.draw("tried".into(), text, false, [], form.window));
    let area = selection.over(area, &focus, form.cx.entity_id());
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(note)
        .child(area)
        .into_any_element()
}

fn forget_fields(view: &mut SettingsView) {
    for id in ["fix-term", "fix-misheard", "fix-phrase", "fix-text"] {
        view.fields.remove(id);
    }
}

/// Opens the form of `teach`, or closes it.
pub fn open_lesson(view: &mut SettingsView, teach: Teach, cx: &mut Context<SettingsView>) {
    forget_fields(view);
    let kept = &mut view.kept.attempt;
    kept.taught = None;
    kept.teaching = (kept.teaching != Some(teach)).then_some(teach);
    cx.notify();
}

fn fixes(form: &mut Form) -> AnyElement {
    let kept = &form.view.kept.attempt;
    let (teaching, taught) = (kept.teaching, kept.taught);
    let fits = kept.said.chars().count() <= LONGEST_PHRASE;
    let term = text_button("teach-term", tr("Vocabulary"), form.window).on_click(
        form.cx
            .listener(|view, _, _, cx| open_lesson(view, Teach::Term, cx)),
    );
    let fix = fits.then(|| {
        text_button("teach-fix", tr("Fix"), form.window).on_click(
            form.cx
                .listener(|view, _, _, cx| open_lesson(view, Teach::Fix, cx)),
        )
    });
    let opened = match teaching {
        None => None,
        Some(Teach::Term) => Some(new_term(form)),
        Some(Teach::Fix) => Some(new_fix(form)),
    };
    let said = taught.map(|taught| {
        let text = match taught {
            Teach::Term => tr("Added to your Dictionary."),
            Teach::Fix => tr("Added to your replacements."),
        };
        div()
            .id("taught")
            .a11y_status(text.clone(), false)
            .child(form.note(text))
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().flex().gap_2().child(term).children(fix))
        .children(opened)
        .children(said)
        .into_any_element()
}

fn taught(view: &mut SettingsView, teach: Teach, cx: &mut Context<SettingsView>) {
    forget_fields(view);
    view.kept.attempt.teaching = None;
    view.kept.attempt.taught = Some(teach);
    cx.notify();
}

fn keep_term(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let term = view.typed_in("fix-term", cx);
    let misheard = view.typed_in("fix-misheard", cx);
    let list = terms(&chosen(cx));
    if term.is_empty() || term_problem(&list, &term, &misheard, None).is_some() {
        return;
    }
    store_terms(&with_terms(list, &term, &misheard), cx);
    taught(view, Teach::Term, cx);
}

fn keep_fix(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let (from, to) = (
        view.typed_in("fix-phrase", cx),
        view.typed_in("fix-text", cx),
    );
    let mut list = replacements(&chosen(cx));
    if from.is_empty() || to.is_empty() || replacement_problem(&list, &from, &to, None).is_some() {
        return;
    }
    list.push(Replacement { from, to });
    store_replacements(&list, cx);
    taught(view, Teach::Fix, cx);
}

fn line(
    form: &mut Form,
    [one, other]: [AnyElement; 2],
    arrow: bool,
    problem: Option<SharedString>,
    keep: fn(&mut SettingsView, &mut Context<SettingsView>),
) -> AnyElement {
    let colors = theme(form.window);
    let add = primary_button("teach", tr("Add"), form.window)
        .on_click(form.cx.listener(move |view, _, _, cx| keep(view, cx)));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(one))
                .children(arrow.then(|| icon("ArrowRight01Icon", px(16.), colors.icon_muted)))
                .child(div().flex_1().min_w_0().child(other))
                .child(add),
        )
        .children(problem.map(|text| problem_line(form, "teach", text)))
        .into_any_element()
}

fn new_term(form: &mut Form) -> AnyElement {
    // The word that is selected in the result is offered.
    let selected = form.view.kept.attempt.selection.text();
    let selected = selected.filter(|text| !text.contains(['\n', '\r']));
    let selected = tidy(&selected.unwrap_or_default());
    let look = |label: SharedString| FieldLook::new(label.clone(), label);
    let one = form.entry("fix-term", &selected, look(tr("Spell as")), keep_term);
    let other = form.entry(
        "fix-misheard",
        "",
        look(tr("Misheard as (optional)")),
        keep_term,
    );
    let problem = term_problem(
        &terms(&form.settings),
        &form.view.typed_in("fix-term", form.cx),
        &form.view.typed_in("fix-misheard", form.cx),
        None,
    );
    let fields = [one.into_any_element(), other.into_any_element()];
    line(form, fields, false, problem, keep_term)
}

fn new_fix(form: &mut Form) -> AnyElement {
    let kept = &form.view.kept.attempt;
    let said = kept.said.clone();
    let text = match &kept.done {
        Some(Ok(tried)) => tried.text.trim().to_owned(),
        _ => String::new(),
    };
    let one = form.entry(
        "fix-phrase",
        &said,
        FieldLook::new(tr("When I say"), ""),
        keep_fix,
    );
    let other = form.entry("fix-text", &text, FieldLook::new(tr("Write"), ""), keep_fix);
    let problem = replacement_problem(
        &replacements(&form.settings),
        &form.view.typed_in("fix-phrase", form.cx),
        &form.view.typed_in("fix-text", form.cx),
        None,
    );
    let about = form.note(tr(
        "When dictation hears this, it writes your text instead. Change the text to what it should write.",
    ));
    let fields = [one.into_any_element(), other.into_any_element()];
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(about)
        .child(line(form, fields, true, problem, keep_fix))
        .into_any_element()
}
