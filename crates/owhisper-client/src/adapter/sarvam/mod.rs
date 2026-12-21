//! Sarvam AI speech-to-text (Saaras / Saarika), strongest on Indian languages.
//! The synchronous REST route takes up to 30 seconds of audio per request, so
//! longer recordings are split upstream (see `AdapterKind::batch_upload_limit`).

use std::path::Path;

use owhisper_interface::ListenParams;
use owhisper_interface::batch::{Alternatives, Channel, Response, Results, Word};
use reqwest::multipart::Form;

use crate::adapter::http::{ensure_success, streaming_file_part};
use crate::adapter::{
    BatchFuture, BatchSttAdapter, ClientWithMiddleware, LanguageQuality, LanguageSupport,
    append_path_if_missing,
};
use crate::error::Error;

pub const DEFAULT_MODEL: &str = "saaras:v3";
const DEFAULT_API_BASE: &str = "https://api.sarvam.ai";
/// ISO 639-1 codes Sarvam documents, sent as `<code>-IN`. Odia is `od` there.
const LANGUAGES: &[(&str, &str)] = &[
    ("hi", "hi-IN"),
    ("bn", "bn-IN"),
    ("kn", "kn-IN"),
    ("ml", "ml-IN"),
    ("mr", "mr-IN"),
    ("or", "od-IN"),
    ("pa", "pa-IN"),
    ("ta", "ta-IN"),
    ("te", "te-IN"),
    ("gu", "gu-IN"),
    ("en", "en-IN"),
];

#[derive(Clone, Default)]
pub struct SarvamAdapter;

impl SarvamAdapter {
    pub fn language_support_batch(languages: &[anlg_language::Language]) -> LanguageSupport {
        if languages
            .iter()
            .all(|language| language_code(language).is_some())
        {
            LanguageSupport::Supported {
                quality: LanguageQuality::NoData,
            }
        } else {
            LanguageSupport::NotSupported
        }
    }
}

fn language_code(language: &anlg_language::Language) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|(code, _)| *code == language.iso639_code())
        .map(|(_, sarvam)| *sarvam)
}

impl BatchSttAdapter for SarvamAdapter {
    fn provider_name(&self) -> &'static str {
        "sarvam"
    }

    fn is_supported_languages(
        &self,
        languages: &[anlg_language::Language],
        _model: Option<&str>,
    ) -> bool {
        Self::language_support_batch(languages).is_supported()
    }

    fn transcribe_file<'a, P: AsRef<Path> + Send + 'a>(
        &'a self,
        client: &'a ClientWithMiddleware,
        api_base: &'a str,
        api_key: &'a str,
        params: &'a ListenParams,
        file_path: P,
    ) -> BatchFuture<'a> {
        let path = file_path.as_ref().to_path_buf();
        Box::pin(async move { transcribe(client, api_base, api_key, params, &path).await })
    }
}

async fn transcribe(
    client: &ClientWithMiddleware,
    api_base: &str,
    api_key: &str,
    params: &ListenParams,
    path: &Path,
) -> Result<Response, Error> {
    let model = crate::adapter::openai_compatible_batch::resolve_model(params, DEFAULT_MODEL);
    // Sarvam detects the language itself with "unknown"; a meeting that may
    // mix languages should not be forced into the first one.
    let language = match params.languages.as_slice() {
        [language] => language_code(language).unwrap_or("unknown"),
        _ => "unknown",
    };
    let mut form = Form::new()
        .text("model", model.to_string())
        .text("language_code", language)
        .text("with_timestamps", "true")
        .part("file", streaming_file_part(path).await?);
    if model.starts_with("saaras:v3") {
        form = form.text("mode", "transcribe");
    }

    let mut url: url::Url = if api_base.is_empty() {
        DEFAULT_API_BASE
            .parse()
            .expect("invalid_default_sarvam_api_base")
    } else {
        api_base.parse().map_err(|e: url::ParseError| {
            Error::AudioProcessing(format!("invalid api_base: {e}"))
        })?
    };
    append_path_if_missing(&mut url, "speech-to-text");

    let response = client
        .post(url.to_string())
        .header("api-subscription-key", api_key)
        .multipart(form)
        .send()
        .await?;
    let payload: SarvamResponse = ensure_success(response).await?.json().await?;
    Ok(convert(payload))
}

#[derive(serde::Deserialize)]
struct SarvamResponse {
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    timestamps: Option<SarvamTimestamps>,
    #[serde(default)]
    language_code: Option<String>,
    #[serde(default)]
    request_id: Option<String>,
}

/// Parallel arrays of chunks (usually phrases, not single words).
#[derive(serde::Deserialize)]
struct SarvamTimestamps {
    #[serde(default)]
    words: Vec<String>,
    #[serde(default)]
    start_time_seconds: Vec<f64>,
    #[serde(default)]
    end_time_seconds: Vec<f64>,
}

fn convert(payload: SarvamResponse) -> Response {
    let words = payload
        .timestamps
        .map(|timestamps| {
            timestamps
                .words
                .into_iter()
                .zip(timestamps.start_time_seconds)
                .zip(timestamps.end_time_seconds)
                .filter(|((text, _), _)| !text.trim().is_empty())
                .map(|((text, start), end)| Word {
                    word: text.trim().to_string(),
                    punctuated_word: Some(text.trim().to_string()),
                    start,
                    end,
                    confidence: 1.0,
                    channel: 0,
                    speaker: None,
                })
                .collect()
        })
        .unwrap_or_default();

    Response {
        metadata: serde_json::json!({
            "provider": "sarvam",
            "language": payload.language_code,
            "request_id": payload.request_id,
        }),
        results: Results {
            channels: vec![Channel {
                alternatives: vec![Alternatives {
                    transcript: payload.transcript.trim().to_string(),
                    confidence: 1.0,
                    words,
                }],
            }],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn supports_only_documented_indian_languages() {
        let support = |codes: &[anlg_language::ISO639]| {
            let languages: Vec<anlg_language::Language> =
                codes.iter().map(|code| (*code).into()).collect();
            SarvamAdapter::language_support_batch(&languages).is_supported()
        };
        use anlg_language::ISO639::*;
        assert!(support(&[Hi, En]));
        assert!(support(&[Or]));
        assert!(!support(&[Fr]));
    }

    #[tokio::test]
    async fn sends_subscription_key_and_language_and_reads_chunks() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/speech-to-text"))
            .and(header("api-subscription-key", "test-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "request_id": "req-1",
                "transcript": "नमस्ते दुनिया",
                "timestamps": {
                    "words": ["नमस्ते", "दुनिया"],
                    "start_time_seconds": [0.0, 0.8],
                    "end_time_seconds": [0.8, 1.5]
                },
                "language_code": "hi-IN"
            })))
            .mount(&server)
            .await;
        let params = ListenParams {
            languages: vec![anlg_language::ISO639::Hi.into()],
            ..Default::default()
        };

        let response = SarvamAdapter
            .transcribe_file(
                &crate::http_client::create_client(),
                &server.uri(),
                "test-key",
                &params,
                anlg_data::english_1::AUDIO_PATH,
            )
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        let body = String::from_utf8_lossy(&requests[0].body);
        assert!(body.contains("name=\"model\"\r\n\r\nsaaras:v3"));
        assert!(body.contains("name=\"mode\"\r\n\r\ntranscribe"));
        assert!(body.contains("name=\"language_code\"\r\n\r\nhi-IN"));
        let alternative = &response.results.channels[0].alternatives[0];
        assert_eq!(alternative.transcript, "नमस्ते दुनिया");
        assert_eq!(alternative.words.len(), 2);
        assert_eq!(alternative.words[1].end, 1.5);
        assert_eq!(response.metadata["language"], "hi-IN");
    }

    #[tokio::test]
    async fn auto_detects_mixed_languages_and_skips_mode_for_saarika() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "transcript": "hello",
                "timestamps": null
            })))
            .mount(&server)
            .await;
        let params = ListenParams {
            model: Some("saarika:v2.5".into()),
            languages: vec![
                anlg_language::ISO639::Hi.into(),
                anlg_language::ISO639::En.into(),
            ],
            ..Default::default()
        };

        let response = SarvamAdapter
            .transcribe_file(
                &crate::http_client::create_client(),
                &server.uri(),
                "test-key",
                &params,
                anlg_data::english_1::AUDIO_PATH,
            )
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        let body = String::from_utf8_lossy(&requests[0].body);
        assert!(body.contains("name=\"language_code\"\r\n\r\nunknown"));
        assert!(!body.contains("name=\"mode\""));
        assert!(
            response.results.channels[0].alternatives[0]
                .words
                .is_empty()
        );
    }
}
