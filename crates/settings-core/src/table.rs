use crate::definition::{DefaultValue, Definition, Kind};

const fn define(
    key: &'static str,
    path: [&'static str; 2],
    kind: Kind,
    default: Option<DefaultValue>,
) -> Definition {
    Definition {
        key,
        path,
        kind,
        default,
        is_list: false,
        is_synced: false,
    }
}

const fn boolean(key: &'static str, path: [&'static str; 2], default: bool) -> Definition {
    define(
        key,
        path,
        Kind::Boolean,
        Some(DefaultValue::Boolean(default)),
    )
}

const fn number(key: &'static str, path: [&'static str; 2], default: f64) -> Definition {
    define(key, path, Kind::Number, Some(DefaultValue::Number(default)))
}

const fn text(key: &'static str, path: [&'static str; 2], default: &'static str) -> Definition {
    define(key, path, Kind::String, Some(DefaultValue::Text(default)))
}

const fn per_system(
    key: &'static str,
    path: [&'static str; 2],
    default: DefaultValue,
) -> Definition {
    define(key, path, Kind::String, Some(default))
}

/// Text without a default: the app decides what an unset one means.
const fn unset(key: &'static str, path: [&'static str; 2]) -> Definition {
    define(key, path, Kind::String, None)
}

/// Text that holds a JSON array.
const fn list(key: &'static str, path: [&'static str; 2], default: &'static str) -> Definition {
    text(key, path, default).list()
}

impl Definition {
    const fn list(mut self) -> Self {
        self.is_list = true;
        self
    }

    const fn synced(mut self) -> Self {
        self.is_synced = true;
        self
    }
}

// Double-tapping one modifier key needs the native macOS event tap.
const DICTATION_SHORTCUT: DefaultValue = DefaultValue::PerSystem {
    macos: "DoubleTap+AltLeft",
    windows: "Control+Alt+Space",
    other: "Control+Alt+Space",
};

const DICTATION_SHORTCUTS: DefaultValue = DefaultValue::PerSystem {
    macos: r#"["DoubleTap+AltLeft"]"#,
    windows: r#"["Control+Alt+Space"]"#,
    other: r#"["Control+Alt+Space"]"#,
};

// Windows reports AltGr as Control + Alt, so Control + Alt + V would take
// AltGr + V, which types "@" on some layouts.
const PASTE_LAST_SHORTCUT: DefaultValue = DefaultValue::PerSystem {
    macos: "Alt+Shift+KeyV",
    windows: "Control+Alt+Shift+KeyV",
    other: "Control+Alt+KeyV",
};

const COMMAND_PALETTE_SHORTCUT: DefaultValue = DefaultValue::PerSystem {
    macos: "Shift+Super+KeyK",
    windows: "Control+Shift+KeyK",
    other: "Control+Shift+KeyK",
};

/// Adding a setting means adding it here and running
/// `UPDATE_SETTINGS=1 cargo test -p settings-core`.
pub static DEFINITIONS: &[Definition] = &[
    boolean(
        "intelligence_disabled",
        ["ai", "intelligence_disabled"],
        false,
    ),
    boolean(
        "dictation_live_preview",
        ["dictation", "live_preview"],
        false,
    ),
    // Labs, Linux: the live preview's words shown in the field as spoken.
    boolean("dictation_live_typing", ["dictation", "live_typing"], false),
    // Labs, macOS: the live preview's words typed into Google Docs, Sheets and
    // Slides as spoken.
    boolean(
        "dictation_live_typing_canvas",
        ["dictation", "live_typing_canvas"],
        false,
    ),
    boolean(
        "dictation_faster_live_text",
        ["dictation", "faster_live_text"],
        false,
    ),
    boolean("dictation_enabled", ["dictation", "enabled"], false),
    // The first dictation shortcut, kept for builds that read a single one and
    // for migrating to `dictation_shortcuts`.
    per_system(
        "dictation_shortcut",
        ["dictation", "shortcut"],
        DICTATION_SHORTCUT,
    ),
    // How often the indicator said that a shortcut must be held, after a tap
    // too short to say anything; it stops after a few times.
    number(
        "dictation_hold_hints_shown",
        ["dictation", "hold_hints_shown"],
        0.0,
    ),
    per_system(
        "dictation_shortcuts",
        ["dictation", "shortcuts"],
        DICTATION_SHORTCUTS,
    )
    .list(),
    // Keeps the microphone open between dictations for a pre-roll; off by
    // default, since the system's microphone indicator then stays on.
    boolean(
        "dictation_warm_microphone",
        ["dictation", "warm_microphone"],
        false,
    ),
    // Seconds the microphone stays open after each dictation so the next one
    // starts at once; 0 closes it as the dictation ends.
    number(
        "dictation_keep_microphone_open_seconds",
        ["dictation", "keep_microphone_open_seconds"],
        0.0,
    ),
    // macOS: records dictation through Apple's voice processing, which offers
    // Voice Isolation in Control Center's Mic Mode.
    boolean(
        "dictation_voice_isolation",
        ["dictation", "voice_isolation"],
        false,
    ),
    // Linux and Windows: cuts background noise from dictations as they record.
    boolean(
        "dictation_noise_reduction",
        ["dictation", "noise_reduction"],
        false,
    ),
    // Leaves other people's voices out of dictations, by the enrolled voiceprint.
    boolean(
        "dictation_own_voice_only",
        ["dictation", "own_voice_only"],
        false,
    ),
    // On by default, as meetings always do: a Bluetooth headset's microphone
    // drops what it plays to call quality.
    boolean(
        "dictation_avoid_bluetooth_microphone",
        ["dictation", "avoid_bluetooth_microphone"],
        true,
    ),
    // The microphone dictation records from while a laptop's lid is closed;
    // "" keeps the usual one.
    text(
        "dictation_clamshell_microphone",
        ["dictation", "clamshell_microphone"],
        "",
    ),
    // Before shortcut modes, whether every shortcut toggled. Still the mode of
    // a shortcut with none stored, and kept to the first one's for older builds.
    boolean("dictation_hands_free", ["dictation", "hands_free"], true),
    // Saying the stop phrase ("stop dictation", "parar ditado") at the end of a
    // hands-free dictation finishes it; needs a live transcript.
    boolean("dictation_stop_phrase", ["dictation", "stop_phrase"], false),
    // Empty uses the phrases of the languages dictated in.
    text(
        "dictation_stop_phrase_text",
        ["dictation", "stop_phrase_text"],
        "",
    ),
    // Listens all the time for a phrase that starts a dictation and, during one,
    // for the stop phrase, with a small local model.
    boolean("dictation_wake_word", ["dictation", "wake_word"], false),
    // Empty uses the phrases of the languages dictated in.
    text("dictation_wake_phrase", ["dictation", "wake_phrase"], ""),
    text(
        "dictation_wake_model",
        ["dictation", "wake_model"],
        "gguf-whisper-base",
    ),
    // JSON `ShortcutMode[]`, one per `dictation_shortcuts` entry by position.
    list(
        "dictation_shortcut_modes",
        ["dictation", "shortcut_modes"],
        "[]",
    ),
    // Cancels a dictation recording hands-free; taken from other apps only
    // while one does.
    text(
        "dictation_cancel_shortcut",
        ["dictation", "cancel_shortcut"],
        "Escape",
    ),
    // Dictates and types the transcript as heard; empty leaves it unbound. It
    // triggers as the first dictation shortcut does.
    text("dictation_raw_shortcut", ["dictation", "raw_shortcut"], ""),
    // Dictates with AI cleanup even while "Clean up with AI" is off; empty
    // leaves it unbound. It triggers as the first dictation shortcut does.
    text(
        "dictation_cleanup_shortcut",
        ["dictation", "cleanup_shortcut"],
        "",
    ),
    // Dictates into a new note instead of the app in front; empty leaves it
    // unbound. It triggers as the first dictation shortcut does.
    text(
        "dictation_memo_shortcut",
        ["dictation", "memo_shortcut"],
        "",
    ),
    // Pastes the last dictation as it was heard, before cleanup; empty leaves
    // it unbound.
    text(
        "dictation_paste_raw_shortcut",
        ["dictation", "paste_raw_shortcut"],
        "",
    ),
    // Takes the last dictation back out of the field, only while it still sits
    // right before the cursor.
    text(
        "dictation_undo_shortcut",
        ["dictation", "undo_shortcut"],
        "",
    ),
    // Holding this key mutes a dictation without ending it; taken from other
    // apps only while one records.
    boolean(
        "dictation_mute_enabled",
        ["dictation", "mute_enabled"],
        true,
    ),
    text(
        "dictation_mute_shortcut",
        ["dictation", "mute_shortcut"],
        "Space",
    ),
    // The language dictation was switched to from a suggestion; empty uses the
    // spoken languages. A dictation preset's language wins over it.
    text("dictation_language", ["dictation", "language"], ""),
    // Offers to switch when a dictation sounds like another of your languages.
    boolean(
        "dictation_language_suggestions",
        ["dictation", "language_suggestions"],
        true,
    ),
    // JSON string[] of languages whose suggestion was dismissed.
    text(
        "dictation_language_dismissed",
        ["dictation", "language_dismissed"],
        "[]",
    ),
    // Processes the last dictation's words again with the current settings and
    // types the result; empty leaves it unbound.
    text(
        "dictation_repeat_shortcut",
        ["dictation", "repeat_shortcut"],
        "",
    ),
    // Seconds of quiet after speech that end a hands-free dictation; 0 never.
    number(
        "dictation_silence_stop_seconds",
        ["dictation", "silence_stop_seconds"],
        0.0,
    ),
    // Saying the send phrase ("send it", "pode enviar") at the end of a
    // dictation presses Return once it is in, after a wait Escape cancels.
    boolean("dictation_send_phrase", ["dictation", "send_phrase"], false),
    // Empty uses the phrases of the languages dictated in.
    text(
        "dictation_send_phrase_text",
        ["dictation", "send_phrase_text"],
        "",
    ),
    // "Hey <name>, …" at the start of a dictation is an instruction for the AI
    // model; empty turns it off.
    text(
        "dictation_assistant_name",
        ["dictation", "assistant_name"],
        "",
    ),
    // Answers "Hey <name>, …" questions in a floating panel instead of typing
    // the answer. Experimental, so off until turned on.
    boolean(
        "dictation_answer_panel",
        ["dictation", "answer_panel"],
        false,
    ),
    // Shows a voice edit as a draft in a floating panel, changed by more
    // instructions and typed over the selection only once confirmed.
    // Experimental, so off until turned on.
    boolean(
        "dictation_voice_edit_preview",
        ["dictation", "voice_edit_preview"],
        false,
    ),
    // Language code each dictation is translated into before it is typed;
    // empty types it in the language it was spoken in.
    text("dictation_translate_to", ["dictation", "translate_to"], ""),
    // Opens the floating scratchpad from any app; empty leaves it unbound.
    text(
        "dictation_scratchpad_shortcut",
        ["dictation", "scratchpad_shortcut"],
        "",
    ),
    // The scratchpad's tabs, as JSON: [{ id, title, text }].
    text("scratchpad_tabs", ["scratchpad", "tabs"], ""),
    boolean("dictation_sounds", ["dictation", "sounds"], true),
    // Speech detector tuning: how sure it must be that audio is speech (0.1-0.9)
    // and how long a silence ends speech, in milliseconds.
    number(
        "dictation_vad_threshold",
        ["dictation", "vad_threshold"],
        0.5,
    ),
    number(
        "dictation_vad_min_silence_ms",
        ["dictation", "vad_min_silence_ms"],
        600.0,
    ),
    text("dictation_sound_output", ["dictation", "sound_output"], ""),
    text(
        "dictation_custom_sounds",
        ["dictation", "custom_sounds"],
        "{}",
    ),
    // A `SoundSet` of the sfx plugin; see `normalizeSoundSet`.
    text(
        "dictation_sound_set",
        ["dictation", "sound_set"],
        "librelog",
    ),
    // Percent of each sound's own level.
    number(
        "dictation_sound_volume",
        ["dictation", "sound_volume"],
        100.0,
    ),
    boolean(
        "dictation_paste_last_enabled",
        ["dictation", "paste_last_enabled"],
        true,
    ),
    per_system(
        "dictation_paste_last_shortcut",
        ["dictation", "paste_last_shortcut"],
        PASTE_LAST_SHORTCUT,
    ),
    // JSON `[{ id, language, provider, model }]`: what the preset shortcut and
    // the tray menu switch dictation between.
    text("dictation_presets", ["dictation", "presets"], "[]"),
    // No default: no key combination is free in every app and layout.
    text(
        "dictation_preset_shortcut",
        ["dictation", "preset_shortcut"],
        "",
    ),
    // The id of the preset last switched to; it counts while its model is the
    // current one.
    text(
        "dictation_preset_active",
        ["dictation", "preset_active"],
        "",
    ),
    boolean(
        "dictation_preset_keyboard_switch",
        ["dictation", "preset_keyboard_switch"],
        false,
    ),
    // JSON `{ [keyboard layout id]: preset id }`.
    text(
        "dictation_preset_keyboard_layouts",
        ["dictation", "preset_keyboard_layouts"],
        "{}",
    ),
    boolean(
        "dictation_add_copied_text",
        ["dictation", "add_copied_text"],
        false,
    ),
    boolean(
        "dictation_keep_on_clipboard",
        ["dictation", "keep_on_clipboard"],
        false,
    ),
    // "paste" | "copy" | "file": "copy" leaves each dictation on the clipboard
    // instead of inserting it, "file" adds it to `dictation_output_file`.
    text(
        "dictation_output_mode",
        ["dictation", "output_mode"],
        "paste",
    ),
    text("dictation_output_file", ["dictation", "output_file"], ""),
    // One line appended at the end of each dictation, not of voice edits.
    boolean("dictation_signature", ["dictation", "signature"], false),
    text(
        "dictation_signature_text",
        ["dictation", "signature_text"],
        "",
    ),
    // A spoken phrase ("paste clipboard", "colar área de transferência") becomes
    // the clipboard's text where it was said.
    boolean(
        "dictation_clipboard_phrase",
        ["dictation", "clipboard_phrase"],
        false,
    ),
    // Empty uses the phrases of the languages dictated in.
    text(
        "dictation_clipboard_phrase_text",
        ["dictation", "clipboard_phrase_text"],
        "",
    ),
    // Cleans up the text selected in the focused app as a dictation would be;
    // no default, so it is off until a shortcut is chosen.
    text(
        "dictation_typed_text_shortcut",
        ["dictation", "typed_text_shortcut"],
        "",
    ),
    // Brings the app a dictation started in back to the front before inserting
    // when another app is in front by then; it changes nothing otherwise.
    boolean(
        "dictation_return_to_app",
        ["dictation", "return_to_app"],
        true,
    ),
    text(
        "dictation_audio_behavior",
        ["dictation", "audio_behavior"],
        "nothing",
    ),
    // Percent of the output volume when dictation starts.
    number(
        "dictation_audio_duck_volume",
        ["dictation", "audio_duck_volume"],
        20.0,
    ),
    boolean(
        "dictation_audio_pause_browser",
        ["dictation", "audio_pause_browser"],
        false,
    ),
    // Off by default, as before it existed: some outputs can't be told apart,
    // and one taken for headphones would leave other audio playing.
    boolean(
        "dictation_audio_speakers_only",
        ["dictation", "audio_speakers_only"],
        false,
    ),
    // "top" | "bottom" | "hidden" | "notch" (macOS); see
    // `normalizeHudPosition`.
    text(
        "dictation_hud_position",
        ["dictation", "hud_position"],
        "top",
    ),
    // Off by default: the HUD stays at its position's edge.
    boolean(
        "dictation_hud_follow_pointer",
        ["dictation", "hud_follow_pointer"],
        false,
    ),
    // Points between the HUD and the Dock or taskbar at the bottom position.
    number(
        "dictation_hud_bottom_gap",
        ["dictation", "hud_bottom_gap"],
        24.0,
    ),
    // The indicator's look: percent of its size and opacity, the scope's colour
    // ("" for the system's) and stillness whatever the system says.
    number("dictation_hud_scale", ["dictation", "hud_scale"], 100.0),
    number("dictation_hud_opacity", ["dictation", "hud_opacity"], 100.0),
    text("dictation_hud_color", ["dictation", "hud_color"], ""),
    boolean(
        "dictation_hud_reduce_motion",
        ["dictation", "hud_reduce_motion"],
        false,
    ),
    // At most this many unpinned dictations stay in History; 0 keeps any number.
    number(
        "dictation_history_max_count",
        ["dictation", "history_max_count"],
        0.0,
    ),
    text(
        "dictation_history_retention",
        ["dictation", "history_retention"],
        "week",
    ),
    // How long kept audio stays, apart from the text: "history" follows the
    // history's retention.
    text(
        "dictation_audio_retention",
        ["dictation", "audio_retention"],
        "history",
    ),
    // The most kept audio in GB, the oldest going first; 0 for no limit.
    number("dictation_audio_max_gb", ["dictation", "audio_max_gb"], 0.0),
    boolean(
        "dictation_history_keep_audio",
        ["dictation", "history_keep_audio"],
        false,
    ),
    // A cancelled dictation is kept in the history with its audio, as one that
    // could not be transcribed is, so it can be transcribed later.
    boolean(
        "dictation_history_keep_cancelled",
        ["dictation", "history_keep_cancelled"],
        false,
    ),
    // Cleans up a finished dictation with the selected language model.
    boolean("dictation_cleanup", ["dictation", "cleanup"], false),
    // The person's own rules for cleanup and edits, after the built-in ones;
    // empty keeps only the built-in ones.
    text(
        "dictation_cleanup_instructions",
        ["dictation", "cleanup_instructions"],
        "",
    ),
    // JSON `[{ id, name, prompt, shortcut }]`: named prompts a dictation can be
    // rewritten with in place of cleanup; see `parseCleanupPrompts`.
    text(
        "dictation_cleanup_prompts",
        ["dictation", "cleanup_prompts"],
        "[]",
    ),
    // The id of the prompt every dictation uses where no mode sets one; empty
    // for none, which cleans up as before.
    text(
        "dictation_cleanup_prompt",
        ["dictation", "cleanup_prompt"],
        "",
    ),
    // "slash compact" types "/compact" and "at main dot rs" types "@main.rs" in
    // code editors and terminals, and in modes that turn it on.
    boolean(
        "dictation_code_commands",
        ["dictation", "code_commands"],
        false,
    ),
    // A model just for cleanup; both empty uses the selected AI model.
    text(
        "dictation_cleanup_provider",
        ["dictation", "cleanup_provider"],
        "",
    ),
    text(
        "dictation_cleanup_model",
        ["dictation", "cleanup_model"],
        "",
    ),
    // Experimental multimodal mode: an audio model transcribes and cleans a
    // dictation in one call. Empty model leaves it off.
    text(
        "dictation_audio_model_provider",
        ["dictation", "audio_model_provider"],
        "",
    ),
    text("dictation_audio_model", ["dictation", "audio_model"], ""),
    // JSON DictationScript[] (`~/dictation/scripts`): the person's own TypeScript
    // over each dictation's text, in order. `approved` holds the hash of the
    // source allowed to use the network.
    text("dictation_scripts", ["dictation", "scripts"], "[]"),
    // Seconds cleanup waits for the model before typing the words as said.
    number(
        "dictation_cleanup_deadline_seconds",
        ["dictation", "cleanup_deadline_seconds"],
        6.0,
    ),
    // A spoken phrase ("rewrite this", "reescreva isto") makes the words after it
    // an instruction the AI model applies to the words before it.
    boolean(
        "dictation_voice_prompt",
        ["dictation", "voice_prompt"],
        false,
    ),
    // Empty uses the phrases of the languages dictated in.
    text(
        "dictation_voice_prompt_phrase",
        ["dictation", "voice_prompt_phrase"],
        "",
    ),
    // "literal" | "polished" | "casual" | "notes", applied without a model; see
    // `dictationStyle`.
    text("dictation_style", ["dictation", "style"], "literal"),
    // Words a minute Insights assumes you type, for dictation's time saved; see
    // `typingSpeed`.
    number("dictation_typing_wpm", ["dictation", "typing_wpm"], 40.0),
    // Rewrites plain dictation in plain, neutral wording with a model on this
    // computer, in place of cleanup.
    boolean(
        "dictation_neutral_voice",
        ["dictation", "neutral_voice"],
        false,
    ),
    // A dictation over selected text is an instruction to edit it.
    boolean("dictation_voice_edit", ["dictation", "voice_edit"], false),
    // Spoken commands applied without a model, in English and Portuguese:
    // hesitations dropped, spoken line breaks, quotes and parentheses, and spoken
    // symbols such as "at sign" or "arroba".
    boolean(
        "dictation_remove_fillers",
        ["dictation", "remove_fillers"],
        false,
    ),
    boolean(
        "dictation_spoken_formatting",
        ["dictation", "spoken_formatting"],
        false,
    ),
    boolean(
        "dictation_spoken_symbols",
        ["dictation", "spoken_symbols"],
        false,
    ),
    boolean(
        "dictation_spoken_emoji",
        ["dictation", "spoken_emoji"],
        false,
    ),
    boolean(
        "dictation_spoken_acronyms",
        ["dictation", "spoken_acronyms"],
        false,
    ),
    // Saying a mode's word first ("email, …") uses that mode for the dictation.
    boolean(
        "dictation_spoken_mode_switch",
        ["dictation", "spoken_mode_switch"],
        false,
    ),
    // A dictation that starts with the command word opens an app, scrolls or
    // goes back instead of being typed; "" for "command" and "comando".
    boolean(
        "dictation_voice_commands",
        ["dictation", "voice_commands"],
        false,
    ),
    text(
        "dictation_voice_command_word",
        ["dictation", "voice_command_word"],
        "",
    ),
    // Chinese in "simplified" or "traditional" characters; "off" as heard.
    text(
        "dictation_chinese_script",
        ["dictation", "chinese_script"],
        "off",
    ),
    // A space between Chinese and English words or numbers.
    boolean(
        "dictation_chinese_spacing",
        ["dictation", "chinese_spacing"],
        false,
    ),
    // Learns punctuation habits from the person's corrections; the habits
    // learned are kept as dictation-core counts them.
    boolean(
        "dictation_learn_punctuation",
        ["dictation", "learn_punctuation"],
        false,
    ),
    text(
        "dictation_punctuation_habits",
        ["dictation", "punctuation_habits"],
        "",
    ),
    boolean(
        "dictation_spoken_disfluencies",
        ["dictation", "spoken_disfluencies"],
        false,
    ),
    // JSON string[]: the person's own hesitations, words or phrases, dropped
    // with the built-in ones while `dictation_remove_fillers` is on.
    list(
        "dictation_filler_words",
        ["dictation", "filler_words"],
        "[]",
    ),
    // Symbols named after a trigger word ("symbol comma"); an empty word uses
    // "symbol" and "símbolo".
    boolean(
        "dictation_symbol_trigger",
        ["dictation", "symbol_trigger"],
        false,
    ),
    text(
        "dictation_symbol_trigger_word",
        ["dictation", "symbol_trigger_word"],
        "",
    ),
    // JSON string[] of "what you say = what is typed", said after the trigger.
    list(
        "dictation_custom_symbols",
        ["dictation", "custom_symbols"],
        "[]",
    ),
    // Breaks a long dictation into paragraphs.
    boolean("dictation_paragraphs", ["dictation", "paragraphs"], false),
    // Dictations with fewer words skip cleanup and Neutral voice; 0 never skips.
    number(
        "dictation_cleanup_skip_words",
        ["dictation", "cleanup_skip_words"],
        0.0,
    ),
    // Shows what cleanup and spoken commands changed after each dictation.
    boolean(
        "dictation_show_changes",
        ["dictation", "show_changes"],
        false,
    ),
    // More context for cleanup and rewrites: the clipboard, the selected text,
    // and the dictations of the last few minutes.
    boolean(
        "dictation_context_clipboard",
        ["dictation", "context_clipboard"],
        false,
    ),
    boolean(
        "dictation_context_selection",
        ["dictation", "context_selection"],
        false,
    ),
    boolean(
        "dictation_context_recent",
        ["dictation", "context_recent"],
        false,
    ),
    // Reads the window being dictated into, to spell its names and terms.
    boolean("dictation_context", ["dictation", "context"], false),
    // Names and terms from the window being dictated into, read under the same
    // rules as `dictation_context`, as speech-to-text vocabulary for that
    // dictation only.
    boolean(
        "dictation_screen_vocabulary",
        ["dictation", "screen_vocabulary"],
        false,
    ),
    // Reads the window's text from its picture, on this device, when
    // accessibility gives none; under the rules of the two above.
    boolean("dictation_context_ocr", ["dictation", "context_ocr"], false),
    // JSON `DictationMode[]` (see `~/dictation/modes`): processing chosen by
    // the app or website in focus. Empty keeps every dictation on the settings
    // above.
    text("dictation_modes", ["dictation", "modes"], "[]"),
    // JSON `ModeRestore`: the speech model to go back to once a dictation is
    // in an app without a mode, after a mode switched it.
    text("dictation_mode_restore", ["dictation", "mode_restore"], ""),
    // JSON `{ apps: string[], websites: string[] }` kept out of context; see
    // `useConfigValue`, which reads an unreadable value as null.
    text(
        "dictation_context_exclusions",
        ["dictation", "context_exclusions"],
        "",
    ),
    // Suggests how the text goes on in the field in front, in any app, with a
    // model on this computer.
    boolean(
        "autocomplete_enabled",
        ["dictation", "autocomplete_enabled"],
        false,
    ),
    // Takes the suggestion, and is taken from other apps only while one shows.
    text(
        "autocomplete_shortcut",
        ["dictation", "autocomplete_shortcut"],
        "Tab",
    ),
    // The built-in model used while the selected AI model isn't on this
    // computer; empty uses the first downloaded.
    text(
        "autocomplete_model",
        ["dictation", "autocomplete_model"],
        "",
    ),
    boolean(
        "autocomplete_window_text",
        ["dictation", "autocomplete_window_text"],
        false,
    ),
    // The key "Send after pasting" presses: "return", or "modifiedReturn" for
    // Command+Return on macOS and Control+Return elsewhere.
    text("dictation_send_key", ["dictation", "send_key"], "return"),
    // "off" | "all" | "apps": presses Return after a dictation is inserted, in
    // every app or only in `dictation_send_after_paste_apps`.
    text(
        "dictation_send_after_paste",
        ["dictation", "send_after_paste"],
        "off",
    ),
    // JSON string[] of app names or bundle ids.
    list(
        "dictation_send_after_paste_apps",
        ["dictation", "send_after_paste_apps"],
        "[]",
    ),
    // The native `InsertMethod`: "auto" | "controlV" | "controlShiftV" |
    // "shiftInsert" | "type" | "keys".
    text(
        "dictation_insert_method",
        ["dictation", "insert_method"],
        "auto",
    ),
    // "off" | "all" | "apps": a line break is pressed as Shift+Enter, in every
    // app or only in `dictation_shift_enter_apps`.
    text("dictation_shift_enter", ["dictation", "shift_enter"], "off"),
    // JSON string[] of app names or bundle ids.
    list(
        "dictation_shift_enter_apps",
        ["dictation", "shift_enter_apps"],
        "[]",
    ),
    // Types into terminals in short blocks instead of pasting, so coding agents
    // show the text instead of a "[Pasted text]" placeholder.
    boolean(
        "dictation_type_in_terminals",
        ["dictation", "type_in_terminals"],
        false,
    ),
    // Without a text field to receive it, a dictation is copied and the
    // indicator says so.
    boolean(
        "dictation_copy_without_field",
        ["dictation", "copy_without_field"],
        false,
    ),
    // JSON string[] of app names or bundle ids whose dictations are never saved
    // to the history.
    list(
        "dictation_history_excluded_apps",
        ["dictation", "history_excluded_apps"],
        "[]",
    ),
    // Learns which Dictionary terms are used and suggests new ones from
    // corrections.
    boolean("dictation_learning", ["dictation", "learning"], false),
    // Opaque blob owned by the dictation plugin's `record_dictation_terms`.
    text("dictation_term_weights", ["dictation", "term_weights"], ""),
    // JSON `{ terms: string[], dismissed: string[] }`: suggestions waiting for
    // review, and those already settled so they aren't offered again.
    text(
        "dictation_dictionary_suggestions",
        ["dictation", "dictionary_suggestions"],
        "",
    ),
    boolean("annotate_enabled", ["annotate", "enabled"], false),
    text(
        "annotate_shortcut",
        ["annotate", "shortcut"],
        "Alt+Shift+KeyS",
    ),
    text(
        "annotate_paste_shortcut",
        ["annotate", "paste_shortcut"],
        "Alt+Shift+KeyA",
    ),
    // Held only while an annotation records, so Shift alone is enough.
    text(
        "annotate_pen_shortcut",
        ["annotate", "pen_shortcut"],
        "Shift+KeyC",
    ),
    // "screen" | "area" | "window": what an annotation records; an area or a
    // window is picked on screen first.
    text("annotate_target", ["annotate", "target"], "screen"),
    boolean("annotate_clicks", ["annotate", "clicks"], true),
    // Control held alone points while an annotation records.
    boolean("annotate_pointing", ["annotate", "pointing"], true),
    // "#rrggbb"; blue is what clicks and pointing are shown in.
    text("annotate_ink_color", ["annotate", "ink_color"], "#ff3b30"),
    // "week" | "month" | "forever"; see `anlg_annotate_core::retention::Preset`.
    text("annotate_retention", ["annotate", "retention"], "week"),
    // Holds the last 15 seconds of the screen in memory, to save with
    // `replay_shortcut`. Off by default: it watches the screen all the time.
    boolean("replay_enabled", ["annotate", "replay_enabled"], false),
    text(
        "replay_shortcut",
        ["annotate", "replay_shortcut"],
        "Alt+Shift+KeyR",
    ),
    // Keeps pictures of the window in front and their text on this computer.
    // Off by default, for the same reason.
    boolean("screen_memory_enabled", ["screen_memory", "enabled"], false),
    text("screen_memory_shortcut", ["screen_memory", "shortcut"], ""),
    // JSON `{ apps: string[], websites: string[] }` the replay and the screen
    // memory leave out, besides `dictation_context_exclusions`.
    text(
        "screen_history_exclusions",
        ["screen_memory", "exclusions"],
        "",
    ),
    // Also browsers that don't tell which of their windows are private.
    boolean(
        "screen_memory_any_browser",
        ["screen_memory", "any_browser"],
        false,
    ),
    number(
        "screen_memory_keep_days",
        ["screen_memory", "keep_days"],
        14.0,
    ),
    number("screen_memory_max_mb", ["screen_memory", "max_mb"], 2048.0),
    // Writes a recap of yesterday by itself, with the model below; without one,
    // recaps are off.
    boolean(
        "screen_memory_daily_recap",
        ["screen_memory", "daily_recap"],
        false,
    ),
    text(
        "screen_memory_recap_provider",
        ["screen_memory", "recap_provider"],
        "",
    ),
    text(
        "screen_memory_recap_model",
        ["screen_memory", "recap_model"],
        "",
    ),
    boolean("capture_enabled", ["capture", "enabled"], false),
    text(
        "capture_shortcut_area",
        ["capture", "shortcut_area"],
        "Alt+Shift+Digit4",
    ),
    text(
        "capture_shortcut_fullscreen",
        ["capture", "shortcut_fullscreen"],
        "Alt+Shift+Digit3",
    ),
    text(
        "capture_shortcut_window",
        ["capture", "shortcut_window"],
        "",
    ),
    text(
        "capture_shortcut_record",
        ["capture", "shortcut_record"],
        "Alt+Shift+Digit5",
    ),
    text(
        "capture_shortcut_gif",
        ["capture", "shortcut_gif"],
        "Alt+Shift+Digit6",
    ),
    // Modifiers alone, held while recording the screen to draw on it.
    text(
        "capture_draw_shortcut",
        ["capture", "draw_shortcut"],
        "Shift",
    ),
    boolean(
        "capture_replace_system_shortcuts",
        ["capture", "replace_system_shortcuts"],
        false,
    ),
    // JSON of the area, fullscreen, record and gif shortcuts from before the
    // macOS ones replaced them; empty while they are not replaced.
    text(
        "capture_shortcuts_before_replace",
        ["capture", "shortcuts_before_replace"],
        "",
    ),
    boolean(
        "capture_copy_to_clipboard",
        ["capture", "copy_to_clipboard"],
        true,
    ),
    boolean(
        "capture_save_to_folder",
        ["capture", "save_to_folder"],
        true,
    ),
    // Empty is the user's Downloads.
    text("capture_folder", ["capture", "folder"], ""),
    boolean("capture_show_card", ["capture", "show_card"], true),
    boolean("capture_open_editor", ["capture", "open_editor"], false),
    boolean(
        "capture_close_after_copy",
        ["capture", "close_after_copy"],
        true,
    ),
    // "png" | "jpeg"
    text("capture_image_format", ["capture", "image_format"], "png"),
    boolean("capture_show_cursor", ["capture", "show_cursor"], false),
    number("capture_record_fps", ["capture", "record_fps"], 30.0),
    number("capture_record_scale", ["capture", "record_scale"], 1.0),
    number(
        "capture_record_max_height",
        ["capture", "record_max_height"],
        0.0,
    ),
    text("capture_record_codec", ["capture", "record_codec"], "h264"),
    boolean("capture_record_cursor", ["capture", "record_cursor"], true),
    boolean(
        "capture_record_microphone",
        ["capture", "record_microphone"],
        false,
    ),
    boolean(
        "capture_record_system_audio",
        ["capture", "record_system_audio"],
        false,
    ),
    number(
        "capture_record_countdown",
        ["capture", "record_countdown"],
        0.0,
    ),
    boolean("capture_record_camera", ["capture", "record_camera"], false),
    boolean("capture_record_keys", ["capture", "record_keys"], false),
    boolean("capture_adjust_area", ["capture", "adjust_area"], false),
    number("capture_gif_fps", ["capture", "gif_fps"], 15.0),
    number("capture_gif_max_width", ["capture", "gif_max_width"], 720.0),
    text("export_directory", ["general", "export_directory"], ""),
    text("export_format", ["general", "export_format"], "pdf"),
    boolean(
        "export_include_memo",
        ["general", "export_include_memo"],
        false,
    ),
    boolean(
        "export_include_summary",
        ["general", "export_include_summary"],
        true,
    ),
    boolean(
        "export_include_transcript",
        ["general", "export_include_transcript"],
        false,
    ),
    boolean("autostart", ["general", "autostart"], false),
    // Until turned off: no dictation history, no automatic meeting recording
    // or prompts, no Annotate, and dictation reads nothing around it.
    boolean("privacy_mode", ["general", "privacy_mode"], false),
    boolean("automatic_updates", ["general", "automatic_updates"], true),
    // Restarts into a downloaded update once nothing records, after a countdown.
    boolean("restart_to_update", ["general", "restart_to_update"], false),
    // The list of what is left to set up, closed on the home screen.
    boolean(
        "setup_checklist_hidden",
        ["general", "setup_checklist_hidden"],
        false,
    ),
    boolean(
        "auto_stop_meetings",
        ["general", "auto_stop_meetings"],
        true,
    ),
    // JSON string[] of AUTO_RECORD_APPS keys whose calls start recording
    // without the meeting prompt.
    list(
        "auto_record_meeting_apps",
        ["general", "auto_record_meeting_apps"],
        "[]",
    ),
    // Replaces `floating_bar_enabled`, which defaulted to on and was saved by the
    // whole settings form whether or not anyone chose it. The new key starts
    // every install with the bar off; older builds keep reading the old key.
    boolean("show_floating_bar", ["general", "show_floating_bar"], false),
    number(
        "floating_bar_opacity",
        ["general", "floating_bar_opacity"],
        0.78,
    ),
    number(
        "live_caption_opacity",
        ["general", "live_caption_opacity"],
        0.3,
    ),
    number(
        "live_caption_width",
        ["general", "live_caption_width"],
        440.0,
    ),
    number(
        "live_caption_line_count",
        ["general", "live_caption_line_count"],
        1.0,
    ),
    text(
        "live_caption_position",
        ["general", "live_caption_position"],
        "topCenter",
    ),
    boolean(
        "live_caption_minimized",
        ["general", "live_caption_minimized"],
        true,
    ),
    boolean("show_app_in_dock", ["general", "show_app_in_dock"], true),
    boolean("show_tray_icon", ["general", "show_tray_icon"], true),
    boolean("start_in_tray", ["general", "start_in_tray"], false),
    boolean("use_24_hour_time", ["general", "use_24_hour_time"], false).synced(),
    text("theme", ["general", "theme"], "system").synced(),
    // An `AccentColor` of `~/shared/theme/accent`.
    text("accent_color", ["general", "accent_color"], "default").synced(),
    // Per device: a comfortable size depends on the display.
    number("zoom_factor", ["general", "zoom_factor"], 1.0),
    text("app_icon", ["general", "app_icon"], "default").synced(),
    boolean(
        "sidebar_show_folder",
        ["general", "sidebar_show_folder"],
        true,
    )
    .synced(),
    boolean("sidebar_show_tags", ["general", "sidebar_show_tags"], false).synced(),
    boolean("save_recordings", ["general", "save_recordings"], true),
    text("audio_retention", ["general", "audio_retention"], "forever"),
    boolean(
        "transcript_hide_fillers",
        ["general", "transcript_hide_fillers"],
        true,
    ),
    // Colors words the transcription model was unsure of, where it says so.
    boolean(
        "transcript_show_confidence",
        ["general", "transcript_show_confidence"],
        false,
    ),
    text(
        "transcript_retention",
        ["general", "transcript_retention"],
        "forever",
    ),
    boolean("remember_speakers", ["general", "remember_speakers"], true),
    boolean("refine_speakers", ["general", "refine_speakers"], true),
    text("microphone_device", ["general", "microphone_device"], ""),
    // Suggests people from the macOS Contacts app while adding participants;
    // off by default, since it asks for access to the address book.
    boolean(
        "participants_from_macos_contacts",
        ["general", "participants_from_macos_contacts"],
        false,
    ),
    // JSON object of microphone name to the input it records, counted from 1,
    // for audio interfaces with a different source on each input; a microphone
    // left out records the mix of all its inputs.
    text(
        "microphone_input_channels",
        ["general", "microphone_input_channels"],
        "{}",
    ),
    boolean("notification_disabled", ["notification", "disabled"], false),
    boolean(
        "forgot_to_record_autostart",
        ["notification", "forgot_to_record_autostart"],
        true,
    ),
    boolean("notification_detect", ["notification", "detect"], true),
    boolean(
        "camera_meeting_detect",
        ["notification", "detect_camera"],
        false,
    ),
    boolean(
        "notification_summary_complete",
        ["notification", "summary_complete"],
        true,
    ),
    boolean(
        "notification_recording",
        ["notification", "recording"],
        true,
    ),
    boolean(
        "notification_completion_sound",
        ["notification", "completion_sound"],
        true,
    ),
    text(
        "notification_completion_sound_name",
        ["notification", "completion_sound_name"],
        "ready",
    ),
    boolean("respect_dnd", ["notification", "respect_dnd"], false),
    boolean("notification_bounce", ["notification", "bounce"], true),
    // Retained so the general setting can honor existing per-event preferences.
    boolean(
        "notification_bounce_summary",
        ["notification", "bounce_summary"],
        true,
    ),
    boolean(
        "notification_bounce_transcript",
        ["notification", "bounce_transcript"],
        true,
    ),
    boolean("lock_app", ["general", "lock_app"], false),
    // Read natively at startup, so the first window opens hidden too.
    boolean(
        "hide_windows_from_screen_share",
        ["general", "hide_windows_from_screen_share"],
        false,
    ),
    // The kinds of private data hidden from online AI services, as a JSON array;
    // Rust reads it too (`crates/pii`, which has the same default).
    text(
        "privacy_redact_kinds",
        ["general", "privacy_redact_kinds"],
        r#"["cards","documents","secrets"]"#,
    ),
    // JSON by setting key: `more`, the shortcuts beside the one the setting
    // holds, or `off`, all of them while the shortcut is turned off.
    text("shortcut_bindings", ["general", "shortcut_bindings"], "{}"),
    // What the app shows when it opens: "tasks" or "notes".
    text("home_screen", ["general", "home_screen"], "tasks"),
    // Opens the command palette inside Librelog; empty turns it off.
    per_system(
        "command_palette_shortcut",
        ["general", "command_palette_shortcut"],
        COMMAND_PALETTE_SHORTCUT,
    ),
    // Starts or stops the meeting recording from any app; empty leaves it
    // unbound.
    text("meeting_shortcut", ["general", "meeting_shortcut"], ""),
    // Minutes without sound on either channel before a meeting stops, after a
    // countdown; 0 never stops it for silence.
    number(
        "meeting_silence_stop_minutes",
        ["general", "meeting_silence_stop_minutes"],
        0.0,
    ),
    // Hours a meeting may record before it stops, after a countdown; 0 leaves
    // only the 12-hour limit.
    number(
        "meeting_max_duration_hours",
        ["general", "meeting_max_duration_hours"],
        0.0,
    ),
    // JSON string[] of microphone names, most preferred first: the first one
    // connected records, ahead of `microphone_device`.
    list(
        "microphone_priority",
        ["general", "microphone_priority"],
        "[]",
    ),
    boolean(
        "consent_auto_send_chat",
        ["general", "consent_auto_send_chat"],
        false,
    ),
    boolean(
        "capture_meeting_chat",
        ["general", "capture_meeting_chat"],
        false,
    ),
    boolean(
        "capture_shared_screens",
        ["general", "capture_shared_screens"],
        false,
    ),
    // Off by default: each new screen is a picture sent to the model chosen
    // here, which may be a cloud one. Empty until one is chosen.
    boolean(
        "meeting_screen_descriptions",
        ["general", "screen_descriptions"],
        false,
    ),
    text(
        "meeting_screen_descriptions_provider",
        ["general", "screen_descriptions_provider"],
        "",
    ),
    text(
        "meeting_screen_descriptions_model",
        ["general", "screen_descriptions_model"],
        "",
    ),
    boolean(
        "meeting_screen_descriptions_in_summary",
        ["general", "screen_descriptions_in_summary"],
        false,
    ),
    // Off by default: each pass is another call to the selected model about
    // every three minutes of meeting, billed to BYOK keys.
    boolean("meeting_live_chapters", ["general", "live_chapters"], false),
    // Pauses media players while a meeting records, as "Pause media" does for
    // dictation.
    boolean(
        "meeting_pause_media",
        ["general", "meeting_pause_media"],
        false,
    ),
    // Silences the microphone in the meeting recording while you dictate into
    // another app.
    boolean(
        "meeting_exclude_dictation",
        ["general", "meeting_exclude_dictation"],
        false,
    ),
    // Transcribes a meeting, live and after, with its steady noise cut; the
    // recording keeps the original audio.
    boolean(
        "meeting_noise_cleanup",
        ["general", "meeting_noise_cleanup"],
        false,
    ),
    // Transcribes only the enrolled person from the meeting's microphone; the
    // recording keeps everyone.
    boolean(
        "meeting_own_voice_only",
        ["general", "meeting_own_voice_only"],
        false,
    ),
    // Experimental: labels the call's voices live for engines that return no
    // speakers, with an embedding of each finished stretch of call audio.
    boolean(
        "meeting_live_diarization",
        ["general", "meeting_live_diarization"],
        false,
    ),
    // Reads in the call app's window who is speaking, to name the lines.
    boolean(
        "meeting_speaker_names",
        ["general", "meeting_speaker_names"],
        false,
    ),
    // Lets Librelog's browser extension start and name a Google Meet recording.
    boolean(
        "browser_extension_enabled",
        ["general", "browser_extension_enabled"],
        false,
    ),
    // The camera the extension chooses in Meet, by its name there; "" keeps it.
    text(
        "browser_extension_camera",
        ["general", "browser_extension_camera"],
        "",
    ),
    // Where a meeting takes the computer's audio from: "" for all of it, or a
    // `device:<id>` / `app:<name>` value from listMeetingAudioSources.
    text(
        "meeting_audio_source",
        ["general", "meeting_audio_source"],
        "",
    ),
    // How macOS captures the computer's audio: "core-audio" or
    // "screen-capture-kit".
    text(
        "macos_system_audio",
        ["general", "macos_system_audio"],
        "core-audio",
    ),
    // Experimental voice filter for calls while dictating, heard by the apps that
    // use Librelog Microphone (crates/virtual-mic).
    boolean(
        "voice_filter_enabled",
        ["dictation", "voice_filter_enabled"],
        false,
    ),
    text(
        "voice_filter_mode",
        ["dictation", "voice_filter_mode"],
        "muffled",
    ),
    // JSON string[] of words or phrases that raise an alert when the other side
    // of a recording meeting says them. Empty turns the radar off.
    text(
        "meeting_word_radar",
        ["general", "meeting_word_radar"],
        "[]",
    ),
    boolean("meeting_app_log", ["general", "meeting_app_log"], false),
    text("ai_language", ["language", "ai_language"], "en"),
    list("spoken_languages", ["language", "spoken_languages"], "[]"),
    // Leaves the spoken language to the speech model, for models that detect
    // it; the others keep the main and spoken languages.
    boolean(
        "spoken_language_auto",
        ["language", "spoken_language_auto"],
        false,
    ),
    boolean(
        "summary_use_main_language",
        ["language", "summary_use_main_language"],
        false,
    ),
    list(
        "personalization_dictionary_terms",
        ["personalization", "dictionary_terms"],
        "[]",
    ),
    // JSON `[{ term, soundsLike }]`: how speech-to-text tends to mishear a
    // Dictionary term. Kept apart from the terms, which older builds read as a
    // list of strings, so going back to one keeps the terms.
    list(
        "personalization_dictionary_sounds_like",
        ["personalization", "dictionary_sounds_like"],
        "[]",
    ),
    // JSON `[{ term, soundsLike }]`: Dictionary terms turned off. Kept out of
    // the terms so everything that reads them skips these without knowing.
    list(
        "personalization_dictionary_disabled",
        ["personalization", "dictionary_disabled"],
        "[]",
    ),
    // JSON `[{ from, to }]`: a phrase said in dictation and what is typed instead.
    text(
        "personalization_dictionary_replacements",
        ["personalization", "dictionary_replacements"],
        "[]",
    ),
    // How strongly speech-to-text leans on Dictionary terms: "off", "light",
    // "normal" (each model's own weight, as before) or "strong".
    text(
        "personalization_dictionary_strength",
        ["personalization", "dictionary_strength"],
        "normal",
    ),
    // How close a word must be to a Dictionary term to be written as it:
    // "off", "low", "medium" or "high" (dictation-core's `FuzzySensitivity`).
    text(
        "personalization_dictionary_fuzzy",
        ["personalization", "dictionary_fuzzy"],
        "off",
    ),
    // Writes misheard spellings as their terms in transcripts saved after a meeting.
    boolean(
        "personalization_dictionary_meetings",
        ["personalization", "dictionary_meetings"],
        false,
    ),
    text(
        "custom_summary_instructions",
        ["personalization", "custom_summary_instructions"],
        "",
    ),
    boolean(
        "custom_summary_instructions_token_aware",
        ["personalization", "custom_summary_instructions_token_aware"],
        false,
    ),
    text("auto_summary_prompt", ["ai", "auto_summary_prompt"], ""),
    // Summarizes each meeting, imported recording and retranscription by
    // itself; when off, summaries are generated only on request.
    boolean("auto_summary", ["ai", "auto_summary"], true),
    // Lets a note's text fill the window instead of a centered column.
    boolean("note_full_width", ["general", "note_full_width"], false),
    // After a summary of a meeting in no folder, asks the model which of the
    // existing folders fits it and offers to move it there.
    boolean(
        "summary_suggest_folder",
        ["ai", "summary_suggest_folder"],
        true,
    ),
    // After a summary, asks the model for the note's tags and offers them.
    boolean("summary_suggest_tags", ["ai", "summary_suggest_tags"], true),
    // Lets the suggested tags include ones that no note has yet.
    boolean(
        "summary_suggest_new_tags",
        ["ai", "summary_suggest_new_tags"],
        false,
    ),
    // Adds the suggested tags without asking.
    boolean("summary_accept_tags", ["ai", "summary_accept_tags"], false),
    // Shows a note's tags on its tasks, and finds the tasks by them.
    boolean(
        "tasks_inherit_note_tags",
        ["general", "tasks_inherit_note_tags"],
        true,
    ),
    // Shows the tags of dictations and captures.
    boolean(
        "tag_captures_and_dictations",
        ["general", "tag_captures_and_dictations"],
        true,
    ),
    // Indexes meetings with a local sentence model, downloaded when turned
    // on, for search by meaning in the app, the chat, the CLI and MCP. The
    // plugin's indexer reads this row natively.
    boolean("semantic_search", ["ai", "semantic_search"], false),
    // Who the user is, added to every summary and chat prompt.
    text("profile_role", ["personalization", "profile_role"], ""),
    text(
        "profile_about_me",
        ["personalization", "profile_about_me"],
        "",
    ),
    // JSON `[{ id, name, text }]`: chat prompts run by typing "/name".
    text("chat_saved_prompts", ["chat", "saved_prompts"], "[]"),
    // Opens a diff to accept before the chat changes a summary, instead of
    // changing it at once with an undo.
    boolean(
        "chat_review_summary_edits",
        ["ai", "chat_review_summary_edits"],
        false,
    ),
    // Starts and ends talking with the chat; empty leaves it off.
    text("voice_chat_shortcut", ["chat", "voice_shortcut"], ""),
    // The person's own MCP servers, whose tools the chat can call (JSON list).
    text("chat_mcp_servers", ["chat", "mcp_servers"], "[]"),
    // Skills (SKILL.md files) the person added for the chat: JSON
    // `[{ id, name, description, content, enabled }]`.
    text("chat_skills", ["chat", "skills"], "[]"),
    list(
        "ignored_platforms",
        ["notification", "ignored_platforms"],
        "[]",
    ),
    list(
        "included_platforms",
        ["notification", "included_platforms"],
        "[]",
    ),
    number(
        "mic_active_threshold",
        ["notification", "mic_active_threshold"],
        15.0,
    ),
    unset("current_llm_provider", ["ai", "current_llm_provider"]),
    unset("current_llm_model", ["ai", "current_llm_model"]),
    text(
        "current_llm_reasoning_effort",
        ["ai", "current_llm_reasoning_effort"],
        "default",
    ),
    // JSON `{ "provider:model": { temperature, topP, maxTokens, contextWindow } }`
    // for summaries; a model without an entry keeps the provider's defaults.
    text("llm_model_parameters", ["ai", "model_parameters"], "{}"),
    unset("current_stt_provider", ["ai", "current_stt_provider"]),
    unset("current_stt_model", ["ai", "current_stt_model"]),
    // A transcription model just for dictation or for Annotate; both empty uses
    // the notes' one.
    text("dictation_stt_provider", ["dictation", "stt_provider"], ""),
    text("dictation_stt_model", ["dictation", "stt_model"], ""),
    text("annotate_stt_provider", ["annotate", "stt_provider"], ""),
    text("annotate_stt_model", ["annotate", "stt_model"], ""),
    // A model just for the chat; both empty uses the selected AI model.
    text(
        "assistant_llm_provider",
        ["ai", "assistant_llm_provider"],
        "",
    ),
    text("assistant_llm_model", ["ai", "assistant_llm_model"], ""),
    text("local_stt_model_path", ["ai", "local_stt_model_path"], ""),
    // Where the GGUF engine runs speech: "auto", "gpu" or "cpu". The local STT
    // server reads it when it loads a model.
    text("local_stt_device", ["ai", "local_stt_device"], "auto"),
    // When an idle on-device model unloads: "immediately", "<minutes>m" or
    // "never". The local STT plugin applies it to the running engines.
    text("local_model_unload", ["ai", "local_model_unload"], "1m"),
    boolean("local_model_prewarm", ["ai", "local_model_prewarm"], false),
    // Experimental: Settings offers a speed test of the downloaded on-device
    // models, timed on a kept dictation, and suggests the one that keeps up.
    boolean(
        "local_stt_speed_test",
        ["ai", "local_stt_speed_test"],
        false,
    ),
    // Experimental: the built-in model server drafts tokens from the prompt
    // (prompt lookup decoding). The local LLM plugin reads it at each start.
    boolean(
        "local_llm_speculative",
        ["ai", "local_llm_speculative"],
        false,
    ),
    // Selects the best downloaded local model for the languages spoken, while a
    // local model is in use.
    boolean(
        "stt_auto_model_per_language",
        ["ai", "stt_auto_model_per_language"],
        false,
    ),
    // The model a failed transcription is tried again with; empty for none.
    text("stt_fallback_provider", ["ai", "stt_fallback_provider"], ""),
    text("stt_fallback_model", ["ai", "stt_fallback_model"], ""),
    // The model a failed summary or title is written with instead; empty for
    // none.
    text(
        "summary_fallback_provider",
        ["ai", "summary_fallback_provider"],
        "",
    ),
    text(
        "summary_fallback_model",
        ["ai", "summary_fallback_model"],
        "",
    ),
    unset("timezone", ["general", "timezone"]),
    unset("week_start", ["general", "week_start"]).synced(),
    // How the app's own requests reach the internet: "system" (the system's
    // proxy, if any), "direct" or "custom" with `network_proxy_url`. Servers on
    // this computer are always reached directly.
    text("network_proxy", ["general", "network_proxy"], "system"),
    text("network_proxy_url", ["general", "network_proxy_url"], ""),
    unset("selected_template_id", ["general", "selected_template_id"]),
    text(
        "automation_draft_template",
        ["automations", "draft_template"],
        "",
    ),
    text("automation_workflows", ["automations", "workflows"], "[]"),
    text(
        "automation_workflows_extended",
        ["automations", "workflows_extended"],
        "",
    ),
    // A profile of your work for AI agents (priorities, people, glossary),
    // written from your recent meetings and read by the MCP server.
    text(
        "agent_profile_doc",
        ["automations", "agent_profile_doc"],
        "",
    ),
    text(
        "agent_profile_updated_at",
        ["automations", "agent_profile_updated_at"],
        "",
    ),
    // Rewrites the agent profile once a week while the app is open.
    boolean(
        "agent_profile_auto_update",
        ["automations", "agent_profile_auto_update"],
        false,
    ),
    // Records the whole screen, without sound, while a meeting records and
    // attaches the video to the note; experimental, so off by default.
    boolean(
        "meeting_screen_video",
        ["general", "meeting_screen_video"],
        false,
    ),
    // Adds facts from new meetings to topic pages once a day while the app is
    // open; off by default, since it sends meetings to the AI model.
    boolean(
        "knowledge_base_enabled",
        ["automations", "knowledge_base_enabled"],
        false,
    ),
    // JSON KnowledgeTopic[] (automations/knowledge-base.ts).
    text(
        "knowledge_base_topics",
        ["automations", "knowledge_base_topics"],
        "[]",
    ),
    // Where the next update starts reading meetings.
    text(
        "knowledge_base_updated_at",
        ["automations", "knowledge_base_updated_at"],
        "",
    ),
    boolean(
        "automation_markdown_export_enabled",
        ["automations", "markdown_export_enabled"],
        false,
    ),
    text(
        "automation_markdown_export_directory",
        ["automations", "markdown_export_directory"],
        "",
    ),
    // Audio files dropped into this folder are imported and transcribed into
    // new notes.
    boolean(
        "watched_folder_enabled",
        ["automations", "watched_folder_enabled"],
        false,
    ),
    text(
        "watched_folder_path",
        ["automations", "watched_folder_path"],
        "",
    ),
    // Comma-separated extensions; empty imports every supported audio type.
    text(
        "watched_folder_extensions",
        ["automations", "watched_folder_extensions"],
        "m4a, mp3, wav",
    ),
    // An existing folder the new notes are filed in; empty leaves them unfiled.
    text(
        "watched_folder_destination",
        ["automations", "watched_folder_destination"],
        "",
    ),
    text(
        "automation_markdown_export_last_run",
        ["automations", "markdown_export_last_run"],
        "",
    ),
    text(
        "automation_markdown_export_files",
        ["automations", "markdown_export_files"],
        "",
    ),
    // A folder with one Markdown file per meeting that the local-api plugin
    // rewrites after every edit. Off until a folder is chosen and it is enabled.
    boolean(
        "automation_markdown_mirror_enabled",
        ["automations", "markdown_mirror_enabled"],
        false,
    ),
    text(
        "automation_markdown_mirror_directory",
        ["automations", "markdown_mirror_directory"],
        "",
    ),
    // JSON MarkdownExportOptions; empty uses the export defaults.
    text(
        "automation_markdown_mirror_options",
        ["automations", "markdown_mirror_options"],
        "",
    ),
    text(
        "automation_markdown_mirror_last_run",
        ["automations", "markdown_mirror_last_run"],
        "",
    ),
    // Commands run on this computer before or after a meeting or a dictation;
    // the hooks plugin reads them natively. Off by default.
    boolean("external_hooks_enabled", ["hooks", "enabled"], false),
    text("hook_before_meeting", ["hooks", "before_meeting"], ""),
    text("hook_after_meeting", ["hooks", "after_meeting"], ""),
    text("hook_before_dictation", ["hooks", "before_dictation"], ""),
    // Gets the dictation's text on standard input.
    text("hook_after_dictation", ["hooks", "after_dictation"], ""),
    number("hook_timeout_seconds", ["hooks", "timeout_seconds"], 30.0),
    text("external_hooks_last_run", ["hooks", "last_run"], ""),
    // Off by default: other apps reach the on-device model only once turned on.
    boolean(
        "local_transcription_api_enabled",
        ["local_api", "transcription_enabled"],
        false,
    ),
    number(
        "local_transcription_api_port",
        ["local_api", "transcription_port"],
        47810.0,
    ),
    number(
        "local_transcription_api_max_upload_mb",
        ["local_api", "transcription_max_upload_mb"],
        100.0,
    ),
    // One origin per line; empty refuses every request from a web page.
    text(
        "local_transcription_api_allowed_origins",
        ["local_api", "transcription_allowed_origins"],
        "",
    ),
    // The coding agent chosen last, and the folder it works in.
    text("coding_agent", ["coding_agent", "agent"], ""),
    text("coding_agent_folder", ["coding_agent", "folder"], ""),
    // Speaks a task for the coding agent; empty leaves it off.
    text(
        "coding_task_shortcut",
        ["coding_agent", "task_shortcut"],
        "",
    ),
    // Off by default: stdio needs no open port.
    boolean("mcp_http_enabled", ["local_api", "mcp_http_enabled"], false),
    number("mcp_http_port", ["local_api", "mcp_http_port"], 47811.0),
];
