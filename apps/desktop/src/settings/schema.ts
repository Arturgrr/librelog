// Double-tapping one modifier key needs the native macOS event tap.
const DEFAULT_DICTATION_SHORTCUT =
  typeof navigator !== "undefined" && navigator.userAgent.includes("Macintosh")
    ? "DoubleTap+AltLeft"
    : "Control+Alt+Space";

// Windows reports AltGr as Control + Alt, so Control + Alt + V would take
// AltGr + V, which types "@" on some layouts.
const DEFAULT_PASTE_LAST_SHORTCUT =
  typeof navigator === "undefined"
    ? "Control+Alt+KeyV"
    : navigator.userAgent.includes("Macintosh")
      ? "Alt+Shift+KeyV"
      : navigator.userAgent.includes("Windows")
        ? "Control+Alt+Shift+KeyV"
        : "Control+Alt+KeyV";

const DEFAULT_COMMAND_PALETTE_SHORTCUT =
  typeof navigator !== "undefined" && navigator.userAgent.includes("Macintosh")
    ? "Shift+Super+KeyK"
    : "Control+Shift+KeyK";

export const SETTING_DEFINITIONS = {
  intelligence_disabled: {
    type: "boolean",
    path: ["ai", "intelligence_disabled"],
    default: false as boolean,
  },
  dictation_live_preview: {
    type: "boolean",
    path: ["dictation", "live_preview"],
    default: false as boolean,
  },
  // Labs, Linux: the live preview's words shown in the field as spoken.
  dictation_live_typing: {
    type: "boolean",
    path: ["dictation", "live_typing"],
    default: false as boolean,
  },
  // Labs, macOS: the live preview's words typed into Google Docs, Sheets and
  // Slides as spoken.
  dictation_live_typing_canvas: {
    type: "boolean",
    path: ["dictation", "live_typing_canvas"],
    default: false as boolean,
  },
  dictation_faster_live_text: {
    type: "boolean",
    path: ["dictation", "faster_live_text"],
    default: false as boolean,
  },
  dictation_enabled: {
    type: "boolean",
    path: ["dictation", "enabled"],
    default: false as boolean,
  },
  // The first dictation shortcut, kept for builds that read a single one and
  // for migrating to `dictation_shortcuts`.
  dictation_shortcut: {
    type: "string",
    path: ["dictation", "shortcut"],
    default: DEFAULT_DICTATION_SHORTCUT as string,
  },
  // How often the indicator said that a shortcut must be held, after a tap
  // too short to say anything; it stops after a few times.
  dictation_hold_hints_shown: {
    type: "number",
    path: ["dictation", "hold_hints_shown"],
    default: 0 as number,
  },
  dictation_shortcuts: {
    type: "string",
    path: ["dictation", "shortcuts"],
    default: JSON.stringify([DEFAULT_DICTATION_SHORTCUT]) as string,
  },
  // Keeps the microphone open between dictations for a pre-roll; off by
  // default, since the system's microphone indicator then stays on.
  dictation_warm_microphone: {
    type: "boolean",
    path: ["dictation", "warm_microphone"],
    default: false as boolean,
  },
  // Seconds the microphone stays open after each dictation so the next one
  // starts at once; 0 closes it as the dictation ends.
  dictation_keep_microphone_open_seconds: {
    type: "number",
    path: ["dictation", "keep_microphone_open_seconds"],
    default: 0 as number,
  },
  // macOS: records dictation through Apple's voice processing, which offers
  // Voice Isolation in Control Center's Mic Mode.
  dictation_voice_isolation: {
    type: "boolean",
    path: ["dictation", "voice_isolation"],
    default: false as boolean,
  },
  // Linux and Windows: cuts background noise from dictations as they record.
  dictation_noise_reduction: {
    type: "boolean",
    path: ["dictation", "noise_reduction"],
    default: false as boolean,
  },
  // Leaves other people's voices out of dictations, by the enrolled voiceprint.
  dictation_own_voice_only: {
    type: "boolean",
    path: ["dictation", "own_voice_only"],
    default: false as boolean,
  },
  // On by default, as meetings always do: a Bluetooth headset's microphone
  // drops what it plays to call quality.
  dictation_avoid_bluetooth_microphone: {
    type: "boolean",
    path: ["dictation", "avoid_bluetooth_microphone"],
    default: true as boolean,
  },
  // The microphone dictation records from while a laptop's lid is closed;
  // "" keeps the usual one.
  dictation_clamshell_microphone: {
    type: "string",
    path: ["dictation", "clamshell_microphone"],
    default: "" as string,
  },
  // Before shortcut modes, whether every shortcut toggled. Still the mode of
  // a shortcut with none stored, and kept to the first one's for older builds.
  dictation_hands_free: {
    type: "boolean",
    path: ["dictation", "hands_free"],
    default: true as boolean,
  },
  // Saying the stop phrase ("stop dictation", "parar ditado") at the end of a
  // hands-free dictation finishes it; needs a live transcript.
  dictation_stop_phrase: {
    type: "boolean",
    path: ["dictation", "stop_phrase"],
    default: false as boolean,
  },
  // Empty uses the phrases of the languages dictated in.
  dictation_stop_phrase_text: {
    type: "string",
    path: ["dictation", "stop_phrase_text"],
    default: "" as string,
  },
  // Listens all the time for a phrase that starts a dictation and, during one,
  // for the stop phrase, with a small local model.
  dictation_wake_word: {
    type: "boolean",
    path: ["dictation", "wake_word"],
    default: false as boolean,
  },
  // Empty uses the phrases of the languages dictated in.
  dictation_wake_phrase: {
    type: "string",
    path: ["dictation", "wake_phrase"],
    default: "" as string,
  },
  dictation_wake_model: {
    type: "string",
    path: ["dictation", "wake_model"],
    default: "gguf-whisper-base" as string,
  },
  // JSON `ShortcutMode[]`, one per `dictation_shortcuts` entry by position.
  dictation_shortcut_modes: {
    type: "string",
    path: ["dictation", "shortcut_modes"],
    default: "[]" as string,
  },
  // Cancels a dictation recording hands-free; taken from other apps only
  // while one does.
  dictation_cancel_shortcut: {
    type: "string",
    path: ["dictation", "cancel_shortcut"],
    default: "Escape" as string,
  },
  // Dictates and types the transcript as heard; empty leaves it unbound. It
  // triggers as the first dictation shortcut does.
  dictation_raw_shortcut: {
    type: "string",
    path: ["dictation", "raw_shortcut"],
    default: "" as string,
  },
  // Dictates with AI cleanup even while "Clean up with AI" is off; empty
  // leaves it unbound. It triggers as the first dictation shortcut does.
  dictation_cleanup_shortcut: {
    type: "string",
    path: ["dictation", "cleanup_shortcut"],
    default: "" as string,
  },
  // Dictates into a new note instead of the app in front; empty leaves it
  // unbound. It triggers as the first dictation shortcut does.
  dictation_memo_shortcut: {
    type: "string",
    path: ["dictation", "memo_shortcut"],
    default: "" as string,
  },
  // Pastes the last dictation as it was heard, before cleanup; empty leaves
  // it unbound.
  dictation_paste_raw_shortcut: {
    type: "string",
    path: ["dictation", "paste_raw_shortcut"],
    default: "" as string,
  },
  // Takes the last dictation back out of the field, only while it still sits
  // right before the cursor.
  dictation_undo_shortcut: {
    type: "string",
    path: ["dictation", "undo_shortcut"],
    default: "" as string,
  },
  // Holding this key mutes a dictation without ending it; taken from other
  // apps only while one records.
  dictation_mute_enabled: {
    type: "boolean",
    path: ["dictation", "mute_enabled"],
    default: true as boolean,
  },
  dictation_mute_shortcut: {
    type: "string",
    path: ["dictation", "mute_shortcut"],
    default: "Space" as string,
  },
  // The language dictation was switched to from a suggestion; empty uses the
  // spoken languages. A dictation preset's language wins over it.
  dictation_language: {
    type: "string",
    path: ["dictation", "language"],
    default: "" as string,
  },
  // Offers to switch when a dictation sounds like another of your languages.
  dictation_language_suggestions: {
    type: "boolean",
    path: ["dictation", "language_suggestions"],
    default: true as boolean,
  },
  // JSON string[] of languages whose suggestion was dismissed.
  dictation_language_dismissed: {
    type: "string",
    path: ["dictation", "language_dismissed"],
    default: "[]" as string,
  },
  // Processes the last dictation's words again with the current settings and
  // types the result; empty leaves it unbound.
  dictation_repeat_shortcut: {
    type: "string",
    path: ["dictation", "repeat_shortcut"],
    default: "" as string,
  },
  // Seconds of quiet after speech that end a hands-free dictation; 0 never.
  dictation_silence_stop_seconds: {
    type: "number",
    path: ["dictation", "silence_stop_seconds"],
    default: 0 as number,
  },
  // Saying the send phrase ("send it", "pode enviar") at the end of a
  // dictation presses Return once it is in, after a wait Escape cancels.
  dictation_send_phrase: {
    type: "boolean",
    path: ["dictation", "send_phrase"],
    default: false as boolean,
  },
  // Empty uses the phrases of the languages dictated in.
  dictation_send_phrase_text: {
    type: "string",
    path: ["dictation", "send_phrase_text"],
    default: "" as string,
  },
  // "Hey <name>, …" at the start of a dictation is an instruction for the AI
  // model; empty turns it off.
  dictation_assistant_name: {
    type: "string",
    path: ["dictation", "assistant_name"],
    default: "" as string,
  },
  // Answers "Hey <name>, …" questions in a floating panel instead of typing
  // the answer. Experimental, so off until turned on.
  dictation_answer_panel: {
    type: "boolean",
    path: ["dictation", "answer_panel"],
    default: false as boolean,
  },
  // Shows a voice edit as a draft in a floating panel, changed by more
  // instructions and typed over the selection only once confirmed.
  // Experimental, so off until turned on.
  dictation_voice_edit_preview: {
    type: "boolean",
    path: ["dictation", "voice_edit_preview"],
    default: false as boolean,
  },
  // Language code each dictation is translated into before it is typed;
  // empty types it in the language it was spoken in.
  dictation_translate_to: {
    type: "string",
    path: ["dictation", "translate_to"],
    default: "" as string,
  },
  // Opens the floating scratchpad from any app; empty leaves it unbound.
  dictation_scratchpad_shortcut: {
    type: "string",
    path: ["dictation", "scratchpad_shortcut"],
    default: "" as string,
  },
  // The scratchpad's tabs, as JSON: [{ id, title, text }].
  scratchpad_tabs: {
    type: "string",
    path: ["scratchpad", "tabs"],
    default: "" as string,
  },
  dictation_sounds: {
    type: "boolean",
    path: ["dictation", "sounds"],
    default: true as boolean,
  },
  // A `SoundSet` of the sfx plugin; see `normalizeSoundSet`.
  // Speech detector tuning: how sure it must be that audio is speech (0.1-0.9)
  // and how long a silence ends speech, in milliseconds.
  dictation_vad_threshold: {
    type: "number",
    path: ["dictation", "vad_threshold"],
    default: 0.5 as number,
  },
  dictation_vad_min_silence_ms: {
    type: "number",
    path: ["dictation", "vad_min_silence_ms"],
    default: 600 as number,
  },
  dictation_sound_output: {
    type: "string",
    path: ["dictation", "sound_output"],
    default: "" as string,
  },
  dictation_custom_sounds: {
    type: "string",
    path: ["dictation", "custom_sounds"],
    default: "{}" as string,
  },
  dictation_sound_set: {
    type: "string",
    path: ["dictation", "sound_set"],
    default: "librelog" as string,
  },
  // Percent of each sound's own level.
  dictation_sound_volume: {
    type: "number",
    path: ["dictation", "sound_volume"],
    default: 100 as number,
  },
  dictation_paste_last_enabled: {
    type: "boolean",
    path: ["dictation", "paste_last_enabled"],
    default: true as boolean,
  },
  dictation_paste_last_shortcut: {
    type: "string",
    path: ["dictation", "paste_last_shortcut"],
    default: DEFAULT_PASTE_LAST_SHORTCUT as string,
  },
  // JSON `[{ id, language, provider, model }]`: what the preset shortcut and
  // the tray menu switch dictation between.
  dictation_presets: {
    type: "string",
    path: ["dictation", "presets"],
    default: "[]" as string,
  },
  // No default: no key combination is free in every app and layout.
  dictation_preset_shortcut: {
    type: "string",
    path: ["dictation", "preset_shortcut"],
    default: "" as string,
  },
  // The id of the preset last switched to; it counts while its model is the
  // current one.
  dictation_preset_active: {
    type: "string",
    path: ["dictation", "preset_active"],
    default: "" as string,
  },
  dictation_preset_keyboard_switch: {
    type: "boolean",
    path: ["dictation", "preset_keyboard_switch"],
    default: false as boolean,
  },
  // JSON `{ [keyboard layout id]: preset id }`.
  dictation_preset_keyboard_layouts: {
    type: "string",
    path: ["dictation", "preset_keyboard_layouts"],
    default: "{}" as string,
  },
  dictation_add_copied_text: {
    type: "boolean",
    path: ["dictation", "add_copied_text"],
    default: false as boolean,
  },
  dictation_keep_on_clipboard: {
    type: "boolean",
    path: ["dictation", "keep_on_clipboard"],
    default: false as boolean,
  },
  // "paste" | "copy" | "file": "copy" leaves each dictation on the clipboard
  // instead of inserting it, "file" adds it to `dictation_output_file`.
  dictation_output_mode: {
    type: "string",
    path: ["dictation", "output_mode"],
    default: "paste" as string,
  },
  dictation_output_file: {
    type: "string",
    path: ["dictation", "output_file"],
    default: "" as string,
  },
  // One line appended at the end of each dictation, not of voice edits.
  dictation_signature: {
    type: "boolean",
    path: ["dictation", "signature"],
    default: false as boolean,
  },
  dictation_signature_text: {
    type: "string",
    path: ["dictation", "signature_text"],
    default: "" as string,
  },
  // A spoken phrase ("paste clipboard", "colar área de transferência") becomes
  // the clipboard's text where it was said.
  dictation_clipboard_phrase: {
    type: "boolean",
    path: ["dictation", "clipboard_phrase"],
    default: false as boolean,
  },
  // Empty uses the phrases of the languages dictated in.
  dictation_clipboard_phrase_text: {
    type: "string",
    path: ["dictation", "clipboard_phrase_text"],
    default: "" as string,
  },
  // Cleans up the text selected in the focused app as a dictation would be;
  // no default, so it is off until a shortcut is chosen.
  dictation_typed_text_shortcut: {
    type: "string",
    path: ["dictation", "typed_text_shortcut"],
    default: "" as string,
  },
  // Brings the app a dictation started in back to the front before inserting
  // when another app is in front by then; it changes nothing otherwise.
  dictation_return_to_app: {
    type: "boolean",
    path: ["dictation", "return_to_app"],
    default: true as boolean,
  },
  dictation_audio_behavior: {
    type: "string",
    path: ["dictation", "audio_behavior"],
    default: "nothing" as string,
  },
  // Percent of the output volume when dictation starts.
  dictation_audio_duck_volume: {
    type: "number",
    path: ["dictation", "audio_duck_volume"],
    default: 20 as number,
  },
  dictation_audio_pause_browser: {
    type: "boolean",
    path: ["dictation", "audio_pause_browser"],
    default: false as boolean,
  },
  // Off by default, as before it existed: some outputs can't be told apart,
  // and one taken for headphones would leave other audio playing.
  dictation_audio_speakers_only: {
    type: "boolean",
    path: ["dictation", "audio_speakers_only"],
    default: false as boolean,
  },
  // "top" | "bottom" | "hidden" | "notch" (macOS); see
  // `normalizeHudPosition`.
  dictation_hud_position: {
    type: "string",
    path: ["dictation", "hud_position"],
    default: "top" as string,
  },
  // Off by default: the HUD stays at its position's edge.
  dictation_hud_follow_pointer: {
    type: "boolean",
    path: ["dictation", "hud_follow_pointer"],
    default: false as boolean,
  },
  // Points between the HUD and the Dock or taskbar at the bottom position.
  dictation_hud_bottom_gap: {
    type: "number",
    path: ["dictation", "hud_bottom_gap"],
    default: 24 as number,
  },
  // The indicator's look: percent of its size and opacity, the scope's colour
  // ("" for the system's) and stillness whatever the system says.
  dictation_hud_scale: {
    type: "number",
    path: ["dictation", "hud_scale"],
    default: 100 as number,
  },
  dictation_hud_opacity: {
    type: "number",
    path: ["dictation", "hud_opacity"],
    default: 100 as number,
  },
  dictation_hud_color: {
    type: "string",
    path: ["dictation", "hud_color"],
    default: "" as string,
  },
  dictation_hud_reduce_motion: {
    type: "boolean",
    path: ["dictation", "hud_reduce_motion"],
    default: false as boolean,
  },
  // At most this many unpinned dictations stay in History; 0 keeps any number.
  dictation_history_max_count: {
    type: "number",
    path: ["dictation", "history_max_count"],
    default: 0 as number,
  },
  dictation_history_retention: {
    type: "string",
    path: ["dictation", "history_retention"],
    default: "week" as string,
  },
  // How long kept audio stays, apart from the text: "history" follows the
  // history's retention.
  dictation_audio_retention: {
    type: "string",
    path: ["dictation", "audio_retention"],
    default: "history" as string,
  },
  // The most kept audio in GB, the oldest going first; 0 for no limit.
  dictation_audio_max_gb: {
    type: "number",
    path: ["dictation", "audio_max_gb"],
    default: 0 as number,
  },
  dictation_history_keep_audio: {
    type: "boolean",
    path: ["dictation", "history_keep_audio"],
    default: false as boolean,
  },
  // A cancelled dictation is kept in the history with its audio, as one that
  // could not be transcribed is, so it can be transcribed later.
  dictation_history_keep_cancelled: {
    type: "boolean",
    path: ["dictation", "history_keep_cancelled"],
    default: false as boolean,
  },
  // Cleans up a finished dictation with the selected language model.
  dictation_cleanup: {
    type: "boolean",
    path: ["dictation", "cleanup"],
    default: false as boolean,
  },
  // The person's own rules for cleanup and edits, after the built-in ones;
  // empty keeps only the built-in ones.
  dictation_cleanup_instructions: {
    type: "string",
    path: ["dictation", "cleanup_instructions"],
    default: "" as string,
  },
  // JSON `[{ id, name, prompt, shortcut }]`: named prompts a dictation can be
  // rewritten with in place of cleanup; see `parseCleanupPrompts`.
  dictation_cleanup_prompts: {
    type: "string",
    path: ["dictation", "cleanup_prompts"],
    default: "[]" as string,
  },
  // The id of the prompt every dictation uses where no mode sets one; empty
  // for none, which cleans up as before.
  dictation_cleanup_prompt: {
    type: "string",
    path: ["dictation", "cleanup_prompt"],
    default: "" as string,
  },
  // "slash compact" types "/compact" and "at main dot rs" types "@main.rs" in
  // code editors and terminals, and in modes that turn it on.
  dictation_code_commands: {
    type: "boolean",
    path: ["dictation", "code_commands"],
    default: false as boolean,
  },
  // A model just for cleanup; both empty uses the selected AI model.
  dictation_cleanup_provider: {
    type: "string",
    path: ["dictation", "cleanup_provider"],
    default: "" as string,
  },
  dictation_cleanup_model: {
    type: "string",
    path: ["dictation", "cleanup_model"],
    default: "" as string,
  },
  // Experimental multimodal mode: an audio model transcribes and cleans a
  // dictation in one call. Empty model leaves it off.
  dictation_audio_model_provider: {
    type: "string",
    path: ["dictation", "audio_model_provider"],
    default: "" as string,
  },
  dictation_audio_model: {
    type: "string",
    path: ["dictation", "audio_model"],
    default: "" as string,
  },
  // JSON DictationScript[] (`~/dictation/scripts`): the person's own TypeScript
  // over each dictation's text, in order. `approved` holds the hash of the
  // source allowed to use the network.
  dictation_scripts: {
    type: "string",
    path: ["dictation", "scripts"],
    default: "[]" as string,
  },
  // Seconds cleanup waits for the model before typing the words as said.
  dictation_cleanup_deadline_seconds: {
    type: "number",
    path: ["dictation", "cleanup_deadline_seconds"],
    default: 6 as number,
  },
  // A spoken phrase ("rewrite this", "reescreva isto") makes the words after it
  // an instruction the AI model applies to the words before it.
  dictation_voice_prompt: {
    type: "boolean",
    path: ["dictation", "voice_prompt"],
    default: false as boolean,
  },
  // Empty uses the phrases of the languages dictated in.
  dictation_voice_prompt_phrase: {
    type: "string",
    path: ["dictation", "voice_prompt_phrase"],
    default: "" as string,
  },
  // "literal" | "polished" | "casual" | "notes", applied without a model; see
  // `dictationStyle`.
  dictation_style: {
    type: "string",
    path: ["dictation", "style"],
    default: "literal" as string,
  },
  // Words a minute Insights assumes you type, for dictation's time saved; see
  // `typingSpeed`.
  dictation_typing_wpm: {
    type: "number",
    path: ["dictation", "typing_wpm"],
    default: 40 as number,
  },
  // Rewrites plain dictation in plain, neutral wording with a model on this
  // computer, in place of cleanup.
  dictation_neutral_voice: {
    type: "boolean",
    path: ["dictation", "neutral_voice"],
    default: false as boolean,
  },
  // A dictation over selected text is an instruction to edit it.
  dictation_voice_edit: {
    type: "boolean",
    path: ["dictation", "voice_edit"],
    default: false as boolean,
  },
  // Spoken commands applied without a model, in English and Portuguese:
  // hesitations dropped, spoken line breaks, quotes and parentheses, and spoken
  // symbols such as "at sign" or "arroba".
  dictation_remove_fillers: {
    type: "boolean",
    path: ["dictation", "remove_fillers"],
    default: false as boolean,
  },
  dictation_spoken_formatting: {
    type: "boolean",
    path: ["dictation", "spoken_formatting"],
    default: false as boolean,
  },
  dictation_spoken_symbols: {
    type: "boolean",
    path: ["dictation", "spoken_symbols"],
    default: false as boolean,
  },
  dictation_spoken_emoji: {
    type: "boolean",
    path: ["dictation", "spoken_emoji"],
    default: false as boolean,
  },
  dictation_spoken_acronyms: {
    type: "boolean",
    path: ["dictation", "spoken_acronyms"],
    default: false as boolean,
  },
  // Saying a mode's word first ("email, …") uses that mode for the dictation.
  dictation_spoken_mode_switch: {
    type: "boolean",
    path: ["dictation", "spoken_mode_switch"],
    default: false as boolean,
  },
  // A dictation that starts with the command word opens an app, scrolls or
  // goes back instead of being typed; "" for "command" and "comando".
  dictation_voice_commands: {
    type: "boolean",
    path: ["dictation", "voice_commands"],
    default: false as boolean,
  },
  dictation_voice_command_word: {
    type: "string",
    path: ["dictation", "voice_command_word"],
    default: "" as string,
  },
  // Chinese in "simplified" or "traditional" characters; "off" as heard.
  dictation_chinese_script: {
    type: "string",
    path: ["dictation", "chinese_script"],
    default: "off" as string,
  },
  // A space between Chinese and English words or numbers.
  dictation_chinese_spacing: {
    type: "boolean",
    path: ["dictation", "chinese_spacing"],
    default: false as boolean,
  },
  // Learns punctuation habits from the person's corrections; the habits
  // learned are kept as dictation-core counts them.
  dictation_learn_punctuation: {
    type: "boolean",
    path: ["dictation", "learn_punctuation"],
    default: false as boolean,
  },
  dictation_punctuation_habits: {
    type: "string",
    path: ["dictation", "punctuation_habits"],
    default: "" as string,
  },
  dictation_spoken_disfluencies: {
    type: "boolean",
    path: ["dictation", "spoken_disfluencies"],
    default: false as boolean,
  },
  // JSON string[]: the person's own hesitations, words or phrases, dropped
  // with the built-in ones while `dictation_remove_fillers` is on.
  dictation_filler_words: {
    type: "string",
    path: ["dictation", "filler_words"],
    default: "[]" as string,
  },
  // Symbols named after a trigger word ("symbol comma"); an empty word uses
  // "symbol" and "símbolo".
  dictation_symbol_trigger: {
    type: "boolean",
    path: ["dictation", "symbol_trigger"],
    default: false as boolean,
  },
  dictation_symbol_trigger_word: {
    type: "string",
    path: ["dictation", "symbol_trigger_word"],
    default: "" as string,
  },
  // JSON string[] of "what you say = what is typed", said after the trigger.
  dictation_custom_symbols: {
    type: "string",
    path: ["dictation", "custom_symbols"],
    default: "[]" as string,
  },
  // Breaks a long dictation into paragraphs.
  dictation_paragraphs: {
    type: "boolean",
    path: ["dictation", "paragraphs"],
    default: false as boolean,
  },
  // Dictations with fewer words skip cleanup and Neutral voice; 0 never skips.
  dictation_cleanup_skip_words: {
    type: "number",
    path: ["dictation", "cleanup_skip_words"],
    default: 0 as number,
  },
  // Shows what cleanup and spoken commands changed after each dictation.
  dictation_show_changes: {
    type: "boolean",
    path: ["dictation", "show_changes"],
    default: false as boolean,
  },
  // More context for cleanup and rewrites: the clipboard, the selected text,
  // and the dictations of the last few minutes.
  dictation_context_clipboard: {
    type: "boolean",
    path: ["dictation", "context_clipboard"],
    default: false as boolean,
  },
  dictation_context_selection: {
    type: "boolean",
    path: ["dictation", "context_selection"],
    default: false as boolean,
  },
  dictation_context_recent: {
    type: "boolean",
    path: ["dictation", "context_recent"],
    default: false as boolean,
  },
  // Reads the window being dictated into, to spell its names and terms.
  dictation_context: {
    type: "boolean",
    path: ["dictation", "context"],
    default: false as boolean,
  },
  // Names and terms from the window being dictated into, read under the same
  // rules as `dictation_context`, as speech-to-text vocabulary for that
  // dictation only.
  dictation_screen_vocabulary: {
    type: "boolean",
    path: ["dictation", "screen_vocabulary"],
    default: false as boolean,
  },
  // Reads the window's text from its picture, on this device, when
  // accessibility gives none; under the rules of the two above.
  dictation_context_ocr: {
    type: "boolean",
    path: ["dictation", "context_ocr"],
    default: false as boolean,
  },
  // JSON `DictationMode[]` (see `~/dictation/modes`): processing chosen by
  // the app or website in focus. Empty keeps every dictation on the settings
  // above.
  dictation_modes: {
    type: "string",
    path: ["dictation", "modes"],
    default: "[]" as string,
  },
  // JSON `ModeRestore`: the speech model to go back to once a dictation is
  // in an app without a mode, after a mode switched it.
  dictation_mode_restore: {
    type: "string",
    path: ["dictation", "mode_restore"],
    default: "" as string,
  },
  // JSON `{ apps: string[], websites: string[] }` kept out of context; see
  // `useConfigValue`, which reads an unreadable value as null.
  dictation_context_exclusions: {
    type: "string",
    path: ["dictation", "context_exclusions"],
    default: "" as string,
  },
  // Suggests how the text goes on in the field in front, in any app, with a
  // model on this computer.
  autocomplete_enabled: {
    type: "boolean",
    path: ["dictation", "autocomplete_enabled"],
    default: false as boolean,
  },
  // Takes the suggestion, and is taken from other apps only while one shows.
  autocomplete_shortcut: {
    type: "string",
    path: ["dictation", "autocomplete_shortcut"],
    default: "Tab" as string,
  },
  // The built-in model used while the selected AI model isn't on this
  // computer; empty uses the first downloaded.
  autocomplete_model: {
    type: "string",
    path: ["dictation", "autocomplete_model"],
    default: "" as string,
  },
  autocomplete_window_text: {
    type: "boolean",
    path: ["dictation", "autocomplete_window_text"],
    default: false as boolean,
  },
  // "off" | "all" | "apps": presses Return after a dictation is inserted, in
  // every app or only in `dictation_send_after_paste_apps`.
  // The key "Send after pasting" presses: "return", or "modifiedReturn" for
  // Command+Return on macOS and Control+Return elsewhere.
  dictation_send_key: {
    type: "string",
    path: ["dictation", "send_key"],
    default: "return" as string,
  },
  dictation_send_after_paste: {
    type: "string",
    path: ["dictation", "send_after_paste"],
    default: "off" as string,
  },
  // JSON string[] of app names or bundle ids.
  dictation_send_after_paste_apps: {
    type: "string",
    path: ["dictation", "send_after_paste_apps"],
    default: "[]" as string,
  },
  // The native `InsertMethod`: "auto" | "controlV" | "controlShiftV" |
  // "shiftInsert" | "type" | "keys".
  dictation_insert_method: {
    type: "string",
    path: ["dictation", "insert_method"],
    default: "auto" as string,
  },
  // "off" | "all" | "apps": a line break is pressed as Shift+Enter, in every
  // app or only in `dictation_shift_enter_apps`.
  dictation_shift_enter: {
    type: "string",
    path: ["dictation", "shift_enter"],
    default: "off" as string,
  },
  // JSON string[] of app names or bundle ids.
  dictation_shift_enter_apps: {
    type: "string",
    path: ["dictation", "shift_enter_apps"],
    default: "[]" as string,
  },
  // Types into terminals in short blocks instead of pasting, so coding agents
  // show the text instead of a "[Pasted text]" placeholder.
  dictation_type_in_terminals: {
    type: "boolean",
    path: ["dictation", "type_in_terminals"],
    default: false as boolean,
  },
  // Without a text field to receive it, a dictation is copied and the
  // indicator says so.
  dictation_copy_without_field: {
    type: "boolean",
    path: ["dictation", "copy_without_field"],
    default: false as boolean,
  },
  // JSON string[] of app names or bundle ids whose dictations are never saved
  // to the history.
  dictation_history_excluded_apps: {
    type: "string",
    path: ["dictation", "history_excluded_apps"],
    default: "[]" as string,
  },
  // Learns which Dictionary terms are used and suggests new ones from
  // corrections.
  dictation_learning: {
    type: "boolean",
    path: ["dictation", "learning"],
    default: false as boolean,
  },
  // Opaque blob owned by the dictation plugin's `record_dictation_terms`.
  dictation_term_weights: {
    type: "string",
    path: ["dictation", "term_weights"],
    default: "" as string,
  },
  // JSON `{ terms: string[], dismissed: string[] }`: suggestions waiting for
  // review, and those already settled so they aren't offered again.
  dictation_dictionary_suggestions: {
    type: "string",
    path: ["dictation", "dictionary_suggestions"],
    default: "" as string,
  },
  annotate_enabled: {
    type: "boolean",
    path: ["annotate", "enabled"],
    default: false as boolean,
  },
  annotate_shortcut: {
    type: "string",
    path: ["annotate", "shortcut"],
    default: "Alt+Shift+KeyS" as string,
  },
  annotate_paste_shortcut: {
    type: "string",
    path: ["annotate", "paste_shortcut"],
    default: "Alt+Shift+KeyA" as string,
  },
  // Held only while an annotation records, so Shift alone is enough.
  annotate_pen_shortcut: {
    type: "string",
    path: ["annotate", "pen_shortcut"],
    default: "Shift+KeyC" as string,
  },
  // "screen" | "area" | "window": what an annotation records; an area or a
  // window is picked on screen first.
  annotate_target: {
    type: "string",
    path: ["annotate", "target"],
    default: "screen" as string,
  },
  annotate_clicks: {
    type: "boolean",
    path: ["annotate", "clicks"],
    default: true as boolean,
  },
  // Control held alone points while an annotation records.
  annotate_pointing: {
    type: "boolean",
    path: ["annotate", "pointing"],
    default: true as boolean,
  },
  // "#rrggbb"; blue is what clicks and pointing are shown in.
  annotate_ink_color: {
    type: "string",
    path: ["annotate", "ink_color"],
    default: "#ff3b30" as string,
  },
  // "week" | "month" | "forever"; see `anlg_annotate_core::retention::Preset`.
  annotate_retention: {
    type: "string",
    path: ["annotate", "retention"],
    default: "week" as string,
  },
  // Holds the last 15 seconds of the screen in memory, to save with
  // `replay_shortcut`. Off by default: it watches the screen all the time.
  replay_enabled: {
    type: "boolean",
    path: ["annotate", "replay_enabled"],
    default: false as boolean,
  },
  replay_shortcut: {
    type: "string",
    path: ["annotate", "replay_shortcut"],
    default: "Alt+Shift+KeyR" as string,
  },
  // Keeps pictures of the window in front and their text on this computer.
  // Off by default, for the same reason.
  screen_memory_enabled: {
    type: "boolean",
    path: ["screen_memory", "enabled"],
    default: false as boolean,
  },
  screen_memory_shortcut: {
    type: "string",
    path: ["screen_memory", "shortcut"],
    default: "" as string,
  },
  // JSON `{ apps: string[], websites: string[] }` the replay and the screen
  // memory leave out, besides `dictation_context_exclusions`.
  screen_history_exclusions: {
    type: "string",
    path: ["screen_memory", "exclusions"],
    default: "" as string,
  },
  // Also browsers that don't tell which of their windows are private.
  screen_memory_any_browser: {
    type: "boolean",
    path: ["screen_memory", "any_browser"],
    default: false as boolean,
  },
  screen_memory_keep_days: {
    type: "number",
    path: ["screen_memory", "keep_days"],
    default: 14 as number,
  },
  screen_memory_max_mb: {
    type: "number",
    path: ["screen_memory", "max_mb"],
    default: 2048 as number,
  },
  // Writes a recap of yesterday by itself, with the model below; without one,
  // recaps are off.
  screen_memory_daily_recap: {
    type: "boolean",
    path: ["screen_memory", "daily_recap"],
    default: false as boolean,
  },
  screen_memory_recap_provider: {
    type: "string",
    path: ["screen_memory", "recap_provider"],
    default: "" as string,
  },
  screen_memory_recap_model: {
    type: "string",
    path: ["screen_memory", "recap_model"],
    default: "" as string,
  },
  capture_enabled: {
    type: "boolean",
    path: ["capture", "enabled"],
    default: false as boolean,
  },
  capture_shortcut_area: {
    type: "string",
    path: ["capture", "shortcut_area"],
    default: "Alt+Shift+Digit4" as string,
  },
  capture_shortcut_fullscreen: {
    type: "string",
    path: ["capture", "shortcut_fullscreen"],
    default: "Alt+Shift+Digit3" as string,
  },
  capture_shortcut_window: {
    type: "string",
    path: ["capture", "shortcut_window"],
    default: "" as string,
  },
  capture_shortcut_record: {
    type: "string",
    path: ["capture", "shortcut_record"],
    default: "Alt+Shift+Digit5" as string,
  },
  capture_shortcut_gif: {
    type: "string",
    path: ["capture", "shortcut_gif"],
    default: "Alt+Shift+Digit6" as string,
  },
  // Modifiers alone, held while recording the screen to draw on it.
  capture_draw_shortcut: {
    type: "string",
    path: ["capture", "draw_shortcut"],
    default: "Shift" as string,
  },
  capture_replace_system_shortcuts: {
    type: "boolean",
    path: ["capture", "replace_system_shortcuts"],
    default: false as boolean,
  },
  // JSON of the area, fullscreen, record and gif shortcuts from before the
  // macOS ones replaced them; empty while they are not replaced.
  capture_shortcuts_before_replace: {
    type: "string",
    path: ["capture", "shortcuts_before_replace"],
    default: "" as string,
  },
  capture_copy_to_clipboard: {
    type: "boolean",
    path: ["capture", "copy_to_clipboard"],
    default: true as boolean,
  },
  capture_save_to_folder: {
    type: "boolean",
    path: ["capture", "save_to_folder"],
    default: true as boolean,
  },
  // Empty is the user's Downloads.
  capture_folder: {
    type: "string",
    path: ["capture", "folder"],
    default: "" as string,
  },
  capture_show_card: {
    type: "boolean",
    path: ["capture", "show_card"],
    default: true as boolean,
  },
  capture_open_editor: {
    type: "boolean",
    path: ["capture", "open_editor"],
    default: false as boolean,
  },
  capture_close_after_copy: {
    type: "boolean",
    path: ["capture", "close_after_copy"],
    default: true as boolean,
  },
  // "png" | "jpeg"
  capture_image_format: {
    type: "string",
    path: ["capture", "image_format"],
    default: "png" as string,
  },
  capture_show_cursor: {
    type: "boolean",
    path: ["capture", "show_cursor"],
    default: false as boolean,
  },
  capture_record_fps: {
    type: "number",
    path: ["capture", "record_fps"],
    default: 30 as number,
  },
  capture_record_scale: {
    type: "number",
    path: ["capture", "record_scale"],
    default: 1 as number,
  },
  capture_record_max_height: {
    type: "number",
    path: ["capture", "record_max_height"],
    default: 0 as number,
  },
  capture_record_codec: {
    type: "string",
    path: ["capture", "record_codec"],
    default: "h264" as string,
  },
  capture_record_cursor: {
    type: "boolean",
    path: ["capture", "record_cursor"],
    default: true as boolean,
  },
  capture_record_microphone: {
    type: "boolean",
    path: ["capture", "record_microphone"],
    default: false as boolean,
  },
  capture_record_system_audio: {
    type: "boolean",
    path: ["capture", "record_system_audio"],
    default: false as boolean,
  },
  capture_record_countdown: {
    type: "number",
    path: ["capture", "record_countdown"],
    default: 0 as number,
  },
  capture_record_camera: {
    type: "boolean",
    path: ["capture", "record_camera"],
    default: false as boolean,
  },
  capture_record_keys: {
    type: "boolean",
    path: ["capture", "record_keys"],
    default: false as boolean,
  },
  capture_adjust_area: {
    type: "boolean",
    path: ["capture", "adjust_area"],
    default: false as boolean,
  },
  capture_gif_fps: {
    type: "number",
    path: ["capture", "gif_fps"],
    default: 15 as number,
  },
  capture_gif_max_width: {
    type: "number",
    path: ["capture", "gif_max_width"],
    default: 720 as number,
  },
  export_directory: {
    type: "string",
    path: ["general", "export_directory"],
    default: "" as string,
  },
  export_format: {
    type: "string",
    path: ["general", "export_format"],
    default: "pdf" as string,
  },
  export_include_memo: {
    type: "boolean",
    path: ["general", "export_include_memo"],
    default: false as boolean,
  },
  export_include_summary: {
    type: "boolean",
    path: ["general", "export_include_summary"],
    default: true as boolean,
  },
  export_include_transcript: {
    type: "boolean",
    path: ["general", "export_include_transcript"],
    default: false as boolean,
  },
  autostart: {
    type: "boolean",
    path: ["general", "autostart"],
    default: false as boolean,
  },
  // Until turned off: no dictation history, no automatic meeting recording
  // or prompts, no Annotate, and dictation reads nothing around it.
  privacy_mode: {
    type: "boolean",
    path: ["general", "privacy_mode"],
    default: false as boolean,
  },
  automatic_updates: {
    type: "boolean",
    path: ["general", "automatic_updates"],
    default: true as boolean,
  },
  // Restarts into a downloaded update once nothing records, after a countdown.
  restart_to_update: {
    type: "boolean",
    path: ["general", "restart_to_update"],
    default: false as boolean,
  },
  // The list of what is left to set up, closed on the home screen.
  setup_checklist_hidden: {
    type: "boolean",
    path: ["general", "setup_checklist_hidden"],
    default: false as boolean,
  },
  auto_stop_meetings: {
    type: "boolean",
    path: ["general", "auto_stop_meetings"],
    default: true as boolean,
  },
  // JSON string[] of AUTO_RECORD_APPS keys whose calls start recording
  // without the meeting prompt.
  auto_record_meeting_apps: {
    type: "string",
    path: ["general", "auto_record_meeting_apps"],
    default: "[]" as string,
  },
  // Replaces `floating_bar_enabled`, which defaulted to on and was saved by the
  // whole settings form whether or not anyone chose it. The new key starts
  // every install with the bar off; older builds keep reading the old key.
  show_floating_bar: {
    type: "boolean",
    path: ["general", "show_floating_bar"],
    default: false as boolean,
  },
  floating_bar_opacity: {
    type: "number",
    path: ["general", "floating_bar_opacity"],
    default: 0.78 as number,
  },
  live_caption_opacity: {
    type: "number",
    path: ["general", "live_caption_opacity"],
    default: 0.3 as number,
  },
  live_caption_width: {
    type: "number",
    path: ["general", "live_caption_width"],
    default: 440 as number,
  },
  live_caption_line_count: {
    type: "number",
    path: ["general", "live_caption_line_count"],
    default: 1 as number,
  },
  live_caption_position: {
    type: "string",
    path: ["general", "live_caption_position"],
    default: "topCenter" as string,
  },
  live_caption_minimized: {
    type: "boolean",
    path: ["general", "live_caption_minimized"],
    default: true as boolean,
  },
  show_app_in_dock: {
    type: "boolean",
    path: ["general", "show_app_in_dock"],
    default: true as boolean,
  },
  show_tray_icon: {
    type: "boolean",
    path: ["general", "show_tray_icon"],
    default: true as boolean,
  },
  start_in_tray: {
    type: "boolean",
    path: ["general", "start_in_tray"],
    default: false as boolean,
  },
  use_24_hour_time: {
    type: "boolean",
    path: ["general", "use_24_hour_time"],
    synced: true,
    default: false as boolean,
  },
  theme: {
    type: "string",
    path: ["general", "theme"],
    default: "system" as string,
    synced: true,
  },
  // An `AccentColor` of `~/shared/theme/accent`.
  accent_color: {
    type: "string",
    path: ["general", "accent_color"],
    default: "default" as string,
    synced: true,
  },
  // Per device: a comfortable size depends on the display.
  zoom_factor: {
    type: "number",
    path: ["general", "zoom_factor"],
    default: 1 as number,
  },
  app_icon: {
    type: "string",
    path: ["general", "app_icon"],
    default: "default" as string,
    synced: true,
  },
  sidebar_show_folder: {
    type: "boolean",
    path: ["general", "sidebar_show_folder"],
    default: true as boolean,
    synced: true,
  },
  sidebar_show_tags: {
    type: "boolean",
    path: ["general", "sidebar_show_tags"],
    default: false as boolean,
    synced: true,
  },
  save_recordings: {
    type: "boolean",
    path: ["general", "save_recordings"],
    default: true as boolean,
  },
  audio_retention: {
    type: "string",
    path: ["general", "audio_retention"],
    default: "forever" as string,
  },
  transcript_hide_fillers: {
    type: "boolean",
    path: ["general", "transcript_hide_fillers"],
    default: true as boolean,
  },
  // Colors words the transcription model was unsure of, where it says so.
  transcript_show_confidence: {
    type: "boolean",
    path: ["general", "transcript_show_confidence"],
    default: false as boolean,
  },
  transcript_retention: {
    type: "string",
    path: ["general", "transcript_retention"],
    default: "forever" as string,
  },
  remember_speakers: {
    type: "boolean",
    path: ["general", "remember_speakers"],
    default: true as boolean,
  },
  refine_speakers: {
    type: "boolean",
    path: ["general", "refine_speakers"],
    default: true as boolean,
  },
  microphone_device: {
    type: "string",
    path: ["general", "microphone_device"],
    default: "" as string,
  },
  // JSON object of microphone name to the input it records, counted from 1,
  // for audio interfaces with a different source on each input; a microphone
  // left out records the mix of all its inputs.
  // Suggests people from the macOS Contacts app while adding participants;
  // off by default, since it asks for access to the address book.
  participants_from_macos_contacts: {
    type: "boolean",
    path: ["general", "participants_from_macos_contacts"],
    default: false as boolean,
  },
  microphone_input_channels: {
    type: "string",
    path: ["general", "microphone_input_channels"],
    default: "{}" as string,
  },
  notification_disabled: {
    type: "boolean",
    path: ["notification", "disabled"],
    default: false as boolean,
  },
  forgot_to_record_autostart: {
    type: "boolean",
    path: ["notification", "forgot_to_record_autostart"],
    default: true as boolean,
  },
  notification_detect: {
    type: "boolean",
    path: ["notification", "detect"],
    default: true as boolean,
  },
  camera_meeting_detect: {
    type: "boolean",
    path: ["notification", "detect_camera"],
    default: false as boolean,
  },
  notification_summary_complete: {
    type: "boolean",
    path: ["notification", "summary_complete"],
    default: true as boolean,
  },
  notification_recording: {
    type: "boolean",
    path: ["notification", "recording"],
    default: true as boolean,
  },
  notification_completion_sound: {
    type: "boolean",
    path: ["notification", "completion_sound"],
    default: true as boolean,
  },
  notification_completion_sound_name: {
    type: "string",
    path: ["notification", "completion_sound_name"],
    default: "ready" as string,
  },
  respect_dnd: {
    type: "boolean",
    path: ["notification", "respect_dnd"],
    default: false as boolean,
  },
  notification_bounce: {
    type: "boolean",
    path: ["notification", "bounce"],
    default: true as boolean,
  },
  // Retained so the general setting can honor existing per-event preferences.
  notification_bounce_summary: {
    type: "boolean",
    path: ["notification", "bounce_summary"],
    default: true as boolean,
  },
  notification_bounce_transcript: {
    type: "boolean",
    path: ["notification", "bounce_transcript"],
    default: true as boolean,
  },
  lock_app: {
    type: "boolean",
    path: ["general", "lock_app"],
    default: false as boolean,
  },
  // Read natively at startup, so the first window opens hidden too.
  hide_windows_from_screen_share: {
    type: "boolean",
    path: ["general", "hide_windows_from_screen_share"],
    default: false as boolean,
  },
  // The kinds of private data hidden from online AI services, as a JSON array;
  // Rust reads it too (`crates/pii`, which has the same default).
  privacy_redact_kinds: {
    type: "string",
    path: ["general", "privacy_redact_kinds"],
    default: '["cards","documents","secrets"]' as string,
  },
  // What the app shows when it opens: "tasks" or "notes".
  // JSON by setting key: `more`, the shortcuts beside the one the setting
  // holds, or `off`, all of them while the shortcut is turned off.
  shortcut_bindings: {
    type: "string",
    path: ["general", "shortcut_bindings"],
    default: "{}" as string,
  },
  home_screen: {
    type: "string",
    path: ["general", "home_screen"],
    default: "tasks" as string,
  },
  // Opens the command palette inside Librelog; empty turns it off.
  command_palette_shortcut: {
    type: "string",
    path: ["general", "command_palette_shortcut"],
    default: DEFAULT_COMMAND_PALETTE_SHORTCUT as string,
  },
  // Starts or stops the meeting recording from any app; empty leaves it
  // unbound.
  meeting_shortcut: {
    type: "string",
    path: ["general", "meeting_shortcut"],
    default: "" as string,
  },
  // Minutes without sound on either channel before a meeting stops, after a
  // countdown; 0 never stops it for silence.
  meeting_silence_stop_minutes: {
    type: "number",
    path: ["general", "meeting_silence_stop_minutes"],
    default: 0 as number,
  },
  // Hours a meeting may record before it stops, after a countdown; 0 leaves
  // only the 12-hour limit.
  meeting_max_duration_hours: {
    type: "number",
    path: ["general", "meeting_max_duration_hours"],
    default: 0 as number,
  },
  // JSON string[] of microphone names, most preferred first: the first one
  // connected records, ahead of `microphone_device`.
  microphone_priority: {
    type: "string",
    path: ["general", "microphone_priority"],
    default: "[]" as string,
  },
  consent_auto_send_chat: {
    type: "boolean",
    path: ["general", "consent_auto_send_chat"],
    default: false as boolean,
  },
  capture_meeting_chat: {
    type: "boolean",
    path: ["general", "capture_meeting_chat"],
    default: false as boolean,
  },
  capture_shared_screens: {
    type: "boolean",
    path: ["general", "capture_shared_screens"],
    default: false as boolean,
  },
  // Off by default: each new screen is a picture sent to the model chosen
  // here, which may be a cloud one. Empty until one is chosen.
  meeting_screen_descriptions: {
    type: "boolean",
    path: ["general", "screen_descriptions"],
    default: false as boolean,
  },
  meeting_screen_descriptions_provider: {
    type: "string",
    path: ["general", "screen_descriptions_provider"],
    default: "" as string,
  },
  meeting_screen_descriptions_model: {
    type: "string",
    path: ["general", "screen_descriptions_model"],
    default: "" as string,
  },
  meeting_screen_descriptions_in_summary: {
    type: "boolean",
    path: ["general", "screen_descriptions_in_summary"],
    default: false as boolean,
  },
  // Off by default: each pass is another call to the selected model about
  // every three minutes of meeting, billed to BYOK keys.
  meeting_live_chapters: {
    type: "boolean",
    path: ["general", "live_chapters"],
    default: false as boolean,
  },
  // Pauses media players while a meeting records, as "Pause media" does for
  // dictation.
  meeting_pause_media: {
    type: "boolean",
    path: ["general", "meeting_pause_media"],
    default: false as boolean,
  },
  // Silences the microphone in the meeting recording while you dictate into
  // another app.
  meeting_exclude_dictation: {
    type: "boolean",
    path: ["general", "meeting_exclude_dictation"],
    default: false as boolean,
  },
  // Transcribes a meeting, live and after, with its steady noise cut; the
  // recording keeps the original audio.
  meeting_noise_cleanup: {
    type: "boolean",
    path: ["general", "meeting_noise_cleanup"],
    default: false as boolean,
  },
  // Transcribes only the enrolled person from the meeting's microphone; the
  // recording keeps everyone.
  meeting_own_voice_only: {
    type: "boolean",
    path: ["general", "meeting_own_voice_only"],
    default: false as boolean,
  },
  // JSON string[] of words or phrases that raise an alert when the other side
  // of a recording meeting says them. Empty turns the radar off.
  // Experimental: labels the call's voices live for engines that return no
  // speakers, with an embedding of each finished stretch of call audio.
  meeting_live_diarization: {
    type: "boolean",
    path: ["general", "meeting_live_diarization"],
    default: false as boolean,
  },
  // Reads in the call app's window who is speaking, to name the lines.
  meeting_speaker_names: {
    type: "boolean",
    path: ["general", "meeting_speaker_names"],
    default: false as boolean,
  },
  // Lets Librelog's browser extension start and name a Google Meet recording.
  browser_extension_enabled: {
    type: "boolean",
    path: ["general", "browser_extension_enabled"],
    default: false as boolean,
  },
  // The camera the extension chooses in Meet, by its name there; "" keeps it.
  browser_extension_camera: {
    type: "string",
    path: ["general", "browser_extension_camera"],
    default: "" as string,
  },
  // Where a meeting takes the computer's audio from: "" for all of it, or a
  // `device:<id>` / `app:<name>` value from listMeetingAudioSources.
  meeting_audio_source: {
    type: "string",
    path: ["general", "meeting_audio_source"],
    default: "" as string,
  },
  // How macOS captures the computer's audio: "core-audio" or
  // "screen-capture-kit".
  macos_system_audio: {
    type: "string",
    path: ["general", "macos_system_audio"],
    default: "core-audio" as string,
  },
  // Experimental voice filter for calls while dictating, heard by the apps that
  // use Librelog Microphone (crates/virtual-mic).
  voice_filter_enabled: {
    type: "boolean",
    path: ["dictation", "voice_filter_enabled"],
    default: false as boolean,
  },
  voice_filter_mode: {
    type: "string",
    path: ["dictation", "voice_filter_mode"],
    default: "muffled" as string,
  },
  meeting_word_radar: {
    type: "string",
    path: ["general", "meeting_word_radar"],
    default: "[]" as string,
  },
  meeting_app_log: {
    type: "boolean",
    path: ["general", "meeting_app_log"],
    default: false as boolean,
  },
  ai_language: {
    type: "string",
    path: ["language", "ai_language"],
    default: "en" as string,
  },
  spoken_languages: {
    type: "string",
    path: ["language", "spoken_languages"],
    default: "[]" as string,
  },
  // Leaves the spoken language to the speech model, for models that detect
  // it; the others keep the main and spoken languages.
  spoken_language_auto: {
    type: "boolean",
    path: ["language", "spoken_language_auto"],
    default: false as boolean,
  },
  summary_use_main_language: {
    type: "boolean",
    path: ["language", "summary_use_main_language"],
    default: false as boolean,
  },
  personalization_dictionary_terms: {
    type: "string",
    path: ["personalization", "dictionary_terms"],
    default: "[]" as string,
  },
  // JSON `[{ term, soundsLike }]`: how speech-to-text tends to mishear a
  // Dictionary term. Kept apart from the terms, which older builds read as a
  // list of strings, so going back to one keeps the terms.
  personalization_dictionary_sounds_like: {
    type: "string",
    path: ["personalization", "dictionary_sounds_like"],
    default: "[]" as string,
  },
  // JSON `[{ term, soundsLike }]`: Dictionary terms turned off. Kept out of
  // the terms so everything that reads them skips these without knowing.
  personalization_dictionary_disabled: {
    type: "string",
    path: ["personalization", "dictionary_disabled"],
    default: "[]" as string,
  },
  // JSON `[{ from, to }]`: a phrase said in dictation and what is typed instead.
  personalization_dictionary_replacements: {
    type: "string",
    path: ["personalization", "dictionary_replacements"],
    default: "[]" as string,
  },
  // How strongly speech-to-text leans on Dictionary terms: "off", "light",
  // "normal" (each model's own weight, as before) or "strong".
  personalization_dictionary_strength: {
    type: "string",
    path: ["personalization", "dictionary_strength"],
    default: "normal" as string,
  },
  // How close a word must be to a Dictionary term to be written as it:
  // "off", "low", "medium" or "high" (dictation-core's `FuzzySensitivity`).
  personalization_dictionary_fuzzy: {
    type: "string",
    path: ["personalization", "dictionary_fuzzy"],
    default: "off" as string,
  },
  // Writes misheard spellings as their terms in transcripts saved after a meeting.
  personalization_dictionary_meetings: {
    type: "boolean",
    path: ["personalization", "dictionary_meetings"],
    default: false as boolean,
  },
  custom_summary_instructions: {
    type: "string",
    path: ["personalization", "custom_summary_instructions"],
    default: "" as string,
  },
  custom_summary_instructions_token_aware: {
    type: "boolean",
    path: ["personalization", "custom_summary_instructions_token_aware"],
    default: false as boolean,
  },
  auto_summary_prompt: {
    type: "string",
    path: ["ai", "auto_summary_prompt"],
    default: "" as string,
  },
  // Summarizes each meeting, imported recording and retranscription by
  // itself; when off, summaries are generated only on request.
  auto_summary: {
    type: "boolean",
    path: ["ai", "auto_summary"],
    default: true as boolean,
  },
  // Lets a note's text fill the window instead of a centered column.
  note_full_width: {
    type: "boolean",
    path: ["general", "note_full_width"],
    default: false as boolean,
  },
  // After a summary of a meeting in no folder, asks the model which of the
  // existing folders fits it and offers to move it there.
  summary_suggest_folder: {
    type: "boolean",
    path: ["ai", "summary_suggest_folder"],
    default: true as boolean,
  },
  // After a summary, asks the model for the note's tags and offers them.
  summary_suggest_tags: {
    type: "boolean",
    path: ["ai", "summary_suggest_tags"],
    default: true as boolean,
  },
  // Lets the suggested tags include ones that no note has yet.
  summary_suggest_new_tags: {
    type: "boolean",
    path: ["ai", "summary_suggest_new_tags"],
    default: false as boolean,
  },
  // Adds the suggested tags without asking.
  summary_accept_tags: {
    type: "boolean",
    path: ["ai", "summary_accept_tags"],
    default: false as boolean,
  },
  // Shows a note's tags on its tasks, and finds the tasks by them.
  tasks_inherit_note_tags: {
    type: "boolean",
    path: ["general", "tasks_inherit_note_tags"],
    default: true as boolean,
  },
  // Shows the tags of dictations and captures.
  tag_captures_and_dictations: {
    type: "boolean",
    path: ["general", "tag_captures_and_dictations"],
    default: true as boolean,
  },
  // Indexes meetings with a local sentence model, downloaded when turned
  // on, for search by meaning in the app, the chat, the CLI and MCP. The
  // plugin's indexer reads this row natively.
  semantic_search: {
    type: "boolean",
    path: ["ai", "semantic_search"],
    default: false as boolean,
  },
  // Who the user is, added to every summary and chat prompt.
  profile_role: {
    type: "string",
    path: ["personalization", "profile_role"],
    default: "" as string,
  },
  profile_about_me: {
    type: "string",
    path: ["personalization", "profile_about_me"],
    default: "" as string,
  },
  // JSON `[{ id, name, text }]`: chat prompts run by typing "/name".
  chat_saved_prompts: {
    type: "string",
    path: ["chat", "saved_prompts"],
    default: "[]" as string,
  },
  // The person's own MCP servers, whose tools the chat can call (JSON list).
  // Starts and ends talking with the chat; empty leaves it off.
  // Opens a diff to accept before the chat changes a summary, instead of
  // changing it at once with an undo.
  chat_review_summary_edits: {
    type: "boolean",
    path: ["ai", "chat_review_summary_edits"],
    default: false as boolean,
  },
  voice_chat_shortcut: {
    type: "string",
    path: ["chat", "voice_shortcut"],
    default: "" as string,
  },
  chat_mcp_servers: {
    type: "string",
    path: ["chat", "mcp_servers"],
    default: "[]" as string,
  },
  // Skills (SKILL.md files) the person added for the chat: JSON
  // `[{ id, name, description, content, enabled }]`.
  chat_skills: {
    type: "string",
    path: ["chat", "skills"],
    default: "[]" as string,
  },
  ignored_platforms: {
    type: "string",
    path: ["notification", "ignored_platforms"],
    default: "[]" as string,
  },
  included_platforms: {
    type: "string",
    path: ["notification", "included_platforms"],
    default: "[]" as string,
  },
  mic_active_threshold: {
    type: "number",
    path: ["notification", "mic_active_threshold"],
    default: 15 as number,
  },
  current_llm_provider: {
    type: "string",
    path: ["ai", "current_llm_provider"],
  },
  current_llm_model: {
    type: "string",
    path: ["ai", "current_llm_model"],
  },
  current_llm_reasoning_effort: {
    type: "string",
    path: ["ai", "current_llm_reasoning_effort"],
    default: "default" as string,
  },
  // JSON `{ "provider:model": { temperature, topP, maxTokens, contextWindow } }`
  // for summaries; a model without an entry keeps the provider's defaults.
  llm_model_parameters: {
    type: "string",
    path: ["ai", "model_parameters"],
    default: "{}" as string,
  },
  current_stt_provider: {
    type: "string",
    path: ["ai", "current_stt_provider"],
  },
  current_stt_model: {
    type: "string",
    path: ["ai", "current_stt_model"],
  },
  // A transcription model just for dictation or for Annotate; both empty uses
  // the notes' one.
  dictation_stt_provider: {
    type: "string",
    path: ["dictation", "stt_provider"],
    default: "" as string,
  },
  dictation_stt_model: {
    type: "string",
    path: ["dictation", "stt_model"],
    default: "" as string,
  },
  annotate_stt_provider: {
    type: "string",
    path: ["annotate", "stt_provider"],
    default: "" as string,
  },
  annotate_stt_model: {
    type: "string",
    path: ["annotate", "stt_model"],
    default: "" as string,
  },
  // A model just for the chat; both empty uses the selected AI model.
  assistant_llm_provider: {
    type: "string",
    path: ["ai", "assistant_llm_provider"],
    default: "" as string,
  },
  assistant_llm_model: {
    type: "string",
    path: ["ai", "assistant_llm_model"],
    default: "" as string,
  },
  local_stt_model_path: {
    type: "string",
    path: ["ai", "local_stt_model_path"],
    default: "" as string,
  },
  // Where the GGUF engine runs speech: "auto", "gpu" or "cpu". The local STT
  // server reads it when it loads a model.
  local_stt_device: {
    type: "string",
    path: ["ai", "local_stt_device"],
    default: "auto" as string,
  },
  // When an idle on-device model unloads: "immediately", "<minutes>m" or
  // "never". The local STT plugin applies it to the running engines.
  local_model_unload: {
    type: "string",
    path: ["ai", "local_model_unload"],
    default: "1m" as string,
  },
  local_model_prewarm: {
    type: "boolean",
    path: ["ai", "local_model_prewarm"],
    default: false as boolean,
  },
  // Experimental: Settings offers a speed test of the downloaded on-device
  // models, timed on a kept dictation, and suggests the one that keeps up.
  local_stt_speed_test: {
    type: "boolean",
    path: ["ai", "local_stt_speed_test"],
    default: false as boolean,
  },
  // Experimental: the built-in model server drafts tokens from the prompt
  // (prompt lookup decoding). The local LLM plugin reads it at each start.
  local_llm_speculative: {
    type: "boolean",
    path: ["ai", "local_llm_speculative"],
    default: false as boolean,
  },
  // Selects the best downloaded local model for the languages spoken, while a
  // local model is in use.
  stt_auto_model_per_language: {
    type: "boolean",
    path: ["ai", "stt_auto_model_per_language"],
    default: false as boolean,
  },
  // The model a failed transcription is tried again with; empty for none.
  stt_fallback_provider: {
    type: "string",
    path: ["ai", "stt_fallback_provider"],
    default: "" as string,
  },
  stt_fallback_model: {
    type: "string",
    path: ["ai", "stt_fallback_model"],
    default: "" as string,
  },
  // The model a failed summary or title is written with instead; empty for
  // none.
  summary_fallback_provider: {
    type: "string",
    path: ["ai", "summary_fallback_provider"],
    default: "" as string,
  },
  summary_fallback_model: {
    type: "string",
    path: ["ai", "summary_fallback_model"],
    default: "" as string,
  },
  timezone: {
    type: "string",
    path: ["general", "timezone"],
  },
  week_start: {
    type: "string",
    path: ["general", "week_start"],
    synced: true,
  },
  // How the app's own requests reach the internet: "system" (the system's
  // proxy, if any), "direct" or "custom" with `network_proxy_url`. Servers on
  // this computer are always reached directly.
  network_proxy: {
    type: "string",
    path: ["general", "network_proxy"],
    default: "system" as string,
  },
  network_proxy_url: {
    type: "string",
    path: ["general", "network_proxy_url"],
    default: "" as string,
  },
  selected_template_id: {
    type: "string",
    path: ["general", "selected_template_id"],
  },
  automation_draft_template: {
    type: "string",
    path: ["automations", "draft_template"],
    default: "" as string,
  },
  automation_workflows: {
    type: "string",
    path: ["automations", "workflows"],
    default: "[]" as string,
  },
  automation_workflows_extended: {
    type: "string",
    path: ["automations", "workflows_extended"],
    default: "" as string,
  },
  // A profile of your work for AI agents (priorities, people, glossary),
  // written from your recent meetings and read by the MCP server.
  agent_profile_doc: {
    type: "string",
    path: ["automations", "agent_profile_doc"],
    default: "" as string,
  },
  agent_profile_updated_at: {
    type: "string",
    path: ["automations", "agent_profile_updated_at"],
    default: "" as string,
  },
  // Rewrites the agent profile once a week while the app is open.
  agent_profile_auto_update: {
    type: "boolean",
    path: ["automations", "agent_profile_auto_update"],
    default: false as boolean,
  },
  // Records the whole screen, without sound, while a meeting records and
  // attaches the video to the note; experimental, so off by default.
  meeting_screen_video: {
    type: "boolean",
    path: ["general", "meeting_screen_video"],
    default: false as boolean,
  },
  // Adds facts from new meetings to topic pages once a day while the app is
  // open; off by default, since it sends meetings to the AI model.
  knowledge_base_enabled: {
    type: "boolean",
    path: ["automations", "knowledge_base_enabled"],
    default: false as boolean,
  },
  // JSON KnowledgeTopic[] (automations/knowledge-base.ts).
  knowledge_base_topics: {
    type: "string",
    path: ["automations", "knowledge_base_topics"],
    default: "[]" as string,
  },
  // Where the next update starts reading meetings.
  knowledge_base_updated_at: {
    type: "string",
    path: ["automations", "knowledge_base_updated_at"],
    default: "" as string,
  },
  automation_markdown_export_enabled: {
    type: "boolean",
    path: ["automations", "markdown_export_enabled"],
    default: false as boolean,
  },
  automation_markdown_export_directory: {
    type: "string",
    path: ["automations", "markdown_export_directory"],
    default: "" as string,
  },
  // Audio files dropped into this folder are imported and transcribed into
  // new notes.
  watched_folder_enabled: {
    type: "boolean",
    path: ["automations", "watched_folder_enabled"],
    default: false as boolean,
  },
  watched_folder_path: {
    type: "string",
    path: ["automations", "watched_folder_path"],
    default: "" as string,
  },
  // Comma-separated extensions; empty imports every supported audio type.
  watched_folder_extensions: {
    type: "string",
    path: ["automations", "watched_folder_extensions"],
    default: "m4a, mp3, wav" as string,
  },
  // An existing folder the new notes are filed in; empty leaves them unfiled.
  watched_folder_destination: {
    type: "string",
    path: ["automations", "watched_folder_destination"],
    default: "" as string,
  },
  automation_markdown_export_last_run: {
    type: "string",
    path: ["automations", "markdown_export_last_run"],
    default: "" as string,
  },
  automation_markdown_export_files: {
    type: "string",
    path: ["automations", "markdown_export_files"],
    default: "" as string,
  },
  // A folder with one Markdown file per meeting that the local-api plugin
  // rewrites after every edit. Off until a folder is chosen and it is enabled.
  automation_markdown_mirror_enabled: {
    type: "boolean",
    path: ["automations", "markdown_mirror_enabled"],
    default: false as boolean,
  },
  automation_markdown_mirror_directory: {
    type: "string",
    path: ["automations", "markdown_mirror_directory"],
    default: "" as string,
  },
  // JSON MarkdownExportOptions; empty uses the export defaults.
  automation_markdown_mirror_options: {
    type: "string",
    path: ["automations", "markdown_mirror_options"],
    default: "" as string,
  },
  automation_markdown_mirror_last_run: {
    type: "string",
    path: ["automations", "markdown_mirror_last_run"],
    default: "" as string,
  },
  // Commands run on this computer before or after a meeting or a dictation;
  // the hooks plugin reads them natively. Off by default.
  external_hooks_enabled: {
    type: "boolean",
    path: ["hooks", "enabled"],
    default: false as boolean,
  },
  hook_before_meeting: {
    type: "string",
    path: ["hooks", "before_meeting"],
    default: "" as string,
  },
  hook_after_meeting: {
    type: "string",
    path: ["hooks", "after_meeting"],
    default: "" as string,
  },
  hook_before_dictation: {
    type: "string",
    path: ["hooks", "before_dictation"],
    default: "" as string,
  },
  // Gets the dictation's text on standard input.
  hook_after_dictation: {
    type: "string",
    path: ["hooks", "after_dictation"],
    default: "" as string,
  },
  hook_timeout_seconds: {
    type: "number",
    path: ["hooks", "timeout_seconds"],
    default: 30 as number,
  },
  external_hooks_last_run: {
    type: "string",
    path: ["hooks", "last_run"],
    default: "" as string,
  },
  // Off by default: other apps reach the on-device model only once turned on.
  local_transcription_api_enabled: {
    type: "boolean",
    path: ["local_api", "transcription_enabled"],
    default: false as boolean,
  },
  local_transcription_api_port: {
    type: "number",
    path: ["local_api", "transcription_port"],
    default: 47_810 as number,
  },
  local_transcription_api_max_upload_mb: {
    type: "number",
    path: ["local_api", "transcription_max_upload_mb"],
    default: 100 as number,
  },
  // One origin per line; empty refuses every request from a web page.
  local_transcription_api_allowed_origins: {
    type: "string",
    path: ["local_api", "transcription_allowed_origins"],
    default: "" as string,
  },
  // The coding agent chosen last, and the folder it works in.
  coding_agent: {
    type: "string",
    path: ["coding_agent", "agent"],
    default: "" as string,
  },
  coding_agent_folder: {
    type: "string",
    path: ["coding_agent", "folder"],
    default: "" as string,
  },
  // Speaks a task for the coding agent; empty leaves it off.
  coding_task_shortcut: {
    type: "string",
    path: ["coding_agent", "task_shortcut"],
    default: "" as string,
  },
  // Off by default: stdio needs no open port.
  mcp_http_enabled: {
    type: "boolean",
    path: ["local_api", "mcp_http_enabled"],
    default: false as boolean,
  },
  mcp_http_port: {
    type: "number",
    path: ["local_api", "mcp_http_port"],
    default: 47_811 as number,
  },
} as const;

export type SettingKey = keyof typeof SETTING_DEFINITIONS;

// Keys marked `synced` persist to the synced_preferences table instead of the
// app_settings table.
export const SYNCED_SETTING_KEYS: ReadonlySet<SettingKey> = new Set(
  (Object.keys(SETTING_DEFINITIONS) as SettingKey[]).filter(
    (key) => "synced" in SETTING_DEFINITIONS[key],
  ),
);

type SettingTypeMap = {
  boolean: boolean;
  number: number;
  string: string;
};

export type SettingValue<K extends SettingKey> =
  SettingTypeMap[(typeof SETTING_DEFINITIONS)[K]["type"]];

export type SettingValues = {
  [K in SettingKey]?: SettingValue<K>;
};
