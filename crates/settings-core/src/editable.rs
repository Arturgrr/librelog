use serde_json::Value;

use crate::definition::{Definition, number_value};

/// A setting the chat and the CLI (`librelog settings`) may change.
#[derive(Debug, Clone, Copy)]
pub struct Editable {
    pub key: &'static str,
    pub rule: Rule,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    Toggle,
    /// Any number of the range.
    Range {
        min: f64,
        max: f64,
    },
    /// The whole numbers of the range.
    Whole {
        min: f64,
        max: f64,
    },
    OneOf(&'static [&'static str]),
}

impl Editable {
    pub fn definition(&self) -> &'static Definition {
        crate::setting(self.key)
    }

    /// The value as the setting stores it, from text a person typed. An error says what the
    /// setting takes instead.
    pub fn parse(&self, raw: &str) -> Result<Value, String> {
        let raw = raw.trim();
        match self.rule {
            Rule::Toggle => raw
                .parse::<bool>()
                .map(Value::from)
                .map_err(|_| "true or false".into()),
            Rule::Range { min, max } => raw
                .parse()
                .ok()
                .filter(|value| (min..=max).contains(value))
                .map(Value::from)
                .ok_or_else(|| format!("a number from {min} to {max}")),
            Rule::Whole { min, max } => raw
                .parse::<f64>()
                .ok()
                .filter(|value| (min..=max).contains(value) && value.fract() == 0.0)
                .map(number_value)
                .ok_or_else(|| format!("a whole number from {min} to {max}")),
            Rule::OneOf(options) => {
                if options.contains(&raw) {
                    Ok(raw.into())
                } else {
                    Err(format!("one of: {}", options.join(", ")))
                }
            }
        }
    }
}

const fn editable(key: &'static str, rule: Rule, description: &'static str) -> Editable {
    Editable {
        key,
        rule,
        description,
    }
}

/// In the order they are listed. Settings that delete data, run commands, open the network or hold
/// the person's own words are left out on purpose.
pub static EDITABLE: &[Editable] = &[
    editable(
        "theme",
        Rule::OneOf(&["system", "light", "dark"]),
        "App color theme",
    ),
    editable(
        "auto_summary",
        Rule::Toggle,
        "Summarize meetings when they end",
    ),
    editable(
        "summary_use_main_language",
        Rule::Toggle,
        "Write summaries in the app's main language",
    ),
    editable(
        "auto_stop_meetings",
        Rule::Toggle,
        "Stop recording when the call ends",
    ),
    editable(
        "note_full_width",
        Rule::Toggle,
        "Let note text fill the window instead of a centered column",
    ),
    editable(
        "meeting_silence_stop_minutes",
        Rule::Whole {
            min: 0.0,
            max: 240.0,
        },
        "Stop a meeting after this many silent minutes (0 never)",
    ),
    editable(
        "meeting_max_duration_hours",
        Rule::Whole {
            min: 0.0,
            max: 24.0,
        },
        "Stop a meeting after this many hours (0 never)",
    ),
    editable(
        "transcript_hide_fillers",
        Rule::Toggle,
        "Hide filler words such as um in transcripts",
    ),
    editable(
        "remember_speakers",
        Rule::Toggle,
        "Recognize known voices in new meetings",
    ),
    editable(
        "show_floating_bar",
        Rule::Toggle,
        "Show the floating bar while recording",
    ),
    editable(
        "floating_bar_opacity",
        Rule::Range { min: 0.2, max: 1.0 },
        "Floating bar opacity (0.2-1)",
    ),
    editable(
        "show_tray_icon",
        Rule::Toggle,
        "Show the tray or menu bar icon",
    ),
    editable(
        "start_in_tray",
        Rule::Toggle,
        "Start without opening the window",
    ),
    editable(
        "sidebar_show_tags",
        Rule::Toggle,
        "Show tags in the sidebar",
    ),
    editable(
        "notification_detect",
        Rule::Toggle,
        "Notify when a meeting is detected",
    ),
    editable(
        "notification_summary_complete",
        Rule::Toggle,
        "Notify when a summary is ready",
    ),
    editable(
        "notification_completion_sound",
        Rule::Toggle,
        "Play a sound when a summary is ready",
    ),
    editable(
        "respect_dnd",
        Rule::Toggle,
        "Stay quiet while Do Not Disturb is on",
    ),
    editable(
        "dictation_enabled",
        Rule::Toggle,
        "Dictation shortcut is on",
    ),
    editable(
        "dictation_sounds",
        Rule::Toggle,
        "Play sounds when dictation starts and stops",
    ),
    editable(
        "dictation_sound_volume",
        Rule::Whole {
            min: 0.0,
            max: 100.0,
        },
        "Dictation sound volume (0-100)",
    ),
    editable(
        "dictation_live_preview",
        Rule::Toggle,
        "Show the words while dictating",
    ),
    editable(
        "dictation_hands_free",
        Rule::Toggle,
        "Double press the shortcut to dictate hands-free",
    ),
    editable(
        "dictation_hud_position",
        Rule::OneOf(&["top", "bottom", "hidden", "notch"]),
        "Where the dictation indicator shows (notch: macOS only)",
    ),
    editable(
        "dictation_hud_follow_pointer",
        Rule::Toggle,
        "Show the dictation indicator on the screen with the pointer",
    ),
    editable(
        "dictation_style",
        Rule::OneOf(&["literal", "polished", "casual", "notes"]),
        "How dictated text is written",
    ),
    editable(
        "dictation_cleanup",
        Rule::Toggle,
        "Clean up dictation with AI",
    ),
    editable(
        "dictation_remove_fillers",
        Rule::Toggle,
        "Remove filler words from dictation",
    ),
    editable(
        "dictation_spoken_formatting",
        Rule::Toggle,
        "Spoken commands such as new line format dictation",
    ),
    editable(
        "dictation_spoken_symbols",
        Rule::Toggle,
        "Spoken symbol names type the symbol",
    ),
    editable(
        "dictation_spoken_emoji",
        Rule::Toggle,
        "Spoken emoji names type the emoji",
    ),
    editable(
        "dictation_spoken_acronyms",
        Rule::Toggle,
        "Letters spoken one by one become an acronym",
    ),
    editable(
        "dictation_paragraphs",
        Rule::Toggle,
        "Split long dictations into paragraphs",
    ),
    editable(
        "dictation_paste_last_enabled",
        Rule::Toggle,
        "Shortcut that pastes the last dictation is on",
    ),
    editable(
        "dictation_keep_on_clipboard",
        Rule::Toggle,
        "Keep dictated text on the clipboard",
    ),
    editable(
        "dictation_return_to_app",
        Rule::Toggle,
        "Type into the app that was active when dictation started",
    ),
    editable(
        "dictation_silence_stop_seconds",
        Rule::Whole {
            min: 0.0,
            max: 60.0,
        },
        "Stop hands-free dictation after this many silent seconds (0 never)",
    ),
];
