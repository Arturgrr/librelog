pub(super) mod ai;
mod history;
mod lists;
pub mod presets;
pub mod scripts;
mod sound;
mod text;
mod wake;

use gpui::{AnyElement, App, SharedString, div, prelude::*, px};
use serde_json::json;

pub use self::lists::{Listed, set_prompt_shortcut};
use self::{
    ai::ai,
    history::history,
    lists::{dialog, modes},
    sound::sound,
    text::text,
    wake::wake_word,
};
use crate::{
    i18n::{fill, language_name, tr},
    models::For,
    ui::components::text_button,
    views::settings::{
        Content,
        ai::Picks,
        form::{FieldLook, Form, chosen, set},
        keys::{DICTATION, Group, Mode as Press, SHORTCUTS, Shortcut, read},
        pages::{general, notes::strings, shortcuts},
    },
};

const MAC: bool = cfg!(target_os = "macos");
const LINUX: bool = cfg!(target_os = "linux");
const MOST_LINES: usize = 200;

type Rows = Vec<AnyElement>;

pub fn page(form: &mut Form) -> Content {
    let parts = vec![
        ("general", tr("General")),
        ("sound", tr("Microphone and sound")),
        ("text", tr("Text")),
        ("ai", tr("AI")),
        ("modes", tr("Modes")),
        ("history", tr("History")),
    ];
    let mut body = match form.view.part {
        Some("sound") => sound(form),
        Some("text") => text(form),
        Some("ai") => ai(form),
        Some("modes") => modes(form),
        Some("history") => history(form),
        _ => general(form),
    };
    body.extend(dialog(form));
    Content {
        parts,
        ..Content::new(tr("Dictation"), body).lead(tr("Speak into the focused text field in your apps. Your transcript appears when you finish. You can start the next dictation while earlier ones are transcribed; they're inserted in order."))
    }
}

fn general(form: &mut Form) -> Rows {
    let mut first = vec![form.toggle(
        "enable-dictation",
        "dictation_enabled",
        Some(tr(
            "Keep Librelog running to use your dictation shortcuts in other apps.",
        )),
    )];
    first.push(form.model("dictation-speech", Picks::Speech(For::Dictation)));
    let suggests = form.settings.is_on("dictation_language_suggestions");
    first.push(
        form.switch_row(
            "language-suggestions",
            tr("Suggest another language"),
            Some(tr("When a dictation sounds like another language than the one you dictate in, a notification offers to switch. Nothing changes until you choose it, and a language you close is not suggested again.")),
            suggests,
            true,
            |on, cx| {
                set("dictation_language_suggestions", on, cx);
                if on {
                    // Turned back on, it may suggest every language again.
                    set("dictation_language_dismissed", "[]", cx);
                }
            },
        ),
    );
    first.extend(language(form));
    let of_dictation: Vec<_> = SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.group == Group::Dictation)
        .collect();
    let about = if LINUX {
        tr(
            "On Wayland, your desktop asks you to approve each new shortcut and may let you choose other keys; Librelog shows the keys it uses. Use Control + Alt + period to cancel a dictation. On X11, press the cancel shortcut. Where a field doesn't take text through accessibility, Librelog pastes it through the clipboard; on Wayland your desktop asks once to allow Librelog to control the keyboard for that.",
        )
    } else {
        tr(
            "The cancel shortcut cancels the dictation you're recording, or else the last one still being transcribed. Let go of a held shortcut to finish, or use the indicator to cancel.",
        )
    };
    let mut live = vec![
        form.toggle(
            "live-preview",
            "dictation_live_preview",
            Some(tr("Show words in the floating panel as you speak. Uses a live connection to your selected transcription provider when supported; an on-device model transcribes what you said again every second or so, which uses more of your computer. Text is inserted when you finish.")),
        ),
        form.toggle(
            "faster-live-text",
            "dictation_faster_live_text",
            Some(tr("Send your voice to the live connection in shorter pieces, so words show up sooner in the preview and for the stop phrase. Uses a little more network.")),
        ),
    ];
    if form.settings.is_on("dictation_live_preview") {
        if LINUX {
            let row = form.switch(
                "live-typing",
                tr("Type live into the field (experimental)"),
                "dictation_live_typing",
                Some(tr("Show the preview's words underlined in the field as you speak, then replace them with the finished text. On Wayland it needs a compositor such as Hyprland or Sway, or IBus, as GNOME has. Elsewhere it works in GTK apps and, on X11, in Google Docs, Word on the web, Zoho Writer and ONLYOFFICE. Other apps get the text when you finish.")),
            );
            live.insert(1, row);
        } else if MAC {
            let row = form.switch(
                "live-typing-canvas",
                tr("Type live into web documents"),
                "dictation_live_typing_canvas",
                Some(tr("Experimental. In Google Docs, Word on the web, Zoho Writer and ONLYOFFICE, types the preview's words as you speak and corrects them until the finished text replaces them. If you type or click meanwhile, it stops and adds only what is missing.")),
            );
            live.insert(1, row);
        }
    }
    let mut body = vec![
        form.rows(first),
        shortcuts::group(form, tr("Shortcuts"), of_dictation),
        form.note(about),
        form.section(tr("Live text"), None, live),
    ];
    let hands_free = read(Shortcut::of(DICTATION), &form.settings)
        .list
        .iter()
        .any(|binding| binding.mode != Some(Press::Hold));
    let mut rows = if hands_free {
        by_voice(form)
    } else {
        Vec::new()
    };
    rows.extend(wake_word(form));
    if !rows.is_empty() {
        body.push(form.section(tr("By voice"), None, rows));
    }
    let tried = try_it(form);
    body.push(form.section(tr("Try it"), None, tried));
    body
}

/// The one language that dictation was told to expect, when it was.
fn language(form: &mut Form) -> Option<AnyElement> {
    let language = form.settings.text("dictation_language");
    if language.is_empty() {
        return None;
    }
    let text = fill(
        tr("Dictating in {name}."),
        "name",
        &language_name(&language),
    );
    let back = text_button(
        "spoken-languages",
        tr("Use my spoken languages"),
        form.window,
    )
    .on_click(|_, _, cx| set("dictation_language", "", cx));
    Some(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(text)
            .child(back)
            .into_any_element(),
    )
}

fn by_voice(form: &mut Form) -> Rows {
    let mut rows = vec![form.switch(
        "stop-by-voice",
        tr("Stop by voice"),
        "dictation_stop_phrase",
        Some(tr("End a hands-free dictation by saying \"stop dictation\" (\"parar ditado\" in Portuguese); the phrase isn't typed. It needs a transcription model that shows live text while you speak; with other models, press the shortcut to finish.")),
    )];
    if form.settings.is_on("dictation_stop_phrase") {
        rows.push(phrase(
            form,
            "dictation_stop_phrase_text",
            tr("Your stop phrase"),
            tr("Leave it empty to use \"stop dictation\" and, in Portuguese, \"parar ditado\" or \"pare o ditado\". Your own phrase replaces them."),
            tr("stop dictation"),
        ));
    }
    let seconds = [0., 2., 3., 5., 10.].map(|it| (it, seconds(it)));
    rows.push(form.number_choice(
        "stop-on-silence",
        "dictation_silence_stop_seconds",
        Some(tr("Ends a hands-free dictation on its own after you have spoken and then stayed quiet this long. A held shortcut still ends when you let go.")),
        seconds.into(),
    ));
    rows
}

fn seconds(count: f64) -> SharedString {
    if count == 0. {
        tr("Off")
    } else {
        fill(tr("{option} seconds"), "option", &count.to_string())
    }
}

/// Where a dictation can be tried.
fn try_it(form: &mut Form) -> Rows {
    let field = form.entry(
        "try-dictation",
        "",
        FieldLook::new(
            tr("Try dictation"),
            tr("Click here, then use a dictation shortcut."),
        )
        .rows(3),
        |_, _| {},
    );
    vec![form.labelled_field(tr("Try dictation"), None, field)]
}

/// Words of the person for something said, which can't be too short to be heard.
fn phrase(
    form: &mut Form,
    key: &'static str,
    label: SharedString,
    hint: SharedString,
    example: SharedString,
) -> AnyElement {
    let value = form.settings.text(key);
    let field = form.text(
        key,
        &value,
        FieldLook::new(label.clone(), example),
        move |text, cx| match phrase_problem(text) {
            Some(problem) => Err(problem),
            None => {
                set(key, text.trim(), cx);
                Ok(())
            }
        },
    );
    let field = form.labelled_field(label, Some(hint), field);
    form.under(field)
}

fn phrase_problem(phrase: &str) -> Option<SharedString> {
    let words: Vec<String> = phrase
        .split(|letter: char| !letter.is_alphanumeric() && !"'’-".contains(letter))
        .map(|word| word.replace(['\'', '’', '-'], ""))
        .filter(|word| !word.is_empty())
        .collect();
    let letters = words
        .concat()
        .chars()
        .filter(|it| it.is_alphabetic())
        .count();
    if phrase.trim().is_empty() {
        None
    } else if words.len() < 2 {
        Some(tr("Use at least two words."))
    } else if letters < 6 {
        Some(tr("Use at least six letters."))
    } else {
        None
    }
}

/// The apps of a setting, one on each line, with the ones that are open to add.
fn apps(
    form: &mut Form,
    key: &'static str,
    label: SharedString,
    placeholder: SharedString,
    empty: Option<SharedString>,
) -> AnyElement {
    let listed = strings(form, key);
    let field = form.lines(
        key,
        &listed,
        FieldLook::new(label.clone(), placeholder),
        MOST_LINES,
        move |apps, cx| set(key, json!(apps).to_string(), cx),
    );
    let picker = open_apps(form, key, move |app, cx| {
        let mut apps: Vec<String> = chosen(cx)
            .list(key)
            .iter()
            .filter_map(|it| it.as_str().map(str::to_owned))
            .collect();
        if !apps.iter().any(|other| other.eq_ignore_ascii_case(app)) {
            apps.push(app.to_owned());
            set(key, json!(apps).to_string(), cx);
        }
    });
    let content = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(field)
        .children(picker);
    let empty = empty
        .filter(|_| listed.is_empty())
        .map(|text| form.note(text));
    let field = form.labelled_field(label, None, content.children(empty));
    form.under(field)
}

/// The apps that are open, to choose one without knowing how it is called.
fn open_apps(
    form: &mut Form,
    id: &'static str,
    pick: impl Fn(&str, &mut App) + 'static,
) -> Option<AnyElement> {
    let apps = form.view.look_around(form.cx)?.apps;
    if apps.is_empty() {
        return None;
    }
    let options = apps
        .into_iter()
        .map(|app| (app.clone(), app.into()))
        .collect();
    let name = tr("Add an open app");
    let list = form.select_shown(
        SharedString::from(format!("apps-{id}")),
        name.clone(),
        name,
        "",
        options,
        pick,
    );
    Some(div().w(px(192.)).child(list).into_any_element())
}

fn styles() -> [(&'static str, SharedString); 4] {
    [
        ("literal", tr("Literal")),
        ("polished", tr("Polished")),
        ("casual", tr("Casual")),
        ("notes", tr("Notes")),
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        ai::{excluded, name_problem},
        *,
    };

    #[test]
    fn what_is_said_for_something_can_not_be_too_short() {
        assert!(phrase_problem("").is_none());
        assert!(phrase_problem("done").is_some());
        assert!(phrase_problem("a be").is_some());
        assert!(phrase_problem("that's all folks").is_none());
        assert!(name_problem("Libby").is_none());
        assert!(name_problem("L").is_some());
        assert!(name_problem("one two three four").is_some());
    }

    #[test]
    fn exclusions_that_can_not_be_read_are_told_apart_from_none() {
        assert_eq!(excluded(""), Some(Default::default()));
        assert_eq!(excluded("not json"), None);
        assert_eq!(
            excluded(r#"{"apps":["Vault"]}"#),
            Some([vec!["Vault".to_owned()], Vec::new()])
        );
    }
}
