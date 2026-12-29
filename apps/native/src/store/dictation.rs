use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};

use anlg_db_core::Db;
use anlg_dictation_core::{
    ClipboardPhrase, DictationStyle, FuzzySensitivity, OutputRules, RankRequest, Replacement,
    SendPhrase, SpokenRules, SpokenSymbol, StopPhrase, SymbolTrigger, VocabularyEntry, WakePhrases,
    chinese::{ChineseOutput, ChineseScript},
    context::ContextExclusions,
    modes::ModeRule,
};
use anlg_dictation_engine::{
    hud::{HudAppearance, HudEvent, HudPosition},
    insertion::{InsertMethod, InsertionOptions, SendAfterInsert, SendKey},
    target_app::TargetApp,
};
use anlg_dictation_runtime::DictationKind;
use anlg_global_shortcuts::{ActionShortcut, DictationShortcut, ShortcutMode};
use anlg_recording_environment::{AudioBehavior, Config};
use gpui::SharedString;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

use crate::i18n::tr;

use super::{
    intelligence::DictationWriters,
    presets::{preset_in_use, presets, presets_of_layouts},
    settings::Settings,
    speech::{
        Keys, LiveModel, Speech, SpeechError, chosen, dictation_language, dictation_model,
        dictation_speech, dictionary, heard_terms, leaves_language, live_dictation, ranked_terms,
        replacements, speech_with, spoken_codes,
    },
};

/// The shortcuts that do one thing, by what they are called and their setting.
const ACTIONS: &[(&str, &str)] = &[
    ("paste-raw", "paste_raw"),
    ("repeat", "repeat"),
    ("undo", "undo"),
    ("scratchpad", "scratchpad"),
    #[cfg(not(windows))]
    ("typed-text", "typed_text"),
];
/// Talks with the chat, with dictation off too.
pub const VOICE_CHAT: &str = "voice-chat";
pub const PROMPT_ACTION: &str = "prompt:";
const MOST_PROMPTS: usize = 20;
const MOST_MODES: usize = 20;
const MOST_SCRIPTS: usize = 20;
const LONGEST_PROMPT: usize = 4_000;
/// The choice of no prompt for the apps of a mode.
const NO_PROMPT: &str = "none";
const BOTTOM_GAP: f64 = 24.;
const WIDEST_BOTTOM_GAP: f64 = 400.;

/// The keys that dictation holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DictationKeys {
    pub shortcuts: Vec<DictationShortcut>,
    /// What each of the shortcuts is for.
    pub kinds: Vec<DictationKind>,
    pub cancel: Vec<String>,
    pub mute: Vec<String>,
    pub paste_last: Option<String>,
    pub preset: Option<String>,
    /// What else they do, and the other keys of the two above.
    pub actions: Vec<ActionShortcut>,
}

/// How the microphone is kept between dictations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MicrophoneRules {
    pub order: Vec<String>,
    pub chosen: Option<String>,
    pub avoid_bluetooth: bool,
    pub stays_open: bool,
    pub open_after: Duration,
    pub voice_isolation: bool,
    pub noise_reduction: bool,
    /// Leaves out what other people say near the microphone.
    pub only_mine: bool,
    pub with_lid_closed: Option<String>,
    pub channels: HashMap<String, u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundRules {
    pub on: bool,
    pub set: String,
    /// From 0 to 1.
    pub volume: f32,
    pub output: Option<String>,
    /// The person's own files, by the moment they are for.
    pub own: HashMap<String, String>,
}

/// Where the text of a dictation goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    App,
    Clipboard,
    File(String),
}

/// The phrases that start and end a dictation, and the model that hears them.
#[derive(Clone, Debug, PartialEq)]
pub struct WakeWord {
    pub model: String,
    pub phrases: WakePhrases,
}

/// The small ones of the catalog, the one that makes the fewest mistakes first.
pub const WAKE_MODELS: [&str; 4] = [
    "gguf-whisper-base",
    "gguf-whisper-tiny",
    "gguf-whisper-base.en",
    "gguf-whisper-tiny.en",
];

/// The one that is chosen to hear the phrases.
pub fn wake_model(settings: &Settings) -> &'static str {
    let chosen = settings.text("dictation_wake_model");
    let known = WAKE_MODELS.iter().find(|model| **model == chosen);
    known.unwrap_or(&WAKE_MODELS[0])
}

/// How the words of a dictation become its text.
#[derive(Clone)]
pub struct Refining {
    pub cleanup: bool,
    /// What is said over selected text is an instruction to change it.
    pub voice_edit: bool,
    /// Tells the model what is in the window.
    pub context: bool,
    pub instructions: String,
    pub deadline: Duration,
    /// Rewrites what comes before a phrase as what comes after it asks.
    pub rewrite_phrase: Option<String>,
    pub rewrites: bool,
    pub style: DictationStyle,
    pub neutral: bool,
    pub assistant_name: String,
    pub paragraphs: bool,
    /// Shorter dictations are typed without a model.
    pub skip_below: u32,
    pub spoken: SpokenRules,
    pub replacements: Vec<Replacement>,
    pub vocabulary: Vec<VocabularyEntry>,
    pub fuzzy: FuzzySensitivity,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MoreContext {
    pub clipboard: bool,
    pub selection: bool,
    pub recent: bool,
}

/// What changes for the apps and the websites that it lists. What it leaves out
/// stays as it was chosen for all of them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mode {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    apps: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    websites: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    cleanup: Option<bool>,
    #[serde(deserialize_with = "or_default")]
    instructions: String,
    #[serde(deserialize_with = "or_default")]
    style: Option<DictationStyle>,
    #[serde(deserialize_with = "or_default")]
    voice_prompt: Option<bool>,
    #[serde(deserialize_with = "or_default")]
    pub preset_id: String,
    #[serde(deserialize_with = "or_default")]
    prompt_id: String,
    #[serde(deserialize_with = "or_default")]
    code_commands: Option<bool>,
    /// Said first, it chooses the mode for one dictation.
    #[serde(deserialize_with = "or_default")]
    trigger: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Prompt {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    name: String,
    #[serde(deserialize_with = "or_default")]
    prompt: String,
    #[serde(deserialize_with = "or_default")]
    shortcut: String,
}

impl Prompt {
    pub fn text(&self) -> &str {
        self.prompt.trim()
    }

    pub fn name(&self) -> SharedString {
        match self.name.trim() {
            "" => tr("Untitled prompt"),
            name => name.to_owned().into(),
        }
    }
}

/// The person's own TypeScript over the text of each dictation.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Script {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    name: String,
    #[serde(deserialize_with = "or_default")]
    pub source: String,
    #[serde(deserialize_with = "or_default")]
    pub enabled: bool,
    /// The source that may use the network, by its hash.
    #[serde(deserialize_with = "or_default")]
    pub approved: Option<String>,
}

impl Script {
    pub fn name(&self) -> SharedString {
        match self.name.trim() {
            "" => tr("Untitled script"),
            name => name.to_owned().into(),
        }
    }
}

pub fn dictation_scripts(settings: &Settings) -> Vec<Script> {
    settings
        .list("dictation_scripts")
        .into_iter()
        .filter_map(|script| serde_json::from_value::<Script>(script).ok())
        .filter(|script| !script.id.is_empty())
        .take(MOST_SCRIPTS)
        .collect()
}

pub fn dictation_prompts(settings: &Settings) -> Vec<Prompt> {
    settings
        .list("dictation_cleanup_prompts")
        .into_iter()
        .filter_map(|prompt| serde_json::from_value::<Prompt>(prompt).ok())
        .filter(|prompt| !prompt.id.is_empty() && prompt.id != NO_PROMPT)
        .take(MOST_PROMPTS)
        .collect()
}

/// Reads what is not as expected as if it was not there.
fn or_default<'de, D: Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(
    deserializer: D,
) -> Result<T, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Everything that the settings say about dictation.
pub struct DictationChoices {
    settings: Arc<Settings>,
    keys_of_providers: Keys,
    pub on: bool,
    pub keys: DictationKeys,
    pub microphone: MicrophoneRules,
    pub sounds: SoundRules,
    pub speech: Result<Speech, Arc<SpeechError>>,
    pub wake: Option<WakeWord>,
    /// The preset that each keyboard layout switches to, by their ids. `None`
    /// when a layout changes nothing.
    pub layouts: Option<BTreeMap<String, String>>,
    /// The words are typed in the field while they are said.
    pub types_live: bool,
    /// Tells what was changed from what was heard.
    pub tells_changes: bool,
    /// The model that writes while the person speaks.
    pub live: Option<LiveModel>,
    pub shows_live_words: bool,
    pub live_words_faster: bool,
    /// The one language that it was told to expect.
    pub language: Option<String>,
    pub writers: DictationWriters,
    pub refining: Refining,
    codes: bool,
    pub more: MoreContext,
    pub reads_screen_terms: bool,
    pub reads_pictures: bool,
    pub screen_languages: Vec<String>,
    /// Nothing when they can't be read, and then nothing is.
    pub exclusions: Option<ContextExclusions>,
    pub modes: Vec<Mode>,
    pub modes_by_voice: bool,
    pub prompts: Vec<Prompt>,
    /// The one that is in use for every app.
    pub prompt: String,
    pub scripts: Vec<Script>,
    /// Said first, it makes a command of what follows. Empty for the usual one.
    pub command_word: Option<String>,
    /// An edit by voice waits in a window until the person takes it.
    pub previews_edits: bool,
    /// A question for the assistant is answered in a window.
    pub answers: bool,
    /// Looks at how the person corrects what was typed.
    pub learns: bool,
    suggests_languages: bool,
    /// The Dictionary for the text, best first.
    pub terms: RankRequest,
    pub output: OutputRules,
    pub stop_phrase: Option<StopPhrase>,
    pub send_phrase: Option<SendPhrase>,
    pub silence: Option<Duration>,
    pub translate_to: String,
    pub destination: Destination,
    pub add_copied: bool,
    pub keep_on_clipboard: bool,
    pub return_to_app: bool,
    pub insertion: InsertionOptions,
    send_everywhere: bool,
    send_apps: Vec<String>,
    send_key: SendKey,
    pub other_sound: Config,
    pub keep_cancelled: bool,
    pub hold_hints: f64,
    pub leave_out_of_meetings: bool,
    pub hud: HudEvent,
    /// How sure of a voice the detector has to be, and for how long it is quiet.
    pub detector: (f32, u32),
}

impl DictationChoices {
    pub async fn load(db: &Db, keys: &Keys) -> anyhow::Result<Self> {
        let settings = Arc::new(Settings::load(db).await?);
        let on = settings.is_on("dictation_enabled");
        let speech = if on {
            dictation_speech(&settings, keys).await
        } else {
            Err(SpeechError::NotSetUp)
        };
        let live = speech
            .as_ref()
            .ok()
            .and_then(|speech| live_dictation(&settings, speech));
        let writers = {
            let (settings, keys) = (settings.clone(), keys.clone());
            tokio::task::spawn_blocking(move || {
                on.then(|| DictationWriters::find(&settings, &keys))
                    .transpose()
            })
            .await?
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "dictations are typed without an AI model");
                None
            })
            .unwrap_or_default()
        };
        Ok(Self::read(settings, keys.clone(), speech, live, writers))
    }

    fn read(
        settings: Arc<Settings>,
        keys_of_providers: Keys,
        speech: Result<Speech, SpeechError>,
        live: Option<LiveModel>,
        writers: DictationWriters,
    ) -> Self {
        let on = |key| settings.is_on(key);
        let open = !on("privacy_mode");
        let language = dictation_language(&settings);
        let languages = spoken_languages(&settings, language.as_deref());
        let local = writers.cleanup.as_ref().is_some_and(|it| it.runs_here());
        let refining = refining(&settings, languages.clone(), local, open);
        let (order, chosen_microphone) = (
            strings(&settings, "microphone_priority"),
            some(settings.text("microphone_device")),
        );
        Self {
            on: on("dictation_enabled"),
            keys: dictation_keys(&settings),
            microphone: MicrophoneRules {
                order,
                chosen: chosen_microphone,
                avoid_bluetooth: on("dictation_avoid_bluetooth_microphone"),
                stays_open: on("dictation_warm_microphone"),
                open_after: Duration::from_secs(
                    settings
                        .number("dictation_keep_microphone_open_seconds")
                        .min(86_400.)
                        .round() as u64,
                ),
                voice_isolation: cfg!(target_os = "macos") && on("dictation_voice_isolation"),
                noise_reduction: !cfg!(target_os = "macos") && on("dictation_noise_reduction"),
                only_mine: on("dictation_own_voice_only"),
                with_lid_closed: some(settings.text("dictation_clamshell_microphone")),
                channels: object(&settings, "microphone_input_channels")
                    .into_iter()
                    .filter_map(|(name, value)| {
                        let channel = u16::try_from(value.as_u64()?).ok()?;
                        (channel > 0).then_some((name, channel))
                    })
                    .collect(),
            },
            sounds: SoundRules {
                on: on("dictation_sounds"),
                set: settings.text("dictation_sound_set"),
                volume: (settings.number("dictation_sound_volume").min(100.) / 100.) as f32,
                output: some(settings.text("dictation_sound_output")),
                own: object(&settings, "dictation_custom_sounds")
                    .into_iter()
                    .filter_map(|(cue, file)| Some((cue, some(file.as_str()?.trim().into())?)))
                    .collect(),
            },
            speech: speech.map_err(Arc::new),
            live,
            layouts: (on("dictation_preset_keyboard_switch") && presets(&settings).len() > 1).then(
                || {
                    let presets = presets_of_layouts(&settings).into_iter();
                    presets
                        .filter_map(|(layout, preset)| {
                            Some((layout, some(preset.as_str()?.to_owned())?))
                        })
                        .collect()
                },
            ),
            wake: on("dictation_wake_word").then(|| WakeWord {
                model: wake_model(&settings).into(),
                phrases: WakePhrases {
                    start: some(settings.text("dictation_wake_phrase").trim().into()),
                    stop: some(settings.text("dictation_stop_phrase_text").trim().into()),
                    languages: languages
                        .iter()
                        .filter(|it| *it != "auto")
                        .cloned()
                        .collect(),
                },
            }),
            types_live: on("dictation_live_preview")
                && (cfg!(target_os = "linux") && on("dictation_live_typing")
                    || cfg!(target_os = "macos") && on("dictation_live_typing_canvas")),
            tells_changes: on("dictation_show_changes") && !on("notification_disabled"),
            shows_live_words: on("dictation_live_preview"),
            live_words_faster: on("dictation_faster_live_text"),
            language,
            writers,
            refining,
            codes: on("dictation_code_commands"),
            more: MoreContext {
                clipboard: open && on("dictation_context_clipboard"),
                selection: open && on("dictation_context_selection"),
                recent: open && on("dictation_context_recent"),
            },
            reads_screen_terms: open && on("dictation_screen_vocabulary"),
            reads_pictures: on("dictation_context_ocr"),
            screen_languages: strings(&settings, "spoken_languages"),
            exclusions: excluded_of(&settings, "dictation_context_exclusions"),
            modes: settings
                .list("dictation_modes")
                .into_iter()
                .filter_map(|mode| serde_json::from_value::<Mode>(mode).ok())
                .filter(|mode| !mode.id.is_empty())
                .take(MOST_MODES)
                .collect(),
            modes_by_voice: on("dictation_spoken_mode_switch"),
            prompts: dictation_prompts(&settings),
            prompt: settings.text("dictation_cleanup_prompt"),
            scripts: dictation_scripts(&settings)
                .into_iter()
                .filter(|script| script.enabled)
                .collect(),
            command_word: on("dictation_voice_commands").then(|| {
                settings
                    .text("dictation_voice_command_word")
                    .trim()
                    .to_owned()
            }),
            previews_edits: on("dictation_voice_edit_preview"),
            answers: on("dictation_answer_panel"),
            learns: open && (on("dictation_learning") || on("dictation_learn_punctuation")),
            suggests_languages: on("dictation_language_suggestions")
                && !on("notification_disabled"),
            terms: ranked_terms(&settings),
            output: output_rules(&settings, &languages),
            stop_phrase: on("dictation_stop_phrase").then(|| StopPhrase {
                phrase: some(settings.text("dictation_stop_phrase_text")),
                languages: languages.clone(),
                heard: false,
            }),
            send_phrase: on("dictation_send_phrase").then(|| SendPhrase {
                phrase: some(settings.text("dictation_send_phrase_text")),
                languages,
            }),
            silence: Some(
                settings
                    .number("dictation_silence_stop_seconds")
                    .min(3_600.),
            )
            .filter(|seconds| *seconds > 0.)
            .map(Duration::from_secs_f64),
            translate_to: settings.text("dictation_translate_to"),
            destination: match &*settings.text("dictation_output_mode") {
                "copy" => Destination::Clipboard,
                "file" => some(settings.text("dictation_output_file"))
                    .map_or(Destination::App, Destination::File),
                _ => Destination::App,
            },
            add_copied: on("dictation_add_copied_text"),
            keep_on_clipboard: on("dictation_keep_on_clipboard"),
            return_to_app: on("dictation_return_to_app"),
            insertion: InsertionOptions {
                method: chosen::<InsertMethod>(&settings.text("dictation_insert_method")),
                shift_enter: apps_of(&settings, "dictation_shift_enter"),
                type_in_terminals: on("dictation_type_in_terminals"),
                copy_without_field: on("dictation_copy_without_field"),
            },
            send_everywhere: settings.text("dictation_send_after_paste") == "all",
            send_apps: apps_of(&settings, "dictation_send_after_paste").unwrap_or_default(),
            send_key: chosen(&settings.text("dictation_send_key")),
            other_sound: Config {
                behavior: match &*settings.text("dictation_audio_behavior") {
                    "mute" => AudioBehavior::Mute,
                    "duck" => AudioBehavior::Duck {
                        volume: (settings.number("dictation_audio_duck_volume").min(100.) / 100.)
                            as f32,
                    },
                    "pause" => AudioBehavior::PauseMedia {
                        browsers: on("dictation_audio_pause_browser"),
                    },
                    _ => AudioBehavior::Nothing,
                },
                prevent_sleep: true,
                speakers_only: on("dictation_audio_speakers_only"),
            },
            keep_cancelled: on("dictation_history_keep_cancelled"),
            hold_hints: settings.number("dictation_hold_hints_shown"),
            leave_out_of_meetings: on("meeting_exclude_dictation"),
            hud: indicator(&settings),
            detector: (
                settings.number("dictation_vad_threshold") as f32,
                settings.number("dictation_vad_min_silence_ms") as u32,
            ),
            settings,
            keys_of_providers,
        }
    }

    /// How dictation listens in a `mode`: with a model of its own, when it has
    /// one.
    pub async fn speech_of(&self, mode: &Mode) -> Option<Result<Speech, SpeechError>> {
        let preset = self
            .settings
            .list("dictation_presets")
            .into_iter()
            .find(|preset| !mode.preset_id.is_empty() && preset["id"] == *mode.preset_id)?;
        let field = |name: &str| some(preset[name].as_str()?.to_owned());
        let model = (field("provider")?, field("model")?);
        // The one that already listens.
        if model == dictation_model(&self.settings) && field("language") == self.language {
            return None;
        }
        let keys = &self.keys_of_providers;
        Some(speech_with(&self.settings, keys, model, field("language")).await)
    }

    /// The Dictionary for the model that listens, with what is on the screen.
    pub fn heard_with(&self, screen: Vec<String>) -> RankRequest {
        RankRequest {
            context_terms: screen,
            ..heard_terms(&self.settings)
        }
    }

    /// What a mode is chosen by.
    pub fn rules_of_modes(&self) -> Vec<ModeRule> {
        self.modes
            .iter()
            .filter(|mode| !mode.apps.is_empty() || !mode.websites.is_empty())
            .map(|mode| ModeRule {
                id: mode.id.clone(),
                apps: mode.apps.clone(),
                websites: mode.websites.clone(),
            })
            .collect()
    }

    /// How a dictation into an `app` is written.
    pub fn refining_in(&self, mode: Option<&Mode>, app: Option<&TargetApp>) -> Refining {
        let mut refining = self.refining.clone();
        refining.spoken.code = mode
            .and_then(|mode| mode.code_commands)
            .unwrap_or(self.codes && app.is_some_and(is_code_app));
        if let Some(mode) = mode {
            mode.change(&mut refining);
        }
        refining
    }

    /// The languages that the person may have spoken, when another one than they
    /// chose is worth telling. The first one is the chosen one.
    pub fn languages_to_tell(&self) -> Vec<String> {
        let settings = &self.settings;
        let pinned = settings.text("dictation_language");
        if !self.suggests_languages
            || preset_in_use(settings, &presets(settings)).is_some()
            || pinned.is_empty() && self.finds_language()
        {
            return Vec::new();
        }
        let mut codes: Vec<String> = some(pinned)
            .into_iter()
            .chain(spoken_codes(settings))
            .collect();
        let mut seen = std::collections::HashSet::new();
        codes.retain(|code| seen.insert(code.clone()));
        codes
    }

    fn finds_language(&self) -> bool {
        let (provider, model) = dictation_model(&self.settings);
        leaves_language(&self.settings, &provider, &model)
    }

    pub fn languages_told(&self) -> Vec<String> {
        strings(&self.settings, "dictation_language_dismissed")
    }

    /// The prompt that a dictation is rewritten with. A mode can choose its own
    /// or none.
    pub fn prompt_in(&self, mode: Option<&Mode>) -> Option<String> {
        let find = |id: &str| self.prompts.iter().find(|prompt| prompt.id == id);
        let own = mode.map_or("", |mode| &mode.prompt_id);
        if own == NO_PROMPT {
            return None;
        }
        let text = find(own).or_else(|| find(&self.prompt))?.prompt.trim();
        some(text.chars().take(LONGEST_PROMPT).collect())
    }

    /// The mode whose word starts the `text`, with the rest of it.
    pub fn mode_said(&self, text: &str) -> Option<(&Mode, String)> {
        self.modes
            .iter()
            .filter(|_| self.modes_by_voice)
            .find_map(|mode| Some((mode, after_words(text, &mode.trigger)?)))
    }

    /// Where the key that sends is pressed once the text is in. `asked` is the
    /// person pressing it with the shortcut that ended the dictation.
    pub fn sends(&self, asked: bool) -> Option<SendAfterInsert> {
        let everywhere = asked || self.send_everywhere;
        (everywhere || !self.send_apps.is_empty()).then(|| SendAfterInsert {
            apps: if everywhere {
                Vec::new()
            } else {
                self.send_apps.clone()
            },
            delay_ms: 0,
            key: self.send_key,
        })
    }
}

impl Mode {
    pub fn change(&self, refining: &mut Refining) {
        if let Some(cleanup) = self.cleanup {
            refining.cleanup = cleanup;
        }
        if let Some(instructions) = some(self.instructions.trim().to_owned()) {
            refining.instructions = instructions;
        }
        if let Some(style) = self.style {
            refining.style = style;
        }
        if let Some(rewrites) = self.voice_prompt {
            refining.rewrites = rewrites;
        }
    }
}

pub(super) fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

pub(super) fn strings(settings: &Settings, key: &str) -> Vec<String> {
    settings
        .list(key)
        .into_iter()
        .filter_map(|entry| some(entry.as_str()?.trim().to_owned()))
        .collect()
}

fn object(settings: &Settings, key: &str) -> serde_json::Map<String, Value> {
    serde_json::from_str(&settings.text(key)).unwrap_or_default()
}

/// The apps where something is done: every one when the list is empty.
fn apps_of(settings: &Settings, key: &str) -> Option<Vec<String>> {
    match &*settings.text(key) {
        "all" => Some(Vec::new()),
        "apps" => Some(strings(settings, &format!("{key}_apps"))).filter(|apps| !apps.is_empty()),
        _ => None,
    }
}

/// The languages that choose the spoken commands. "auto" goes first when the
/// model finds out which one it is.
fn spoken_languages(settings: &Settings, chosen: Option<&str>) -> Vec<String> {
    if let Some(language) = chosen {
        return vec![language.to_owned()];
    }
    let (provider, model) = dictation_model(settings);
    leaves_language(settings, &provider, &model)
        .then(|| "auto".to_owned())
        .into_iter()
        .chain(some(settings.text("ai_language")))
        .chain(strings(settings, "spoken_languages"))
        .collect()
}

fn refining(settings: &Settings, languages: Vec<String>, local: bool, open: bool) -> Refining {
    let on = |key| settings.is_on(key);
    let one_of = |key, options: &[u32], other| {
        let number = settings.number(key) as u32;
        if options.contains(&number) {
            number
        } else {
            other
        }
    };
    let symbols = strings(settings, "dictation_custom_symbols")
        .iter()
        .filter_map(|line| {
            let (say, write) = line.split_once('=')?;
            let (say, write) = (say.trim(), write.trim());
            (!say.is_empty() && !write.is_empty()).then(|| SpokenSymbol {
                say: say.to_owned(),
                write: write.to_owned(),
            })
        })
        .collect();
    Refining {
        cleanup: on("dictation_cleanup"),
        voice_edit: on("dictation_voice_edit"),
        context: open && on("dictation_context"),
        instructions: settings.text("dictation_cleanup_instructions"),
        deadline: Duration::from_secs(
            one_of("dictation_cleanup_deadline_seconds", &[3, 6, 10, 20], 6).into(),
        ),
        rewrite_phrase: some(settings.text("dictation_voice_prompt_phrase")),
        rewrites: on("dictation_voice_prompt"),
        style: chosen(&settings.text("dictation_style")),
        neutral: local && on("dictation_neutral_voice"),
        assistant_name: settings.text("dictation_assistant_name"),
        paragraphs: on("dictation_paragraphs"),
        skip_below: one_of("dictation_cleanup_skip_words", &[3, 5, 8], 0),
        spoken: SpokenRules {
            languages,
            fillers: on("dictation_remove_fillers"),
            filler_words: strings(settings, "dictation_filler_words"),
            formatting: on("dictation_spoken_formatting"),
            symbols: on("dictation_spoken_symbols"),
            symbol_trigger: on("dictation_symbol_trigger").then(|| SymbolTrigger {
                word: some(settings.text("dictation_symbol_trigger_word")),
                symbols,
            }),
            code: false,
            emoji: on("dictation_spoken_emoji"),
            acronyms: on("dictation_spoken_acronyms"),
            disfluencies: on("dictation_spoken_disfluencies"),
        },
        replacements: replacements(settings),
        vocabulary: dictionary(settings),
        fuzzy: chosen(&settings.text("personalization_dictionary_fuzzy")),
    }
}

fn output_rules(settings: &Settings, languages: &[String]) -> OutputRules {
    let on = |key| settings.is_on(key);
    let script: Option<ChineseScript> = chosen(&settings.text("dictation_chinese_script"));
    let spacing = on("dictation_chinese_spacing");
    OutputRules {
        signature: some(settings.text("dictation_signature_text"))
            .filter(|_| on("dictation_signature")),
        clipboard_phrase: on("dictation_clipboard_phrase").then(|| ClipboardPhrase {
            phrase: some(settings.text("dictation_clipboard_phrase_text")),
            languages: languages.to_vec(),
        }),
        chinese: (script.is_some() || spacing).then_some(ChineseOutput { script, spacing }),
        punctuation: some(settings.text("dictation_punctuation_habits"))
            .filter(|_| on("dictation_learn_punctuation")),
    }
}

/// The apps and websites in the list of a setting. None when it can't be read.
pub(crate) fn excluded_of(settings: &Settings, key: &str) -> Option<ContextExclusions> {
    let Some(stored) = some(settings.text(key)) else {
        return Some(ContextExclusions::default());
    };
    #[derive(Deserialize)]
    struct Stored {
        #[serde(default)]
        apps: Vec<String>,
        #[serde(default)]
        websites: Vec<String>,
    }
    let stored: Stored = serde_json::from_str(&stored).ok()?;
    Some(ContextExclusions {
        apps: stored.apps,
        websites: stored.websites,
    })
}

fn indicator(settings: &Settings) -> HudEvent {
    let on = |key| settings.is_on(key);
    let position = chosen(&settings.text("dictation_hud_position"));
    let gap = settings.number("dictation_hud_bottom_gap");
    let gap = if gap.is_finite() { gap } else { BOTTOM_GAP };
    let scale = settings.number("dictation_hud_scale") as u8;
    let color = settings.text("dictation_hud_color");
    let look = HudAppearance {
        scale: if [80, 125].contains(&scale) {
            scale
        } else {
            100
        },
        opacity: settings
            .number("dictation_hud_opacity")
            .clamp(30., 100.)
            .round() as u8,
        color: color
            .strip_prefix('#')
            .filter(|digits| digits.len() == 6)
            .and_then(|digits| u32::from_str_radix(digits, 16).ok()),
        reduce_motion: on("dictation_hud_reduce_motion"),
    };
    let usual = HudAppearance {
        scale: 100,
        opacity: 100,
        color: None,
        reduce_motion: false,
    };
    HudEvent::Started {
        position: match position {
            HudPosition::Notch if !cfg!(target_os = "macos") => HudPosition::Top,
            position => position,
        },
        follow_pointer: on("dictation_hud_follow_pointer"),
        bottom_gap: Some(gap.min(WIDEST_BOTTOM_GAP).round() as u16),
        appearance: (look != usual).then_some(look),
    }
}

fn dictation_keys(settings: &Settings) -> DictationKeys {
    let modes = strings_in_place(settings, "dictation_shortcut_modes");
    let usual = if settings.is_on("dictation_hands_free") {
        ShortcutMode::Tap
    } else {
        ShortcutMode::HoldOrDoubleTap
    };
    // Older versions had only one.
    let old = settings.row("dictation_shortcut");
    let own = match (settings.row("dictation_shortcuts"), old) {
        (None, Some(Value::String(only))) if !only.is_empty() => vec![only.clone()],
        _ => strings_in_place(settings, "dictation_shortcuts"),
    };
    let mut shortcuts: Vec<_> = own
        .into_iter()
        .enumerate()
        .filter(|(_, shortcut)| !shortcut.is_empty())
        .map(|(at, shortcut)| DictationShortcut {
            shortcut,
            mode: modes
                .get(at)
                .and_then(|mode| serde_json::from_value(mode.as_str().into()).ok())
                .unwrap_or(usual),
        })
        .collect();
    let mut kinds = vec![DictationKind::Dictation; shortcuts.len()];
    // They work as the first one does.
    let mode = shortcuts
        .first()
        .map_or(ShortcutMode::Tap, |first| first.mode);
    for (kind, name) in [
        (DictationKind::Raw, "raw"),
        (DictationKind::Cleanup, "cleanup"),
        (DictationKind::Memo, "memo"),
    ] {
        for shortcut in shortcuts_of(settings, &format!("dictation_{name}_shortcut"), false) {
            shortcuts.push(DictationShortcut { shortcut, mode });
            kinds.push(kind);
        }
    }
    let paste_last = if settings.is_on("dictation_paste_last_enabled") {
        shortcuts_of(settings, "dictation_paste_last_shortcut", false)
    } else {
        Vec::new()
    };
    let preset = if presets(settings).len() > 1 {
        shortcuts_of(settings, "dictation_preset_shortcut", false)
    } else {
        Vec::new()
    };
    let others = |id: &str, keys: &[String]| -> Vec<_> {
        let id = format!("alternative:{id}");
        keys.iter()
            .skip(1)
            .map(|shortcut| ActionShortcut {
                id: id.clone(),
                shortcut: shortcut.clone(),
            })
            .collect()
    };
    let mut actions = [others("paste-last", &paste_last), others("preset", &preset)].concat();
    for (id, name) in ACTIONS {
        let keys = shortcuts_of(settings, &format!("dictation_{name}_shortcut"), false);
        actions.extend(keys.into_iter().map(|shortcut| ActionShortcut {
            id: (*id).to_owned(),
            shortcut,
        }));
    }
    let talks = shortcuts_of(settings, "voice_chat_shortcut", false);
    actions.extend(talks.into_iter().map(|shortcut| ActionShortcut {
        id: VOICE_CHAT.into(),
        shortcut,
    }));
    let of_prompts = dictation_prompts(settings)
        .into_iter()
        .filter(|prompt| !prompt.shortcut.is_empty());
    actions.extend(of_prompts.map(|prompt| ActionShortcut {
        id: format!("{PROMPT_ACTION}{}", prompt.id),
        shortcut: prompt.shortcut,
    }));
    DictationKeys {
        shortcuts,
        kinds,
        paste_last: paste_last.into_iter().next(),
        preset: preset.into_iter().next(),
        actions,
        cancel: shortcuts_of(settings, "dictation_cancel_shortcut", true),
        mute: if settings.is_on("dictation_mute_enabled") {
            shortcuts_of(settings, "dictation_mute_shortcut", true)
        } else {
            Vec::new()
        },
    }
}

/// With an empty text for what is not one, for each says something of the one in
/// the same place of another list.
fn strings_in_place(settings: &Settings, key: &str) -> Vec<String> {
    settings
        .list(key)
        .into_iter()
        .map(|entry| entry.as_str().unwrap_or_default().trim().to_owned())
        .collect()
}

/// The keys of one shortcut: the first is in its setting and the others are
/// beside it. A shortcut that is only held while dictating has its usual key
/// when it has none.
pub(crate) fn shortcuts_of(settings: &Settings, key: &str, held: bool) -> Vec<String> {
    let beside = object(settings, "shortcut_bindings").remove(key);
    let main = settings.text(key);
    if main.is_empty() && beside.as_ref().is_some_and(|it| it["off"].is_array()) {
        return Vec::new();
    }
    let usual = || {
        let usual = anlg_settings_core::setting(key).default_value();
        usual.and_then(|usual| some(usual.as_str()?.to_owned()))
    };
    let first = some(main).or_else(|| held.then(usual).flatten());
    let more = beside
        .as_ref()
        .and_then(|beside| beside["more"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|shortcut| some(shortcut.as_str()?.to_owned()));
    first.into_iter().chain(more).collect()
}

/// The words of the names of code editors and terminals.
const CODE_APPS: &[&str] = &[
    "alacritty",
    "clion",
    "cmd",
    "code",
    "codium",
    "cursor",
    "emacs",
    "fleet",
    "foot",
    "ghostty",
    "goland",
    "gvim",
    "hyper",
    "intellij",
    "iterm",
    "iterm2",
    "kitty",
    "konsole",
    "neovide",
    "nova",
    "nvim",
    "powershell",
    "ptyxis",
    "pwsh",
    "pycharm",
    "rider",
    "rustrover",
    "subl",
    "sublime",
    "tabby",
    "terminal",
    "tilix",
    "vim",
    "vscode",
    "vscodium",
    "warp",
    "webstorm",
    "wezterm",
    "windowsterminal",
    "windsurf",
    "xcode",
    "xterm",
    "zed",
];

fn is_code_app(app: &TargetApp) -> bool {
    [Some(&app.name), app.id.as_ref()]
        .into_iter()
        .flatten()
        .map(|name| name.to_lowercase())
        .any(|name| {
            name.split(|letter: char| !letter.is_ascii_alphanumeric())
                .any(|word| CODE_APPS.contains(&word))
                || ["android studio", "visual studio"]
                    .iter()
                    .any(|phrase| name.contains(phrase))
        })
}

/// What comes after the `words` that a `text` starts with, whatever their case
/// and accents. Nothing when there is nothing after them.
fn after_words(text: &str, words: &str) -> Option<String> {
    let mut wanted = plain_words(words).into_iter();
    let mut next = wanted.next()?;
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|letter: char| !letter.is_alphanumeric());
        let end = rest
            .find(|letter: char| !letter.is_alphanumeric() && !is_combining_mark(letter))
            .unwrap_or(rest.len());
        if plain_words(&rest[..end]) != [next] {
            return None;
        }
        rest = rest[end..].trim_start_matches(|letter: char| !letter.is_alphanumeric());
        match wanted.next() {
            Some(word) => next = word,
            None => break,
        }
    }
    let mut letters = rest.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

fn plain_words(text: &str) -> Vec<String> {
    text.nfd()
        .filter(|letter| !is_combining_mark(*letter))
        .collect::<String>()
        .to_lowercase()
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::store::{Store, set_setting};

    fn load(settings: &[(&'static str, Value)]) -> DictationChoices {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let settings = settings.to_vec();
        store
            .block_on(|db| async move {
                for (key, value) in settings {
                    set_setting(&db, key, value).await?;
                }
                let keys: Keys = Arc::new(|_| Ok(None));
                DictationChoices::load(&db, &keys).await
            })
            .unwrap()
    }

    #[test]
    fn each_shortcut_has_its_way_and_its_use() {
        let choices = load(&[
            ("dictation_shortcuts", r#"["F8","","F7"]"#.into()),
            (
                "dictation_shortcut_modes",
                r#"["hold","tap","doubleTap"]"#.into(),
            ),
            ("dictation_memo_shortcut", "F9".into()),
            (
                "shortcut_bindings",
                json!({ "dictation_memo_shortcut": { "more": ["F10"] } })
                    .to_string()
                    .into(),
            ),
        ]);
        let keys = &choices.keys;
        let found: Vec<_> = keys
            .shortcuts
            .iter()
            .zip(&keys.kinds)
            .map(|(key, kind)| (key.shortcut.as_str(), key.mode, *kind))
            .collect();
        assert_eq!(
            found,
            [
                ("F8", ShortcutMode::Hold, DictationKind::Dictation),
                ("F7", ShortcutMode::DoubleTap, DictationKind::Dictation),
                ("F9", ShortcutMode::Hold, DictationKind::Memo),
                ("F10", ShortcutMode::Hold, DictationKind::Memo),
            ],
        );
        // It is always possible to cancel one.
        assert!(!keys.cancel.is_empty());
    }

    #[test]
    fn a_mode_changes_only_what_it_says() {
        let modes = json!([
            {
                "id": "mail",
                "apps": ["Mail"],
                "cleanup": true,
                "instructions": "Be formal.",
                "promptId": "none",
                "trigger": "modo e-mail",
                "style": "nonsense",
            },
            { "id": "", "apps": ["Nobody"] },
            { "id": "said", "trigger": "notes" },
        ]);
        let choices = load(&[
            ("dictation_cleanup", false.into()),
            ("dictation_modes", modes.to_string().into()),
            ("dictation_spoken_mode_switch", true.into()),
            (
                "dictation_cleanup_prompts",
                r#"[{"id":"a","prompt":"Make it short."}]"#.into(),
            ),
            ("dictation_cleanup_prompt", "a".into()),
        ]);
        let rules = choices.rules_of_modes();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].id, "mail");

        let usual = choices.refining_in(None, None);
        assert!(!usual.cleanup && !usual.spoken.code);
        let (mail, rest) = choices.mode_said("Modo e-mail, obrigado a todos").unwrap();
        assert_eq!(rest, "Obrigado a todos");
        let changed = choices.refining_in(Some(mail), None);
        assert!(changed.cleanup);
        assert_eq!(changed.instructions, "Be formal.");
        assert!(changed.style == usual.style);
        assert_eq!(choices.prompt_in(None).as_deref(), Some("Make it short."));
        assert_eq!(choices.prompt_in(Some(mail)), None);
        assert!(choices.mode_said("notes").is_none());
        assert!(choices.mode_said("notebooks are nice").is_none());
    }

    #[test]
    fn the_key_that_sends_is_pressed_where_it_was_chosen() {
        assert!(load(&[]).sends(false).is_none());
        assert_eq!(load(&[]).sends(true).unwrap().apps, [""; 0]);
        let some = load(&[
            ("dictation_send_after_paste", "apps".into()),
            ("dictation_send_after_paste_apps", r#"["Slack"]"#.into()),
        ]);
        assert_eq!(some.sends(false).unwrap().apps, ["Slack"]);
        assert_eq!(some.sends(true).unwrap().apps, [""; 0]);
    }

    #[test]
    fn knows_the_apps_where_code_is_written() {
        let app = |name: &str, id: Option<&str>| TargetApp {
            name: name.into(),
            id: id.map(str::to_owned),
        };
        assert!(is_code_app(&app("Editor", Some("com.microsoft.VSCode"))));
        assert!(is_code_app(&app("Visual Studio 2022", None)));
        assert!(!is_code_app(&app("Barcode Reader", None)));
    }

    #[test]
    fn a_closed_keychain_only_stops_the_providers_that_need_a_key() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let speaks = |provider: &'static str| {
            store
                .block_on(|db| async move {
                    set_setting(&db, "dictation_enabled", true.into()).await?;
                    set_setting(&db, "current_stt_provider", provider.into()).await?;
                    set_setting(&db, "current_stt_model", "whisper-1".into()).await?;
                    let address = json!({ "type": "stt", "base_url": "http://127.0.0.1:1/v1" });
                    set_setting(&db, "ai_provider:stt:openai_compatible", address).await?;
                    let keys: Keys = Arc::new(|_| anyhow::bail!("no keychain"));
                    DictationChoices::load(&db, &keys).await
                })
                .unwrap()
                .speech
                .is_ok()
        };
        assert!(speaks("openai_compatible"));
        assert!(!speaks("openai"));
    }

    #[test]
    fn unreadable_exclusions_keep_everything_out() {
        assert!(load(&[]).exclusions.is_some());
        let broken = load(&[("dictation_context_exclusions", "{".into())]);
        assert!(broken.exclusions.is_none());
    }
}
