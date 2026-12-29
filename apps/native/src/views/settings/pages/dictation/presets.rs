use std::time::Duration;

use anlg_dictation_engine::keyboard_layout::{KeyboardLayoutSupport, KeyboardLayouts};
use gpui::{AnyElement, App, Context, SharedString, Task, div, prelude::*, px};
use serde_json::{Value, json};

use super::Rows;
use crate::{
    dictation::{dictation, is_installed},
    i18n::{fill, language_code, language_name, spoken_languages, tr},
    models::models,
    providers::providers,
    store::{self, Preset},
    ui::{
        components::{TEXT, TEXT_XS, icon_button, text_button},
        theme::theme,
    },
    views::settings::{
        SettingsView,
        ai::{speech_name, speech_offers},
        form::{Form, chosen, set},
        keys::Shortcut,
    },
};

const MOST: usize = 6;
const PAUSE: Duration = Duration::from_secs(3);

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

/// The layouts of the keyboard, read again now and then while the page is open.
#[derive(Default)]
pub struct Layouts {
    found: Option<Result<KeyboardLayouts, String>>,
    task: Option<Task<()>>,
}

fn look_at_layouts(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    if view.kept.layouts.task.is_some() || !is_installed(cx) {
        return;
    }
    view.kept.layouts.task = Some(cx.spawn(async move |this, cx| {
        loop {
            let Ok(look) = this.update(cx, |_, cx| {
                dictation(cx).update(cx, |it, cx| it.keyboard_layouts(cx))
            }) else {
                return;
            };
            let found = Some(look.await);
            let kept = this.update(cx, |this, cx| {
                if this.kept.layouts.found != found {
                    this.kept.layouts.found = found;
                    cx.notify();
                }
            });
            if kept.is_err() {
                return;
            }
            cx.background_executor().timer(PAUSE).await;
        }
    }));
}

/// Which preset each layout of the keyboard switches to.
fn layouts(form: &mut Form, presets: &[Preset]) -> Rows {
    let on = form.settings.is_on("dictation_preset_keyboard_switch");
    let mut rows = vec![form.toggle(
        "switch-with-keyboard-layout",
        "dictation_preset_keyboard_switch",
        Some(tr("Changing the keyboard layout switches dictation to the preset you link to it. During a dictation or a meeting, the switch waits until it ends.")),
    )];
    if !on {
        return rows;
    }
    look_at_layouts(form.view, form.cx);
    let found = match &form.view.kept.layouts.found {
        None => return rows,
        Some(Ok(found)) => match found.support {
            KeyboardLayoutSupport::Supported => found.clone(),
            KeyboardLayoutSupport::Wayland => {
                rows.push(form.note(tr("This desktop does not tell apps which keyboard layout is in use. Switching with the layout works on X11 sessions and on KDE Plasma.")));
                return rows;
            }
            KeyboardLayoutSupport::Unavailable => {
                rows.push(form.note(tr(
                    "Librelog cannot read the keyboard layout on this computer.",
                )));
                return rows;
            }
        },
        Some(Err(_)) => {
            rows.push(form.note(tr(
                "Librelog cannot read the keyboard layout on this computer.",
            )));
            return rows;
        }
    };
    let links = store::presets_of_layouts(&form.settings);
    let mut listed: Vec<_> = found
        .layouts
        .iter()
        .map(|layout| (layout.id.clone(), layout.name.clone()))
        .collect();
    // One that was taken out of the system keeps its link.
    for id in links.keys() {
        if !listed.iter().any(|(listed, _)| listed == id) {
            listed.push((id.clone(), id.clone()));
        }
    }
    let mut options = vec![(String::new(), tr("Do not switch"))];
    options.extend(presets.iter().map(|it| (it.id.clone(), it.label())));
    for (id, name) in listed {
        let linked = links.get(&id).and_then(Value::as_str).unwrap_or_default();
        let linked = presets.iter().find(|preset| preset.id == linked);
        let in_use = (found.current.as_ref() == Some(&id)).then(|| {
            div()
                .text_size(TEXT_XS)
                .text_color(theme(form.window).text_muted)
                .child(tr("In use"))
        });
        let control = form.select(
            SharedString::from(format!("layout-{id}")),
            fill(tr("Preset for {name}"), "name", &name),
            linked.map_or("", |preset| &preset.id),
            options.clone(),
            move |preset, cx| {
                let mut links = store::presets_of_layouts(&chosen(cx));
                if preset.is_empty() {
                    links.remove(&id);
                } else {
                    links.insert(id.clone(), preset.into());
                }
                set(
                    "dictation_preset_keyboard_layouts",
                    Value::from(links).to_string(),
                    cx,
                );
            },
        );
        rows.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(TEXT)
                        .child(div().min_w_0().truncate().child(name))
                        .children(in_use),
                )
                .child(div().w(px(224.)).flex_none().child(control))
                .into_any_element(),
        );
    }
    rows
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
        _ => {
            rows.push(form.shortcuts([Shortcut::of("dictation_preset_shortcut")]));
            rows.extend(layouts(form, &presets));
        }
    }
    form.section(
        tr("Dictation presets"),
        Some(tr("Switch the dictation language and speech model with one shortcut, or from the tray menu, without opening Settings. Notes keep their own speech model.")),
        rows,
    )
}
