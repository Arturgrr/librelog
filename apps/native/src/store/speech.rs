use std::{collections::HashSet, sync::Arc};

use anlg_db_core::Db;
use anlg_dictation_core::{FuzzySensitivity, VocabularyEntry};
use anlg_language::Language;
use anlg_transcription_core::listener2::{BatchProvider, is_supported_languages_batch};
use anyhow::Context as _;
use owhisper_interface::KeywordBoost;
use serde_json::Value;

use super::settings::Settings;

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

/// A model that transcribes a recording and how to reach it.
#[derive(Clone, Debug)]
pub struct SpeechModel {
    pub provider: BatchProvider,
    pub model: String,
    pub address: String,
    pub key: String,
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

pub async fn load_speech(db: &Db, keys: &Keys, note: &str) -> Result<Speech, SpeechError> {
    let settings = Arc::new(Settings::load(db).await?);
    let languages = languages(&settings);
    let find = |provider: &'static str, model: &'static str| {
        let (settings, keys, languages) = (settings.clone(), keys.clone(), languages.clone());
        async move {
            let (provider, model) = (settings.text(provider), settings.text(model));
            tokio::task::spawn_blocking(move || {
                find_model(&settings, &keys, &provider, model, languages)
            })
            .await
            .context("look for the model")?
        }
    };
    let model = find("current_stt_provider", "current_stt_model").await?;
    let fallback = find("stt_fallback_provider", "stt_fallback_model").await;
    let fallback = fallback.ok().filter(|fallback| {
        fallback.model != model.model || fallback.provider.to_string() != model.provider.to_string()
    });

    let dictionary = dictionary(&settings);
    let strength = settings.text("personalization_dictionary_strength");
    let (people, speakers) = people(db, note).await?;
    // The newest terms are the likeliest to come up, so they go first when a
    // provider cuts the list.
    let terms = dictionary
        .iter()
        .rev()
        .filter(|_| strength != "off")
        .map(|entry| entry.term.clone());
    let mut keywords = distinct(people.into_iter().chain(terms));
    keywords.truncate(MOST_KEYWORDS);
    let spells = settings.is_on("personalization_dictionary_meetings");
    Ok(Speech {
        model,
        fallback,
        keywords,
        keyword_boost: chosen(&strength),
        speakers,
        noise_cleanup: settings.is_on("meeting_noise_cleanup"),
        vocabulary: if spells { dictionary } else { Vec::new() },
        fuzzy: chosen(&settings.text("personalization_dictionary_fuzzy")),
    })
}

/// The choice that a setting names, or the default one.
fn chosen<T: Default + serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_value(name.into()).unwrap_or_default()
}

fn find_model(
    settings: &Settings,
    keys: &Keys,
    provider: &str,
    model: String,
    languages: Vec<Language>,
) -> Result<SpeechModel, SpeechError> {
    if provider.is_empty() || model.is_empty() {
        return Err(SpeechError::NotSetUp);
    }
    let Some(kind) = kind_of(provider) else {
        return Err(SpeechError::NotHere(model));
    };
    let on_device = matches!(kind, BatchProvider::Soniqo | BatchProvider::AppleSpeech);
    let (address, key) = if on_device {
        (String::new(), String::new())
    } else {
        reach(settings, keys, provider)?
    };
    let name = match &kind {
        BatchProvider::AppleSpeech => "apple-speech".to_owned(),
        kind => kind.to_string(),
    };
    if !is_supported_languages_batch(&name, Some(&model), &languages).unwrap_or(true) {
        return Err(SpeechError::Languages(model));
    }
    let finds_language = on_device || LANGUAGE_FINDERS.contains(&provider);
    let leave_it = finds_language && settings.is_on("spoken_language_auto");
    Ok(SpeechModel {
        provider: kind,
        model,
        address,
        key,
        languages: if leave_it { Vec::new() } else { languages },
    })
}

/// How the provider is spoken to, or nothing when its models can't transcribe a
/// recording from here. The ones that need the current app's own server can't.
fn kind_of(provider: &str) -> Option<BatchProvider> {
    match provider {
        "amazon_bedrock" => Some(BatchProvider::OpenAI),
        "litellm" => Some(BatchProvider::OpenAICompatible),
        "custom" | "cloudflare_workers_ai" => Some(BatchProvider::Deepgram),
        "soniqo" if cfg!(all(target_os = "macos", target_arch = "aarch64")) => {
            Some(BatchProvider::Soniqo)
        }
        "apple_speech" if cfg!(target_os = "macos") => Some(BatchProvider::AppleSpeech),
        provider => provider
            .parse()
            .ok()
            .filter(|kind: &BatchProvider| kind.to_adapter_kind().is_some()),
    }
}

/// The address and the key of a provider.
fn reach(
    settings: &Settings,
    keys: &Keys,
    provider: &str,
) -> Result<(String, String), SpeechError> {
    let saved = settings
        .row(&format!("ai_provider:stt:{provider}"))
        .or_else(|| settings.old_file()?.get("ai")?.get("stt")?.get(provider));
    let field = |name: &str| {
        let value = saved.and_then(|saved| saved.get(name)?.as_str());
        value.map(str::trim).filter(|value| !value.is_empty())
    };
    let own = ADDRESSES.iter().find(|(name, _)| *name == provider);
    let address = field("base_url")
        .or(own.map(|(_, address)| *address))
        .ok_or(SpeechError::NotSetUp)?;
    let key = match keys(&format!("stt:{provider}"))? {
        Some(key) => key.trim().to_owned(),
        // Older versions kept it beside the address.
        None => field("api_key").unwrap_or_default().to_owned(),
    };
    if key.is_empty() && !KEYLESS.contains(&provider) {
        return Err(SpeechError::NotSetUp);
    }
    let mut address = address.to_owned();
    if provider == "amazon_bedrock" {
        let mut url = url::Url::parse(&address).context("read the address of the provider")?;
        url.query_pairs_mut().append_pair("provider", provider);
        address = url.into();
    }
    Ok((address, key))
}

/// The main language and the spoken ones, each once.
fn languages(settings: &Settings) -> Vec<Language> {
    let mut seen = HashSet::new();
    let spoken = settings.list("spoken_languages").into_iter();
    std::iter::once(Value::from(settings.text("ai_language")))
        .chain(spoken)
        .filter_map(|code| code.as_str()?.parse::<Language>().ok())
        .filter(|language| seen.insert(language.iso639_code().to_owned()))
        .collect()
}

/// The names of the people in the meeting and of where they work, and how many
/// they are with the person, when others were added.
async fn people(db: &Db, note: &str) -> anyhow::Result<(Vec<String>, Option<u32>)> {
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
    }
    voices.retain(|id| !id.is_empty());
    names.append(&mut places);
    let count = u32::try_from(voices.len()).ok().filter(|count| *count > 1);
    Ok((names, count))
}

/// The terms with how they are misheard.
fn dictionary(settings: &Settings) -> Vec<VocabularyEntry> {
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
    fn the_model_is_the_one_chosen_in_the_current_app() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            let load = |keys| {
                let (db, note) = (db.clone(), note.clone());
                async move { load_speech(&db, &keys, &note).await }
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
            assert_eq!(speech.keywords, ["Ana Lima", "Librelog"]);
            assert_eq!(speech.keyword_boost, KeywordBoost::Strong);
            assert_eq!(speech.fuzzy, FuzzySensitivity::Low);
            assert_eq!(speech.vocabulary[0].sounds_like, ["livre log"]);

            choose(&db, &[("current_stt_provider", json!("gguf"))]).await;
            assert!(matches!(
                load(no_keys()).await,
                Err(SpeechError::NotHere(model)) if model == "nova-3"
            ));
        });
    }
}
