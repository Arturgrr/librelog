use gpui::{AnyElement, SharedString, div, prelude::*, px};
use serde_json::json;

use super::{MAC, MOST_LINES, Rows, apps, phrase, scripts::scripts, styles};
use crate::{
    i18n::tr,
    ui::{components::text_button, theme::MEDIUM},
    views::settings::{
        form::{FieldLook, Form, set},
        index,
        pages::notes::strings,
    },
};

const LONGEST_SIGNATURE: usize = 200;

pub fn text(form: &mut Form) -> Rows {
    let goes = destination(form);
    let sends = sending(form);
    let written = written(form);
    let scripts = scripts(form);
    vec![
        form.section(tr("Where it goes"), None, goes),
        form.section(tr("Sending"), None, sends),
        form.section(tr("How it is written"), None, written),
        form.rows(scripts),
    ]
}

fn destination(form: &mut Form) -> Rows {
    let stored = form.settings.text("dictation_output_mode");
    let mode = match &*stored {
        "copy" | "file" => stored,
        _ => "paste".into(),
    };
    let text = match &*mode {
        "file" => tr(
            "Each dictation is added to the end of a text file, with its time, and nothing is typed.",
        ),
        "copy" => tr(
            "Each dictation goes to the clipboard, and nothing is typed. Paste it where you want it.",
        ),
        _ => tr("Each dictation is inserted into the focused text field."),
    };
    let control = form.select(
        "dictation-output",
        index::title("dictation-output"),
        &mode,
        vec![
            ("paste".into(), tr("Paste")),
            ("copy".into(), tr("Copy only")),
            ("file".into(), tr("Add to a file")),
        ],
        |value, cx| set("dictation_output_mode", value, cx),
    );
    let mut rows = vec![form.row("dictation-output", Some(text), control)];
    if mode == "file" {
        rows.push(output_file(form));
    }
    if mode == "paste" {
        rows.push(form.toggle(
            "return-to-app",
            "dictation_return_to_app",
            Some(tr("If you move to another app before the text is ready, Librelog switches back before inserting. When it can't, the text goes where the focus is.")),
        ));
    }
    rows.extend(insertion(form));
    rows.push(form.switch(
        "signature",
        tr("Add a signature"),
        "dictation_signature",
        Some(tr("Adds a line at the end of each dictation, such as \"— sent by voice\". Edits of selected text don't get it.")),
    ));
    if form.settings.is_on("dictation_signature") {
        let value = form.settings.text("dictation_signature_text");
        let label = tr("Your signature");
        let look = FieldLook::new(label.clone(), tr("— sent by voice")).at_most(LONGEST_SIGNATURE);
        let field = form.text("signature-text", &value, look, |text, cx| {
            set("dictation_signature_text", text.trim(), cx);
            Ok(())
        });
        let field = form.labelled_field(label, None, field);
        rows.push(form.under(field));
    }
    rows.push(form.switch(
        "clipboard-by-voice",
        tr("Paste the clipboard by voice"),
        "dictation_clipboard_phrase",
        Some(tr("Say \"paste clipboard\" (\"colar área de transferência\" in Portuguese) in a dictation to put the text you copied there.")),
    ));
    if form.settings.is_on("dictation_clipboard_phrase") {
        rows.push(phrase(
            form,
            "dictation_clipboard_phrase_text",
            tr("Your clipboard phrase"),
            tr("Leave it empty to use \"paste clipboard\" and, in Portuguese, \"colar área de transferência\". Your own phrase replaces them."),
            tr("paste clipboard"),
        ));
    }
    rows.push(form.toggle(
        "add-copied-text",
        "dictation_add_copied_text",
        Some(tr("Text you copy while a dictation records, like a link or a quote, is added after your words. Off by default; what was on the clipboard before you started is never added.")),
    ));
    rows.push(form.toggle(
        "keep-last-on-clipboard",
        "dictation_keep_on_clipboard",
        Some(if MAC {
            tr("Paste it anywhere with ⌘V, without a shortcut. It replaces what was on the clipboard.")
        } else {
            tr("Paste it anywhere with Ctrl+V, without a shortcut. It replaces what was on the clipboard.")
        }),
    ));
    rows
}

fn output_file(form: &mut Form) -> AnyElement {
    let path = form.settings.text("dictation_output_file");
    let text = if path.is_empty() {
        tr("Choose a file. Until then, dictations are copied.")
    } else {
        path.clone().into()
    };
    let control = text_button("choose-output-file", tr("Choose file…"), form.window).on_click(
        move |_, _, cx| {
            let stored = std::path::Path::new(&path);
            let folder = stored
                .parent()
                .filter(|folder| folder.is_absolute())
                .map(std::path::Path::to_path_buf)
                .or_else(dirs::document_dir)
                .or_else(dirs::home_dir)
                .unwrap_or_default();
            let name = stored
                .file_name()
                .map_or("dictations.md".into(), |name| name.to_string_lossy());
            let picked = cx.prompt_for_new_path(&folder, Some(&name));
            cx.spawn(async move |cx| {
                if let Ok(Ok(Some(path))) = picked.await {
                    let path = path.display().to_string();
                    cx.update(|cx| set("dictation_output_file", path, cx));
                }
            })
            .detach();
        },
    );
    form.named_row("dictation-output-file", tr("File"), Some(text), control)
}

fn where_to() -> Vec<(&'static str, SharedString)> {
    vec![
        ("off", tr("Off")),
        ("all", tr("In every app")),
        ("apps", tr("Only in these apps")),
    ]
}

fn app_example() -> SharedString {
    if MAC {
        tr("One app name or bundle ID per line")
    } else {
        tr("One app or program name per line, like Slack or code")
    }
}

fn insertion(form: &mut Form) -> Rows {
    let mut methods = vec![
        ("auto".to_owned(), tr("Automatic")),
        (
            "controlV".to_owned(),
            if MAC {
                tr("Clipboard and Command+V")
            } else {
                tr("Clipboard and Control+V")
            },
        ),
    ];
    if !MAC {
        methods.push(("controlShiftV".into(), tr("Clipboard and Control+Shift+V")));
        methods.push(("shiftInsert".into(), tr("Clipboard and Shift+Insert")));
    }
    methods.push(("type".into(), tr("Typing the text")));
    methods.push(("keys".into(), tr("Typing keys (remote desktop)")));
    let stored = form.settings.text("dictation_insert_method");
    let method = if methods.iter().any(|(method, _)| *method == stored) {
        stored
    } else {
        "auto".into()
    };
    let text = match &*method {
        "keys" => tr(
            "Presses the keys of your keyboard layout one by one, for remote desktops and virtual machines that pass on keys but not typed text.",
        ),
        "type" => tr("Types the text without using the clipboard. Slower for long dictations."),
        "auto" => tr(
            "Each app gets text the way it takes it best. Choose another way if an app or terminal doesn't take your dictations.",
        ),
        _ => tr(
            "Puts the dictation on the clipboard and presses these keys in every app, then puts back what was on the clipboard.",
        ),
    };
    let control = form.select(
        "insert-method",
        index::title("insert-method"),
        &method,
        methods,
        |value, cx| set("dictation_insert_method", value, cx),
    );
    let mut rows = vec![form.row("insert-method", Some(text), control)];
    if method == "auto" {
        rows.push(form.toggle(
            "type-in-terminals",
            "dictation_type_in_terminals",
            Some(tr("Types long dictations into terminals a little at a time instead of pasting them, so coding agents such as Claude Code and Codex show your words instead of a pasted-text placeholder. A dictation with line breaks is still pasted, unless new lines are Shift+Enter in that terminal.")),
        ));
    }
    rows.push(form.toggle(
        "copy-without-field",
        "dictation_copy_without_field",
        Some(tr("When you finish without a text field selected, puts the dictation on the clipboard and says so beside the indicator. If Librelog can't tell, it inserts the text as usual.")),
    ));
    rows.push(form.choice(
        "shift-enter",
        "dictation_shift_enter",
        Some(tr("Presses Shift+Enter for each line break, so a chat or coding agent doesn't send your message halfway through.")),
        where_to(),
    ));
    if form.settings.text("dictation_shift_enter") == "apps" {
        rows.push(apps(
            form,
            "dictation_shift_enter_apps",
            tr("Shift+Enter in these apps"),
            app_example(),
            Some(tr("Line breaks stay as they are until you list an app.")),
        ));
    }
    rows
}

fn sending(form: &mut Form) -> Rows {
    let mut rows = vec![form.choice(
        "send-after-pasting",
        "dictation_send_after_paste",
        Some(tr("Presses Return after your dictation is inserted, so chats and coding agents send it. Only when the whole dictation went into the field that still has focus; never in password fields or after editing a selection by voice.")),
        where_to(),
    )];
    let sends = form.settings.text("dictation_send_after_paste");
    if sends == "all" || sends == "apps" {
        rows.push(form.choice(
            "send-key",
            "dictation_send_key",
            Some(tr(
                "Some apps add a new line on Return and send with a modifier instead.",
            )),
            vec![
                ("return", tr("Return")),
                (
                    "modifiedReturn",
                    if MAC {
                        tr("Command-Return")
                    } else {
                        tr("Ctrl+Enter")
                    },
                ),
            ],
        ));
    }
    if sends == "apps" {
        rows.push(apps(
            form,
            "dictation_send_after_paste_apps",
            tr("Send in these apps"),
            app_example(),
            Some(tr("Nothing is sent until you list an app.")),
        ));
    }
    rows.push(form.toggle(
        "send-by-voice",
        "dictation_send_phrase",
        Some(tr("End a dictation with \"send it\" (\"pode enviar\" in Portuguese) to press Return once it is typed, so a chat sends it. The phrase isn't typed, and Librelog waits 2 seconds first: press Escape to cancel sending.")),
    ));
    if form.settings.is_on("dictation_send_phrase") {
        rows.push(phrase(
            form,
            "dictation_send_phrase_text",
            tr("Your send phrase"),
            tr("Leave it empty to use \"send it\" or \"send message\" and, in Portuguese, \"pode enviar\" or \"enviar mensagem\". Your own phrase replaces them."),
            tr("send it"),
        ));
    }
    rows
}

fn written(form: &mut Form) -> Rows {
    let title = div()
        .text_size(px(14.))
        .font_weight(MEDIUM)
        .child(tr("Spoken commands"));
    let about = form.note(tr("Applied instantly on this computer, without AI, when you dictate in English or Portuguese."));
    let mut rows = vec![
        div().child(title).child(about).into_any_element(),
        form.toggle(
            "remove-hesitations",
            "dictation_remove_fillers",
            Some(tr("Drops sounds like \"um\", \"uh\", \"éé\", \"hã\", \"eh\", \"euh\", \"äh\" and \"ehm\" in English, Portuguese, Spanish, French, German and Italian, and writes a word you repeat three times in a row (\"I I I think\") once. Real words, such as \"é\" in \"ele é bom\", are kept.")),
        ),
    ];
    if form.settings.is_on("dictation_remove_fillers") {
        rows.push(word_list(
            form,
            "dictation_filler_words",
            tr("Also remove"),
            tr("Your own hesitations, words or phrases, one per line, removed in any language and in any case, such as \"tipo\" or \"you know\"."),
            tr("One word or phrase per line"),
        ));
    }
    let spoken: [(&'static str, &'static str, SharedString); 6] = [
        (
            "spoken-formatting",
            "dictation_spoken_formatting",
            tr(
                "Say \"new line\", \"new paragraph\", \"open quote\" … \"close quote\" or \"open parenthesis\" … \"close parenthesis\" (\"nova linha\", \"novo parágrafo\", \"abre aspas\" … \"fecha aspas\", \"abre parênteses\" … \"fecha parênteses\") to type them.",
            ),
        ),
        (
            "spoken-symbols",
            "dictation_spoken_symbols",
            tr(
                "Say \"at sign\" or \"arroba\" for @, \"hashtag\" for #, \"underline\" in Portuguese for _, and \"dot com\" or \"ponto com\" for .com, joined to the words next to them.",
            ),
        ),
        (
            "spoken-emoji",
            "dictation_spoken_emoji",
            tr(
                "Say an emoji's name with the word \"emoji\", such as \"thumbs up emoji\" or \"emoji de joinha\", to type 👍. Hearts, fire, rockets, laughing, eyes and about 40 more.",
            ),
        ),
        (
            "spoken-acronyms",
            "dictation_spoken_acronyms",
            tr(
                "Three or more letters spelled one by one, such as \"A P I\", are written as the acronym: API. Works in any language.",
            ),
        ),
        (
            "spoken-disfluencies",
            "dictation_spoken_disfluencies",
            tr(
                "Experimental. Drops repeated words (\"I I think\"), words cut off and restarted, and what you correct out loud (\"at 3, no, at 4\" becomes \"at 4\"), in English and Portuguese, without AI. It only removes words you said, and leaves anything it isn't sure about, such as names, numbers and \"that that\".",
            ),
        ),
        (
            "symbols-after-a-word",
            "dictation_symbol_trigger",
            tr(
                "Say \"symbol\" (\"símbolo\" in Portuguese) and then a symbol's name to type it, such as \"symbol comma\", \"symbol colon\", \"symbol open bracket\" or \"símbolo ponto e vírgula\": over 50 punctuation marks and symbols, joined to the words next to them. Without the trigger word, the names stay words.",
            ),
        ),
    ];
    for (id, key, text) in spoken {
        rows.push(form.toggle(id, key, Some(text)));
    }
    if form.settings.is_on("dictation_symbol_trigger") {
        let value = form.settings.text("dictation_symbol_trigger_word");
        let look = FieldLook::new(tr("Trigger word"), tr("symbol"));
        let field = form.text("trigger-word", &value, look, |text, cx| {
            set("dictation_symbol_trigger_word", text.trim(), cx);
            Ok(())
        });
        let hint =
            tr("Leave it empty to use \"symbol\" and \"símbolo\". Your own word replaces them.");
        let field = form.labelled_field(tr("Trigger word"), Some(hint), field);
        rows.push(form.under(field));
        rows.push(word_list(
            form,
            "dictation_custom_symbols",
            tr("Your own symbols"),
            tr("One per line, what you say after the trigger word, then \"=\", then what is typed: \"smiley = :)\" or \"arrow = =>\". Yours win over the built-in names."),
            tr("smiley = :)"),
        ));
    }
    rows.push(form.toggle(
        "paragraphs",
        "dictation_paragraphs",
        Some(tr("Breaks a long dictation into paragraphs at the end of a sentence, about every 45 words. A field of one line gets it on one line.")),
    ));
    rows.push(form.toggle(
        "learn-punctuation",
        "dictation_learn_punctuation",
        Some(tr("When you fix only the punctuation of a dictation, such as taking off the last period or adding a comma after a word, Librelog notices it. After the same fix three times, it punctuates that way for you. Fixing it back once forgets it. Works where Librelog can read the field.")),
    ));
    if !form
        .settings
        .text("dictation_punctuation_habits")
        .is_empty()
    {
        let forget = text_button(
            "forget-punctuation",
            tr("Forget learned punctuation"),
            form.window,
        )
        .on_click(|_, _, cx| set("dictation_punctuation_habits", "", cx));
        let forget = div().flex().child(forget).into_any_element();
        rows.push(form.under(forget));
    }
    rows.push(form.toggle(
        "code-commands",
        "dictation_code_commands",
        Some(tr("In code editors and terminals, a dictation that starts with \"slash\" and a word types a command, such as \"slash compact\" for /compact, and \"at\" before a file name with a known extension types a mention, such as \"at main dot rs\" for @main.rs. A mode can turn this on or off in its apps.")),
    ));
    rows.push(form.choice(
        "writing-style",
        "dictation_style",
        Some(tr("How each dictation is written, after any AI cleanup or rewrite. Literal keeps your words as they are. Polished capitalizes sentences, ends them with a period and writes out \"gonna\" or \"pra\". Casual starts sentences in lowercase and drops the last period of a short message. Notes writes short lines, and a list when you say several sentences. Polished, Casual and Notes also drop hesitations. Rules for English or Portuguese apply only when you dictate in just one of them.")),
        styles().into(),
    ));
    rows.push(form.choice(
        "chinese-script",
        "dictation_chinese_script",
        Some(tr("Writes Chinese in Simplified or Traditional characters, whichever your speech model heard. Each character is converted on its own, so a rare word may need a fix.")),
        vec![
            ("off", tr("As heard")),
            ("simplified", tr("Simplified")),
            ("traditional", tr("Traditional")),
        ],
    ));
    rows.push(form.toggle(
        "chinese-spacing",
        "dictation_chinese_spacing",
        Some(tr("Puts a space between Chinese and the English words or numbers you say in the same sentence, as in \"我用 Python 写\".")),
    ));
    rows
}

/// Words of the person, one on each line.
fn word_list(
    form: &mut Form,
    key: &'static str,
    label: SharedString,
    hint: SharedString,
    example: SharedString,
) -> AnyElement {
    let listed = strings(form, key);
    let field = form.lines(
        key,
        &listed,
        FieldLook::new(label.clone(), example),
        MOST_LINES,
        move |words, cx| set(key, json!(words).to_string(), cx),
    );
    let field = form.labelled_field(label, Some(hint), field);
    form.under(field)
}
