// Written by `UPDATE_SETTINGS=1 cargo test -p settings-core` from
// crates/settings-core/src/table.rs. Do not edit.

const userAgent =
  typeof navigator === "undefined" ? "" : navigator.userAgent;

const perSystem = (macos: string, windows: string, other: string): string =>
  userAgent.includes("Macintosh")
    ? macos
    : userAgent.includes("Windows")
      ? windows
      : other;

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
  dictation_live_typing: {
    type: "boolean",
    path: ["dictation", "live_typing"],
    default: false as boolean,
  },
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
  dictation_shortcut: {
    type: "string",
    path: ["dictation", "shortcut"],
    default: perSystem("DoubleTap+AltLeft", "Control+Alt+Space", "Control+Alt+Space") as string,
  },
  dictation_hold_hints_shown: {
    type: "number",
    path: ["dictation", "hold_hints_shown"],
    default: 0 as number,
  },
  dictation_shortcuts: {
    type: "string",
    path: ["dictation", "shortcuts"],
    default: perSystem("[\"DoubleTap+AltLeft\"]", "[\"Control+Alt+Space\"]", "[\"Control+Alt+Space\"]") as string,
  },
  dictation_warm_microphone: {
    type: "boolean",
    path: ["dictation", "warm_microphone"],
    default: false as boolean,
  },
  dictation_keep_microphone_open_seconds: {
    type: "number",
    path: ["dictation", "keep_microphone_open_seconds"],
    default: 0 as number,
  },
  dictation_voice_isolation: {
    type: "boolean",
    path: ["dictation", "voice_isolation"],
    default: false as boolean,
  },
  dictation_noise_reduction: {
    type: "boolean",
    path: ["dictation", "noise_reduction"],
    default: false as boolean,
  },
  dictation_own_voice_only: {
    type: "boolean",
    path: ["dictation", "own_voice_only"],
    default: false as boolean,
  },
  dictation_avoid_bluetooth_microphone: {
    type: "boolean",
    path: ["dictation", "avoid_bluetooth_microphone"],
    default: true as boolean,
  },
  dictation_clamshell_microphone: {
    type: "string",
    path: ["dictation", "clamshell_microphone"],
    default: "" as string,
  },
  dictation_hands_free: {
    type: "boolean",
    path: ["dictation", "hands_free"],
    default: true as boolean,
  },
  dictation_stop_phrase: {
    type: "boolean",
    path: ["dictation", "stop_phrase"],
    default: false as boolean,
  },
  dictation_stop_phrase_text: {
    type: "string",
    path: ["dictation", "stop_phrase_text"],
    default: "" as string,
  },
  dictation_wake_word: {
    type: "boolean",
    path: ["dictation", "wake_word"],
    default: false as boolean,
  },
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
  dictation_shortcut_modes: {
    type: "string",
    path: ["dictation", "shortcut_modes"],
    default: "[]" as string,
  },
  dictation_cancel_shortcut: {
    type: "string",
    path: ["dictation", "cancel_shortcut"],
    default: "Escape" as string,
  },
  dictation_raw_shortcut: {
    type: "string",
    path: ["dictation", "raw_shortcut"],
    default: "" as string,
  },
  dictation_cleanup_shortcut: {
    type: "string",
    path: ["dictation", "cleanup_shortcut"],
    default: "" as string,
  },
  dictation_memo_shortcut: {
    type: "string",
    path: ["dictation", "memo_shortcut"],
    default: "" as string,
  },
  dictation_paste_raw_shortcut: {
    type: "string",
    path: ["dictation", "paste_raw_shortcut"],
    default: "" as string,
  },
  dictation_undo_shortcut: {
    type: "string",
    path: ["dictation", "undo_shortcut"],
    default: "" as string,
  },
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
  dictation_language: {
    type: "string",
    path: ["dictation", "language"],
    default: "" as string,
  },
  dictation_language_suggestions: {
    type: "boolean",
    path: ["dictation", "language_suggestions"],
    default: true as boolean,
  },
  dictation_language_dismissed: {
    type: "string",
    path: ["dictation", "language_dismissed"],
    default: "[]" as string,
  },
  dictation_repeat_shortcut: {
    type: "string",
    path: ["dictation", "repeat_shortcut"],
    default: "" as string,
  },
  dictation_silence_stop_seconds: {
    type: "number",
    path: ["dictation", "silence_stop_seconds"],
    default: 0 as number,
  },
  dictation_send_phrase: {
    type: "boolean",
    path: ["dictation", "send_phrase"],
    default: false as boolean,
  },
  dictation_send_phrase_text: {
    type: "string",
    path: ["dictation", "send_phrase_text"],
    default: "" as string,
  },
  dictation_assistant_name: {
    type: "string",
    path: ["dictation", "assistant_name"],
    default: "" as string,
  },
  dictation_answer_panel: {
    type: "boolean",
    path: ["dictation", "answer_panel"],
    default: false as boolean,
  },
  dictation_voice_edit_preview: {
    type: "boolean",
    path: ["dictation", "voice_edit_preview"],
    default: false as boolean,
  },
  dictation_translate_to: {
    type: "string",
    path: ["dictation", "translate_to"],
    default: "" as string,
  },
  dictation_scratchpad_shortcut: {
    type: "string",
    path: ["dictation", "scratchpad_shortcut"],
    default: "" as string,
  },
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
    default: perSystem("Alt+Shift+KeyV", "Control+Alt+Shift+KeyV", "Control+Alt+KeyV") as string,
  },
  dictation_presets: {
    type: "string",
    path: ["dictation", "presets"],
    default: "[]" as string,
  },
  dictation_preset_shortcut: {
    type: "string",
    path: ["dictation", "preset_shortcut"],
    default: "" as string,
  },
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
  dictation_clipboard_phrase: {
    type: "boolean",
    path: ["dictation", "clipboard_phrase"],
    default: false as boolean,
  },
  dictation_clipboard_phrase_text: {
    type: "string",
    path: ["dictation", "clipboard_phrase_text"],
    default: "" as string,
  },
  dictation_typed_text_shortcut: {
    type: "string",
    path: ["dictation", "typed_text_shortcut"],
    default: "" as string,
  },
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
  dictation_audio_speakers_only: {
    type: "boolean",
    path: ["dictation", "audio_speakers_only"],
    default: false as boolean,
  },
  dictation_hud_position: {
    type: "string",
    path: ["dictation", "hud_position"],
    default: "top" as string,
  },
  dictation_hud_follow_pointer: {
    type: "boolean",
    path: ["dictation", "hud_follow_pointer"],
    default: false as boolean,
  },
  dictation_hud_bottom_gap: {
    type: "number",
    path: ["dictation", "hud_bottom_gap"],
    default: 24 as number,
  },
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
  dictation_audio_retention: {
    type: "string",
    path: ["dictation", "audio_retention"],
    default: "history" as string,
  },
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
  dictation_history_keep_cancelled: {
    type: "boolean",
    path: ["dictation", "history_keep_cancelled"],
    default: false as boolean,
  },
  dictation_cleanup: {
    type: "boolean",
    path: ["dictation", "cleanup"],
    default: false as boolean,
  },
  dictation_cleanup_instructions: {
    type: "string",
    path: ["dictation", "cleanup_instructions"],
    default: "" as string,
  },
  dictation_cleanup_prompts: {
    type: "string",
    path: ["dictation", "cleanup_prompts"],
    default: "[]" as string,
  },
  dictation_cleanup_prompt: {
    type: "string",
    path: ["dictation", "cleanup_prompt"],
    default: "" as string,
  },
  dictation_code_commands: {
    type: "boolean",
    path: ["dictation", "code_commands"],
    default: false as boolean,
  },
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
  dictation_scripts: {
    type: "string",
    path: ["dictation", "scripts"],
    default: "[]" as string,
  },
  dictation_cleanup_deadline_seconds: {
    type: "number",
    path: ["dictation", "cleanup_deadline_seconds"],
    default: 6 as number,
  },
  dictation_voice_prompt: {
    type: "boolean",
    path: ["dictation", "voice_prompt"],
    default: false as boolean,
  },
  dictation_voice_prompt_phrase: {
    type: "string",
    path: ["dictation", "voice_prompt_phrase"],
    default: "" as string,
  },
  dictation_style: {
    type: "string",
    path: ["dictation", "style"],
    default: "literal" as string,
  },
  dictation_typing_wpm: {
    type: "number",
    path: ["dictation", "typing_wpm"],
    default: 40 as number,
  },
  dictation_neutral_voice: {
    type: "boolean",
    path: ["dictation", "neutral_voice"],
    default: false as boolean,
  },
  dictation_voice_edit: {
    type: "boolean",
    path: ["dictation", "voice_edit"],
    default: false as boolean,
  },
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
  dictation_spoken_mode_switch: {
    type: "boolean",
    path: ["dictation", "spoken_mode_switch"],
    default: false as boolean,
  },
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
  dictation_chinese_script: {
    type: "string",
    path: ["dictation", "chinese_script"],
    default: "off" as string,
  },
  dictation_chinese_spacing: {
    type: "boolean",
    path: ["dictation", "chinese_spacing"],
    default: false as boolean,
  },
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
  dictation_filler_words: {
    type: "string",
    path: ["dictation", "filler_words"],
    default: "[]" as string,
  },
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
  dictation_custom_symbols: {
    type: "string",
    path: ["dictation", "custom_symbols"],
    default: "[]" as string,
  },
  dictation_paragraphs: {
    type: "boolean",
    path: ["dictation", "paragraphs"],
    default: false as boolean,
  },
  dictation_cleanup_skip_words: {
    type: "number",
    path: ["dictation", "cleanup_skip_words"],
    default: 0 as number,
  },
  dictation_show_changes: {
    type: "boolean",
    path: ["dictation", "show_changes"],
    default: false as boolean,
  },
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
  dictation_context: {
    type: "boolean",
    path: ["dictation", "context"],
    default: false as boolean,
  },
  dictation_screen_vocabulary: {
    type: "boolean",
    path: ["dictation", "screen_vocabulary"],
    default: false as boolean,
  },
  dictation_context_ocr: {
    type: "boolean",
    path: ["dictation", "context_ocr"],
    default: false as boolean,
  },
  dictation_modes: {
    type: "string",
    path: ["dictation", "modes"],
    default: "[]" as string,
  },
  dictation_mode_restore: {
    type: "string",
    path: ["dictation", "mode_restore"],
    default: "" as string,
  },
  dictation_context_exclusions: {
    type: "string",
    path: ["dictation", "context_exclusions"],
    default: "" as string,
  },
  autocomplete_enabled: {
    type: "boolean",
    path: ["dictation", "autocomplete_enabled"],
    default: false as boolean,
  },
  autocomplete_shortcut: {
    type: "string",
    path: ["dictation", "autocomplete_shortcut"],
    default: "Tab" as string,
  },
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
  dictation_send_after_paste_apps: {
    type: "string",
    path: ["dictation", "send_after_paste_apps"],
    default: "[]" as string,
  },
  dictation_insert_method: {
    type: "string",
    path: ["dictation", "insert_method"],
    default: "auto" as string,
  },
  dictation_shift_enter: {
    type: "string",
    path: ["dictation", "shift_enter"],
    default: "off" as string,
  },
  dictation_shift_enter_apps: {
    type: "string",
    path: ["dictation", "shift_enter_apps"],
    default: "[]" as string,
  },
  dictation_type_in_terminals: {
    type: "boolean",
    path: ["dictation", "type_in_terminals"],
    default: false as boolean,
  },
  dictation_copy_without_field: {
    type: "boolean",
    path: ["dictation", "copy_without_field"],
    default: false as boolean,
  },
  dictation_history_excluded_apps: {
    type: "string",
    path: ["dictation", "history_excluded_apps"],
    default: "[]" as string,
  },
  dictation_learning: {
    type: "boolean",
    path: ["dictation", "learning"],
    default: false as boolean,
  },
  dictation_term_weights: {
    type: "string",
    path: ["dictation", "term_weights"],
    default: "" as string,
  },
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
  annotate_pen_shortcut: {
    type: "string",
    path: ["annotate", "pen_shortcut"],
    default: "Shift+KeyC" as string,
  },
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
  annotate_pointing: {
    type: "boolean",
    path: ["annotate", "pointing"],
    default: true as boolean,
  },
  annotate_ink_color: {
    type: "string",
    path: ["annotate", "ink_color"],
    default: "#ff3b30" as string,
  },
  annotate_retention: {
    type: "string",
    path: ["annotate", "retention"],
    default: "week" as string,
  },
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
  screen_history_exclusions: {
    type: "string",
    path: ["screen_memory", "exclusions"],
    default: "" as string,
  },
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
  restart_to_update: {
    type: "boolean",
    path: ["general", "restart_to_update"],
    default: false as boolean,
  },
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
  auto_record_meeting_apps: {
    type: "string",
    path: ["general", "auto_record_meeting_apps"],
    default: "[]" as string,
  },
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
    default: false as boolean,
    synced: true,
  },
  theme: {
    type: "string",
    path: ["general", "theme"],
    default: "system" as string,
    synced: true,
  },
  accent_color: {
    type: "string",
    path: ["general", "accent_color"],
    default: "default" as string,
    synced: true,
  },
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
  hide_windows_from_screen_share: {
    type: "boolean",
    path: ["general", "hide_windows_from_screen_share"],
    default: false as boolean,
  },
  privacy_redact_kinds: {
    type: "string",
    path: ["general", "privacy_redact_kinds"],
    default: "[\"cards\",\"documents\",\"secrets\"]" as string,
  },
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
  command_palette_shortcut: {
    type: "string",
    path: ["general", "command_palette_shortcut"],
    default: perSystem("Shift+Super+KeyK", "Control+Shift+KeyK", "Control+Shift+KeyK") as string,
  },
  meeting_shortcut: {
    type: "string",
    path: ["general", "meeting_shortcut"],
    default: "" as string,
  },
  meeting_silence_stop_minutes: {
    type: "number",
    path: ["general", "meeting_silence_stop_minutes"],
    default: 0 as number,
  },
  meeting_max_duration_hours: {
    type: "number",
    path: ["general", "meeting_max_duration_hours"],
    default: 0 as number,
  },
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
  meeting_live_chapters: {
    type: "boolean",
    path: ["general", "live_chapters"],
    default: false as boolean,
  },
  meeting_pause_media: {
    type: "boolean",
    path: ["general", "meeting_pause_media"],
    default: false as boolean,
  },
  meeting_exclude_dictation: {
    type: "boolean",
    path: ["general", "meeting_exclude_dictation"],
    default: false as boolean,
  },
  meeting_noise_cleanup: {
    type: "boolean",
    path: ["general", "meeting_noise_cleanup"],
    default: false as boolean,
  },
  meeting_own_voice_only: {
    type: "boolean",
    path: ["general", "meeting_own_voice_only"],
    default: false as boolean,
  },
  meeting_live_diarization: {
    type: "boolean",
    path: ["general", "meeting_live_diarization"],
    default: false as boolean,
  },
  meeting_speaker_names: {
    type: "boolean",
    path: ["general", "meeting_speaker_names"],
    default: false as boolean,
  },
  browser_extension_enabled: {
    type: "boolean",
    path: ["general", "browser_extension_enabled"],
    default: false as boolean,
  },
  browser_extension_camera: {
    type: "string",
    path: ["general", "browser_extension_camera"],
    default: "" as string,
  },
  meeting_audio_source: {
    type: "string",
    path: ["general", "meeting_audio_source"],
    default: "" as string,
  },
  macos_system_audio: {
    type: "string",
    path: ["general", "macos_system_audio"],
    default: "core-audio" as string,
  },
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
  personalization_dictionary_sounds_like: {
    type: "string",
    path: ["personalization", "dictionary_sounds_like"],
    default: "[]" as string,
  },
  personalization_dictionary_disabled: {
    type: "string",
    path: ["personalization", "dictionary_disabled"],
    default: "[]" as string,
  },
  personalization_dictionary_replacements: {
    type: "string",
    path: ["personalization", "dictionary_replacements"],
    default: "[]" as string,
  },
  personalization_dictionary_strength: {
    type: "string",
    path: ["personalization", "dictionary_strength"],
    default: "normal" as string,
  },
  personalization_dictionary_fuzzy: {
    type: "string",
    path: ["personalization", "dictionary_fuzzy"],
    default: "off" as string,
  },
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
  auto_summary: {
    type: "boolean",
    path: ["ai", "auto_summary"],
    default: true as boolean,
  },
  note_full_width: {
    type: "boolean",
    path: ["general", "note_full_width"],
    default: false as boolean,
  },
  summary_suggest_folder: {
    type: "boolean",
    path: ["ai", "summary_suggest_folder"],
    default: true as boolean,
  },
  summary_suggest_tags: {
    type: "boolean",
    path: ["ai", "summary_suggest_tags"],
    default: true as boolean,
  },
  summary_suggest_new_tags: {
    type: "boolean",
    path: ["ai", "summary_suggest_new_tags"],
    default: false as boolean,
  },
  summary_accept_tags: {
    type: "boolean",
    path: ["ai", "summary_accept_tags"],
    default: false as boolean,
  },
  tasks_inherit_note_tags: {
    type: "boolean",
    path: ["general", "tasks_inherit_note_tags"],
    default: true as boolean,
  },
  tag_captures_and_dictations: {
    type: "boolean",
    path: ["general", "tag_captures_and_dictations"],
    default: true as boolean,
  },
  semantic_search: {
    type: "boolean",
    path: ["ai", "semantic_search"],
    default: false as boolean,
  },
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
  chat_saved_prompts: {
    type: "string",
    path: ["chat", "saved_prompts"],
    default: "[]" as string,
  },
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
  local_stt_device: {
    type: "string",
    path: ["ai", "local_stt_device"],
    default: "auto" as string,
  },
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
  local_stt_speed_test: {
    type: "boolean",
    path: ["ai", "local_stt_speed_test"],
    default: false as boolean,
  },
  local_llm_speculative: {
    type: "boolean",
    path: ["ai", "local_llm_speculative"],
    default: false as boolean,
  },
  stt_auto_model_per_language: {
    type: "boolean",
    path: ["ai", "stt_auto_model_per_language"],
    default: false as boolean,
  },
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
  agent_profile_auto_update: {
    type: "boolean",
    path: ["automations", "agent_profile_auto_update"],
    default: false as boolean,
  },
  meeting_screen_video: {
    type: "boolean",
    path: ["general", "meeting_screen_video"],
    default: false as boolean,
  },
  knowledge_base_enabled: {
    type: "boolean",
    path: ["automations", "knowledge_base_enabled"],
    default: false as boolean,
  },
  knowledge_base_topics: {
    type: "string",
    path: ["automations", "knowledge_base_topics"],
    default: "[]" as string,
  },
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
  watched_folder_extensions: {
    type: "string",
    path: ["automations", "watched_folder_extensions"],
    default: "m4a, mp3, wav" as string,
  },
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
  local_transcription_api_enabled: {
    type: "boolean",
    path: ["local_api", "transcription_enabled"],
    default: false as boolean,
  },
  local_transcription_api_port: {
    type: "number",
    path: ["local_api", "transcription_port"],
    default: 47810 as number,
  },
  local_transcription_api_max_upload_mb: {
    type: "number",
    path: ["local_api", "transcription_max_upload_mb"],
    default: 100 as number,
  },
  local_transcription_api_allowed_origins: {
    type: "string",
    path: ["local_api", "transcription_allowed_origins"],
    default: "" as string,
  },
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
  coding_task_shortcut: {
    type: "string",
    path: ["coding_agent", "task_shortcut"],
    default: "" as string,
  },
  mcp_http_enabled: {
    type: "boolean",
    path: ["local_api", "mcp_http_enabled"],
    default: false as boolean,
  },
  mcp_http_port: {
    type: "number",
    path: ["local_api", "mcp_http_port"],
    default: 47811 as number,
  },
} as const;

// Text settings that hold a JSON array.
export const LIST_SETTING_KEYS = [
  "dictation_shortcuts",
  "dictation_shortcut_modes",
  "dictation_filler_words",
  "dictation_custom_symbols",
  "dictation_send_after_paste_apps",
  "dictation_shift_enter_apps",
  "dictation_history_excluded_apps",
  "auto_record_meeting_apps",
  "microphone_priority",
  "spoken_languages",
  "personalization_dictionary_terms",
  "personalization_dictionary_sounds_like",
  "personalization_dictionary_disabled",
  "ignored_platforms",
  "included_platforms",
] as const;
