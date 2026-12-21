//! Telling the call's voices apart while a meeting records, for engines that
//! return no speakers of their own (the on-device ones). Each finished stretch
//! of call audio gets a voice embedding, and the embedding joins the closest
//! voice heard so far or starts a new one, so no speaker count is needed.
//! Providers that diarize keep their own labels: only unlabeled words change.

use std::collections::VecDeque;

use owhisper_interface::stream::StreamResponse;

/// Turns 16 kHz mono speech into a voice embedding. Implemented by the app,
/// which owns the embedding model.
pub trait SpeakerEmbedder: Send {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>>;
}

const SAMPLE_RATE: usize = crate::actors::SAMPLE_RATE as usize;
// Long enough to cover a final result arriving a few seconds after the speech.
const BUFFER_SECONDS: usize = 30;
// Shorter speech gives an embedding too noisy to tell voices apart.
const MIN_SPAN_SECONDS: f64 = 1.0;
// More adds little to the embedding and keeps each one quick, since it runs
// as the result arrives.
const MAX_SPAN_SECONDS: f64 = 10.0;
// The cosine distance the bundled diarizer clusters with (pyannote-local's
// DiarizationConfig::clustering_threshold), so live and settled labels agree.
const SAME_VOICE_MAX_DISTANCE: f32 = 0.7045;
/// The call channel of a microphone-and-system-audio stream.
const REMOTE_CHANNEL: i32 = 1;

pub struct LiveDiarizer {
    embedder: Box<dyn SpeakerEmbedder>,
    remote: VecDeque<f32>,
    /// The stream sample `remote[0]` was heard at.
    buffer_start: usize,
    voices: VoiceClusters,
}

impl LiveDiarizer {
    pub fn new(embedder: Box<dyn SpeakerEmbedder>) -> Self {
        Self {
            embedder,
            remote: VecDeque::with_capacity(SAMPLE_RATE * BUFFER_SECONDS),
            buffer_start: 0,
            voices: VoiceClusters::default(),
        }
    }

    /// Keeps the call audio sent to the stream, as 16-bit little-endian PCM.
    pub fn push_remote(&mut self, pcm: &[u8]) {
        self.remote.extend(
            pcm.chunks_exact(2)
                .map(|bytes| f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0),
        );
        let excess = self
            .remote
            .len()
            .saturating_sub(SAMPLE_RATE * BUFFER_SECONDS);
        self.remote.drain(..excess);
        self.buffer_start += excess;
    }

    /// Gives the unlabeled words of a final call-audio result a voice.
    pub fn label(&mut self, response: &mut StreamResponse) {
        let StreamResponse::TranscriptResponse {
            is_final: true,
            channel,
            channel_index,
            ..
        } = response
        else {
            return;
        };
        if channel_index.first() != Some(&REMOTE_CHANNEL) {
            return;
        }
        let Some(words) = channel
            .alternatives
            .first_mut()
            .map(|alternative| &mut alternative.words)
        else {
            return;
        };
        if words.is_empty() || words.iter().any(|word| word.speaker.is_some()) {
            return;
        }
        let start = words.iter().map(|word| word.start).fold(f64::MAX, f64::min);
        let end = words.iter().map(|word| word.end).fold(f64::MIN, f64::max);
        if end - start < MIN_SPAN_SECONDS {
            return;
        }
        let Some(samples) = self.samples(start, end.min(start + MAX_SPAN_SECONDS)) else {
            return;
        };
        let Some(embedding) = self.embedder.embed(&samples) else {
            return;
        };
        let voice = self.voices.assign(&embedding) as i32;
        for word in words.iter_mut() {
            word.speaker = Some(voice);
        }
    }

    fn samples(&self, start: f64, end: f64) -> Option<Vec<f32>> {
        let first = (start.max(0.0) * SAMPLE_RATE as f64) as usize;
        let last = (end * SAMPLE_RATE as f64) as usize;
        let from = first.checked_sub(self.buffer_start)?;
        let to = last
            .saturating_sub(self.buffer_start)
            .min(self.remote.len());
        (to > from).then(|| self.remote.range(from..to).copied().collect())
    }
}

#[derive(Default)]
struct VoiceClusters {
    /// Sum of each voice's normalized embeddings; its direction is the centroid.
    sums: Vec<Vec<f32>>,
}

impl VoiceClusters {
    fn assign(&mut self, embedding: &[f32]) -> usize {
        let embedding = normalize(embedding);
        let closest = self
            .sums
            .iter()
            .enumerate()
            .map(|(index, sum)| (index, cosine_distance(&normalize(sum), &embedding)))
            .min_by(|left, right| left.1.total_cmp(&right.1));
        match closest {
            Some((index, distance)) if distance <= SAME_VOICE_MAX_DISTANCE => {
                for (total, value) in self.sums[index].iter_mut().zip(&embedding) {
                    *total += value;
                }
                index
            }
            _ => {
                self.sums.push(embedding);
                self.sums.len() - 1
            }
        }
    }
}

fn normalize(vector: &[f32]) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm == 0.0 {
        return vector.to_vec();
    }
    vector.iter().map(|value| value / norm).collect()
}

fn cosine_distance(left: &[f32], right: &[f32]) -> f32 {
    1.0 - left.iter().zip(right).map(|(a, b)| a * b).sum::<f32>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use owhisper_interface::stream::{Alternatives, Channel, Metadata, Word};

    // Two "voices": the embedding is which of two pitches the audio holds.
    struct PitchEmbedder;

    impl SpeakerEmbedder for PitchEmbedder {
        fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
            let high = samples.iter().filter(|sample| **sample > 0.0).count();
            Some(if high * 2 > samples.len() {
                vec![1.0, 0.0]
            } else {
                vec![0.0, 1.0]
            })
        }
    }

    fn pcm(seconds: usize, value: i16) -> Vec<u8> {
        std::iter::repeat_n(value.to_le_bytes(), SAMPLE_RATE * seconds)
            .flatten()
            .collect()
    }

    fn result(channel: i32, start: f64, end: f64, speaker: Option<i32>) -> StreamResponse {
        StreamResponse::TranscriptResponse {
            start,
            duration: end - start,
            is_final: true,
            speech_final: true,
            from_finalize: false,
            channel: Channel {
                alternatives: vec![Alternatives {
                    transcript: "hello there".into(),
                    words: vec![
                        Word {
                            word: "hello".into(),
                            start,
                            end: (start + end) / 2.0,
                            confidence: 1.0,
                            speaker,
                            punctuated_word: None,
                            language: None,
                        },
                        Word {
                            word: "there".into(),
                            start: (start + end) / 2.0,
                            end,
                            confidence: 1.0,
                            speaker,
                            punctuated_word: None,
                            language: None,
                        },
                    ],
                    confidence: 1.0,
                    languages: vec![],
                }],
            },
            metadata: Metadata::default(),
            channel_index: vec![channel, 2],
        }
    }

    fn speakers(response: &StreamResponse) -> Vec<Option<i32>> {
        let StreamResponse::TranscriptResponse { channel, .. } = response else {
            unreachable!()
        };
        channel.alternatives[0]
            .words
            .iter()
            .map(|word| word.speaker)
            .collect()
    }

    #[test]
    fn tells_voices_apart_without_a_speaker_count() {
        let mut diarizer = LiveDiarizer::new(Box::new(PitchEmbedder));
        diarizer.push_remote(&pcm(2, 1000));
        diarizer.push_remote(&pcm(2, -1000));
        diarizer.push_remote(&pcm(2, 1000));

        let mut first = result(1, 0.0, 2.0, None);
        let mut second = result(1, 2.0, 4.0, None);
        let mut third = result(1, 4.0, 6.0, None);
        diarizer.label(&mut first);
        diarizer.label(&mut second);
        diarizer.label(&mut third);

        assert_eq!(speakers(&first), [Some(0), Some(0)]);
        assert_eq!(speakers(&second), [Some(1), Some(1)]);
        assert_eq!(speakers(&third), [Some(0), Some(0)]);
    }

    #[test]
    fn leaves_the_microphone_short_speech_and_provider_labels_alone() {
        let mut diarizer = LiveDiarizer::new(Box::new(PitchEmbedder));
        diarizer.push_remote(&pcm(4, 1000));

        let mut mic = result(0, 0.0, 2.0, None);
        let mut short = result(1, 0.0, 0.5, None);
        let mut labeled = result(1, 0.0, 2.0, Some(3));
        diarizer.label(&mut mic);
        diarizer.label(&mut short);
        diarizer.label(&mut labeled);

        assert_eq!(speakers(&mic), [None, None]);
        assert_eq!(speakers(&short), [None, None]);
        assert_eq!(speakers(&labeled), [Some(3), Some(3)]);
    }

    #[test]
    fn audio_older_than_the_buffer_is_not_labeled() {
        let mut diarizer = LiveDiarizer::new(Box::new(PitchEmbedder));
        diarizer.push_remote(&pcm(BUFFER_SECONDS + 5, 1000));

        let mut stale = result(1, 0.0, 2.0, None);
        let mut recent = result(1, 30.0, 32.0, None);
        diarizer.label(&mut stale);
        diarizer.label(&mut recent);

        assert_eq!(speakers(&stale), [None, None]);
        assert_eq!(speakers(&recent), [Some(0), Some(0)]);
    }
}
