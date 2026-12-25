//! Speechify's Homer, a dictation model reached over one WebSocket.
//! https://docs.speechify.ai/build/guides/dictation/messages

use std::sync::{Arc, Mutex};

use anlg_ws_client::client::Message;
use owhisper_interface::{ListenParams, stream::StreamResponse};
use serde_json::{Value, json};

use super::{LanguageQuality, LanguageSupport, RealtimeSttAdapter, host_matches, segment};

pub(crate) const DEFAULT_MODEL: &str = "homer-1.0";
const DEFAULT_API_BASE: &str = "https://api.speechify.ai";
const PATH: &str = "/v1/audio/dictation/ws";
const RATE: u32 = 16_000;
/// The service refuses a context with more terms.
const MAX_TERMS: usize = 200;

#[derive(Clone, Default)]
pub struct SpeechifyAdapter {
    state: Arc<Mutex<segment::SegmentState>>,
}

impl SpeechifyAdapter {
    pub(crate) fn is_speechify_url(base_url: &str) -> bool {
        host_matches(base_url, |host| host == "api.speechify.ai")
    }

    pub fn language_support(languages: &[anlg_language::Language]) -> LanguageSupport {
        if languages.iter().all(|lang| lang.iso639().code() == "en") {
            LanguageSupport::Supported {
                quality: LanguageQuality::NoData,
            }
        } else {
            LanguageSupport::NotSupported
        }
    }
}

impl RealtimeSttAdapter for SpeechifyAdapter {
    fn fork_session(&self) -> Self {
        Self::default()
    }

    fn provider_name(&self) -> &'static str {
        "speechify"
    }

    fn required_sample_rate(&self) -> Option<u32> {
        Some(RATE)
    }

    fn is_supported_languages(
        &self,
        languages: &[anlg_language::Language],
        _: Option<&str>,
    ) -> bool {
        Self::language_support(languages).is_supported()
    }

    fn supports_native_multichannel(&self) -> bool {
        false
    }

    fn build_ws_url(&self, base: &str, params: &ListenParams, _: u8) -> url::Url {
        let mut url = segment::ws_url(base, DEFAULT_API_BASE, PATH);
        let model = params.model.as_deref().filter(|model| !model.is_empty());
        url.query_pairs_mut()
            .append_pair("input_format", "pcm_16000")
            .append_pair("model", model.unwrap_or(DEFAULT_MODEL));
        url
    }

    fn build_auth_header(&self, key: Option<&str>) -> Option<(&'static str, String)> {
        key.map(|key| ("Authorization", format!("Bearer {key}")))
    }

    fn keep_alive_message(&self) -> Option<Message> {
        None
    }

    fn initial_message(&self, _: Option<&str>, params: &ListenParams, _: u8) -> Option<Message> {
        let terms: Vec<_> = params.keywords.iter().take(MAX_TERMS).collect();
        (!terms.is_empty()).then(|| {
            segment::message(json!({"type": "input.context", "context": {"dictionary": terms}}))
        })
    }

    fn audio_to_message(&self, audio: bytes::Bytes) -> Message {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audio(audio.len(), RATE);
        Message::Binary(audio)
    }

    fn finalize_message(&self) -> Message {
        segment::message(json!({"type": "input.close"}))
    }

    fn parse_response(&self, raw: &str) -> Vec<StreamResponse> {
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            return vec![];
        };
        let sent = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .end(RATE);
        let text = value["text"].as_str().unwrap_or_default();
        match value["type"].as_str().unwrap_or_default() {
            // Each one holds every word so far.
            "dictation.partial" => vec![segment::response(text, 0.0, sent, false, None)],
            "dictation.done" => {
                let end = value["audio_duration_ms"]
                    .as_f64()
                    .map_or(sent, |ms| ms / 1000.0);
                let mut response = segment::response(text, 0.0, end, true, None);
                if let StreamResponse::TranscriptResponse { from_finalize, .. } = &mut response {
                    *from_finalize = true;
                }
                vec![response]
            }
            "dictation.error" => vec![segment::error("speechify", &value["error"])],
            _ => vec![],
        }
    }
}

#[cfg(feature = "local")]
mod batch {
    use std::path::Path;

    use futures_util::StreamExt;
    use owhisper_interface::{
        MixedMessage,
        batch::{Alternatives, Channel, Response, Results},
    };

    use super::*;
    use crate::{
        adapter::{BatchFuture, BatchSttAdapter, ClientWithMiddleware},
        error::Error,
    };

    /// 100 ms of audio.
    const CHUNK_BYTES: usize = 3200;
    /// The longest wait for the service to say something.
    const SILENCE: std::time::Duration = std::time::Duration::from_secs(60);

    impl BatchSttAdapter for SpeechifyAdapter {
        fn provider_name(&self) -> &'static str {
            "speechify"
        }

        fn is_supported_languages(
            &self,
            languages: &[anlg_language::Language],
            _: Option<&str>,
        ) -> bool {
            Self::language_support(languages).is_supported()
        }

        /// There is no route for files, so the file goes through a session of
        /// its own, faster than it plays.
        fn transcribe_file<'a, P: AsRef<Path> + Send + 'a>(
            &'a self,
            _: &'a ClientWithMiddleware,
            base: &'a str,
            key: &'a str,
            params: &'a ListenParams,
            path: P,
        ) -> BatchFuture<'a> {
            let path = path.as_ref().to_owned();
            Box::pin(async move {
                let audio = tokio::task::spawn_blocking(move || pcm(&path)).await??;
                let client = crate::ListenClient::builder()
                    .adapter::<Self>()
                    .api_base(base)
                    .api_key(key)
                    .params(ListenParams {
                        channels: 1,
                        sample_rate: RATE,
                        ..params.clone()
                    })
                    .build_single()
                    .await?;
                let (sent, all_sent) = tokio::sync::oneshot::channel();
                let mut left = audio;
                let mut sent = Some(sent);
                let chunks = futures_util::stream::poll_fn(move |_| {
                    let chunk = left.split_to(left.len().min(CHUNK_BYTES));
                    std::task::Poll::Ready(if chunk.is_empty() {
                        if let Some(sent) = sent.take() {
                            let _ = sent.send(());
                        }
                        None
                    } else {
                        Some(MixedMessage::Audio(chunk))
                    })
                });
                let (responses, handle) =
                    client.from_realtime_audio(chunks).await.map_err(socket)?;
                tokio::pin!(responses);
                tokio::pin!(all_sent);
                let mut closing = false;
                loop {
                    let response = tokio::select! {
                        _ = &mut all_sent, if !closing => {
                            closing = true;
                            crate::FinalizeHandle::finalize(&handle).await;
                            continue;
                        }
                        response = tokio::time::timeout(SILENCE, responses.next()) => response,
                    };
                    let response = response
                        .map_err(|_| failed("Speechify stopped answering."))?
                        .ok_or_else(|| failed("Speechify ended the session early."))?
                        .map_err(socket)?;
                    match response {
                        StreamResponse::ErrorResponse { error_message, .. } => {
                            return Err(failed(&error_message));
                        }
                        StreamResponse::TranscriptResponse {
                            from_finalize: true,
                            channel,
                            ..
                        } => {
                            // A session the service ended by itself holds only part.
                            if !closing {
                                return Err(failed("Speechify ended the session early."));
                            }
                            let transcript = channel
                                .alternatives
                                .into_iter()
                                .next()
                                .map(|alternative| alternative.transcript)
                                .unwrap_or_default();
                            return Ok(Response {
                                metadata: json!({}),
                                results: Results {
                                    channels: vec![Channel {
                                        alternatives: vec![Alternatives {
                                            transcript,
                                            confidence: 1.0,
                                            words: vec![],
                                        }],
                                    }],
                                },
                            });
                        }
                        _ => {}
                    }
                }
            })
        }
    }

    fn socket(error: anlg_ws_client::Error) -> Error {
        Error::WebSocket(error.to_string())
    }

    fn failed(message: &str) -> Error {
        Error::provider_failure(message.to_owned(), true)
    }

    fn pcm(path: &Path) -> Result<bytes::Bytes, Error> {
        use anlg_audio_utils::Source;
        let audio = |error: anlg_audio_utils::Error| Error::AudioProcessing(error.to_string());
        let source = anlg_audio_utils::source_from_path(path).map_err(audio)?;
        let channels = usize::from(u16::from(source.channels()));
        let samples = anlg_audio_utils::resample_audio(source, RATE).map_err(audio)?;
        let mono: Vec<f32> = anlg_audio_utils::mono_frames(samples.into_iter(), channels).collect();
        Ok(anlg_audio_utils::f32_to_i16_samples(&mono)
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_the_dictionary_and_reads_the_finished_text() {
        let adapter = SpeechifyAdapter::default();
        let params = ListenParams {
            keywords: vec!["Kestrel".into()],
            ..Default::default()
        };
        assert_eq!(
            adapter.build_ws_url("", &params, 1).as_str(),
            "wss://api.speechify.ai/v1/audio/dictation/ws?input_format=pcm_16000&model=homer-1.0"
        );
        let context: Value = serde_json::from_str(
            &adapter
                .initial_message(None, &params, 1)
                .unwrap()
                .into_text()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            context,
            json!({"type": "input.context", "context": {"dictionary": ["Kestrel"]}})
        );
        adapter.audio_to_message(vec![0; 64_000].into());
        for (raw, wanted, last) in [
            (
                r#"{"type":"dictation.partial","text":"hello kes","chunks":[]}"#,
                "hello kes",
                false,
            ),
            (
                r#"{"type":"dictation.done","reason":"closed","text":"Hello, Kestrel.","transcript":"hello kestrel","audio_duration_ms":2000}"#,
                "Hello, Kestrel.",
                true,
            ),
        ] {
            let responses = adapter.parse_response(raw);
            let StreamResponse::TranscriptResponse {
                from_finalize,
                duration,
                channel,
                ..
            } = &responses[0]
            else {
                panic!("expected text");
            };
            assert_eq!(channel.alternatives[0].transcript, wanted);
            assert_eq!((*from_finalize, *duration), (last, 2.0));
        }
        assert!(matches!(
            &adapter.parse_response(
                r#"{"type":"dictation.error","error":{"code":"validation_failed","message":"Unknown field"}}"#
            )[0],
            StreamResponse::ErrorResponse { error_message, .. } if error_message == "Unknown field"
        ));
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn streams_a_whole_file_and_waits_for_the_finished_text() {
        use crate::adapter::BatchSttAdapter;
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message as WsMessage;

        let file = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
        let mut writer = hound::WavWriter::create(
            file.path(),
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..RATE {
            writer.write_sample(123_i16).unwrap();
        }
        writer.finalize().unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut heard = 0;
            loop {
                match ws.next().await.unwrap().unwrap() {
                    WsMessage::Binary(audio) => heard += audio.len(),
                    WsMessage::Text(text) if text.contains("input.close") => break,
                    _ => {}
                }
            }
            ws.send(WsMessage::Text(
                r#"{"type":"dictation.done","reason":"closed","text":"All of it.","audio_duration_ms":1000}"#
                    .into(),
            ))
            .await
            .unwrap();
            heard
        });
        let http = reqwest_middleware::ClientBuilder::new(reqwest::Client::new()).build();
        let base = format!("http://{address}");
        let response = SpeechifyAdapter::default()
            .transcribe_file(&http, &base, "key", &ListenParams::default(), file.path())
            .await
            .unwrap();
        assert_eq!(
            response.results.channels[0].alternatives[0].transcript,
            "All of it."
        );
        assert_eq!(server.await.unwrap(), 32_000);
    }
}
