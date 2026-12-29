use gpui::{AnyElement, Context, div, prelude::*, px};

use super::{Number, installed, labelled, number_field, number_in, off, renew, token, wrong};
use crate::{
    agents::{API_PORT_SETTING, Server, port},
    i18n::tr,
    ui::{
        components::{button, mono, text_button},
        theme::{radius, theme},
    },
    views::settings::{
        SettingsView,
        form::{FieldLook, Form, chosen, set_all},
    },
};

const PORT: &str = "api-port";
const UPLOAD: &str = "api-upload";
const ORIGINS: &str = "api-origins";
const TOKEN: &str = "api-token";
const UPLOAD_SETTING: &str = "local_transcription_api_max_upload_mb";
const ORIGINS_SETTING: &str = "local_transcription_api_allowed_origins";

pub fn section(form: &mut Form) -> Option<AnyElement> {
    installed(form.cx)?;
    let mut rows = vec![form.toggle(
        "local-api",
        "local_transcription_api_enabled",
        Some(tr("Other apps on this computer can send audio to an OpenAI-compatible endpoint and get it back transcribed by your on-device model. Nothing leaves your computer, and dictation always goes first.")),
    )];
    if form.settings.is_on("local_transcription_api_enabled") {
        rows.extend([endpoint(form), secret(form), options(form)]);
    }
    Some(form.section(tr("Local transcription API"), None, rows))
}

fn endpoint(form: &mut Form) -> AnyElement {
    let agents = installed(form.cx);
    let status = agents.and_then(|agents| agents.read(form.cx).api().cloned());
    let (url, error) = status.map_or((None, None), |status| (status.url, status.error));
    if let Some(error) = error {
        return wrong(error, form.window);
    }
    let Some(url) = url else {
        return form.note(tr("Starting…"));
    };
    let endpoint = format!("{url}/v1/audio/transcriptions");
    let shown = mono(endpoint.clone())
        .truncate()
        .line_height(px(16.))
        .text_color(theme(form.window).text_muted);
    let copy = button("copy-endpoint", tr("Copy"), "CopyIcon", form.window)
        .debug_selector(|| "copy-endpoint".into())
        .on_click(form.cx.listener(move |view, _, _, cx| {
            view.copied(endpoint.clone(), tr("Endpoint copied"), cx);
        }));
    super::tool(
        tr("Endpoint"),
        Some(shown.into_any_element()),
        vec![copy.into_any_element()],
    )
}

fn secret(form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let row = match token(form, Server::Api, TOKEN) {
        Some(Err(error)) => wrong(error, form.window),
        token => {
            let token = token.and_then(Result::ok);
            let shown = token.clone().unwrap_or_else(|| "…".into());
            let copy = button("copy-api-token", tr("Copy"), "CopyIcon", form.window)
                .debug_selector(|| "copy-api-token".into());
            let copy = off(copy, token.is_none()).when_some(token, |copy, token| {
                copy.on_click(form.cx.listener(move |view, _, _, cx| {
                    view.copied(token.clone(), tr("Token copied"), cx);
                }))
            });
            let new = text_button("new-api-token", tr("Regenerate"), form.window).on_click(
                form.cx.listener(|_, _, _, cx| {
                    let said = tr("New token in use. Apps with the old one need the new one.");
                    renew(Server::Api, TOKEN, said, cx);
                }),
            );
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    mono(shown)
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(radius::MD)
                        .bg(colors.surface_raised_base)
                        .line_height(px(16.)),
                )
                .child(copy)
                .child(new)
                .into_any_element()
        }
    };
    labelled(
        tr("Token"),
        Some(tr("Apps send it as \"Authorization: Bearer\" with every request. It is kept in your system's secure storage.")),
        form.window,
    )
    .gap_2()
    .child(row)
    .into_any_element()
}

fn numbers(settings: &crate::store::Settings) -> [Number; 2] {
    [
        Number {
            id: PORT,
            label: tr("Port"),
            value: port(settings, API_PORT_SETTING).into(),
            least: 1024,
            most: 65535,
            wrong: tr("Use a port from 1024 to 65535."),
        },
        Number {
            id: UPLOAD,
            label: tr("Largest upload (MB)"),
            value: settings.number(UPLOAD_SETTING),
            least: 1,
            most: 1024,
            wrong: tr("Use 1 to 1024 MB."),
        },
    ]
}

fn save(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let [port, upload] = numbers(&chosen(cx)).map(|it| number_in(view, &it, cx));
    let (Some(port), Some(upload)) = (port, upload) else {
        return;
    };
    let origins = view.typed_in(ORIGINS, cx);
    set_all(
        [
            (API_PORT_SETTING, port.into()),
            (UPLOAD_SETTING, upload.into()),
            (ORIGINS_SETTING, origins.into()),
        ],
        cx,
    );
    view.said(tr("Local transcription API settings saved"), cx);
}

fn options(form: &mut Form) -> AnyElement {
    let settings = form.settings.clone();
    let numbers = numbers(&settings);
    let can = numbers
        .iter()
        .all(|it| number_in(form.view, it, form.cx).is_some());
    let fields = numbers.map(|it| number_field(form, it, save));
    let look = FieldLook::new(
        tr("Web pages allowed to call the API"),
        "https://example.com",
    );
    let origins = form.entry(ORIGINS, &settings.text(ORIGINS_SETTING), look.rows(3), save);
    let store = text_button("save-api", tr("Save"), form.window);
    let store = off(store, !can).when(can, |view| {
        view.on_click(form.cx.listener(|view, _, _, cx| save(view, cx)))
    });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().flex_wrap().gap_4().children(fields))
        .child(
            labelled(
                tr("Web pages allowed to call the API"),
                Some(tr("One origin per line, such as https://example.com. Leave it empty to refuse every request from a web page, which is the safest choice.")),
                form.window,
            )
            .child(origins),
        )
        .child(div().flex().child(store))
        .into_any_element()
}
