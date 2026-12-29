use gpui::{AnyElement, SharedString};
use serde_json::json;

use super::{
    super::{
        Content,
        form::{Form, set},
        index,
    },
    permissions,
};
use crate::{
    i18n::tr,
    lock::{self, Locks},
    sharing,
};

const KINDS: [(&str, &str); 5] = [
    ("cards", "hide-private-cards"),
    ("documents", "hide-private-documents"),
    ("secrets", "hide-private-secrets"),
    ("emails", "hide-private-emails"),
    ("phones", "hide-private-phones"),
];

pub fn page(form: &mut Form) -> Content {
    let parts = vec![
        ("privacy", tr("Privacy")),
        ("permissions", tr("Permissions")),
    ];
    let body = if form.view.part == Some("permissions") {
        permissions::rows(form)
    } else {
        form.view.kept.permissions = None;
        privacy(form)
    };
    Content {
        parts,
        ..Content::new(tr("Privacy and permissions"), body)
    }
}

fn privacy(form: &mut Form) -> Vec<AnyElement> {
    let mut kinds: Vec<_> = KINDS
        .into_iter()
        .map(|(kind, row)| private_kind(form, kind, row))
        .collect();
    kinds.push(form.note(tr("No detector finds everything. Names, addresses, images and the audio sent to an online transcription service are not covered. For a meeting that must stay private, use models that run on this computer.")));
    let rows = vec![
        form.toggle(
            "privacy-mode",
            "privacy_mode",
            Some(tr("Until you turn it off, dictations stay out of your history and learning, dictation reads nothing on screen, from the clipboard or from earlier dictations, calls are neither recorded automatically nor announced, and Show stays off. Dictation itself keeps working.")),
        ),
        lock_app(form),
        hide_windows(form),
    ];
    vec![
        form.rows(rows),
        form.section(
            tr("Private data sent to online services"),
            Some(tr("Librelog finds these on this computer and sends a label such as [CARD 1] instead, to AI providers, webhooks and connected agents. In summaries, chat and dictation you still see the real value. Models that run on this computer get the text as it is.")),
            kinds,
        ),
    ]
}

fn lock_app(form: &mut Form) -> AnyElement {
    let locks = form.cx.global::<Locks>();
    let (available, asking) = (locks.available(), locks.asking());
    let text = if !available {
        tr("Device authentication is not available on this computer.")
    } else if cfg!(windows) {
        tr("Require Windows Hello face, PIN, or password when opening Librelog.")
    } else {
        tr("Require Touch ID or your password when opening Librelog.")
    };
    form.switch_row(
        "lock-app",
        index::title("lock-app"),
        Some(text),
        available && form.settings.is_on("lock_app"),
        available && !asking,
        |on, cx| {
            let confirmed = lock::confirm_settings(cx);
            cx.spawn(async move |cx| {
                if confirmed.await {
                    cx.update(|cx| {
                        set("lock_app", on, cx);
                        lock::lock_app(cx);
                    });
                }
            })
            .detach();
        },
    )
}

fn hide_windows(form: &mut Form) -> AnyElement {
    let text = if sharing::AVAILABLE {
        tr(
            "Leave every Librelog window out of screen sharing, screenshots and screen recordings, as the recording indicators already are. You still see them on your screen.",
        )
    } else {
        tr(
            "Linux doesn't let apps leave their windows out of screen sharing, so Librelog's windows stay visible to others there.",
        )
    };
    form.switch_row(
        "hide-windows-from-screen-share",
        index::title("hide-windows-from-screen-share"),
        Some(text),
        sharing::AVAILABLE && form.settings.is_on("hide_windows_from_screen_share"),
        sharing::AVAILABLE,
        |on, cx| set("hide_windows_from_screen_share", on, cx),
    )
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
