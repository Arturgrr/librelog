//! Every setting that the search of the settings finds, by the id of its row,
//! and where the `librelog://settings` links lead.

use gpui::{App, SharedString};

use super::{Page, open_settings};
use crate::i18n::tr;
pub use crate::views::palette::plain as fold;

pub struct Entry {
    pub id: &'static str,
    pub page: Page,
    /// The part of the page that has the row.
    pub part: Option<&'static str>,
    pub title: fn() -> SharedString,
    pub keywords: fn() -> SharedString,
}

pub static ENTRIES: &[Entry] = &[
    Entry {
        id: "home-screen",
        page: Page::General,
        part: None,
        title: || tr("Home screen"),
        keywords: || tr("start first tasks notes last screen open launch"),
    },
    Entry {
        id: "folders-of-captures-and-dictations",
        page: Page::Notes,
        part: Some("folders"),
        title: || tr("Folders on captures and dictations"),
        keywords: || tr("folder tag screenshot dictation"),
    },
    Entry {
        id: "start-at-login",
        page: Page::General,
        part: None,
        title: || tr("Start Librelog at login"),
        keywords: || tr("launch startup open automatically"),
    },
    Entry {
        id: "main-language",
        page: Page::General,
        part: None,
        title: || tr("Main language"),
        keywords: || tr("language locale transcription"),
    },
    Entry {
        id: "summary-language",
        page: Page::General,
        part: None,
        title: || tr("Use main language for summaries"),
        keywords: || tr("language summary"),
    },
    Entry {
        id: "week-start",
        page: Page::General,
        part: None,
        title: || tr("Week starts on"),
        keywords: || tr("calendar monday sunday"),
    },
    Entry {
        id: "export-location",
        page: Page::General,
        part: None,
        title: || tr("Export location"),
        keywords: || tr("export folder pdf markdown text org download"),
    },
    Entry {
        id: "network-proxy",
        page: Page::General,
        part: None,
        title: || tr("Network proxy"),
        keywords: || tr("proxy direct connection firewall vpn corporate network download"),
    },
    Entry {
        id: "accent-color",
        page: Page::Appearance,
        part: None,
        title: || tr("Accent color"),
        keywords: || tr("color colour theme highlight blue green purple"),
    },
    Entry {
        id: "time-format",
        page: Page::Appearance,
        part: None,
        title: || tr("Use 24-hour time"),
        keywords: || tr("clock time format"),
    },
    Entry {
        id: "enable-dictation",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Enable dictation"),
        keywords: || tr("dictation voice typing speech"),
    },
    Entry {
        id: "keep-microphone-ready",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Keep microphone ready"),
        keywords: || tr("microphone warm open latency"),
    },
    Entry {
        id: "keep-microphone-open",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Keep microphone open after dictating"),
        keywords: || tr("microphone open latency quick next dictation"),
    },
    Entry {
        id: "voice-isolation",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Voice isolation"),
        keywords: || tr("noise background voice processing mic mode"),
    },
    Entry {
        id: "noise-reduction",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Noise reduction"),
        keywords: || tr("noise background fan hum denoise suppression"),
    },
    Entry {
        id: "mute-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Hold to mute"),
        keywords: || tr("mute microphone hold space key shortcut"),
    },
    Entry {
        id: "paste-last-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Paste last dictation"),
        keywords: || tr("paste again repeat shortcut"),
    },
    Entry {
        id: "paste-raw-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Paste last dictation as heard"),
        keywords: || tr("paste raw original unprocessed shortcut"),
    },
    Entry {
        id: "repeat-dictation-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Repeat last dictation"),
        keywords: || tr("repeat again reprocess redo shortcut"),
    },
    Entry {
        id: "undo-dictation-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Undo last dictation"),
        keywords: || tr("undo erase remove delete last dictation shortcut"),
    },
    Entry {
        id: "switch-preset-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Switch preset"),
        keywords: || tr("preset model language switch"),
    },
    Entry {
        id: "language-suggestions",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Suggest another language"),
        keywords: || tr("language switch detect spoken another"),
    },
    Entry {
        id: "dictation-scripts",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Scripts"),
        keywords: || tr("script typescript javascript code custom transformation"),
    },
    Entry {
        id: "learn-punctuation",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Learn my punctuation"),
        keywords: || tr("punctuation period comma habits corrections learn"),
    },
    Entry {
        id: "voice-commands",
        page: Page::Dictation,
        part: Some("modes"),
        title: || tr("Voice commands"),
        keywords: || tr("command open app scroll go back control computer"),
    },
    Entry {
        id: "answer-panel",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Answer questions in a panel"),
        keywords: || tr("assistant question ask voice floating panel answer experimental"),
    },
    Entry {
        id: "voice-edit-preview",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Preview edits by voice"),
        keywords: || tr("voice edit draft panel confirm insert rewrite selection"),
    },
    Entry {
        id: "learn-from-corrections",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Learn from your corrections"),
        keywords: || tr("corrections dictionary learn"),
    },
    Entry {
        id: "scratchpad-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Scratchpad"),
        keywords: || tr("floating notes window quick note always on top shortcut tabs"),
    },
    #[cfg(not(windows))]
    Entry {
        id: "typed-text-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Clean up typed text"),
        keywords: || tr("typed text cleanup rewrite shortcut"),
    },
    Entry {
        id: "wake-word",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Wake word"),
        keywords: || tr("hey voice activation always listening hands-free phrase start stop"),
    },
    Entry {
        id: "audio-model-dictation",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Transcribe and clean in one step"),
        keywords: || tr("multimodal audio model gemini gpt audio one step experimental"),
    },
    Entry {
        id: "show-what-changed",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Show what changed"),
        keywords: || tr("diff changes edits notification cleanup"),
    },
    #[cfg(target_os = "linux")]
    Entry {
        id: "live-typing",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Type live into the field"),
        keywords: || tr("live typing type as you speak wayland x11 linux gtk google docs word"),
    },
    #[cfg(target_os = "macos")]
    Entry {
        id: "live-typing-canvas",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Type live into web documents"),
        keywords: || {
            tr("live typing type as you speak canvas browser google docs word zoho onlyoffice mac")
        },
    },
    Entry {
        id: "avoid-bluetooth-microphone",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Avoid Bluetooth headset microphone"),
        keywords: || tr("bluetooth headset airpods microphone"),
    },
    Entry {
        id: "clamshell-microphone",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Microphone with the lid closed"),
        keywords: || tr("clamshell lid closed laptop external display monitor microphone"),
    },
    Entry {
        id: "microphone-input-channel",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Input channel"),
        keywords: || tr("audio interface input channel mono stereo multichannel"),
    },
    Entry {
        id: "live-preview",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Live transcript preview"),
        keywords: || tr("live words streaming preview"),
    },
    Entry {
        id: "faster-live-text",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Faster live text"),
        keywords: || tr("live words latency delay preview speed"),
    },
    Entry {
        id: "dictation-sounds",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Dictation sounds"),
        keywords: || tr("sounds beep cue volume"),
    },
    Entry {
        id: "dictation-sound-output",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Play sounds on"),
        keywords: || tr("sound output device speaker headphones"),
    },
    Entry {
        id: "dictation-indicator",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Dictation indicator"),
        keywords: || tr("indicator overlay hud notch"),
    },
    Entry {
        id: "indicator-follows-pointer",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Indicator follows the pointer"),
        keywords: || tr("indicator hud mouse cursor pointer monitor display"),
    },
    Entry {
        id: "indicator-height",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Indicator height"),
        keywords: || tr("indicator hud dock taskbar bottom gap offset"),
    },
    Entry {
        id: "dictation-hud-size",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Indicator size"),
        keywords: || tr("indicator hud size bigger smaller scale"),
    },
    Entry {
        id: "dictation-hud-opacity",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Indicator opacity"),
        keywords: || tr("indicator hud opacity transparency transparent"),
    },
    Entry {
        id: "dictation-hud-color",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Indicator color"),
        keywords: || tr("indicator hud color colour accent"),
    },
    Entry {
        id: "dictation-hud-still",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Still indicator"),
        keywords: || tr("indicator hud animation motion still reduce"),
    },
    Entry {
        id: "while-dictating",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("While dictating"),
        keywords: || tr("pause mute lower music media"),
    },
    Entry {
        id: "dictation-output",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Output"),
        keywords: || tr("paste type insert clipboard copy"),
    },
    Entry {
        id: "dictation-output-file",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Dictation file"),
        keywords: || tr("file append log notes txt markdown output"),
    },
    Entry {
        id: "return-to-app",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Return to the app you started in"),
        keywords: || tr("focus switch app paste"),
    },
    Entry {
        id: "keep-last-on-clipboard",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Keep last dictation on the clipboard"),
        keywords: || tr("clipboard copy"),
    },
    Entry {
        id: "add-copied-text",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Add text copied while dictating"),
        keywords: || tr("clipboard copy link paste append"),
    },
    Entry {
        id: "send-after-pasting",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Send after pasting"),
        keywords: || tr("enter return submit send"),
    },
    Entry {
        id: "send-key",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Key that sends"),
        keywords: || tr("send enter return ctrl command cmd chat"),
    },
    Entry {
        id: "insert-method",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Insert text by"),
        keywords: || tr("paste type clipboard control shift insert remote desktop keys method"),
    },
    Entry {
        id: "type-in-terminals",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Type into terminals"),
        keywords: || tr("terminal claude code codex agent pasted text lines"),
    },
    Entry {
        id: "copy-without-field",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Copy when there is no text field"),
        keywords: || tr("clipboard copied card no field focus indicator"),
    },
    Entry {
        id: "shift-enter",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("New lines as Shift+Enter"),
        keywords: || tr("line break newline paragraph enter chat send"),
    },
    Entry {
        id: "remove-hesitations",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Remove hesitations"),
        keywords: || tr("filler um uh words"),
    },
    Entry {
        id: "spoken-formatting",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Spoken formatting"),
        keywords: || tr("new line paragraph commands"),
    },
    Entry {
        id: "spoken-symbols",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Spoken symbols"),
        keywords: || tr("punctuation symbols comma period"),
    },
    Entry {
        id: "spoken-emoji",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Spoken emoji"),
        keywords: || tr("emoji emoticon smiley thumbs up"),
    },
    Entry {
        id: "spoken-acronyms",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Spelled acronyms"),
        keywords: || tr("acronym letters spell initials abbreviation"),
    },
    Entry {
        id: "spoken-disfluencies",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Clean up what I say"),
        keywords: || tr("disfluencies repetitions false starts corrections stutter cleanup tagger"),
    },
    Entry {
        id: "symbols-after-a-word",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Symbols after a trigger word"),
        keywords: || tr("symbol trigger punctuation code comma colon custom"),
    },
    Entry {
        id: "code-commands",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Slash commands and file mentions"),
        keywords: || tr("slash command mention file code terminal editor agent"),
    },
    Entry {
        id: "paragraphs",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Paragraphs"),
        keywords: || tr("paragraph long text blocks line breaks"),
    },
    Entry {
        id: "skip-ai-for-short-dictations",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Skip AI for short dictations"),
        keywords: || tr("short quick fast instant words cleanup"),
    },
    Entry {
        id: "more-context",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("More context for cleanup"),
        keywords: || tr("clipboard selection recent dictations context"),
    },
    Entry {
        id: "writing-style",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Writing style"),
        keywords: || tr("style tone casual formal"),
    },
    Entry {
        id: "chinese-script",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Chinese characters"),
        keywords: || tr("chinese simplified traditional mandarin 中文 简体 繁體 convert"),
    },
    Entry {
        id: "chinese-spacing",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Space Chinese from English"),
        keywords: || tr("chinese english mixed spacing pangu"),
    },
    Entry {
        id: "spoken-mode-switch",
        page: Page::Dictation,
        part: Some("modes"),
        title: || tr("Choose a mode by voice"),
        keywords: || tr("mode switch spoken word voice trigger"),
    },
    Entry {
        id: "clean-up-with-ai",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Clean up with AI"),
        keywords: || tr("cleanup grammar AI rewrite"),
    },
    Entry {
        id: "cleanup-prompts",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Cleanup prompts"),
        keywords: || tr("prompt email summarize summary agent rewrite custom"),
    },
    Entry {
        id: "neutral-voice",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Neutral voice"),
        keywords: || tr("neutral plain anonymous style privacy rewrite local"),
    },
    Entry {
        id: "rewrite-by-voice",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Rewrite by voice"),
        keywords: || tr("voice command rewrite AI"),
    },
    Entry {
        id: "translate-dictation",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Translate dictation"),
        keywords: || tr("translation language translate output English Portuguese"),
    },
    Entry {
        id: "edit-selection-by-voice",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Edit selected text by voice"),
        keywords: || tr("selection edit voice AI"),
    },
    Entry {
        id: "use-screen",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Use what's on screen"),
        keywords: || tr("screen context window names"),
    },
    Entry {
        id: "read-screen-pictures",
        page: Page::Dictation,
        part: Some("ai"),
        title: || tr("Read apps that hide their text"),
        keywords: || tr("screen ocr picture text recognition context remote desktop"),
    },
    Entry {
        id: "dictionary-strength",
        page: Page::Dictionary,
        part: None,
        title: || tr("Strength"),
        keywords: || tr("vocabulary boost weight terms keywords"),
    },
    Entry {
        id: "dictionary-close-matches",
        page: Page::Dictionary,
        part: None,
        title: || tr("Close matches in dictation"),
        keywords: || tr("fuzzy similar sounds like misspelled spelling phonetic"),
    },
    Entry {
        id: "dictation-retention",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Keep dictations for"),
        keywords: || tr("history retention delete days"),
    },
    Entry {
        id: "dictation-history-max-count",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Keep at most"),
        keywords: || tr("history size limit maximum dictations pin pinned"),
    },
    Entry {
        id: "keep-audio",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Keep dictation audio"),
        keywords: || tr("recording audio wav history"),
    },
    Entry {
        id: "dictation-audio-retention",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Keep audio for"),
        keywords: || tr("audio recording retention delete days storage"),
    },
    Entry {
        id: "dictation-audio-max-size",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Most audio kept"),
        keywords: || tr("audio size limit gb disk storage zip export"),
    },
    Entry {
        id: "stop-on-silence",
        page: Page::Dictation,
        part: Some("general"),
        title: || tr("Stop when you stop talking"),
        keywords: || tr("silence quiet pause automatic stop hands-free"),
    },
    Entry {
        id: "speech-detection-sensitivity",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Speech detection sensitivity"),
        keywords: || tr("vad voice activity detection threshold noise sensitive"),
    },
    Entry {
        id: "speech-detection-silence",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Silence that ends speech"),
        keywords: || tr("vad pause silence min milliseconds"),
    },
    Entry {
        id: "send-by-voice",
        page: Page::Dictation,
        part: Some("text"),
        title: || tr("Send by voice"),
        keywords: || tr("send it enter return message phrase"),
    },
    Entry {
        id: "keep-cancelled-dictations",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Keep cancelled dictations"),
        keywords: || tr("cancel recover undo history audio"),
    },
    Entry {
        id: "history-excluded-apps",
        page: Page::Dictation,
        part: Some("history"),
        title: || tr("Never save dictations from"),
        keywords: || tr("password manager privacy exclude apps history"),
    },
    Entry {
        id: "auto-summary",
        page: Page::Notes,
        part: Some("models"),
        title: || tr("Summarize automatically"),
        keywords: || tr("summary automatic generate meeting ends"),
    },
    Entry {
        id: "note-full-width",
        page: Page::Notes,
        part: Some("models"),
        title: || tr("Full-width notes"),
        keywords: || tr("wide reading width centered column text margins"),
    },
    Entry {
        id: "meeting-exclude-dictation",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("Leave dictation out of the meeting"),
        keywords: || tr("dictation microphone transcript exclude"),
    },
    Entry {
        id: "meeting-noise-cleanup",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("Reduce noise before transcribing"),
        keywords: || tr("noise reduction denoise fan hum background transcription"),
    },
    Entry {
        id: "watched-folder",
        page: Page::Notes,
        part: Some("files"),
        title: || tr("Transcribe audio from a folder"),
        keywords: || tr("watched folder voice memos import automatic phone"),
    },
    Entry {
        id: "import-dictations",
        page: Page::Notes,
        part: Some("files"),
        title: || tr("Dictations from other apps"),
        keywords: || {
            tr("import wispr flow superwhisper voiceink handy openwhispr history csv migrate")
        },
    },
    Entry {
        id: "import-vocabulary",
        page: Page::Notes,
        part: Some("files"),
        title: || tr("Words and replacements from other apps"),
        keywords: || {
            tr(
                "import vocabulary dictionary snippets wispr flow superwhisper voiceink handy openwhispr migrate",
            )
        },
    },
    #[cfg(target_os = "macos")]
    Entry {
        id: "import-text-replacements",
        page: Page::Notes,
        part: Some("files"),
        title: || tr("Text replacements from macOS"),
        keywords: || tr("import keyboard shortcuts snippets dictionary migrate"),
    },
    Entry {
        id: "import-recordings",
        page: Page::Notes,
        part: Some("files"),
        title: || tr("Import recordings"),
        keywords: || tr("import audio video files batch queue url link download transcribe"),
    },
    Entry {
        id: "meeting-own-voice-only",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("Keep only my voice on the microphone (experimental)"),
        keywords: || tr("own voice other people background speakers voiceprint isolate"),
    },
    Entry {
        id: "own-voice-only",
        page: Page::Dictation,
        part: Some("sound"),
        title: || tr("Keep only my voice (experimental)"),
        keywords: || tr("own voice other people background speakers voiceprint isolate"),
    },
    Entry {
        id: "remember-speakers",
        page: Page::Notes,
        part: Some("voices"),
        title: || tr("Remember speakers"),
        keywords: || tr("voice print speakers names"),
    },
    Entry {
        id: "meeting-live-diarization",
        page: Page::Notes,
        part: Some("voices"),
        title: || tr("Separate voices live (experimental)"),
        keywords: || tr("diarization speakers voices live labels who is speaking"),
    },
    Entry {
        id: "meeting-audio-source",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("Meeting audio"),
        keywords: || tr("system audio app output device source speaker record only one app"),
    },
    #[cfg(target_os = "macos")]
    Entry {
        id: "macos-system-audio",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("System audio capture"),
        keywords: || tr("ScreenCaptureKit Core Audio mute silent system sound mac"),
    },
    Entry {
        id: "meeting-pause-media",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("Pause media while recording"),
        keywords: || tr("music spotify pause media playback"),
    },
    Entry {
        id: "microphone-priority",
        page: Page::Notes,
        part: Some("recording"),
        title: || tr("Microphone order"),
        keywords: || tr("microphone priority preferred order headset fallback"),
    },
    Entry {
        id: "enable-annotate",
        page: Page::Annotate,
        part: None,
        title: || tr("Enable Show"),
        keywords: || tr("show annotate screen ink draw"),
    },
    Entry {
        id: "privacy-mode",
        page: Page::Privacy,
        part: None,
        title: || tr("Privacy Mode"),
        keywords: || tr("privacy pause history capture incognito private"),
    },
    Entry {
        id: "hide-private-cards",
        page: Page::Privacy,
        part: None,
        title: || tr("Cards and bank accounts"),
        keywords: || tr("credit card iban redact hide private data provider"),
    },
    Entry {
        id: "hide-private-documents",
        page: Page::Privacy,
        part: None,
        title: || tr("Personal documents"),
        keywords: || tr("cpf cnpj rg passport ssn redact hide private data provider"),
    },
    Entry {
        id: "hide-private-secrets",
        page: Page::Privacy,
        part: None,
        title: || tr("Passwords and keys"),
        keywords: || tr("password api key token pin redact hide private data provider"),
    },
    Entry {
        id: "hide-private-emails",
        page: Page::Privacy,
        part: None,
        title: || tr("Email addresses"),
        keywords: || tr("email redact hide private data provider"),
    },
    Entry {
        id: "hide-private-phones",
        page: Page::Privacy,
        part: None,
        title: || tr("Phone numbers"),
        keywords: || tr("phone redact hide private data provider"),
    },
    Entry {
        id: "dictation-shortcuts",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Dictation shortcuts"),
        keywords: || tr("dictation shortcut hotkey key start push to talk"),
    },
    Entry {
        id: "cancel-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Cancel shortcut"),
        keywords: || tr("cancel dictation escape shortcut"),
    },
    Entry {
        id: "raw-dictation-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Dictate without processing"),
        keywords: || tr("raw as heard shortcut"),
    },
    Entry {
        id: "cleanup-dictation-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Dictate with AI cleanup"),
        keywords: || tr("cleanup AI shortcut"),
    },
    Entry {
        id: "memo-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Voice memo"),
        keywords: || tr("memo note dictation shortcut"),
    },
    Entry {
        id: "annotate-ink-color",
        page: Page::Annotate,
        part: None,
        title: || tr("Ink color"),
        keywords: || tr("show annotate ink pen draw color red yellow"),
    },
    Entry {
        id: "annotate-clicks",
        page: Page::Annotate,
        part: None,
        title: || tr("Mark clicks"),
        keywords: || tr("show annotate click mouse button record"),
    },
    Entry {
        id: "annotate-pointing",
        page: Page::Annotate,
        part: None,
        title: || tr("Hold Control to point"),
        keywords: || tr("show annotate point pointer halo control"),
    },
    Entry {
        id: "annotate-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Show shortcut"),
        keywords: || tr("show annotate record draw shortcut"),
    },
    Entry {
        id: "annotate-paste-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Paste last annotation shortcut"),
        keywords: || tr("show annotate paste shortcut"),
    },
    Entry {
        id: "annotate-pen-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Pen shortcut"),
        keywords: || tr("show annotate pen draw shortcut"),
    },
    Entry {
        id: "enable-screenshots",
        page: Page::Captures,
        part: Some("general"),
        title: || tr("Enable screenshots and recordings"),
        keywords: || tr("screenshot screen recording capture"),
    },
    Entry {
        id: "capture-close-after-copy",
        page: Page::Captures,
        part: Some("general"),
        title: || tr("Close the editor after copying"),
        keywords: || tr("screenshot editor copy clipboard close card"),
    },
    Entry {
        id: "capture-area-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Capture area"),
        keywords: || tr("screenshot area shortcut"),
    },
    Entry {
        id: "capture-fullscreen-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Capture full screen"),
        keywords: || tr("screenshot full screen shortcut"),
    },
    Entry {
        id: "capture-window-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Capture window"),
        keywords: || tr("screenshot window shortcut"),
    },
    Entry {
        id: "capture-record-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Record screen"),
        keywords: || tr("screen recording movie shortcut"),
    },
    Entry {
        id: "capture-gif-shortcut",
        page: Page::Shortcuts,
        part: None,
        title: || tr("Record GIF"),
        keywords: || tr("gif animation recording shortcut"),
    },
];

/// Settings that had another name when tags were not folders yet.
const RENAMED: [(&str, &str); 1] = [(
    "tag-captures-and-dictations",
    "folders-of-captures-and-dictations",
)];

pub fn find(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.id == id)
}

pub fn title(id: &str) -> SharedString {
    find(id).map_or_else(|| id.to_owned().into(), |entry| (entry.title)())
}

/// The settings that have every word of `query`, folded. Those whose title has
/// the whole query come first.
pub fn search(query: &str) -> Vec<&'static Entry> {
    let words: Vec<_> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let whole = words.join(" ");
    let mut found: Vec<_> = ENTRIES
        .iter()
        .filter_map(|entry| {
            let title = fold(&(entry.title)());
            let text = format!("{title} {}", fold(&(entry.keywords)()));
            words
                .iter()
                .all(|word| text.contains(word))
                .then(|| (!title.contains(&whole), entry))
        })
        .collect();
    found.sort_by_key(|(later, _)| *later);
    found.into_iter().map(|(_, entry)| entry).collect()
}

/// Opens what a `librelog://settings/<page>?setting=<id>` link names. A page
/// that isn't here opens General.
pub fn settings_link(page: &str, setting: Option<&str>, cx: &mut App) {
    let setting = setting.map(|named| {
        RENAMED
            .iter()
            .find(|(old, _)| *old == named)
            .map_or(named, |(_, new)| *new)
    });
    let (page, first_row) = match page {
        "appearance" => (Page::Appearance, None),
        "shortcuts" => (Page::Shortcuts, None),
        "notes" | "meetings" => (Page::Notes, None),
        "dictation" => (Page::Dictation, None),
        "dictation-history" => (Page::Dictation, Some("dictation-retention")),
        "annotate" => (Page::Annotate, None),
        "dictionary" => (Page::Dictionary, None),
        "privacy" | "permissions" => (Page::Privacy, None),
        _ => (Page::General, None),
    };
    open_settings(page, setting.or(first_row), cx);
}
