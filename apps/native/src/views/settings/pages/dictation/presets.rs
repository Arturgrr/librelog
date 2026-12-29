use gpui::{AnyElement, App, SharedString, div, prelude::*, px};
use serde_json::{Value, json};

use super::Rows;
use crate::{
    i18n::{fill, language_code, language_name, spoken_languages, tr},
    models::models,
    providers::providers,
    store::{self, Preset},
    ui::components::{icon_button, text_button},
    views::settings::{
        ai::{speech_name, speech_offers},
        form::{Form, chosen, set},
        keys::Shortcut,
    },
};

const MOST: usize = 6;

/// Every language that a preset can be of, by its name.
fn languages() -> Vec<(String, SharedString)> {
    let mut languages: Vec<_> = spoken_languages()
        .map(|code| (code.to_owned(), language_name(code)))
        .collect();
    languages.sort_by_key(|(_, name)| name.to_lowercase());
    languages
}

fn store_list(presets: &[Preset], cx: &mut App) {
    let list: Vec<Value> = presets.iter().map(Preset::stored).collect();
    set("dictation_presets", json!(list).to_string(), cx);
}

fn change(at: usize, how: impl FnOnce(&mut Preset), cx: &mut App) {
    let mut presets = store::presets(&chosen(cx));
    if let Some(preset) = presets.get_mut(at) {
        how(preset);
        store_list(&presets, cx);
    }
}

pub fn presets(form: &mut Form) -> AnyElement {
    let presets = store::presets(&form.settings);
    let known = providers(form.cx);
    let offers: Vec<_> = speech_offers(
        known.read(form.cx),
        models(form.cx).read(form.cx),
        None,
        form.cx,
    )
    .into_iter()
    .filter(|(provider, ..)| provider != "local_file")
    .collect();
    let of_languages = languages();
    let mut rows: Rows = Vec::new();
    for (at, preset) in presets.iter().enumerate() {
        let number = (at + 1).to_string();
        let language = form.select(
            SharedString::from(format!("preset-language-{at}")),
            fill(tr("Preset {number} language"), "number", &number),
            language_code(&preset.language),
            of_languages.clone(),
            move |code, cx| {
                let code = code.to_owned();
                change(at, |preset| preset.language = code, cx);
            },
        );
        let key = |provider: &str, model: &str| format!("{provider}|{model}");
        let mut options: Vec<_> = offers
            .iter()
            .map(|(provider, model, label)| (key(provider, model), label.clone()))
            .collect();
        let used = key(&preset.provider, &preset.model);
        if !options.iter().any(|(id, _)| *id == used) {
            let label = Some(&preset.model_label).filter(|label| !label.is_empty());
            let label = label.unwrap_or(&preset.model).clone();
            options.insert(0, (used.clone(), label.into()));
        }
        let model = form.select(
            SharedString::from(format!("preset-model-{at}")),
            fill(tr("Preset {number} speech model"), "number", &number),
            &used,
            options,
            move |value, cx| {
                let Some((provider, model)) = value.split_once('|') else {
                    return;
                };
                let settings = chosen(cx);
                let name = speech_name(&settings, provider, model, models(cx).read(cx));
                let (provider, model) = (provider.to_owned(), model.to_owned());
                change(
                    at,
                    |preset| {
                        preset.provider = provider;
                        preset.model = model;
                        preset.model_label = name.into();
                    },
                    cx,
                );
            },
        );
        let remove = icon_button(
            SharedString::from(format!("remove-preset-{at}")),
            fill(tr("Remove preset {number}"), "number", &number),
            "Cancel01Icon",
            form.window,
        )
        .on_click(move |_, _, cx| {
            let mut presets = store::presets(&chosen(cx));
            if at < presets.len() {
                presets.remove(at);
                store_list(&presets, cx);
            }
        });
        rows.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(160.)).flex_none().child(language))
                .child(div().min_w_0().flex_1().child(model))
                .child(remove)
                .into_any_element(),
        );
    }
    let used = store::dictation_model(&form.settings);
    if presets.len() < MOST && !used.0.is_empty() && !used.1.is_empty() {
        let add =
            text_button("add-preset", tr("Add preset"), form.window).on_click(move |_, _, cx| {
                let settings = chosen(cx);
                let (provider, model) = used.clone();
                let name = speech_name(&settings, &provider, &model, models(cx).read(cx));
                let main = settings.text("ai_language");
                let mut presets = store::presets(&settings);
                presets.push(Preset {
                    id: uuid::Uuid::new_v4().to_string(),
                    language: if main.is_empty() {
                        "en".into()
                    } else {
                        language_code(&main).to_owned()
                    },
                    provider,
                    model,
                    model_label: name.into(),
                });
                store_list(&presets, cx);
            });
        rows.push(div().flex().child(add).into_any_element());
    }
    match presets.len() {
        1 => rows.push(form.note(tr("Add another preset to switch between them."))),
        0 => {}
        _ => rows.push(form.shortcuts([Shortcut::of("dictation_preset_shortcut")])),
    }
    form.section(
        tr("Dictation presets"),
        Some(tr("Switch the dictation language and speech model with one shortcut, or from the tray menu, without opening Settings. Notes keep their own speech model.")),
        rows,
    )
}
