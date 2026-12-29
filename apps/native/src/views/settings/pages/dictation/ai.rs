use gpui::{AnyElement, App, SharedString, div, prelude::*, px};
use serde_json::{Value, json};

use super::super::dictionary::try_cleanup;
use super::lists::{LONGEST_PROMPT, Listed, MOST_LISTED, edit, items};
use super::{MOST_LINES, Rows, open_apps, phrase, seconds};
use crate::{
    i18n::{fill, tr, tr_in},
    models::models,
    providers::{Writes, providers},
    store::hears_audio,
    ui::{
        components::text_button,
        theme::{MEDIUM, theme},
    },
    views::{
        menu::MenuItem,
        settings::{
            ai::{Picks, text_offers},
            form::{FieldLook, Form, chosen, set, set_all},
            index,
        },
    },
};

const LONGEST_NAME: usize = 40;

pub fn name_problem(name: &str) -> Option<SharedString> {
    if name.trim().is_empty() {
        None
    } else if name.chars().filter(|it| it.is_alphabetic()).count() < 2 {
        Some(tr("Use at least two letters."))
    } else if name.split_whitespace().count() > 3 {
        Some(tr("Use at most three words."))
    } else {
        None
    }
}

pub fn ai(form: &mut Form) -> Rows {
    let mut rows = vec![form.toggle(
        "clean-up-with-ai",
        "dictation_cleanup",
        Some(tr("Removes filler words, fixes punctuation and applies the corrections you say (\"no, I mean Friday\") using your selected AI model. If the model is slow or fails, your words are typed as you said them.")),
    )];
    if form.settings.is_on("dictation_cleanup") {
        rows.push(form.model("cleanup-model", Picks::Text(Writes::Cleanup)));
        rows.push(audio_model(form));
        rows.extend(cleanup(form));
    }
    rows.push(form.toggle(
        "neutral-voice",
        "dictation_neutral_voice",
        Some(tr("Rewrites each dictation in plain, standard wording with the same meaning, so your word choice and speaking habits don't show in what you type. It runs in place of cleanup, and only with a model on this computer (Built-in, Apple Intelligence, Ollama, LM Studio or Unsloth). If the rewrite changes a number, a negation, a quote, a link or code, your words are typed as you said them.")),
    ));
    rows.push(form.toggle(
        "rewrite-by-voice",
        "dictation_voice_prompt",
        Some(tr("End a dictation with \"rewrite this\" (\"reescreva isto\" in Portuguese) and say how to change it, such as \"we ship Friday, rewrite this, make it formal\". Your AI model rewrites only that dictation, in place of cleanup. If it is slow or fails, the words before the phrase are typed.")),
    ));
    if form.settings.is_on("dictation_voice_prompt") {
        rows.push(phrase(
            form,
            "dictation_voice_prompt_phrase",
            tr("Your rewrite phrase"),
            tr("Leave it empty to use \"rewrite this\" and, in Portuguese, \"reescreva isto\" or \"reescreve isso\". Your own phrase replaces them."),
            tr("rewrite this"),
        ));
    }
    rows.push(assistant(form));
    let name = form.settings.text("dictation_assistant_name");
    let name = name.trim();
    let about = if name.is_empty() {
        tr(
            "Give your assistant a name above, then ask it a question from any app; your AI model answers in a floating panel instead of typing.",
        )
    } else {
        let text = tr(
            "Ask \"Hey {assistantName}\" a question from any app, such as \"Hey {assistantName}, what does this error mean?\", and your AI model answers in a floating panel instead of typing. The selected text, and the clipboard when you let cleanup read it, are sent with the question.",
        );
        fill(text, "assistantName", name)
    };
    let on = form.settings.is_on("dictation_answer_panel");
    rows.push(form.switch_row(
        "answer-panel",
        tr("Answer questions in a panel (experimental)"),
        Some(about),
        on,
        on || !name.is_empty(),
        |on, cx| set("dictation_answer_panel", on, cx),
    ));
    rows.push(translate(form));
    rows.push(form.toggle(
        "edit-selection-by-voice",
        "dictation_voice_edit",
        Some(tr("Select text, then dictate an instruction such as \"make this shorter\" to rewrite it with your selected AI model. If the edit fails, the selection is left unchanged.")),
    ));
    if form.settings.is_on("dictation_voice_edit") {
        let preview = form.toggle(
            "voice-edit-preview",
            "dictation_voice_edit_preview",
            Some(tr("Show the edited text in a floating panel first. Dictate or type more changes, then choose Insert to write it over your selection. Experimental.")),
        );
        rows.push(form.under(preview));
    }
    rows.push(form.toggle(
        "use-screen",
        "dictation_context",
        Some(tr("Reads text from the window you dictate into so AI cleanup and edits spell its names and terms correctly. Password fields, password managers, private windows and the apps and websites below are never read, and nothing read is kept.")),
    ));
    rows.push(form.switch(
        "screen-names",
        tr("Hear the names on screen"),
        "dictation_screen_vocabulary",
        Some(tr("Reads the window you dictate into, under the same rules as above, and gives up to 24 of its names and technical terms to your transcription model as vocabulary for that dictation only. With a cloud provider they are sent along with your audio. Nothing read is kept. Dictations with names on screen are transcribed from the whole recording when you finish, which can take a moment longer.")),
    ));
    let reads = ["dictation_context", "dictation_screen_vocabulary"]
        .iter()
        .any(|key| form.settings.is_on(key));
    if reads {
        rows.push(form.toggle(
            "read-screen-pictures",
            "dictation_context_ocr",
            Some(tr("When an app gives Librelog no text to read, such as a remote desktop or a canvas editor, takes a picture of its window and reads the text from it on this computer, under the same rules as above. The picture is never kept or sent.")),
        ));
    }
    rows.push(form.toggle(
        "learn-from-corrections",
        "dictation_learning",
        Some(tr("Gives the words you dictate most a better chance of being heard right, and suggests Dictionary words when you fix a dictated word in the field. What it learns stays on this computer.")),
    ));
    rows.push(exclusions(form));
    vec![form.rows(rows), prompts(form)]
}

/// A model that hears the recording and writes the text by itself.
fn audio_model(form: &mut Form) -> AnyElement {
    let title = tr("Transcribe and clean in one step");
    let chosen = (
        form.settings.text("dictation_audio_model_provider"),
        form.settings.text("dictation_audio_model"),
    );
    let known = providers(form.cx);
    let offers = text_offers(known.read(form.cx), models(form.cx).read(form.cx), form.cx);
    let key = |provider: &str, model: &str| format!("{provider}\n{model}");
    let used = if chosen.0.is_empty() || chosen.1.is_empty() {
        String::new()
    } else {
        key(&chosen.0, &chosen.1)
    };
    let mut options = vec![(String::new(), tr("Off"))];
    options.extend(
        offers
            .into_iter()
            .filter(|(provider, model, _)| {
                hears_audio(provider, model) || key(provider, model) == used
            })
            .map(|(provider, model, label)| (key(&provider, &model), label)),
    );
    let control = form.select("audio-model", title.clone(), &used, options, |value, cx| {
        let (provider, model) = value.split_once('\n').unwrap_or_default();
        set_all(
            [
                ("dictation_audio_model_provider", provider.into()),
                ("dictation_audio_model", model.into()),
            ],
            cx,
        );
    });
    form.row(
        "audio-model-dictation",
        Some(tr("Experimental. An audio model from Gemini or OpenAI hears the recording and writes the cleaned text in one call, instead of speech-to-text followed by cleanup. If it fails or takes longer than 20 seconds, the dictation goes through speech-to-text as usual. Voice memos and edits by voice always use speech-to-text.")),
        control,
    )
}

fn cleanup(form: &mut Form) -> Rows {
    let waits = [3., 6., 10., 20.].map(|it| (it, seconds(it)));
    let title = tr("Wait for cleanup");
    let value = form.settings.number("dictation_cleanup_deadline_seconds");
    let control = form.select(
        "cleanup-deadline",
        title.clone(),
        &value.to_string(),
        waits
            .into_iter()
            .map(|(value, name)| (value.to_string(), name))
            .collect(),
        |value, cx| {
            if let Ok(seconds) = value.parse::<i64>() {
                set("dictation_cleanup_deadline_seconds", seconds, cx);
            }
        },
    );
    let wait = form.named_row(
        "cleanup-deadline",
        title,
        Some(tr("How long to wait for the model before typing your words as you said them. Edits by voice wait at least 17 seconds.")),
        control,
    );
    let words = [0., 3., 5., 8.].map(|words: f64| {
        let name = if words == 0. {
            tr("Never")
        } else {
            fill(tr("Under {option} words"), "option", &words.to_string())
        };
        (words, name)
    });
    let skip = form.number_choice(
        "skip-ai-for-short-dictations",
        "dictation_cleanup_skip_words",
        Some(tr("Types a short dictation right away, with your spoken commands but without AI. Rewrite by voice still uses the model.")),
        words.into(),
    );
    let more = div()
        .child(
            div()
                .text_size(px(14.))
                .font_weight(MEDIUM)
                .child(tr("More context for cleanup")),
        )
        .child(form.note(tr("Sent to your cleanup model only to spell names and terms, never typed. Neutral voice doesn't use it.")))
        .into_any_element();
    let clipboard = form.switch(
        "more-context",
        tr("Clipboard"),
        "dictation_context_clipboard",
        Some(tr("The text you last copied, when you start dictating.")),
    );
    let selection = form.switch(
        "context-selection",
        tr("Selected text"),
        "dictation_context_selection",
        Some(tr(
            "The text selected in the field you dictate into, where it can be read.",
        )),
    );
    let recent = form.switch(
        "context-recent",
        tr("Recent dictations"),
        "dictation_context_recent",
        Some(tr("What you dictated in the last few minutes.")),
    );
    let label = tr("Your instructions");
    let value = form.settings.text("dictation_cleanup_instructions");
    let look = FieldLook::new(
        label.clone(),
        tr("For example: Write in British English. Never use exclamation marks."),
    )
    .rows(4)
    .at_most(LONGEST_PROMPT);
    let field = form.text("cleanup-instructions", &value, look, |text, cx| {
        set("dictation_cleanup_instructions", text.trim(), cx);
        Ok(())
    });
    let about = tr(
        "By default, cleanup removes filler words and stutters, fixes grammar, punctuation and capitalization, writes numbers, dates, money, emails and links the way they're typed, spells your Dictionary words, and applies the corrections you say. It never answers, adds to or translates what you said. Your instructions come after these rules and win where they conflict; they also apply to edits by voice.",
    );
    let instructions = form.labelled_field(label, Some(about), field);
    let changes = form.toggle(
        "show-what-changed",
        "dictation_show_changes",
        Some(tr(
            "After each dictation, a notification lists the words cleanup changed.",
        )),
    );
    let mut rows = vec![
        wait,
        skip,
        more,
        clipboard,
        selection,
        recent,
        changes,
        instructions,
    ];
    rows.extend(try_cleanup(form));
    let rows = form.rows(rows);
    vec![form.under(rows)]
}

fn assistant(form: &mut Form) -> AnyElement {
    let value = form.settings.text("dictation_assistant_name");
    let label = tr("Assistant name");
    let look = FieldLook::new(label.clone(), tr("Libby")).at_most(LONGEST_NAME);
    let field = form.text(
        "assistant-name",
        &value,
        look,
        |text, cx| match name_problem(text) {
            Some(problem) => Err(problem),
            None => {
                set("dictation_assistant_name", text.trim(), cx);
                Ok(())
            }
        },
    );
    let title = div()
        .text_size(px(14.))
        .font_weight(MEDIUM)
        .mb_1()
        .child(tr("Call your assistant by name"));
    let about = form.note(tr("Give your assistant a name, then start a dictation with \"Hey\" and the name, such as \"Hey Libby, write a polite no to this invite\". Your AI model writes what you ask, and that is typed in place of your words. Leave it empty to turn this off."));
    let field = form.labelled_field(label, None, field);
    let view = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().child(title).child(about))
        .child(field);
    form.found("assistant-name", view)
}

fn translate(form: &mut Form) -> AnyElement {
    let mut options = vec![(String::new(), tr("Don't translate"))];
    options.extend(super::general::languages());
    let value = form.settings.text("dictation_translate_to");
    let control = form.select(
        "translate-dictation",
        index::title("translate-dictation"),
        &value,
        options,
        |code, cx| set("dictation_translate_to", code, cx),
    );
    form.row(
        "translate-dictation",
        Some(tr("Types each dictation in this language, whatever language you speak, such as speaking Portuguese and typing English. Your cleanup model translates it after cleanup; if it is slow or fails, your words are typed as you said them.")),
        control,
    )
}

/// Nothing when what is stored can't be read.
pub fn excluded(stored: &str) -> Option<[Vec<String>; 2]> {
    if stored.is_empty() {
        return Some(Default::default());
    }
    let stored: Value = serde_json::from_str(stored).ok()?;
    let list = |name: &str| -> Option<Vec<String>> {
        match &stored[name] {
            Value::Null => Some(Vec::new()),
            list => serde_json::from_value(list.clone()).ok(),
        }
    };
    stored.is_object().then_some(())?;
    Some([list("apps")?, list("websites")?])
}

/// A list of apps and websites to leave out, and what it says.
pub(in crate::views::settings::pages) struct LeftOut {
    pub key: &'static str,
    /// Where the links find it, and what its fields are called.
    pub row: &'static str,
    pub fields: [&'static str; 3],
    pub title: SharedString,
    pub about: SharedString,
    pub unreadable: SharedString,
    pub apps: SharedString,
    pub websites: SharedString,
}

impl LeftOut {
    pub fn draw(self, form: &mut Form) -> AnyElement {
        let key = self.key;
        let stored = excluded(&form.settings.text(key));
        let unreadable = stored.is_none();
        let [apps, websites] = stored.unwrap_or_default();
        let store = move |index: usize| {
            move |lines: Vec<String>, cx: &mut App| {
                let mut next = excluded(&chosen(cx).text(key)).unwrap_or_default();
                next[index] = lines;
                let [apps, websites] = next;
                let value = json!({ "apps": apps, "websites": websites });
                set(key, value.to_string(), cx);
            }
        };
        let title = div()
            .text_size(px(14.))
            .font_weight(MEDIUM)
            .mb_1()
            .child(self.title);
        let about = form.note(self.about);
        let [app_field, website_field, picks] = self.fields;
        let field = form.lines(
            app_field,
            &apps,
            FieldLook::new(self.apps.clone(), tr("One app name or bundle ID per line")),
            MOST_LINES,
            store(0),
        );
        let picker = open_apps(form, picks, move |app, cx| {
            let mut apps = excluded(&chosen(cx).text(key)).unwrap_or_default()[0].clone();
            if !apps.iter().any(|other| other.eq_ignore_ascii_case(app)) {
                apps.push(app.to_owned());
                store(0)(apps, cx);
            }
        });
        let field = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(field)
            .children(picker);
        let apps = form.labelled_field(self.apps, None, field);
        let field = form.lines(
            website_field,
            &websites,
            FieldLook::new(
                self.websites.clone(),
                tr("One domain per line, like bank.example"),
            ),
            MOST_LINES,
            store(1),
        );
        let websites = form.labelled_field(self.websites, None, field);
        let trouble = unreadable.then(|| {
            div()
                .text_color(theme(form.window).danger)
                .child(self.unreadable)
        });
        let view = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().child(title).child(about))
            .children(trouble)
            .child(apps)
            .child(websites);
        form.found(self.row, view)
    }
}

fn exclusions(form: &mut Form) -> AnyElement {
    let list = LeftOut {
        key: "dictation_context_exclusions",
        row: "dictation-exclusions",
        fields: ["excluded-apps", "excluded-websites", "excluded"],
        title: tr("Apps and websites dictation never reads"),
        about: tr(
            "Dictation reads the text around the cursor to fit what it types, and reads fields and windows for the options above. It never reads the apps and websites listed here.",
        ),
        unreadable: tr(
            "Your exclusions could not be read, so no window is read until you save them again.",
        ),
        apps: tr("Never read these apps"),
        websites: tr("Never read these websites"),
    };
    list.draw(form)
}

fn prompts(form: &mut Form) -> AnyElement {
    let of = Listed::Prompt;
    let list = form.settings.list(of.key());
    let stored = form.settings.text("dictation_cleanup_prompt");
    let mut options = vec![(String::new(), tr_in("cleanup prompt", "None"))];
    options.extend(
        list.iter()
            .filter_map(|item| Some((item["id"].as_str()?.to_owned(), of.name(item)))),
    );
    let value = if options.iter().any(|(id, _)| *id == stored) {
        stored
    } else {
        String::new()
    };
    let control = form.select(
        "cleanup-prompts",
        index::title("cleanup-prompts"),
        &value,
        options,
        |id, cx| set("dictation_cleanup_prompt", id, cx),
    );
    let row = form.row(
        "cleanup-prompts",
        Some(tr(
            "Your AI model rewrites each dictation as the active prompt says, in place of cleanup, even with Clean up with AI off. Switch prompts here, with a prompt's shortcut, even while you dictate, or give a mode its own. If the model is slow or fails, your words are typed as you said them.",
        )),
        control,
    );
    let mut rows = vec![row];
    rows.extend(items(form, of));
    if list.len() < MOST_LISTED {
        rows.push(add_prompt(form));
    }
    form.rows(rows)
}

fn add_prompt(form: &mut Form) -> AnyElement {
    let anchor = form
        .view
        .anchors
        .entry("add-prompt".into())
        .or_default()
        .clone();
    let templates = [
        (
            tr("Blank prompt"),
            SharedString::default(),
            SharedString::default(),
        ),
        (
            tr("Email"),
            tr("Email"),
            tr(
                "Write this as a clear, friendly email. Add a greeting and a sign-off if they are missing, keep every name, date and number, and don't add a subject line.",
            ),
        ),
        (
            tr("Summarize"),
            tr("Summarize"),
            tr(
                "Summarize this in a few short sentences, or as a short bulleted list when it covers several points. Keep names, numbers and decisions.",
            ),
        ),
        (
            tr("Prompt Engineer"),
            tr("Prompt Engineer"),
            tr(
                "Turn this into a short, clear prompt for a coding agent. State the task first, then the files, constraints and what done looks like. Keep file names, commands, code and error messages exactly as said, leave out filler, and write it as an instruction to the agent, not as a reply.",
            ),
        ),
    ];
    let view = form.cx.weak_entity();
    let items: Vec<_> = templates
        .into_iter()
        .map(|(label, name, prompt)| {
            let view = view.clone();
            MenuItem::choice(label, false, move |_, cx| {
                let item = json!({ "name": &*name, "prompt": &*prompt });
                let _ = view.update(cx, |view, cx| edit(view, Listed::Prompt, &item, cx));
            })
        })
        .collect();
    let overlays = form.view.overlays.clone();
    let button = text_button("add-prompt", tr("Add prompt"), form.window)
        .relative()
        .child(anchor.track())
        .on_click(move |_, window, cx| {
            let (items, at) = (items.clone(), anchor.below());
            overlays.update(cx, |overlays, cx| overlays.open_menu(items, at, window, cx));
        });
    div().flex().child(button).into_any_element()
}
