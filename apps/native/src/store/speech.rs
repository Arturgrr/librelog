use std::{collections::HashSet, sync::Arc};

use anlg_db_core::Db;
use anlg_dictation_core::{
    FuzzySensitivity, RankRequest, Replacement, VocabularyEntry, rank_terms,
};
use anlg_language::Language;
use anlg_listener_core::{TranscriptionMode, actors::resolve_transcription_mode};
use anlg_local_stt_engine::LocalModel;
use anlg_transcription_core::listener2::{
    BatchProvider, is_supported_languages_batch, is_supported_languages_live,
};
use anyhow::Context as _;
use owhisper_interface::KeywordBoost;
use serde_json::Value;

use super::{
    note_words::{company_of, words_of},
    settings::Settings,
};
use crate::models::LocalSpeech;

/// Finds the key of a provider, saved as `stt:deepgram`. Slow: it can ask the
/// person first.
pub type Keys = Arc<dyn Fn(&str) -> anyhow::Result<Option<String>> + Send + Sync>;

const MOST_KEYWORDS: usize = 50;

/// Where each provider answers unless the person chose another address. The
/// ones left out have no address of their own.
const ADDRESSES: &[(&str, &str)] = &[
    ("alebex", "https://asr.alebex.ai"),
    ("aquavoice", "https://api.aquavoice.com/v1"),
    ("assemblyai", "https://api.assemblyai.com"),
    ("cartesia", "https://api.cartesia.ai"),
    ("cohere", "https://api.cohere.com/v2"),
    ("corti", "https://api.eu.corti.app"),
    ("dashscope", "https://dashscope-intl.aliyuncs.com"),
    ("deepgram", "https://api.deepgram.com/v1"),
    ("elevenlabs", "https://api.elevenlabs.io"),
    ("fishaudio", "https://api.fish.audio/v1"),
    ("gladia", "https://api.gladia.io"),
    ("google_cloud", "https://speech.googleapis.com/v1"),
    (
        "google_generative_ai",
        "https://generativelanguage.googleapis.com/v1beta",
    ),
    ("gradium", "https://api.gradium.ai"),
    ("groq", "https://api.groq.com/openai/v1"),
    ("inworld", "https://api.inworld.ai"),
    ("meta", "https://api.meta.ai/v1"),
    ("mistral", "https://api.mistral.ai/v1"),
    ("modulate", "https://platform.modulate.ai"),
    ("nari", "https://api.narilabs.com"),
    ("openai", "https://api.openai.com/v1"),
    ("openrouter", "https://openrouter.ai/api/v1"),
    ("pyannote", "https://api.pyannote.ai"),
    ("revai", "https://api.rev.ai/speechtotext/v1"),
    ("sarvam", "https://api.sarvam.ai"),
    ("scaleway", "https://api.scaleway.ai/v1"),
    ("siliconflow", "https://api.siliconflow.com/v1"),
    ("smallestai", "https://api.smallest.ai"),
    ("soniox", "https://api.soniox.com"),
    ("speechify", "https://api.speechify.ai"),
    ("speechmatics", "https://eu1.asr.api.speechmatics.com/v2"),
    ("tinfoil", "https://inference.tinfoil.sh/v1"),
    ("together", "https://api.together.xyz/v1"),
    ("wisprflow", "https://platform-api.wisprflow.ai"),
    ("xai", "https://api.x.ai/v1"),
    ("zai", "https://api.z.ai/api/paas/v4"),
    ("zoom_scribe", "https://api.zoom.us/v2/aiservices/scribe"),
];

/// Servers of one's own often take no key.
const KEYLESS: &[&str] = &["nvidia", "openai_compatible", "litellm"];

/// The ones that can be left to find out the language.
const LANGUAGE_FINDERS: &[&str] = &["openai", "groq", "elevenlabs", "gladia"];

/// And the models of this computer that can.
const LANGUAGE_FINDING_MODELS: &[&str] = &[
    "gguf-whisper-large-v3-turbo",
    "gguf-parakeet-tdt-0.6b-v3",
    "gguf-parakeet-ultra",
    "gguf-qwen3-asr-0.6b",
    "gguf-qwen3-asr-1.7b",
    "gguf-nemotron-3.5-asr",
    "gguf-whisper-small",
    "gguf-whisper-base",
    "gguf-whisper-tiny",
    "gguf-granite-speech-5.0",
    "gguf-voxtral-mini-3b",
    "gguf-orukeet",
    "gguf-sensevoice-small",
    "gguf-cohere-transcribe-2",
    "gguf-cohere-transcribe-2-nano",
    "gguf-gigaam-multilingual-v2",
    "gguf-fluid-speech-pro",
    "gguf-ribbon-1",
    "soniqo-parakeet-batch",
    "soniqo-qwen3-small",
    "soniqo-qwen3-large",
];

/// The ones whose address is also to say who they are.
const ROUTED: &[&str] = &[
    "alebex",
    "amazon_bedrock",
    "gradium",
    "inworld",
    "modulate",
    "nvidia",
];

/// The ones that only transcribe a whole recording.
const RECORDINGS_ONLY: &[&str] = &[
    "amazon_bedrock",
    "aquavoice",
    "aws_transcribe",
    "azure_speech",
    "cohere",
    "fishaudio",
    "google_cloud",
    "groq",
    "litellm",
    "openai_compatible",
    "openrouter",
    "pyannote",
    "revai",
    "sarvam",
    "scaleway",
    "siliconflow",
    "speechify",
    "speechmatics",
    "tinfoil",
    "together",
    "zai",
];

/// And the models that do, of the others.
const RECORDINGS_ONLY_MODELS: &[(&str, &[&str])] = &[
    (
        "assemblyai",
        &["assemblyai-stt-3-7", "universal-3-5-pro", "universal-3-pro"],
    ),
    ("elevenlabs", &["scribe_v2", "scribe_v3"]),
    ("gladia", &["solaria-3"]),
    ("mistral", &["voxtral-mini-2602", "voxtral-mini-latest"]),
    ("smallestai", &["pulse-pro"]),
    ("soniox", &["stt-async-v4", "stt-async-v5"]),
];

/// A model that transcribes a recording and how to reach it.
#[derive(Clone, Debug)]
pub struct SpeechModel {
    pub provider: BatchProvider,
    pub model: String,
    pub address: String,
    pub key: String,
    /// It runs on this computer, which says its address when it is used.
    pub local: Option<LocalSpeech>,
    /// What it should expect to hear. Empty leaves it to the model.
    pub languages: Vec<Language>,
}

#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error("no transcription provider is set up")]
    NotSetUp,
    #[error("{0} does not run in this app")]
    NotHere(String),
    #[error("{0} does not know the languages")]
    Languages(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// How the settings say that the recording of a note is transcribed.
#[derive(Clone)]
pub struct Speech {
    pub model: SpeechModel,
    /// Takes over when the first one fails.
    pub fallback: Option<SpeechModel>,
    pub keywords: Vec<String>,
    pub keyword_boost: KeywordBoost,
    pub speakers: Option<u32>,
    pub noise_cleanup: bool,
    /// The Dictionary, when transcripts are spelled with it.
    pub vocabulary: Vec<VocabularyEntry>,
    pub fuzzy: FuzzySensitivity,
}

/// How the settings say that a meeting is transcribed while it goes on.
pub struct LiveSpeech {
    /// As the settings call it.
    pub provider: String,
    pub model: SpeechModel,
    /// The model only follows the main one of the languages.
    pub main_language_only: bool,
    pub keywords: Vec<String>,
    pub keyword_boost: KeywordBoost,
    pub noise_cleanup: bool,
    /// Tells apart the voices that share a side of the call.
    pub separate_voices: bool,
}

/// The model that writes a dictation while it is said.
#[derive(Clone, Debug)]
pub struct LiveModel {
    /// As the settings call it.
    pub provider: String,
    pub model: SpeechModel,
    /// It only follows the main one of the languages.
    pub main_language_only: bool,
}

/// Nothing when the chosen model only transcribes a whole recording.
pub async fn load_live_speech(
    db: &Db,
    keys: &Keys,
    note: &str,
) -> Result<Option<LiveSpeech>, SpeechError> {
    let settings = Arc::new(Settings::load(db).await?);
    let provider = settings.text("current_stt_provider");
    let name = settings.text("current_stt_model");
    if only_recordings(&provider, &name) {
        return Ok(None);
    }
    let (reader, from) = (settings.clone(), provider.clone());
    let keys = keys.clone();
    let found = tokio::task::spawn_blocking(move || reach_model(&reader, &keys, &from, &name))
        .await
        .context("look for the model")??;
    let Some((model, main_language_only)) =
        follow(found, languages(&settings), &settings, &provider)
    else {
        return Ok(None);
    };
    let (keywords, keyword_boost, _) = keywords(db, &settings, note).await?;
    Ok(Some(LiveSpeech {
        provider,
        model,
        main_language_only,
        keywords,
        keyword_boost,
        noise_cleanup: settings.is_on("meeting_noise_cleanup"),
        separate_voices: settings.is_on("meeting_live_diarization"),
    }))
}

/// Whether the model can't transcribe live.
pub fn only_recordings(provider: &str, model: &str) -> bool {
    matches!(provider, "gguf" | "local_file")
        || (provider == "soniqo" && model != "soniqo-parakeet-streaming")
        || RECORDINGS_ONLY.contains(&provider)
        || RECORDINGS_ONLY_MODELS
            .iter()
            .any(|(from, models)| *from == provider && models.contains(&model))
}

/// The model with the languages that it can follow live, and whether that is
/// only the main one.
fn follow(
    mut model: SpeechModel,
    languages: Vec<Language>,
    settings: &Settings,
    provider: &str,
) -> Option<(SpeechModel, bool)> {
    model.address = match model.provider {
        BatchProvider::Soniqo => anlg_transcribe_soniqo::LOCAL_BASE_URL.into(),
        BatchProvider::AppleSpeech => anlg_transcribe_speechanalyzer::LOCAL_BASE_URL.into(),
        _ => model.address,
    };
    let follows = |languages: &[Language]| {
        resolve_transcription_mode(
            TranscriptionMode::Live,
            &model.address,
            &model.model,
            languages,
        ) == TranscriptionMode::Live
    };
    let on_device = on_device(&model.provider);
    let hinted = if leaves_language(settings, provider, &model.model) {
        Vec::new()
    } else {
        languages
    };
    let one = |language: &Language| vec![language.clone()];
    let chosen = if follows(&hinted) {
        hinted.clone()
    } else if on_device {
        // Better to follow the language it guesses than none.
        let known = hinted.iter().map(one).find(|language| follows(language));
        known.or_else(|| follows(&[]).then(Vec::new))?
    } else {
        hinted.first().map(one).filter(|main| follows(main))?
    };
    let less = chosen.len() < hinted.len();
    model.languages = chosen;
    Some((model, less))
}

/// What was chosen for one transcription only. What is left out is as the
/// settings say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpeechChoice {
    /// The provider and the model.
    pub model: Option<(String, String)>,
    pub language: Option<String>,
}

pub async fn load_speech(
    db: &Db,
    keys: &Keys,
    note: &str,
    choice: &SpeechChoice,
) -> Result<Speech, SpeechError> {
    let settings = Arc::new(Settings::load(db).await?);
    let model = choice
        .model
        .clone()
        .unwrap_or_else(|| chosen_model(&settings, "current_stt"));
    recording_speech(db, keys, settings, model, note, choice.language.as_deref()).await
}

/// How the settings say that the narration of an annotation is transcribed: with
/// a model of its own, or else the one of the notes.
pub async fn load_annotate_speech(db: &Db, keys: &Keys) -> Result<Speech, SpeechError> {
    let settings = Arc::new(Settings::load(db).await?);
    let model = own_model(&settings, "annotate_stt");
    let speech = recording_speech(db, keys, settings, model, "", None).await?;
    Ok(Speech {
        speakers: Some(1),
        ..speech
    })
}

/// The model of this computer that transcribes annotations, if one does.
pub async fn local_annotate_speech(db: &Db) -> anyhow::Result<Option<LocalSpeech>> {
    let settings = Settings::load(db).await?;
    let (provider, model) = own_model(&settings, "annotate_stt");
    Ok(local_speech(&settings, &provider, &model))
}

async fn recording_speech(
    db: &Db,
    keys: &Keys,
    settings: Arc<Settings>,
    model: (String, String),
    note: &str,
    language: Option<&str>,
) -> Result<Speech, SpeechError> {
    let language = language.and_then(|code| code.parse().ok());
    let guesses = language.is_none();
    let heard = language.map_or_else(|| languages(&settings), |language| vec![language]);
    let (keywords, keyword_boost, speakers) = keywords(db, &settings, note).await?;
    let (vocabulary, fuzzy) = spelling(&settings);
    let (model, fallback) = find_models(&settings, keys, model, heard, guesses).await?;
    Ok(Speech {
        model,
        fallback,
        keywords,
        keyword_boost,
        speakers,
        noise_cleanup: settings.is_on("meeting_noise_cleanup"),
        vocabulary,
        fuzzy,
    })
}

/// How the settings say that a dictation is transcribed. The Dictionary is for
/// the text it becomes, so it is left out.
pub async fn load_dictation_speech(
    db: &Db,
    keys: &Keys,
    choice: SpeechChoice,
) -> Result<Speech, SpeechError> {
    let settings = Arc::new(Settings::load(db).await?);
    let model = choice.model.unwrap_or_else(|| dictation_model(&settings));
    let language = choice.language.or_else(|| dictation_language(&settings));
    speech_with(&settings, keys, model, language).await
}

pub(super) async fn dictation_speech(
    settings: &Arc<Settings>,
    keys: &Keys,
) -> Result<Speech, SpeechError> {
    let (model, language) = (dictation_model(settings), dictation_language(settings));
    speech_with(settings, keys, model, language).await
}

/// How a dictation is transcribed with a `model`, that hears the `language` or
/// else the ones of the settings.
pub(super) async fn speech_with(
    settings: &Arc<Settings>,
    keys: &Keys,
    model: (String, String),
    language: Option<String>,
) -> Result<Speech, SpeechError> {
    let language = language.and_then(|code| code.parse().ok());
    let guesses = language.is_none();
    let (model, fallback) = find_models(
        settings,
        keys,
        model,
        language.map_or_else(|| languages(settings), |language| vec![language]),
        guesses,
    )
    .await?;
    Ok(Speech {
        model,
        fallback,
        keywords: rank_terms(&heard_terms(settings)),
        keyword_boost: chosen(&settings.text("personalization_dictionary_strength")),
        speakers: Some(1),
        noise_cleanup: false,
        vocabulary: Vec::new(),
        fuzzy: FuzzySensitivity::default(),
    })
}

/// Dictation's model with the languages that it can write live, when it can.
pub(super) fn live_dictation(settings: &Settings, speech: &Speech) -> Option<LiveModel> {
    let (provider, model) = dictation_model(settings);
    if only_recordings(&provider, &model) {
        return None;
    }
    let language = dictation_language(settings).and_then(|code| code.parse().ok());
    let languages = language.map_or_else(|| languages(settings), |language| vec![language]);
    let (model, main_language_only) = follow(speech.model.clone(), languages, settings, &provider)?;
    Some(LiveModel {
        provider,
        model,
        main_language_only,
    })
}

/// The terms of the Dictionary, to be ranked for a dictation.
pub(super) fn ranked_terms(settings: &Settings) -> RankRequest {
    let learns = settings.is_on("dictation_learning") && !settings.is_on("privacy_mode");
    let weights = settings.text("dictation_term_weights");
    RankRequest {
        now_ms: chrono::Utc::now().timestamp_millis().max(0) as u64,
        dictionary: dictionary(settings)
            .into_iter()
            .map(|entry| entry.term)
            .collect(),
        replacements: replacements(settings),
        context_terms: Vec::new(),
        weights: (learns && !weights.is_empty()).then_some(weights),
        limit: None,
    }
}

/// The ones that the model is told: none when the person turned that off.
pub(super) fn heard_terms(settings: &Settings) -> RankRequest {
    let mut terms = ranked_terms(settings);
    if settings.text("personalization_dictionary_strength") == "off" {
        terms.dictionary.clear();
    }
    terms
}

pub(super) fn replacements(settings: &Settings) -> Vec<Replacement> {
    settings
        .list("personalization_dictionary_replacements")
        .into_iter()
        .filter_map(|entry| serde_json::from_value::<Replacement>(entry).ok())
        .filter(|entry| !entry.from.trim().is_empty())
        .collect()
}

/// The provider and the model that a setting names.
fn chosen_model(settings: &Settings, name: &str) -> (String, String) {
    (
        settings.text(&format!("{name}_provider")),
        settings.text(&format!("{name}_model")),
    )
}

/// The model that a setting names, or else the one of the notes.
fn own_model(settings: &Settings, name: &str) -> (String, String) {
    let own = chosen_model(settings, name);
    if own.0.is_empty() || own.1.is_empty() {
        chosen_model(settings, "current_stt")
    } else {
        own
    }
}

pub fn dictation_model(settings: &Settings) -> (String, String) {
    let used = own_model(settings, "dictation_stt");
    // The current app switches the model for the app in front, and says which
    // one to go back to.
    let switch: Value =
        serde_json::from_str(&settings.text("dictation_mode_restore")).unwrap_or_default();
    let named = |of: &Value| {
        let name = |key: &str| of[key].as_str().filter(|name| !name.is_empty());
        Some((name("provider")?.to_owned(), name("model")?.to_owned()))
    };
    match (named(&switch["applied"]), named(&switch["to"])) {
        (Some(applied), Some(own)) if applied == used => own,
        _ => used,
    }
}

/// The one language that dictation was told to expect: that of the preset it
/// was switched to, while its model is still the one in use, or the pinned one.
pub(super) fn dictation_language(settings: &Settings) -> Option<String> {
    let (provider, model) = dictation_model(settings);
    let active = settings.text("dictation_preset_active");
    let preset = settings
        .list("dictation_presets")
        .into_iter()
        .find(|preset| {
            preset["id"] == *active && preset["provider"] == *provider && preset["model"] == *model
        });
    let language = match preset {
        Some(preset) => preset["language"].as_str().unwrap_or_default().to_owned(),
        None => settings.text("dictation_language"),
    };
    (!language.is_empty()).then_some(language)
}

/// The model and the one that takes over when it fails.
async fn find_models(
    settings: &Arc<Settings>,
    keys: &Keys,
    model: (String, String),
    languages: Vec<Language>,
    guesses: bool,
) -> Result<(SpeechModel, Option<SpeechModel>), SpeechError> {
    let find = |(provider, model): (String, String)| {
        let (settings, keys, languages) = (settings.clone(), keys.clone(), languages.clone());
        async move {
            tokio::task::spawn_blocking(move || {
                find_model(&settings, &keys, &provider, model, languages, guesses)
            })
            .await
            .context("look for the model")?
        }
    };
    let model = find(model).await?;
    let fallback = find(chosen_model(settings, "stt_fallback")).await;
    let fallback = fallback.ok().filter(|fallback| {
        fallback.model != model.model || fallback.provider.to_string() != model.provider.to_string()
    });
    Ok((model, fallback))
}

/// The Dictionary, when transcripts are spelled with it, and how close a word
/// has to be.
pub(super) fn spelling(settings: &Settings) -> (Vec<VocabularyEntry>, FuzzySensitivity) {
    let spells = settings.is_on("personalization_dictionary_meetings");
    (
        if spells {
            dictionary(settings)
        } else {
            Vec::new()
        },
        chosen(&settings.text("personalization_dictionary_fuzzy")),
    )
}

pub async fn load_spelling(db: &Db) -> anyhow::Result<(Vec<VocabularyEntry>, FuzzySensitivity)> {
    Ok(spelling(&Settings::load(db).await?))
}

/// What the model is told to expect, how much, and how many people there are.
async fn keywords(
    db: &Db,
    settings: &Settings,
    note: &str,
) -> anyhow::Result<(Vec<String>, KeywordBoost, Option<u32>)> {
    let dictionary = dictionary(settings);
    let strength = settings.text("personalization_dictionary_strength");
    let (people, speakers) = people(db, note).await?;
    // The newest terms are the likeliest to come up, so they go first when a
    // provider cuts the list.
    let terms = dictionary
        .iter()
        .rev()
        .filter(|_| strength != "off")
        .map(|entry| entry.term.clone());
    let said = words_of(&written(db, note).await?);
    let mut keywords = distinct(people.into_iter().chain(terms).chain(said));
    keywords.truncate(MOST_KEYWORDS);
    Ok((keywords, chosen(&strength), speakers))
}

/// What the person wrote in the note, and its title.
async fn written(db: &Db, note: &str) -> anyhow::Result<String> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT sessions.title, session_documents.body FROM sessions
         LEFT JOIN session_documents ON session_documents.id = sessions.id
           AND session_documents.kind = 'note' AND session_documents.deleted_at IS NULL
         WHERE sessions.id = ? AND sessions.deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    let Some((title, body)) = row else {
        return Ok(String::new());
    };
    let body = body.unwrap_or_default();
    let text = match serde_json::from_str::<Value>(&body) {
        Ok(document) => anlg_tiptap::tiptap_json_to_md(&document).unwrap_or_default(),
        Err(_) => body,
    };
    Ok(format!("{text}\n{title}"))
}

/// The choice that a setting names, or the default one.
pub(super) fn chosen<T: Default + serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_value(name.into()).unwrap_or_default()
}

fn find_model(
    settings: &Settings,
    keys: &Keys,
    provider: &str,
    model: String,
    languages: Vec<Language>,
    guesses: bool,
) -> Result<SpeechModel, SpeechError> {
    let found = reach_model(settings, keys, provider, &model)?;
    let name = match &found.provider {
        BatchProvider::AppleSpeech => "apple-speech".to_owned(),
        _ if provider == "local_file" => provider.to_owned(),
        kind => kind.to_string(),
    };
    if !is_supported_languages_batch(&name, Some(&model), &languages).unwrap_or(true) {
        return Err(SpeechError::Languages(model));
    }
    let leaves = guesses && leaves_language(settings, provider, &model);
    Ok(SpeechModel {
        languages: if leaves { Vec::new() } else { languages },
        ..found
    })
}

/// The model without languages.
fn reach_model(
    settings: &Settings,
    keys: &Keys,
    provider: &str,
    model: &str,
) -> Result<SpeechModel, SpeechError> {
    if provider.is_empty() || model.is_empty() {
        return Err(SpeechError::NotSetUp);
    }
    let local = local_speech(settings, provider, model);
    let (kind, (address, key)) = if local.is_some() {
        let kind = match provider {
            "soniqo" => BatchProvider::Soniqo,
            "apple_speech" => BatchProvider::AppleSpeech,
            _ => BatchProvider::WhisperLocal,
        };
        (kind, Default::default())
    } else if provider == "local_file" && settings.text("local_stt_model_path").is_empty() {
        return Err(SpeechError::NotSetUp);
    } else if let Some(kind) = kind_of(provider) {
        (kind, reach(settings, keys, provider)?)
    } else {
        return Err(SpeechError::NotHere(model.to_owned()));
    };
    Ok(SpeechModel {
        local,
        provider: kind,
        model: model.to_owned(),
        address,
        key,
        languages: Vec::new(),
    })
}

fn on_device(provider: &BatchProvider) -> bool {
    matches!(provider, BatchProvider::Soniqo | BatchProvider::AppleSpeech)
}

/// Whether the person chose to let the model find out the language, and it can.
pub(super) fn leaves_language(settings: &Settings, provider: &str, model: &str) -> bool {
    (LANGUAGE_FINDERS.contains(&provider) || LANGUAGE_FINDING_MODELS.contains(&model))
        && settings.is_on("spoken_language_auto")
}

/// What the settings choose of the models that this computer can run.
pub fn local_speech(settings: &Settings, provider: &str, model: &str) -> Option<LocalSpeech> {
    if provider == "local_file" {
        let file = settings.text("local_stt_model_path");
        let runs = anlg_local_stt_engine::runs_model_files();
        return (runs && !file.is_empty()).then(|| LocalSpeech::File(file.into()));
    }
    let model: LocalModel = serde_json::from_value(model.into()).ok()?;
    let own = match model {
        LocalModel::Soniqo(_) => "soniqo",
        LocalModel::AppleSpeech(_) => "apple_speech",
        LocalModel::Whisper(_) | LocalModel::Gguf(_) => "gguf",
    };
    (own == provider && anlg_local_stt_engine::is_model_available(&model))
        .then_some(LocalSpeech::Model(model))
}

/// How the provider is spoken to, or nothing when its models can't transcribe a
/// recording from here. The ones that need the current app's own server can't.
fn kind_of(provider: &str) -> Option<BatchProvider> {
    match provider {
        "amazon_bedrock" => Some(BatchProvider::OpenAI),
        "litellm" => Some(BatchProvider::OpenAICompatible),
        "custom" | "cloudflare_workers_ai" => Some(BatchProvider::Deepgram),
        provider => provider
            .parse()
            .ok()
            .filter(|kind: &BatchProvider| kind.to_adapter_kind().is_some()),
    }
}

/// The saved key called `name`. One that isn't needed doesn't stand in the way when
/// the system's keychain can't be read.
pub(super) fn read_key(keys: &Keys, name: &str, optional: bool) -> anyhow::Result<Option<String>> {
    match keys(name) {
        Err(error) if optional => {
            tracing::warn!(%error, name, "going on without a key");
            Ok(None)
        }
        key => key,
    }
}

/// Where the provider answers, unless it is at an address of the person's.
pub fn speech_address(provider: &str) -> Option<&'static str> {
    let own = ADDRESSES.iter().find(|(name, _)| *name == provider);
    own.map(|(_, address)| *address)
}

pub fn speech_takes_no_key(provider: &str) -> bool {
    KEYLESS.contains(&provider)
}

/// Whether this app can transcribe with a provider that is not this computer.
pub fn reaches_speech(provider: &str) -> bool {
    kind_of(provider).is_some()
}

/// Whether a model transcribes recordings in a language, or else in all the ones
/// of the settings.
pub fn transcribes(
    settings: &Settings,
    provider: &str,
    model: &str,
    language: Option<&str>,
) -> bool {
    let Some(language) = language.and_then(|code| code.parse::<Language>().ok()) else {
        return unknown_languages(settings, provider, model, false).is_none();
    };
    is_supported_languages_batch(known_as(provider), Some(model), &[language]).unwrap_or(true)
}

fn known_as(provider: &str) -> &str {
    match provider {
        "custom" | "cloudflare_workers_ai" => "deepgram",
        "litellm" => "openai_compatible",
        "apple_speech" => "apple-speech",
        provider => provider,
    }
}

/// Which of the languages of the settings a model can't transcribe, live or a
/// whole recording. None at all when it knows each but not all of them at once,
/// and nothing when it is fine.
pub fn unknown_languages(
    settings: &Settings,
    provider: &str,
    model: &str,
    live: bool,
) -> Option<Vec<String>> {
    let name = known_as(provider);
    let check = if live {
        is_supported_languages_live
    } else {
        is_supported_languages_batch
    };
    let model = (!model.is_empty()).then_some(model);
    let knows = |languages: &[Language]| check(name, model, languages).unwrap_or(true);
    let languages = languages(settings);
    if knows(&languages) {
        return None;
    }
    let unknown = languages
        .iter()
        .filter(|language| !knows(std::slice::from_ref(language)));
    Some(unknown.map(|language| language.bcp47_code()).collect())
}

/// The address and the key of a provider.
fn reach(
    settings: &Settings,
    keys: &Keys,
    provider: &str,
) -> Result<(String, String), SpeechError> {
    let saved = settings.provider("stt", provider);
    let field = |name: &str| {
        let value = saved.and_then(|saved| saved.get(name)?.as_str());
        value.map(str::trim).filter(|value| !value.is_empty())
    };
    let address = field("base_url")
        .or(speech_address(provider))
        .ok_or(SpeechError::NotSetUp)?;
    let keyless = KEYLESS.contains(&provider);
    let key = match read_key(keys, &format!("stt:{provider}"), keyless)? {
        Some(key) => key.trim().to_owned(),
        // Older versions kept it beside the address.
        None => field("api_key").unwrap_or_default().to_owned(),
    };
    if key.is_empty() && !keyless {
        return Err(SpeechError::NotSetUp);
    }
    let mut address = address.to_owned();
    if ROUTED.contains(&provider) {
        let mut url = url::Url::parse(&address).context("read the address of the provider")?;
        url.query_pairs_mut().append_pair("provider", provider);
        address = url.into();
    }
    Ok((address, key))
}

/// The main language and the spoken ones, each once.
pub(super) fn languages(settings: &Settings) -> Vec<Language> {
    let mut seen = HashSet::new();
    let spoken = settings.list("spoken_languages").into_iter();
    std::iter::once(Value::from(settings.text("ai_language")))
        .chain(spoken)
        .filter_map(|code| code.as_str()?.parse::<Language>().ok())
        .filter(|language| seen.insert(language.iso639_code().to_owned()))
        .collect()
}

/// The codes of [`languages`], as they are written in the settings.
pub fn spoken_codes(settings: &Settings) -> Vec<String> {
    let languages = languages(settings);
    languages.iter().map(|it| it.bcp47_code()).collect()
}

/// The names of the people in the meeting and of where they work, and how many
/// they are with the person, when others were added.
pub(super) async fn people(db: &Db, note: &str) -> anyhow::Result<(Vec<String>, Option<u32>)> {
    let rows = anlg_db_app::list_session_participants(db.pool(), note).await?;
    let mut voices = HashSet::new();
    let (mut names, mut places) = (Vec::new(), Vec::new());
    for person in &rows {
        voices.insert(&person.owner_user_id);
        voices.insert(&person.human_id);
        if person.human_id != person.owner_user_id {
            names.push(person.display_name.clone());
        }
        places.push(person.organization_name.clone());
        if person.human_id != person.owner_user_id {
            places.extend(company_of(&person.email));
        }
    }
    voices.retain(|id| !id.is_empty());
    names.append(&mut places);
    let count = u32::try_from(voices.len()).ok().filter(|count| *count > 1);
    Ok((names, count))
}

pub async fn dictionary_terms(db: &Db) -> anyhow::Result<Vec<String>> {
    let settings = Settings::load(db).await?;
    let entries = dictionary(&settings).into_iter();
    Ok(entries.map(|entry| entry.term).collect())
}

/// The terms with how they are misheard.
pub(super) fn dictionary(settings: &Settings) -> Vec<VocabularyEntry> {
    let read = |value: Value| match value {
        Value::String(term) => Some(VocabularyEntry {
            term,
            sounds_like: Vec::new(),
        }),
        entry => serde_json::from_value::<VocabularyEntry>(entry).ok(),
    };
    let entries = |key| settings.list(key).into_iter().filter_map(read);
    let terms: Vec<_> = entries("personalization_dictionary_terms").collect();
    let misheard: Vec<_> = terms
        .iter()
        .cloned()
        .chain(entries("personalization_dictionary_sounds_like"))
        .collect();
    distinct(terms.into_iter().map(|entry| entry.term))
        .into_iter()
        .map(|term| VocabularyEntry {
            sounds_like: misheard
                .iter()
                .filter(|entry| tidy(&entry.term).to_lowercase() == term.to_lowercase())
                .flat_map(|entry| entry.sounds_like.iter().cloned())
                .collect(),
            term,
        })
        .collect()
}

fn tidy(term: &str) -> String {
    term.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Each term once, whatever its case, without the ones of a single letter.
fn distinct(terms: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    terms
        .map(|term| tidy(&term))
        .filter(|term| term.chars().count() > 1 && seen.insert(term.to_lowercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::store::{Store, create_note, set_setting};

    fn no_keys() -> Keys {
        Arc::new(|_| Ok(None))
    }

    fn deepgram_key() -> Keys {
        Arc::new(|name| Ok((name == "stt:deepgram").then(|| " secret ".to_owned())))
    }

    async fn choose(db: &Db, settings: &[(&str, Value)]) {
        for (key, value) in settings {
            set_setting(db, key, value.clone()).await.unwrap();
        }
    }

    #[test]
    fn the_addresses_are_the_ones_of_the_current_app() {
        let source = include_str!("../../../desktop/src/settings/ai/stt/shared.tsx");
        let mut provider = "";
        let mut found = Vec::new();
        for line in source.lines().map(str::trim) {
            let quoted = || line.split('"').nth(1).unwrap_or_default();
            if line.starts_with("id: \"") {
                provider = quoted();
            } else if line.starts_with("baseUrl: \"") && !quoted().is_empty() {
                found.push((provider, quoted()));
            }
        }
        found.sort_unstable();
        assert_eq!(found, ADDRESSES);
    }

    #[test]
    fn the_same_models_as_in_the_current_app_only_transcribe_recordings() {
        let source = include_str!("../../../desktop/src/stt/capabilities.ts");
        let start = source
            .find("export function getSttModelTranscriptionMode(")
            .unwrap();
        let source = &source[start..];
        let source = &source[..source.find("\n}\n").unwrap()];
        let list = source.find("provider === \"groq\"").unwrap();
        let list = &source[list..list + source[list..].find(") {").unwrap()];
        let mut found: Vec<_> = list
            .lines()
            .filter_map(|line| line.split('"').nth(1))
            .collect();
        found.sort_unstable();
        assert_eq!(found, RECORDINGS_ONLY);
        for (provider, models) in RECORDINGS_ONLY_MODELS {
            assert!(source.contains(&format!("provider === \"{provider}\"")));
            for model in *models {
                assert!(
                    source.contains(&format!("model === \"{model}\"")),
                    "{model}"
                );
            }
        }
    }

    #[test]
    fn the_same_models_as_in_the_current_app_find_out_the_language() {
        let source = include_str!("../../../desktop/src/stt/capabilities.ts");
        let start = source.find("const LANGUAGE_DETECTING_MODELS").unwrap();
        let list = &source[start..];
        let list = &list[..list.find("]);").unwrap()];
        let found: Vec<_> = list
            .lines()
            .filter_map(|line| line.split('"').nth(1))
            .collect();
        assert_eq!(found, LANGUAGE_FINDING_MODELS);
    }

    #[test]
    fn a_live_model_follows_the_main_language_when_it_can_not_follow_all() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let load = || async { load_live_speech(&db, &deepgram_key(), "").await.unwrap() };
            choose(
                &db,
                &[
                    ("current_stt_provider", json!("deepgram")),
                    ("current_stt_model", json!("nova-3")),
                    ("ai_language", json!("pt")),
                    ("spoken_languages", json!(["en"])),
                ],
            )
            .await;
            let both = load().await.unwrap();
            assert!(!both.main_language_only);
            assert_eq!(both.model.languages.len(), 2);

            choose(&db, &[("spoken_languages", json!(["he"]))]).await;
            let main = load().await.unwrap();
            assert!(main.main_language_only);
            assert_eq!(main.model.languages, ["pt".parse().unwrap()]);

            choose(&db, &[("current_stt_provider", json!("groq"))]).await;
            assert!(load().await.is_none());
        });
    }

    #[test]
    fn the_model_is_the_one_chosen_in_the_current_app() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            let load = |keys| {
                let (db, note) = (db.clone(), note.clone());
                async move { load_speech(&db, &keys, &note, &SpeechChoice::default()).await }
            };
            assert!(matches!(
                load(deepgram_key()).await,
                Err(SpeechError::NotSetUp)
            ));

            choose(
                &db,
                &[
                    ("current_stt_provider", json!("deepgram")),
                    ("current_stt_model", json!("nova-3")),
                    ("ai_language", json!("pt-BR")),
                    ("spoken_languages", json!("[\"pt\",\"en\"]")),
                    ("stt_fallback_provider", json!("openai_compatible")),
                    ("stt_fallback_model", json!("whisper")),
                    (
                        "ai_provider:stt:openai_compatible",
                        json!({ "base_url": "http://localhost:9/v1", "api_key": "" }),
                    ),
                    (
                        "personalization_dictionary_terms",
                        json!("[\"Librelog\",\"librelog\",\"Ana  Lima\"]"),
                    ),
                    (
                        "personalization_dictionary_sounds_like",
                        json!([{ "term": "Librelog", "soundsLike": ["livre log"] }]),
                    ),
                    ("personalization_dictionary_meetings", json!(true)),
                    ("personalization_dictionary_strength", json!("strong")),
                    ("personalization_dictionary_fuzzy", json!("low")),
                ],
            )
            .await;
            sqlx::query("UPDATE sessions SET title = 'Plano da Aurora' WHERE id = ?")
                .bind(&note)
                .execute(db.pool())
                .await
                .unwrap();
            // Without a key it is as if it was never chosen.
            assert!(matches!(load(no_keys()).await, Err(SpeechError::NotSetUp)));

            let speech = load(deepgram_key()).await.unwrap();
            assert_eq!(speech.model.model, "nova-3");
            assert_eq!(speech.model.address, "https://api.deepgram.com/v1");
            assert_eq!(speech.model.key, "secret");
            let languages: Vec<_> = speech
                .model
                .languages
                .iter()
                .map(|language| language.iso639_code())
                .collect();
            assert_eq!(languages, ["pt", "en"]);
            assert_eq!(speech.fallback.unwrap().address, "http://localhost:9/v1");
            assert_eq!(speech.keywords, ["Ana Lima", "Librelog", "Aurora"]);
            assert_eq!(speech.keyword_boost, KeywordBoost::Strong);
            assert_eq!(speech.fuzzy, FuzzySensitivity::Low);
            assert_eq!(speech.vocabulary[0].sounds_like, ["livre log"]);

            choose(&db, &[("current_stt_provider", json!("gguf"))]).await;
            assert!(matches!(
                load(no_keys()).await,
                Err(SpeechError::NotHere(model)) if model == "nova-3"
            ));
            #[cfg(feature = "gguf")]
            {
                choose(
                    &db,
                    &[
                        ("current_stt_model", json!("gguf-whisper-tiny")),
                        ("spoken_language_auto", json!(true)),
                    ],
                )
                .await;
                let here = load(no_keys()).await.unwrap().model;
                assert!(matches!(here.local, Some(LocalSpeech::Model(_))));
                assert!(here.languages.is_empty());
                let live = load_live_speech(&db, &no_keys(), "").await;
                assert!(live.unwrap().is_none());

                choose(
                    &db,
                    &[
                        ("current_stt_provider", json!("local_file")),
                        ("current_stt_model", json!("local-file")),
                    ],
                )
                .await;
                assert!(matches!(load(no_keys()).await, Err(SpeechError::NotSetUp)));
                choose(&db, &[("local_stt_model_path", json!("/a/model.gguf"))]).await;
                let file = load(no_keys()).await.unwrap().model.local;
                assert_eq!(file, Some(LocalSpeech::File("/a/model.gguf".into())));
            }
        });
    }
}
