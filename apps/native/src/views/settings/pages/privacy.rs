use gpui::{AnyElement, SharedString};
use serde_json::json;

use super::super::{
    Content,
    form::{Form, set},
    index,
};
use crate::i18n::tr;

const KINDS: [(&str, &str); 5] = [
    ("cards", "hide-private-cards"),
    ("documents", "hide-private-documents"),
    ("secrets", "hide-private-secrets"),
    ("emails", "hide-private-emails"),
    ("phones", "hide-private-phones"),
];

pub fn page(form: &mut Form) -> Content {
    let mut kinds: Vec<_> = KINDS
        .into_iter()
        .map(|(kind, row)| private_kind(form, kind, row))
        .collect();
    kinds.push(form.note(tr("No detector finds everything. Names, addresses, images and the audio sent to an online transcription service are not covered. For a meeting that must stay private, use models that run on this computer.")));
    let body = vec![
        form.toggle(
            "privacy-mode",
            "privacy_mode",
            Some(tr("Until you turn it off, dictations stay out of your history and learning, dictation reads nothing on screen, from the clipboard or from earlier dictations, calls are neither recorded automatically nor announced, and Show stays off. Dictation itself keeps working.")),
        ),
        form.section(
            tr("Private data sent to online services"),
            Some(tr("Librelog finds these on this computer and sends a label such as [CARD 1] instead, to AI providers, webhooks and connected agents. In summaries, chat and dictation you still see the real value. Models that run on this computer get the text as it is.")),
            kinds,
        ),
    ];
    Content::new(tr("Privacy and permissions"), body)
}

fn private_kind(form: &mut Form, kind: &'static str, row: &'static str) -> AnyElement {
    let stored = form.settings.list("privacy_redact_kinds");
    let hidden: Vec<&str> = KINDS
        .iter()
        .map(|(kind, _)| *kind)
        .filter(|kind| stored.iter().any(|other| other == kind))
        .collect();
    form.switch_row(
        row,
        index::title(row),
        describe(kind),
        hidden.contains(&kind),
        true,
        move |on, cx| {
            let next: Vec<_> = KINDS
                .iter()
                .map(|(other, _)| *other)
                .filter(|other| {
                    if *other == kind {
                        on
                    } else {
                        hidden.contains(other)
                    }
                })
                .collect();
            set("privacy_redact_kinds", json!(next).to_string(), cx);
        },
    )
}

fn describe(kind: &str) -> Option<SharedString> {
    match kind {
        "cards" => Some(tr("Card numbers, security codes and IBANs.")),
        "documents" => Some(tr(
            "CPF, CNPJ, RG, CNH, passport, US Social Security number and similar.",
        )),
        "secrets" => Some(tr(
            "API keys, tokens, PINs and what follows \"my password is\".",
        )),
        "emails" => Some(tr(
            "The AI then can't tell people or companies apart by their address.",
        )),
        _ => None,
    }
}
