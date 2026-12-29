use gpui::{AnyElement, App, SharedString, div, prelude::*};

use super::{
    super::{
        Content,
        form::{FieldLook, Form, chosen, set, set_all},
    },
    captures::{choose_folder, shortened},
};
use crate::{
    i18n::{self, language_code, language_name, tr},
    startup,
    ui::components::text_button,
};

const PROXIES: [&str; 4] = ["http", "https", "socks5", "socks5h"];

/// The languages that the speech models know.
const LANGUAGES: [&str; 49] = [
    "ar", "be", "bg", "bn", "bs", "ca", "cs", "da", "de", "el", "en", "es", "et", "fa", "fi", "fr",
    "he", "hi", "hr", "hu", "id", "it", "ja", "kn", "ko", "lt", "lv", "mk", "mr", "ms", "nl", "no",
    "pl", "pt", "ro", "ru", "sk", "sl", "sr", "sv", "ta", "te", "th", "tl", "tr", "uk", "ur", "vi",
    "zh",
];

pub fn page(form: &mut Form) -> Content {
    let mut opening = vec![form.choice(
        "home-screen",
        "home_screen",
        Some(tr("What Librelog shows when it opens.")),
        vec![
            ("tasks", tr("Tasks")),
            ("notes", tr("Notes")),
            ("last", tr("Last screen open")),
        ],
    )];
    opening.extend(start_at_login(form));
    let region = vec![
        main_language(form),
        form.toggle(
            "summary-language",
            "summary_use_main_language",
            Some(tr(
                "When off, summaries follow the detected meeting language.",
            )),
        ),
        more_languages(form),
        detect(form),
        week_start(form),
    ];
    let network = vec![exports(form), proxy(form)];
    let body = vec![
        form.section(tr("Opening"), None, opening),
        form.section(tr("Language & Region"), None, region),
        form.section(tr("Data and network"), None, network),
    ];
    Content::new(tr("General"), body)
}

fn exports(form: &mut Form) -> AnyElement {
    let own = form.settings.text("export_directory");
    let folder = if own.is_empty() {
        dirs::download_dir()
            .unwrap_or_default()
            .display()
            .to_string()
    } else {
        own.clone()
    };
    let usual = (!own.is_empty()).then(|| {
        text_button("export-downloads", tr("Use Downloads"), form.window)
            .on_click(|_, _, cx| set("export_directory", "", cx))
    });
    let choose = text_button("export-folder", tr("Choose folder"), form.window)
        .on_click(|_, _, cx| choose_folder("export_directory", tr("Choose export folder"), cx));
    let home = dirs::home_dir();
    form.row(
        "export-location",
        Some(shortened(&folder, home.as_deref())),
        div().flex().gap_2().children(usual).child(choose),
    )
}

fn start_at_login(form: &mut Form) -> Option<AnyElement> {
    if !startup::is_available() {
        return None;
    }
    let overlays = form.view.overlays.clone();
    // The entry of the computer is what starts it, whatever is stored.
    let on = form.settings.is_on("autostart") && startup::is_on();
    Some(form.switch_row(
        "start-at-login",
        super::super::index::title("start-at-login"),
        Some(tr("Have Librelog ready when you sign in.")),
        on,
        true,
        move |on, cx| match startup::set(on) {
            Ok(()) => set("autostart", on, cx),
            Err(error) => {
                tracing::error!(%error, "could not change how the app starts at login");
                overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not save the changes. Try again."), cx);
                });
            }
        },
    ))
}

/// Every language by its name, in the order of the names.
pub fn languages() -> Vec<(String, SharedString)> {
    let mut languages: Vec<(String, SharedString)> = LANGUAGES
        .iter()
        .map(|code| ((*code).to_owned(), language_name(code)))
        .collect();
    languages.sort_by_key(|(_, name)| super::super::index::fold(name));
    languages
}

fn main_language(form: &mut Form) -> AnyElement {
    let value = form.settings.text("ai_language");
    let code = language_code(&value).to_owned();
    let title = super::super::index::title("main-language");
    let control = form.select_shown(
        "main-language",
        title,
        if value.is_empty() {
            tr("Select language")
        } else {
            language_name(&code)
        },
        &code,
        languages(),
        |language, cx| {
            let others = more_spoken(&chosen(cx).list("spoken_languages"), language);
            set_all(
                [
                    ("ai_language", language.into()),
                    ("spoken_languages", as_list(&others)),
                ],
                cx,
            );
        },
    );
    form.row(
        "main-language",
        Some(tr("Default language for transcription and AI responses.")),
        control,
    )
}

fn as_list(values: &[String]) -> serde_json::Value {
    serde_json::json!(values).to_string().into()
}

/// The languages spoken besides the main one, each once.
fn more_spoken(spoken: &[serde_json::Value], main: &str) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    for tag in spoken.iter().filter_map(serde_json::Value::as_str) {
        let code = language_code(tag);
        if !code.is_empty() && code != language_code(main) && !codes.iter().any(|it| it == code) {
            codes.push(code.to_owned());
        }
    }
    codes
}

fn more_languages(form: &mut Form) -> AnyElement {
    let main = form.settings.text("ai_language");
    let spoken = more_spoken(&form.settings.list("spoken_languages"), &main);
    let named: Vec<_> = spoken
        .iter()
        .map(|code| (code.clone(), language_name(code)))
        .collect();
    let left = languages()
        .into_iter()
        .filter(|(code, _)| *code != language_code(&main) && !spoken.contains(code))
        .collect();
    let change = move |edit: &dyn Fn(&mut Vec<String>), cx: &mut App| {
        let settings = chosen(cx);
        let main = settings.text("ai_language");
        let mut codes = more_spoken(&settings.list("spoken_languages"), &main);
        edit(&mut codes);
        set("spoken_languages", as_list(&codes), cx);
    };
    let chips = form.chips("spoken", &named, move |code, cx| {
        change(&|codes| codes.retain(|other| other != code), cx);
    });
    let add = form.select_shown(
        "spoken-languages",
        tr("Add spoken language"),
        tr("Add language"),
        "",
        left,
        move |code, cx| change(&|codes| codes.push(code.to_owned()), cx),
    );
    let row = form.named_row(
        "spoken-languages",
        tr("Additional spoken languages"),
        Some(tr(
            "Used for transcription and automatic summary language detection.",
        )),
        add,
    );
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(row)
        .children(chips)
        .into_any_element()
}

fn detect(form: &mut Form) -> AnyElement {
    form.switch(
        "detect-language",
        tr("Detect the spoken language"),
        "spoken_language_auto",
        Some(tr("Your speech model works out which language you speak, so you can talk in any language it knows.")),
    )
}

fn week_start(form: &mut Form) -> AnyElement {
    let usual = if i18n::usually_on_sunday() {
        "sunday"
    } else {
        "monday"
    };
    let value = form.settings.text("week_start");
    let control = form.select(
        "week-start",
        super::super::index::title("week-start"),
        if value.is_empty() { usual } else { &value },
        vec![
            ("sunday".into(), tr("Sunday")),
            ("monday".into(), tr("Monday")),
        ],
        move |day, cx| set("week_start", if day == usual { "" } else { day }, cx),
    );
    form.row(
        "week-start",
        Some(tr("Choose which day begins your calendar week.")),
        control,
    )
}

fn proxy(form: &mut Form) -> AnyElement {
    let mode = form.settings.text("network_proxy");
    let mode = if ["direct", "custom"].contains(&&*mode) {
        mode
    } else {
        "system".into()
    };
    let select = form.select(
        "network-proxy",
        super::super::index::title("network-proxy"),
        &mode,
        vec![
            ("system".into(), tr("System proxy")),
            ("direct".into(), tr("Direct connection")),
            ("custom".into(), tr("Custom proxy")),
        ],
        |mode, cx| set("network_proxy", mode, cx),
    );
    let address = (mode == "custom").then(|| {
        let url = form.settings.text("network_proxy_url");
        form.text(
            "proxy-address",
            &url,
            FieldLook::new(tr("Proxy address"), "http://proxy.example.com:3128"),
            |text, cx| {
                let text = text.trim();
                if !is_proxy(text) {
                    return Err(tr("Use an address such as http://proxy.example.com:3128."));
                }
                set("network_proxy_url", text, cx);
                Ok(())
            },
        )
    });
    let control = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(select)
        .children(address);
    form.row(
        "network-proxy",
        Some(tr("How Librelog reaches cloud AI providers and downloads models. AI running on this computer, such as Ollama or LM Studio, is always reached directly.")),
        control,
    )
}

fn is_proxy(address: &str) -> bool {
    url::Url::parse(address).is_ok_and(|url| {
        PROXIES.contains(&url.scheme()) && url.host_str().is_some_and(|it| !it.is_empty())
    })
}
