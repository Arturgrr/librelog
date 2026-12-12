//! Calls to services that speak the OpenAI API: speaches or whisper.cpp for
//! transcription, Ollama, llama.cpp or vLLM for chat and embeddings.

use std::path::Path;

use anlg_server_protocol::{Transcript, TranscriptSegment, TranscriptWord};
use serde_json::{Value, json};

use super::{EngineError, EngineResult, TranscribeOptions};

pub(super) async fn check(response: reqwest::Response) -> EngineResult<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(EngineError::Upstream {
        status: status.as_u16(),
        body: body.chars().take(500).collect(),
    })
}

pub(super) async fn transcribe(
    http: &reqwest::Client,
    base: &str,
    auth: Option<&str>,
    audio: &Path,
    mime: &str,
    model: &str,
    options: &TranscribeOptions,
) -> EngineResult<Transcript> {
    let bytes = tokio::fs::read(audio)
        .await
        .map_err(|e| EngineError::Failed(e.to_string()))?;
    let name = audio
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio".into());
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(name)
        .mime_str(mime)
        .map_err(|e| EngineError::Failed(e.to_string()))?;
    let mut form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", model.to_string())
        .text("response_format", "verbose_json")
        .text("timestamp_granularities[]", "segment")
        .text("timestamp_granularities[]", "word");
    if let Some(language) = &options.language {
        form = form.text("language", language.clone());
    }
    if let Some(prompt) = &options.prompt {
        form = form.text("prompt", prompt.clone());
    }
    let mut request = http
        .post(format!(
            "{}/audio/transcriptions",
            base.trim_end_matches('/')
        ))
        .timeout(std::time::Duration::from_secs(60 * 60))
        .multipart(form);
    if let Some(auth) = auth {
        request = request.bearer_auth(auth);
    }
    let response = check(request.send().await?).await?;
    let body: Value = response.json().await?;
    let mut transcript = parse_verbose_transcription(&body);
    transcript.model = Some(model.to_string());
    Ok(transcript)
}

fn ms(value: Option<&Value>) -> i64 {
    value
        .and_then(Value::as_f64)
        .map(|s| (s * 1000.0).round() as i64)
        .unwrap_or_default()
}

/// Reads OpenAI's `verbose_json` (and the faster-whisper worker's output,
/// which has the same segment shape).
pub fn parse_verbose_transcription(body: &Value) -> Transcript {
    let words: Vec<TranscriptWord> = body
        .get("words")
        .or_else(|| body.get("word_timestamps"))
        .and_then(Value::as_array)
        .map(|words| {
            words
                .iter()
                .map(|w| TranscriptWord {
                    start_ms: ms(w.get("start")),
                    end_ms: ms(w.get("end")),
                    text: w
                        .get("word")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let segments: Vec<TranscriptSegment> = body
        .get("segments")
        .and_then(Value::as_array)
        .map(|segments| {
            segments
                .iter()
                .map(|s| {
                    let start_ms = ms(s.get("start"));
                    let end_ms = ms(s.get("end"));
                    let own_words: Vec<TranscriptWord> = s
                        .get("words")
                        .and_then(Value::as_array)
                        .map(|ws| {
                            ws.iter()
                                .map(|w| TranscriptWord {
                                    start_ms: ms(w.get("start")),
                                    end_ms: ms(w.get("end")),
                                    text: w
                                        .get("word")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .trim()
                                        .to_string(),
                                })
                                .collect()
                        })
                        .unwrap_or_else(|| {
                            words
                                .iter()
                                .filter(|w| {
                                    w.start_ms >= start_ms && w.start_ms < end_ms.max(start_ms + 1)
                                })
                                .cloned()
                                .collect()
                        });
                    TranscriptSegment {
                        start_ms,
                        end_ms,
                        text: s
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_string(),
                        speaker: s.get("speaker").and_then(Value::as_str).map(str::to_string),
                        words: own_words,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let text = body
        .get("text")
        .or_else(|| body.get("transcription"))
        .and_then(Value::as_str)
        .map(|t| t.trim().to_string())
        .unwrap_or_else(|| {
            segments
                .iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        });
    Transcript {
        text,
        language: body
            .get("language")
            .or_else(|| body.get("detected_language"))
            .and_then(Value::as_str)
            .map(str::to_string),
        duration_ms: body
            .get("duration")
            .and_then(Value::as_f64)
            .map(|d| (d * 1000.0) as i64)
            .or_else(|| segments.last().map(|s| s.end_ms)),
        segments,
        model: None,
    }
}

pub(super) async fn chat(
    http: &reqwest::Client,
    base: &str,
    auth: Option<&str>,
    body: Value,
) -> EngineResult<reqwest::Response> {
    let mut request = http
        .post(format!("{}/chat/completions", base.trim_end_matches('/')))
        .timeout(std::time::Duration::from_secs(30 * 60))
        .json(&body);
    if let Some(auth) = auth {
        request = request.bearer_auth(auth);
    }
    check(request.send().await?).await
}

pub(super) async fn embed(
    http: &reqwest::Client,
    base: &str,
    auth: Option<&str>,
    model: &str,
    inputs: &[String],
) -> EngineResult<Vec<Vec<f32>>> {
    let mut request = http
        .post(format!("{}/embeddings", base.trim_end_matches('/')))
        .json(&json!({ "model": model, "input": inputs }));
    if let Some(auth) = auth {
        request = request.bearer_auth(auth);
    }
    let body: Value = check(request.send().await?).await?.json().await?;
    let mut data: Vec<(i64, Vec<f32>)> = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::Failed("embeddings without data".into()))?
        .iter()
        .map(|item| {
            let index = item
                .get("index")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            let mut vector: Vec<f32> = item
                .get("embedding")
                .and_then(Value::as_array)
                .map(|v| {
                    v.iter()
                        .filter_map(Value::as_f64)
                        .map(|x| x as f32)
                        .collect()
                })
                .unwrap_or_default();
            normalize(&mut vector);
            (index, vector)
        })
        .collect();
    data.sort_by_key(|(index, _)| *index);
    if data.len() != inputs.len() {
        return Err(EngineError::Failed("fewer embeddings than inputs".into()));
    }
    Ok(data.into_iter().map(|(_, v)| v).collect())
}

pub(super) fn normalize(vector: &mut [f32]) {
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in vector.iter_mut() {
            *x /= norm;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbose_json_keeps_words_under_their_segment() {
        let body = json!({
            "text": " Olá mundo. Tudo bem?",
            "language": "portuguese",
            "duration": 2.5,
            "segments": [
                {"start": 0.0, "end": 1.2, "text": " Olá mundo."},
                {"start": 1.2, "end": 2.5, "text": " Tudo bem?"}
            ],
            "words": [
                {"word": " Olá", "start": 0.0, "end": 0.5},
                {"word": " mundo.", "start": 0.5, "end": 1.2},
                {"word": " Tudo", "start": 1.3, "end": 1.8},
                {"word": " bem?", "start": 1.8, "end": 2.5}
            ]
        });
        let transcript = parse_verbose_transcription(&body);
        assert_eq!(transcript.text, "Olá mundo. Tudo bem?");
        assert_eq!(transcript.duration_ms, Some(2500));
        assert_eq!(transcript.segments.len(), 2);
        assert_eq!(transcript.segments[1].words.len(), 2);
        assert_eq!(transcript.segments[1].words[0].text, "Tudo");
    }
}
