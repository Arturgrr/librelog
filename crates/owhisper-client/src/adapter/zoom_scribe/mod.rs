//! Zoom Scribe (Zoom AI Services): "Fast" transcription for recorded audio
//! and the live WebSocket mode. Ported from Anarlog (MIT).

mod batch;
mod live;

use std::sync::{Arc, Mutex};

use anlg_language::Language;
use owhisper_interface::ListenParams;
use serde_json::{Value, json};

use super::{LanguageQuality, LanguageSupport, parsing::parse_speaker_id};
use crate::error::Error;

const DEFAULT_BASE: &str = "https://api.zoom.us/v2/aiservices/scribe";
const DEFAULT_MODEL: &str = "zoom-scribe-multilingual";
const LOCALES: &[(&str, &str)] = &[
    ("en", "en-US"),
    ("ar", "ar-SA"),
    ("zh", "zh-CN"),
    ("fr", "fr-FR"),
    ("de", "de-DE"),
    ("it", "it-IT"),
    ("ja", "ja-JP"),
    ("ko", "ko-KR"),
    ("pt", "pt-BR"),
    ("es", "es-ES"),
];

#[derive(Default)]
struct Session {
    model: String,
    closing: bool,
    samples: u64,
    item_starts: std::collections::HashMap<String, f64>,
    start: f64,
    end: f64,
}

#[derive(Clone, Default)]
pub struct ZoomScribeAdapter {
    session: Arc<Mutex<Session>>,
}

impl ZoomScribeAdapter {
    const MAX_REQUEST_BYTES: usize = 2_000_000;
    /// Base64 grows audio by 4/3, and the whole JSON body must stay under
    /// Zoom's 2 MB request cap.
    pub(crate) const MAX_AUDIO_BYTES: usize = Self::MAX_REQUEST_BYTES / 4 * 3;

    pub fn is_scribe_url(base_url: &str) -> bool {
        url::Url::parse(base_url).ok().is_some_and(|url| {
            url.host_str() == Some("api.zoom.us")
                && (url.path() == "/v2/aiservices/scribe"
                    || url.path().starts_with("/v2/aiservices/scribe/"))
        })
    }

    fn require_key(key: &str) -> Result<(), Error> {
        if key.trim().is_empty() {
            return Err(Error::provider_configuration(
                "zoom_scribe",
                "Set a Zoom AI Services API key before transcribing.",
            ));
        }
        Ok(())
    }

    pub fn language_support(languages: &[Language], model: Option<&str>) -> LanguageSupport {
        let model = resolve_model(model);
        let supported = if model == DEFAULT_MODEL {
            languages.iter().all(|language| locale(language).is_some())
        } else {
            supported_model(model)
                && languages.len() <= 1
                && languages.iter().all(|lang| {
                    locale(lang).is_some()
                        && (model.strip_prefix("zoom-scribe-") == Some(lang.iso639_code())
                            || (model == "zoom-scribe-en-pro" && lang.iso639_code() == "en"))
                })
        };
        if supported {
            LanguageSupport::Supported {
                quality: LanguageQuality::NoData,
            }
        } else {
            LanguageSupport::NotSupported
        }
    }
}

fn resolve_model(model: Option<&str>) -> &str {
    model
        .filter(|model| !model.is_empty() && !crate::providers::is_meta_model(model))
        .unwrap_or(DEFAULT_MODEL)
}

fn supported_model(model: &str) -> bool {
    model == DEFAULT_MODEL
        || model == "zoom-scribe-en-pro"
        || LOCALES.iter().any(|(language, _)| {
            *language != "ko" && model.strip_prefix("zoom-scribe-") == Some(*language)
        })
}

fn locale(language: &Language) -> Option<String> {
    if language.iso639_code() == "zh" && language.region() == Some("HK") {
        return None;
    }
    let (_, default) = LOCALES
        .iter()
        .find(|(code, _)| *code == language.iso639_code())?;
    if language.region().is_none() {
        return Some((*default).into());
    }
    let bcp47 = language.bcp47_code();
    LOCALES
        .iter()
        .map(|(_, locale)| *locale)
        .chain(["ar-AE", "pt-PT"])
        .find(|locale| locale.eq_ignore_ascii_case(&bcp47))
        .or(Some(*default))
        .map(str::to_owned)
}

fn config(params: &ListenParams, live: bool) -> Result<Value, Error> {
    let model = resolve_model(params.model.as_deref());
    if model != DEFAULT_MODEL
        && !ZoomScribeAdapter::language_support(&params.languages, Some(model)).is_supported()
    {
        return Err(Error::provider_configuration(
            "zoom_scribe",
            "the selected model does not support these languages",
        ));
    }
    let mut config = json!({
        "model": model,
        "diarization": params.num_speakers != Some(1),
    });
    if live {
        config["interim_results"] = json!(true);
    } else {
        config["word_time_offsets"] = json!(true);
        config["channel_separation"] = json!(params.channels == 2);
    }
    if model == DEFAULT_MODEL {
        config["language_detection"] = json!({"mode": "continuous"});
    } else {
        config["language"] = json!(params.languages.first().and_then(locale).unwrap_or_else(
            || {
                LOCALES
                    .iter()
                    .find(|(code, _)| model.strip_prefix("zoom-scribe-") == Some(*code))
                    .map(|(_, locale)| *locale)
                    .unwrap_or("en-US")
                    .into()
            }
        ));
    }
    // The meeting title, participants and Dictionary arrive as keywords;
    // Zoom takes them as vocabulary phrases of at most 50 characters.
    let phrases: Vec<_> = params
        .keywords
        .iter()
        .map(|word| word.trim())
        .filter(|word| !word.is_empty() && word.chars().count() <= 50)
        .take(100)
        .collect();
    if !phrases.is_empty() {
        config["vocabulary"] = json!({"phrases": phrases});
    }
    Ok(config)
}

fn endpoint(base: &str, operation: &str) -> Result<url::Url, Error> {
    let mut url = url::Url::parse(if base.is_empty() { DEFAULT_BASE } else { base })
        .map_err(|_| Error::provider_configuration("zoom_scribe", "invalid base URL"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::provider_configuration(
            "zoom_scribe",
            "invalid base URL",
        ));
    }
    let path = url.path().trim_end_matches('/');
    let path = path
        .strip_suffix("/live")
        .or_else(|| path.strip_suffix("/transcribe"))
        .unwrap_or(path);
    url.set_path(&format!("{path}/{operation}"));
    let query: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| key != "provider")
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    url.set_query(None);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    url.set_fragment(None);
    Ok(url)
}

fn speaker(value: &Value) -> Option<usize> {
    value.as_str().and_then(parse_speaker_id)
}

fn tracking_id() -> String {
    format!("librelog_{}", uuid::Uuid::new_v4())
}

/// Zoom's Chinese model spaces every character apart; join them back while
/// keeping spaces next to Latin text.
fn clean_text(text: &str, model: &str) -> String {
    if model != "zoom-scribe-zh" {
        return text.to_string();
    }
    fn chinese(c: char) -> bool {
        matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
            || "，。！？；：、（）《》“”‘’".contains(c)
    }
    let mut output = String::new();
    let mut pending = String::new();
    let mut previous = None;
    for c in text.trim().chars() {
        if matches!(c, ' ' | '\t') {
            pending.push(c);
            continue;
        }
        if !(previous.is_some_and(chinese) && chinese(c)) {
            output.push_str(&pending);
        }
        pending.clear();
        output.push(c);
        previous = Some(c);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_locales_and_rejects_incompatible_languages() {
        let params = |languages: &[&str], model: &str| ListenParams {
            languages: languages.iter().map(|code| code.parse().unwrap()).collect(),
            model: Some(model.into()),
            ..Default::default()
        };
        let en = config(&params(&["en"], "zoom-scribe-en-pro"), false).unwrap();
        assert_eq!(en["language"], "en-US");
        assert!(en.get("language_detection").is_none());
        assert_eq!(
            config(&params(&["en-GB"], "zoom-scribe-en"), false).unwrap()["language"],
            "en-US"
        );
        let multi = config(&params(&["de-DE", "ko"], "zoom-scribe-multilingual"), false).unwrap();
        assert_eq!(multi["language_detection"], json!({"mode": "continuous"}));
        assert!(config(&params(&["zh"], "zoom-scribe-en"), false).is_err());
        assert!(config(&params(&["ko"], "zoom-scribe-ko"), false).is_err());
    }

    #[test]
    fn routes_official_and_custom_endpoints_without_routing_params() {
        assert!(ZoomScribeAdapter::is_scribe_url(DEFAULT_BASE));
        assert!(!ZoomScribeAdapter::is_scribe_url(
            "https://api.zoom.us/v2/meetings"
        ));
        let url = endpoint(
            "http://127.0.0.1:8000/v2/aiservices/scribe?provider=zoom_scribe",
            "transcribe",
        )
        .unwrap();
        assert_eq!(url.path(), "/v2/aiservices/scribe/transcribe");
        assert!(url.query().is_none());
        assert!(endpoint("https://user@api.zoom.us/v2/aiservices/scribe", "x").is_err());
    }

    #[test]
    fn live_captions_replace_each_other_and_finals_keep_their_time_and_speaker() {
        use crate::adapter::RealtimeSttAdapter;
        use owhisper_interface::stream::StreamResponse;

        let adapter = ZoomScribeAdapter::default();
        let read = |event: Value| {
            let responses = adapter.parse_response(&event.to_string());
            let [
                StreamResponse::TranscriptResponse {
                    channel,
                    is_final,
                    from_finalize,
                    start,
                    ..
                },
            ] = &responses[..]
            else {
                panic!("expected one transcript, got {responses:?}");
            };
            let alternative = &channel.alternatives[0];
            (
                alternative.transcript.clone(),
                *is_final,
                *from_finalize,
                *start,
                alternative.words.first().and_then(|word| word.speaker),
            )
        };
        adapter.parse_response(
            r#"{"type":"input_audio_buffer.speech_started","item_id":"a","audio_start_ms":1200}"#,
        );
        assert_eq!(
            read(json!({"type": "transcription.delta", "item_id": "a", "delta": "Hello wor"})),
            ("Hello wor".into(), false, false, 1.2, None)
        );
        assert_eq!(
            read(json!({
                "type": "transcription.completed", "item_id": "a", "transcript": "Hello world.",
                "audio_start_ms": 1200, "audio_end_ms": 2800, "speaker": "Speaker 2",
            })),
            ("Hello world.".into(), true, false, 1.2, Some(2))
        );
        // Zoom closing the session early is an error; after a stop it is the end.
        assert!(matches!(
            adapter.parse_response(r#"{"type":"session.closed"}"#)[..],
            [StreamResponse::ErrorResponse { .. }]
        ));
        adapter.finalize_message();
        assert!(read(json!({"type": "session.closed"})).2);
    }

    #[test]
    fn chinese_cleaning_preserves_other_models_and_newlines() {
        let text = "你 好 ， 世 界 hello world\n新 的 一 行 [Speaker 1]";
        assert_eq!(
            clean_text(text, "zoom-scribe-zh"),
            "你好，世界 hello world\n新的一行 [Speaker 1]"
        );
        assert_eq!(clean_text(text, "zoom-scribe-multilingual"), text);
    }
}
