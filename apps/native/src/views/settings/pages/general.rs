use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use super::{
    super::{
        Content,
        form::{FieldLook, Form, chosen, set, set_all},
    },
    captures::{choose_folder, shortened},
};
use crate::{
    clock::own_zone,
    i18n::{self, fill, language_code, language_name, tr},
    recorder::{Phase, recorder},
    startup,
    tray::is_out_of_sight,
    ui::{
        components::text_button,
        theme::{MEDIUM, radius, theme},
        tooltip::tooltip,
    },
    views::{self, changelog},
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
    opening.extend(tray(form));
    opening.push(set_up_again(form));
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
        time_zone(form),
        week_start(form),
    ];
    let mut network = super::storage::rows(form);
    network.extend([exports(form), proxy(form)]);
    let updates = crate::views::updates::rows(form);
    let mut body = vec![
        form.section(tr("Opening"), None, opening),
        form.section(tr("Language & Region"), None, region),
        form.section(tr("Data and network"), None, network),
    ];
    if !updates.is_empty() {
        body.push(form.section(tr("Updates"), None, updates));
    }
    body.push(whats_new(form));
    Content::new(tr("General"), body)
}

/// What changed in the installed version, or in another one.
fn whats_new(form: &mut Form) -> AnyElement {
    let installed = changelog::installed();
    let versions = changelog::versions();
    let usual = if versions.contains(&installed) {
        installed
    } else {
        versions.first().copied().unwrap_or(installed)
    };
    let shown = form
        .view
        .kept
        .release
        .as_deref()
        .unwrap_or(usual)
        .to_owned();
    let options = versions
        .iter()
        .map(|version| {
            let name = if *version == installed {
                fill(tr("{option} (installed)"), "option", version)
            } else {
                (*version).into()
            };
            ((*version).to_owned(), name)
        })
        .collect();
    let view = form.cx.weak_entity();
    let pick = form.select(
        "release-notes-version",
        tr("Release notes version"),
        &shown,
        options,
        move |version, cx| {
            let version = version.to_owned();
            let _ = view.update(cx, |view, cx| {
                view.kept.release = Some(version);
                cx.notify();
            });
        },
    );
    let colors = theme(form.window);
    let notes = div()
        .id(SharedString::from(format!("release-{shown}")))
        .max_h(px(384.))
        .overflow_y_scroll()
        .p_4()
        .rounded(radius::LG)
        .border_1()
        .border_color(colors.border_base)
        .child(changelog::body(&shown, form.window));
    let view = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(MEDIUM)
                        .child(tr("What's new")),
                )
                .child(div().w(px(192.)).child(pick)),
        )
        .child(notes);
    form.found("whats-new", view)
}

fn tray(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    #[cfg(target_os = "macos")]
    rows.push(form.toggle(
        "show-in-dock",
        "show_app_in_dock",
        Some(tr(
            "Show Librelog in the Dock and app switcher while its window is open.",
        )),
    ));
    let out_of_sight = is_out_of_sight(form.cx);
    let text = if cfg!(target_os = "macos") {
        Some(tr(
            "Open Librelog from the menu bar, where it keeps running after you close the window.",
        ))
    } else {
        out_of_sight.then(|| tr("GNOME shows tray icons only with the AppIndicator extension. Until it's on, closing the window minimizes Librelog instead of hiding it. To quit Librelog, press Control + Q."))
    };
    rows.push(form.toggle("show-tray-icon", "show_tray_icon", text));
    if form.settings.is_on("show_tray_icon") && !out_of_sight {
        rows.push(form.toggle(
            "start-in-tray",
            "start_in_tray",
            Some(tr("Librelog starts without opening its window. Open it from the icon when you need it.")),
        ));
    }
    rows
}

fn set_up_again(form: &mut Form) -> AnyElement {
    // The setup hides what stops a recording.
    let records = recorder(form.cx).read(form.cx).phase() != Phase::Idle;
    let button = text_button("set-up-again", tr("Set up again"), form.window).map(|view| {
        if records {
            view.opacity(0.5)
                .tooltip(tooltip(tr("Stop the recording first."), None))
        } else {
            view.on_click(|_, _, cx| views::set_up_again(cx))
        }
    });
    form.row(
        "set-up-again",
        Some(tr("Go through the first setup again. Your notes and settings stay as they are, except what you change there.")),
        button,
    )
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
        choose_main_language,
    );
    form.row(
        "main-language",
        Some(tr("Default language for transcription and AI responses.")),
        control,
    )
}

/// The one that was the main one is not spoken any more.
pub fn choose_main_language(language: &str, cx: &mut App) {
    let others = more_spoken(&chosen(cx).list("spoken_languages"), language);
    set_all(
        [
            ("ai_language", language.into()),
            ("spoken_languages", as_list(&others)),
        ],
        cx,
    );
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

fn time_zone(form: &mut Form) -> AnyElement {
    let zones = [
        ("Pacific/Honolulu", tr("Hawaii"), "UTC-10"),
        ("America/Anchorage", tr("Alaska"), "UTC-9"),
        ("America/Los_Angeles", tr("Pacific Time"), "UTC-8"),
        ("America/Denver", tr("Mountain Time"), "UTC-7"),
        ("America/Chicago", tr("Central Time"), "UTC-6"),
        ("America/New_York", tr("Eastern Time"), "UTC-5"),
        ("America/Sao_Paulo", tr("Sao Paulo"), "UTC-3"),
        ("Atlantic/Reykjavik", tr("Reykjavik"), "UTC+0"),
        ("Europe/London", tr("London"), "UTC+0/+1"),
        ("Europe/Paris", tr("Paris"), "UTC+1/+2"),
        ("Europe/Berlin", tr("Berlin"), "UTC+1/+2"),
        ("Africa/Cairo", tr("Cairo"), "UTC+2"),
        ("Europe/Moscow", tr("Moscow"), "UTC+3"),
        ("Asia/Dubai", tr("Dubai"), "UTC+4"),
        ("Asia/Kolkata", tr("India"), "UTC+5:30"),
        ("Asia/Bangkok", tr("Bangkok"), "UTC+7"),
        ("Asia/Singapore", tr("Singapore"), "UTC+8"),
        ("Asia/Shanghai", tr("China"), "UTC+8"),
        ("Asia/Tokyo", tr("Tokyo"), "UTC+9"),
        ("Asia/Seoul", tr("Seoul"), "UTC+9"),
        ("Australia/Sydney", tr("Sydney"), "UTC+10/+11"),
        ("Pacific/Auckland", tr("Auckland"), "UTC+12/+13"),
    ];
    let own = own_zone();
    let mut options: Vec<(String, SharedString)> = zones
        .into_iter()
        .map(|(zone, name, hours)| (zone.to_owned(), format!("{name} ({hours})").into()))
        .collect();
    let value = form.settings.text("timezone");
    let value = if value.is_empty() { own.clone() } else { value };
    for zone in [&own, &value] {
        if !options.iter().any(|(other, _)| other == zone) {
            options.insert(0, (zone.clone(), zone.replace('_', " ").into()));
        }
    }
    let control = form.select(
        "timezone",
        super::super::index::title("timezone"),
        &value,
        options,
        move |zone, cx| set("timezone", if zone == own { "" } else { zone }, cx),
    );
    form.row(
        "timezone",
        Some(tr("Show the timeline in your preferred timezone.")),
        control,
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
