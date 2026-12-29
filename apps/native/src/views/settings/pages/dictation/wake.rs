use anlg_local_stt_engine::LocalModel;
use gpui::{AnyElement, div, prelude::*};

use super::{Rows, phrase};
use crate::{
    dictation::{WakeState, dictation, is_installed},
    i18n::{fill, tr},
    models::{Model, models},
    store::{WAKE_MODELS, wake_model},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, text_button},
        theme::theme,
    },
    views::settings::form::{Form, set},
};

fn speech_model(id: &str) -> Option<Model> {
    let model = serde_json::from_value(id.into()).ok()?;
    Some(Model::Speech(LocalModel::Gguf(model)))
}

/// Starting and ending a dictation by voice, with the microphone listening.
pub fn wake_word(form: &mut Form) -> Rows {
    let known = models(form.cx);
    let offered: Vec<_> = {
        let known = known.read(form.cx);
        WAKE_MODELS
            .iter()
            .filter_map(|id| {
                let model = speech_model(id)?;
                known.offers(&model).then(|| {
                    let name = known.display_name(&model);
                    ((*id).to_owned(), name)
                })
            })
            .collect()
    };
    let loaded = known.read(form.cx).loaded();
    // Nothing here can listen for it.
    if loaded && offered.is_empty() && !form.settings.is_on("dictation_wake_word") {
        return Vec::new();
    }
    let mut rows = vec![form.toggle(
        "wake-word",
        "dictation_wake_word",
        Some(tr("Say a phrase to start dictating and another to finish, with no keys. While this is on, the microphone stays open and a small model on this computer listens for the phrases; nothing it hears is saved or sent. It pauses during meetings and while the screen is locked.")),
    )];
    if !form.settings.is_on("dictation_wake_word") {
        return rows;
    }
    let chosen = wake_model(&form.settings);
    let status = status(form, chosen);
    rows.push(form.under(status));
    rows.push(phrase(
        form,
        "dictation_wake_phrase",
        tr("Phrase that starts dictation"),
        tr("Leave it empty to use \"start dictation\" and, in Portuguese, \"começar ditado\" or \"iniciar ditado\". Say it on its own, then wait for the start sound."),
        tr("start dictation"),
    ));
    rows.push(phrase(
        form,
        "dictation_stop_phrase_text",
        tr("Phrase that ends dictation"),
        tr("Leave it empty to use \"stop dictation\" and, in Portuguese, \"parar ditado\" or \"pare o ditado\". Say it at the end; it isn't typed."),
        tr("stop dictation"),
    ));
    let title = tr("Listening model");
    let control = form.select("wake-model", title.clone(), chosen, offered, |model, cx| {
        set("dictation_wake_model", model.to_owned(), cx);
    });
    let row = form.named_row(
        "wake-model",
        title,
        Some(tr("Runs on the processor, and only when it hears something as short as a phrase. Tiny is lighter; Base makes fewer mistakes. The English ones suit English phrases best.")),
        control,
    );
    rows.push(form.under(row));
    rows
}

fn status(form: &mut Form, chosen: &str) -> AnyElement {
    let colors = theme(form.window);
    let state = if is_installed(form.cx) {
        dictation(form.cx).read(form.cx).wake_state().clone()
    } else {
        WakeState::Off
    };
    let failed = matches!(state, WakeState::Failed(_));
    let text = match state {
        WakeState::NoModel => return download(form, chosen),
        WakeState::Off => tr("Not listening while dictation is off."),
        WakeState::InMeeting => tr("Paused while a meeting records."),
        WakeState::InVoiceChat => tr("Paused while you talk with the chat."),
        WakeState::Locked => tr("Paused while the screen is locked."),
        WakeState::Paused => tr("Paused with your shortcuts."),
        WakeState::Starting => tr("Starting to listen…"),
        WakeState::Listening => tr("Listening for your phrase now."),
        WakeState::Failed(why) => fill(tr("Can't listen: {0}"), "0", &why),
    };
    div()
        .id("wake-state")
        .a11y_status(text.clone(), failed)
        .text_size(TEXT_XS)
        .text_color(if failed {
            colors.danger
        } else {
            colors.text_muted
        })
        .child(text)
        .into_any_element()
}

fn download(form: &mut Form, chosen: &str) -> AnyElement {
    let colors = theme(form.window);
    let known = models(form.cx);
    let view = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .text_size(TEXT_XS)
        .child(
            div()
                .text_color(colors.text_muted)
                .child(tr("Not listening yet: its model has to be downloaded.")),
        );
    let Some(model) = speech_model(chosen) else {
        return view.into_any_element();
    };
    let of_models = known.read(form.cx);
    let failure = of_models.failure(&model).cloned();
    if let Some(done) = of_models.progress(&model) {
        return view
            .child(tr("Downloading…"))
            .child(format!("{done}%"))
            .into_any_element();
    }
    let button = text_button("download-wake-model", tr("Download"), form.window)
        .on_click(move |_, _, cx| known.update(cx, |known, cx| known.fetch(model.clone(), cx)));
    view.child(button)
        .children(failure.map(|text| div().text_color(colors.danger).child(text)))
        .into_any_element()
}
