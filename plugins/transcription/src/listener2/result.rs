use std::sync::Mutex;

use anlg_transcription_core::listener2::SPEAKER_SEPARATION_ERROR_KEY;
use owhisper_interface::{batch, batch_stream::BatchStreamEvent, stream::StreamResponse};

use crate::TranscriptionResult;

/// The languages a model reports while it transcribes, by how many words were heard in each. The
/// finished response no longer says.
#[derive(Default)]
pub struct HeardLanguages(Mutex<Vec<(String, usize)>>);

impl HeardLanguages {
    pub fn observe(&self, event: &BatchStreamEvent) {
        let BatchStreamEvent::Segment {
            response: StreamResponse::TranscriptResponse { channel, .. },
            ..
        } = event
        else {
            return;
        };
        let Some(alternative) = channel.alternatives.first() else {
            return;
        };
        let language = alternative
            .languages
            .first()
            .or_else(|| {
                alternative
                    .words
                    .iter()
                    .find_map(|word| word.language.as_ref())
            })
            .filter(|language| !language.is_empty());
        let words = if alternative.words.is_empty() {
            alternative.transcript.split_whitespace().count()
        } else {
            alternative.words.len()
        };
        let (Some(language), Ok(mut heard)) = (language, self.0.lock()) else {
            return;
        };
        match heard.iter_mut().find(|(known, _)| known == language) {
            Some((_, count)) => *count += words,
            None => heard.push((language.clone(), words)),
        }
    }

    fn most(&self) -> Option<String> {
        let heard = self.0.lock().ok()?;
        heard
            .iter()
            .rev()
            .max_by_key(|(_, count)| *count)
            .map(|(language, _)| language.clone())
    }
}

pub fn transcription_result(
    response: &batch::Response,
    heard: &HeardLanguages,
) -> TranscriptionResult {
    TranscriptionResult {
        words: anlg_transcript::batch_response_words(response),
        language: heard.most(),
        speaker_separation_error: response.metadata[SPEAKER_SEPARATION_ERROR_KEY]
            .as_str()
            .filter(|error| !error.is_empty())
            .map(ToOwned::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_language_most_words_were_heard_in_outlives_the_segments() {
        let heard = HeardLanguages::default();
        for (languages, transcript) in [
            (json!(["en"]), "hello"),
            (json!(["pt"]), "olá mundo"),
            (json!([]), "one two three"),
        ] {
            heard.observe(
                &serde_json::from_value(json!({
                    "type": "segment",
                    "percentage": 0.5,
                    "response": {
                        "type": "Results",
                        "start": 0.0,
                        "duration": 1.0,
                        "is_final": true,
                        "speech_final": true,
                        "from_finalize": false,
                        "channel": { "alternatives": [{
                            "transcript": transcript,
                            "words": [],
                            "confidence": 1.0,
                            "languages": languages,
                        }] },
                        "metadata": {
                            "request_id": "",
                            "model_info": { "name": "", "version": "", "arch": "" },
                            "model_uuid": "",
                        },
                        "channel_index": [0, 1],
                    },
                }))
                .unwrap(),
            );
        }
        let response = serde_json::from_value(json!({
            "metadata": { "speaker_separation_error": "no model" },
            "results": { "channels": [] },
        }))
        .unwrap();
        let result = transcription_result(&response, &heard);
        assert_eq!(result.language.as_deref(), Some("pt"));
        assert_eq!(result.speaker_separation_error.as_deref(), Some("no model"));
    }
}
