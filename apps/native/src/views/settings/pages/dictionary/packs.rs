//! Many terms at once: pasted, or of a subject.

use std::collections::HashSet;

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::{
    super::super::{
        SettingsView,
        form::{FieldLook, Form, chosen},
    },
    MOST_TERMS, Term, csv, split, store_terms, terms,
};
use crate::{
    i18n::{fill, plural, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, raise, text_button},
        theme::{radius, theme},
    },
};

pub struct Pack {
    id: &'static str,
    name: fn() -> SharedString,
    terms: &'static [&'static str],
}

const PACKS: [Pack; 4] = [
    Pack {
        id: "software",
        name: || tr("Software development"),
        terms: &[
            "GitHub",
            "GitLab",
            "TypeScript",
            "JavaScript",
            "Python",
            "Rust",
            "Kubernetes",
            "Docker",
            "PostgreSQL",
            "SQLite",
            "Redis",
            "GraphQL",
            "REST API",
            "JSON",
            "YAML",
            "OAuth",
            "WebSocket",
            "localhost",
            "npm",
            "pnpm",
            "React",
            "Next.js",
            "Tailwind",
            "Vite",
            "pull request",
            "CI/CD",
        ],
    },
    Pack {
        id: "ai",
        name: || tr("AI and machine learning"),
        terms: &[
            "OpenAI",
            "ChatGPT",
            "Anthropic",
            "Claude",
            "Gemini",
            "Llama",
            "Mistral",
            "Ollama",
            "LM Studio",
            "Hugging Face",
            "PyTorch",
            "LLM",
            "RAG",
            "embeddings",
            "fine-tuning",
            "Whisper",
            "Parakeet",
            "MCP",
        ],
    },
    Pack {
        id: "business",
        name: || tr("Business and meetings"),
        terms: &[
            "OKR",
            "KPI",
            "ROI",
            "SaaS",
            "B2B",
            "B2C",
            "MRR",
            "ARR",
            "churn",
            "roadmap",
            "stakeholder",
            "kickoff",
            "follow-up",
            "onboarding",
            "go-to-market",
            "EBITDA",
        ],
    },
    Pack {
        id: "design",
        name: || tr("Product and design"),
        terms: &[
            "Figma",
            "FigJam",
            "Storybook",
            "UX",
            "UI",
            "wireframe",
            "mockup",
            "design system",
            "user story",
            "Jira",
            "Linear",
            "Notion",
            "MVP",
            "A/B test",
        ],
    },
];

impl Pack {
    fn has(&self, term: &str) -> bool {
        let term = term.to_lowercase();
        self.terms.iter().any(|other| other.to_lowercase() == term)
    }

    /// How many of its terms are in the Dictionary, on or off.
    fn had(&self, list: &[Term]) -> usize {
        let known: HashSet<_> = list.iter().map(|entry| entry.term.to_lowercase()).collect();
        let known = |term: &&&str| known.contains(&term.to_lowercase());
        self.terms.iter().filter(known).count()
    }

    fn add(&self, list: Vec<Term>) -> Vec<Term> {
        let new: Vec<_> = self
            .terms
            .iter()
            .map(|term| ((*term).to_owned(), Vec::new()))
            .collect();
        csv::merge_terms(list, &new).0
    }

    /// A term that was given misheard spellings is the person's own, and stays.
    fn remove(&self, mut list: Vec<Term>) -> Vec<Term> {
        list.retain(|entry| !self.has(&entry.term) || !entry.misheard.is_empty());
        list
    }
}

pub fn packs(form: &mut Form) -> AnyElement {
    let list = terms(&form.settings);
    let full = list.len() >= MOST_TERMS;
    let colors = theme(form.window);
    let mut rows = raise(div(), form.window)
        .rounded(radius::LG)
        .bg(colors.surface_raised_base)
        .overflow_hidden();
    for (at, pack) in PACKS.iter().enumerate() {
        let (had, all) = (pack.had(&list), pack.terms.len());
        let name = (pack.name)();
        let id = |what: &str| SharedString::from(format!("{what}-pack-{}", pack.id));
        let remove = (had > 0).then(|| {
            text_button(id("remove"), tr("Remove"), form.window)
                .aria_label(format!("{}: {name}", tr("Remove")))
                .on_click(move |_, _, cx| {
                    store_terms(&PACKS[at].remove(terms(&chosen(cx))), cx);
                })
        });
        let add = (had < all && !full).then(|| {
            text_button(id("add"), tr("Add"), form.window)
                .aria_label(format!("{}: {name}", tr("Add")))
                .on_click(move |_, _, cx| {
                    store_terms(&PACKS[at].add(terms(&chosen(cx))), cx);
                })
        });
        let count = fill(tr("{have} of {total}"), "have", &had.to_string());
        rows = rows.child(
            div()
                .min_h(px(48.))
                .py_2()
                .pl_4()
                .pr_3()
                .flex()
                .items_center()
                .gap_3()
                .when(at > 0, |view| {
                    view.border_t_1().border_color(colors.border_muted)
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(div().text_size(TEXT).child(name))
                        .child(
                            div()
                                .truncate()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(format!("{}…", pack.terms[..6].join(", "))),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(fill(count, "total", &all.to_string())),
                )
                .children(remove)
                .children(add),
        );
    }
    form.section(
        tr("Term packs"),
        Some(tr("Add a set of common terms on a subject in one go. Removing a pack keeps the terms you gave misheard spellings to.")),
        vec![rows.into_any_element()],
    )
}

/// The terms that are pasted, one in each line or between commas.
#[derive(Default)]
pub struct Pasted {
    open: bool,
    /// How many were added, and how many did not fit.
    done: Option<(usize, usize)>,
}

const FIELD: &str = "many-terms";

fn paste(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let new: Vec<_> = split(&view.typed_in(FIELD, cx), 1)
        .into_iter()
        .map(|term| (term, Vec::new()))
        .collect();
    if new.is_empty() {
        return;
    }
    let (list, summary) = csv::merge_terms(terms(&chosen(cx)), &new);
    if !summary.added.is_empty() {
        store_terms(&list, cx);
    }
    view.kept.dictionary.pasted.done = Some((summary.added.len(), summary.skipped));
    view.empty_field(FIELD, cx);
}

pub fn many(form: &mut Form) -> AnyElement {
    if !form.view.kept.dictionary.pasted.open {
        let open = button(
            "add-many-terms",
            tr("Add many terms"),
            "PlusIcon",
            form.window,
        )
        .on_click(form.cx.listener(|view, _, _, cx| {
            view.kept.dictionary.pasted = Pasted {
                open: true,
                done: None,
            };
            cx.notify();
        }));
        return div().flex().child(open).into_any_element();
    }
    let count = split(&form.view.typed_in(FIELD, form.cx), 1).len();
    let look = FieldLook::new(
        tr("Terms to add"),
        tr("One term per line, or separated by commas"),
    );
    let field = form.entry(FIELD, "", look.rows(3), |_, _| {});
    let text = tr("{count, plural, one {Add # term} other {Add # terms}}");
    let add = text_button("add-pasted-terms", plural(text, count), form.window)
        .when(count == 0, |view| view.opacity(0.5))
        .on_click(form.cx.listener(|view, _, _, cx| paste(view, cx)));
    let done = text_button("many-terms-done", tr("Done"), form.window).on_click(form.cx.listener(
        |view, _, _, cx| {
            view.kept.dictionary.pasted.open = false;
            view.fields.remove(FIELD);
            cx.notify();
        },
    ));
    let said = form.view.kept.dictionary.pasted.done.map(|(added, skipped)| {
        let mut text = plural(
            tr("{0, plural, one {Added # term.} other {Added # terms.}}"),
            added,
        )
        .to_string();
        if skipped > 0 {
            let more = plural(
                tr("{0, plural, one {# was skipped: too long, too short or past the limit.} other {# were skipped: too long, too short or past the limit.}}"),
                skipped,
            );
            text += &format!(" {more}");
        }
        let text = SharedString::from(text);
        div()
            .id("pasted-terms")
            .a11y_status(text.clone(), false)
            .child(form.note(text))
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(field)
        .child(div().flex().gap_2().child(add).child(done))
        .children(said)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_leaves_what_is_the_persons() {
        let own = Term {
            term: "figma".into(),
            misheard: vec!["fig ma".into()],
            on: false,
        };
        let pack = &PACKS[3];
        let list = pack.add(vec![own.clone()]);
        assert_eq!(list.len(), pack.terms.len());
        assert_eq!(list[0], own);
        assert_eq!(pack.had(&list), pack.terms.len());
        assert_eq!(pack.remove(list), [own]);
    }
}
