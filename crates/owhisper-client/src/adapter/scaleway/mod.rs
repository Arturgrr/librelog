use std::path::Path;

use owhisper_interface::ListenParams;

use crate::adapter::openai_compatible_batch::{OpenAICompatibleBatchConfig, transcribe};
use crate::adapter::{
    BatchFuture, BatchSttAdapter, ClientWithMiddleware, LanguageQuality, LanguageSupport,
};

/// Scaleway Generative APIs serve Whisper behind an OpenAI-compatible
/// `/audio/transcriptions` route. Project-scoped endpoints
/// (`https://api.scaleway.ai/<project-id>/v1`) work as the base URL too.
#[derive(Clone, Default)]
pub struct ScalewayAdapter;

impl ScalewayAdapter {
    pub const API_BASE: &'static str = "https://api.scaleway.ai/v1";

    pub fn language_support_batch(_languages: &[anlg_language::Language]) -> LanguageSupport {
        LanguageSupport::Supported {
            quality: LanguageQuality::NoData,
        }
    }
}

impl BatchSttAdapter for ScalewayAdapter {
    fn provider_name(&self) -> &'static str {
        "scaleway"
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
        Box::pin(async move {
            transcribe(
                client,
                api_base,
                api_key,
                params,
                &path,
                OpenAICompatibleBatchConfig {
                    provider: "scaleway",
                    default_api_base: Self::API_BASE,
                    default_model: "whisper-large-v3",
                    transcription_path: "audio/transcriptions",
                    // Segment timings keep long recordings placeable; Scaleway
                    // does not return word timestamps.
                    response_format: Some("verbose_json"),
                    timestamp_field: None,
                    include_language: true,
                    prompt_keywords: true,
                },
            )
            .await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn sends_language_and_glossary_and_reads_segments() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/audio/transcriptions"))
            .and(header("authorization", "Bearer test-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "text": " Hello Paris. Fine.",
                "segments": [
                    { "start": 0.0, "end": 2.5, "text": " Hello Paris." },
                    { "start": 2.5, "end": 4.0, "text": " Fine." }
                ],
                "words": null
            })))
            .mount(&server)
            .await;
        let params = ListenParams {
            languages: vec![anlg_language::ISO639::Fr.into()],
            keywords: vec!["Librelog".to_string(), "Scaleway".to_string()],
            ..Default::default()
        };

        let response = ScalewayAdapter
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
        assert!(body.contains("whisper-large-v3"));
        assert!(body.contains("verbose_json"));
        assert!(body.contains("name=\"language\"\r\n\r\nfr"));
        assert!(body.contains("Librelog, Scaleway"));
        let alternative = &response.results.channels[0].alternatives[0];
        assert!(alternative.transcript.contains("Hello Paris."));
        assert_eq!(alternative.words.first().map(|word| word.end), Some(2.5));
    }
}
