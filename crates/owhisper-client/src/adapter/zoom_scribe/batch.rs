use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use owhisper_interface::{
    ListenParams,
    batch::{Alternatives, Channel, Response, Results, Word},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ZoomScribeAdapter, config, endpoint, speaker};
use crate::adapter::{BatchFuture, BatchSttAdapter, ClientWithMiddleware, http::ensure_success};
use crate::error::Error;

impl BatchSttAdapter for ZoomScribeAdapter {
    fn provider_name(&self) -> &'static str {
        "zoom_scribe"
    }

    fn is_supported_languages(
        &self,
        languages: &[anlg_language::Language],
        model: Option<&str>,
    ) -> bool {
        Self::language_support(languages, model).is_supported()
    }

    fn transcribe_file<'a, P: AsRef<Path> + Send + 'a>(
        &'a self,
        client: &'a ClientWithMiddleware,
        base: &'a str,
        key: &'a str,
        params: &'a ListenParams,
        file_path: P,
    ) -> BatchFuture<'a> {
        Box::pin(async move {
            Self::require_key(key)?;
            let config = config(params, false)?;
            if params.channels > 2 {
                return Err(Error::provider_configuration(
                    "zoom_scribe",
                    "Fast supports mono or stereo audio",
                ));
            }
            let audio = tokio::fs::read(file_path.as_ref())
                .await
                .map_err(|e| Error::AudioProcessing(e.to_string()))?;
            if audio.len() > Self::MAX_AUDIO_BYTES {
                return Err(request_too_large());
            }
            let mime = audio_mime(&audio).ok_or_else(|| {
                Error::AudioProcessing(
                    "Zoom Scribe requires WAV, MP3, M4A, MP4, or WebM audio".into(),
                )
            })?;
            let body = encoded_body(&audio, mime, config)?;
            let response = client
                .post(endpoint(base, "transcribe")?.to_string())
                .bearer_auth(key)
                .header("Content-Type", "application/json")
                .header("x-zm-trackingid", super::tracking_id())
                .body(body)
                .send()
                .await?;
            if response.status() == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
                return Err(Error::UnexpectedStatus {
                    status: response.status(),
                    body: "The audio is too large for a single Zoom Scribe request; compress it and retry."
                        .into(),
                });
            }
            let response: FastResponse = ensure_success(response).await?.json().await?;
            convert(response, params)
        })
    }
}

fn encoded_body(audio: &[u8], mime: &str, config: Value) -> Result<String, Error> {
    let body = json!({
        "file": format!("data:{mime};base64,{}", STANDARD.encode(audio)),
        "config": config,
        "outputs": {"text_polishing": {"enabled": false}},
    })
    .to_string();
    if body.len() > ZoomScribeAdapter::MAX_REQUEST_BYTES {
        return Err(request_too_large());
    }
    Ok(body)
}

fn request_too_large() -> Error {
    Error::provider_failure(
        format!(
            "Zoom Scribe accepts requests up to {} bytes.",
            ZoomScribeAdapter::MAX_REQUEST_BYTES
        ),
        false,
    )
}

fn audio_mime(audio: &[u8]) -> Option<&'static str> {
    if audio.starts_with(b"RIFF") && audio.get(8..12) == Some(b"WAVE") {
        Some("audio/wav")
    } else if audio.get(4..8) == Some(b"ftyp") {
        Some("audio/mp4")
    } else if audio.starts_with(b"\x1a\x45\xdf\xa3") {
        Some("audio/webm")
    } else if audio.starts_with(b"ID3")
        || (audio.len() >= 2 && audio[0] == 0xff && audio[1] & 0xe0 == 0xe0)
    {
        Some("audio/mpeg")
    } else {
        None
    }
}

#[derive(Deserialize)]
struct FastResponse {
    result: FastResult,
    request_id: Option<String>,
    duration_sec: Option<f64>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct FastResult {
    #[serde(default)]
    text_display: String,
    #[serde(default)]
    segments: Vec<FastSegment>,
}

#[derive(Deserialize)]
struct FastSegment {
    start: f64,
    end: f64,
    text: String,
    #[serde(default)]
    channel: usize,
    #[serde(default)]
    speaker: Value,
    #[serde(default)]
    words: Vec<FastWord>,
}

#[derive(Deserialize)]
struct FastWord {
    word: String,
    start: f64,
    end: f64,
}

fn convert(response: FastResponse, params: &ListenParams) -> Result<Response, Error> {
    let channels = usize::from(params.channels.max(1));
    let model = super::resolve_model(params.model.as_deref());
    let mut alternatives: Vec<_> = (0..channels)
        .map(|_| Alternatives {
            transcript: String::new(),
            confidence: 1.0,
            words: Vec::new(),
        })
        .collect();
    for segment in response.result.segments {
        let Some(alternative) = alternatives.get_mut(segment.channel) else {
            return Err(Error::provider_failure(
                "Zoom Scribe returned an invalid audio channel",
                false,
            ));
        };
        if !alternative.transcript.is_empty() {
            alternative.transcript.push(' ');
        }
        alternative.transcript.push_str(&segment.text);
        let speaker = speaker(&segment.speaker);
        let words = if segment.words.is_empty() && !segment.text.is_empty() {
            vec![FastWord {
                word: segment.text,
                start: segment.start,
                end: segment.end,
            }]
        } else {
            segment.words
        };
        alternative.words.extend(words.into_iter().map(|word| Word {
            punctuated_word: Some(word.word.clone()),
            word: word.word,
            start: word.start,
            end: word.end,
            confidence: 1.0,
            // Speakers diarized out of one mono mix must use the mixed-capture
            // channel, or the transcript collapses them into one label.
            channel: if channels == 1 && params.num_speakers != Some(1) {
                crate::adapter::MIXED_CAPTURE_CHANNEL
            } else {
                segment.channel as i32
            },
            speaker,
        }));
    }
    if !response.result.text_display.trim().is_empty()
        && alternatives
            .iter()
            .flat_map(|alternative| &alternative.words)
            .all(|word| word.word.trim().is_empty())
    {
        return Err(Error::provider_failure(
            "Zoom Scribe returned text without timed words",
            false,
        ));
    }
    if channels == 1 && !response.result.text_display.is_empty() {
        alternatives[0].transcript = response.result.text_display;
    }
    for alternative in &mut alternatives {
        alternative.transcript = super::clean_text(&alternative.transcript, model);
        for word in &mut alternative.words {
            word.word = super::clean_text(&word.word, model);
            if let Some(text) = &mut word.punctuated_word {
                *text = super::clean_text(text, model);
            }
        }
    }
    Ok(Response {
        metadata: json!({
            "provider": "zoom_scribe",
            "request_id": response.request_id,
            "duration": response.duration_sec,
            "model": model,
            "provider_model": response.model,
        }),
        results: Results {
            channels: alternatives
                .into_iter()
                .map(|alternative| Channel {
                    alternatives: vec![alternative],
                })
                .collect(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn wav_file(name: &str, len: u64) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("{name}-{}.wav", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"RIFF\x00\x00\x00\x00WAVE").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(len)
            .unwrap();
        path
    }

    #[tokio::test]
    async fn requires_a_key_before_any_request() {
        let server = MockServer::start().await;
        let file = wav_file("zoom-key", 12);
        let result = ZoomScribeAdapter::default()
            .transcribe_file(
                &crate::http_client::create_client(),
                &server.uri(),
                "  ",
                &ListenParams::default(),
                &file,
            )
            .await;
        assert!(matches!(result, Err(Error::ProviderConfiguration { .. })));
        assert!(server.received_requests().await.unwrap().is_empty());
        std::fs::remove_file(file).ok();
    }

    #[tokio::test]
    async fn preserves_stereo_channels_timestamps_speakers_and_vocabulary() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/scribe/transcribe"))
            .and(header("Authorization", "Bearer test-key"))
            .and(body_partial_json(json!({"config": {
                "word_time_offsets": true,
                "channel_separation": true,
                "vocabulary": {"phrases": ["Librelog"]}
            }})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "result": {"text_display": "left right", "segments": [
                    {"text": "left", "start": 0.1, "end": 0.5, "channel": 0, "speaker": "Speaker 1",
                     "words": [{"word": "left", "start": 0.2, "end": 0.4}]},
                    {"text": "right", "start": 0.6, "end": 0.9, "channel": 1, "speaker": "Speaker 2"}
                ]}
            })))
            .expect(1)
            .mount(&server)
            .await;
        let file = wav_file("zoom-stereo", 12);
        let response = ZoomScribeAdapter::default()
            .transcribe_file(
                &crate::http_client::create_client(),
                &format!("{}/scribe", server.uri()),
                "test-key",
                &ListenParams {
                    channels: 2,
                    keywords: vec!["Librelog".into()],
                    ..Default::default()
                },
                &file,
            )
            .await
            .unwrap();
        std::fs::remove_file(file).ok();
        let left = &response.results.channels[0].alternatives[0];
        let right = &response.results.channels[1].alternatives[0];
        assert_eq!(left.transcript, "left");
        assert_eq!((left.words[0].start, left.words[0].end), (0.2, 0.4));
        assert_eq!(right.transcript, "right");
        assert_eq!(
            (right.words[0].channel, right.words[0].speaker),
            (1, Some(2))
        );
    }

    #[tokio::test]
    async fn rejects_audio_over_the_request_cap_before_upload() {
        let server = MockServer::start().await;
        let file = wav_file("zoom-large", ZoomScribeAdapter::MAX_AUDIO_BYTES as u64 + 1);
        let result = ZoomScribeAdapter::default()
            .transcribe_file(
                &crate::http_client::create_client(),
                &server.uri(),
                "test-key",
                &ListenParams::default(),
                &file,
            )
            .await;
        std::fs::remove_file(file).ok();
        assert!(matches!(result, Err(Error::ProviderFailure { .. })));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn encoded_body_caps_the_whole_json_envelope() {
        let encode = |audio: &[u8], phrase: &str| {
            encoded_body(
                audio,
                "audio/wav",
                json!({"vocabulary": {"phrases": [phrase]}}),
            )
        };
        let available = ZoomScribeAdapter::MAX_REQUEST_BYTES - encode(&[], "").unwrap().len();
        let audio = vec![0u8; available / 4 * 3];
        let phrase = "a".repeat(available % 4);
        assert_eq!(
            encode(&audio, &phrase).unwrap().len(),
            ZoomScribeAdapter::MAX_REQUEST_BYTES
        );
        assert!(encode(&audio, &format!("{phrase}b")).is_err());
    }

    #[test]
    fn marks_mono_diarization_as_mixed_capture() {
        let response: FastResponse = serde_json::from_value(json!({
            "result": {"text_display": "Hello.", "segments": [
                {"text": "Hello.", "start": 0.1, "end": 0.5, "speaker": "Speaker 1"}
            ]}
        }))
        .unwrap();
        let response = convert(response, &ListenParams::default()).unwrap();
        let word = &response.results.channels[0].alternatives[0].words[0];
        assert_eq!(word.channel, crate::adapter::MIXED_CAPTURE_CHANNEL);
        assert_eq!(word.speaker, Some(1));
    }
}
