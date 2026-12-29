use std::collections::{HashMap, HashSet, VecDeque};

use anlg_db_core::Db;
use anlg_transcript::{BatchTranscriptWord, StoredTranscriptWord};
use owhisper_interface::batch;
use serde_json::Value;

use super::{Settings, speech::people, transcript::metadata, transcript_edit};

/// The only transcript of a note, whose voices a model of this computer tells
/// apart without hearing the words again.
pub struct Unseparated {
    pub transcript: String,
    pub started_at: f64,
    pub speakers: Option<u32>,
    pub noise_cleanup: bool,
    words: Vec<StoredTranscriptWord>,
}

/// The transcript, unless it has no words.
pub async fn load_unseparated(
    db: &Db,
    note: &str,
    transcript: &str,
) -> anyhow::Result<Option<Unseparated>> {
    let mut connection = db.pool().acquire().await?;
    let words = transcript_edit::words(&mut connection, transcript).await?;
    if words.is_empty() {
        return Ok(None);
    }
    let started_at: i64 = sqlx::query_scalar("SELECT started_at_ms FROM transcripts WHERE id = ?")
        .bind(transcript)
        .fetch_one(&mut *connection)
        .await?;
    drop(connection);
    let settings = Settings::load(db).await?;
    Ok(Some(Unseparated {
        transcript: transcript.to_owned(),
        started_at: started_at as f64,
        speakers: people(db, note).await?.1,
        noise_cleanup: settings.is_on("meeting_noise_cleanup"),
        words,
    }))
}

type Key = (i64, i64, String);

fn key(text: &str, start: f64, end: f64) -> Key {
    (
        start.round() as i64,
        end.round() as i64,
        text.trim().to_owned(),
    )
}

impl Unseparated {
    /// When each word was said. One without a time still needs a length.
    fn times(&self) -> Vec<(f64, f64)> {
        let mut last = 0.;
        let times = self.words.iter().map(|word| {
            let start = word.start_ms.unwrap_or(last);
            last = word.end_ms.unwrap_or(start).max(start + 1.);
            (start, last)
        });
        times.collect()
    }

    pub fn for_model(&self) -> Vec<batch::Word> {
        let words = self.words.iter().zip(self.times());
        words
            .map(|(word, (start, end))| batch::Word {
                word: word.text.clone().unwrap_or_default(),
                punctuated_word: None,
                start: start / 1000.,
                end: end / 1000.,
                confidence: 1.,
                channel: word.channel.unwrap_or(0.) as i32,
                speaker: None,
            })
            .collect()
    }

    /// The model only adds who speaks and may move a word to the microphone that
    /// all share, so each word keeps its id, its text and what is known of it.
    pub(super) fn keep_words(&self, heard: &mut [StoredTranscriptWord]) -> HashMap<String, String> {
        let mut known: HashMap<Key, VecDeque<&StoredTranscriptWord>> = HashMap::new();
        for (word, (start, end)) in self.words.iter().zip(self.times()) {
            let text = word.text.as_deref().unwrap_or_default();
            known
                .entry(key(text, start, end))
                .or_default()
                .push_back(word);
        }
        let mut ids = HashMap::new();
        for word in heard {
            let text = word.text.as_deref().unwrap_or_default();
            let (start, end) = (word.start_ms.unwrap_or(0.), word.end_ms.unwrap_or(0.));
            let found = known.get_mut(&key(text, start, end));
            let Some(source) = found.and_then(VecDeque::pop_front) else {
                continue;
            };
            let new = metadata(word.metadata.as_ref());
            let mut all = new.as_object().cloned().unwrap_or_default();
            if let Value::Object(old) = metadata(source.metadata.as_ref()) {
                all.extend(old);
            }
            if new["shared_mic"] == true {
                all.insert("shared_mic".into(), true.into());
            }
            ids.insert(
                std::mem::replace(&mut word.id, source.id.clone()),
                source.id.clone(),
            );
            word.text.clone_from(&source.text);
            word.metadata = Some(Value::Object(all).to_string().into());
        }
        ids
    }
}

/// Whether two voices were told apart on the same side of the meeting. One on
/// each side changes nothing that the transcript shows.
pub fn has_two_voices(heard: &[BatchTranscriptWord]) -> bool {
    let mut voices: HashMap<i32, HashSet<i32>> = HashMap::new();
    for word in heard {
        voices
            .entry(word.channel)
            .or_default()
            .extend(word.speaker_index);
    }
    voices.values().any(|voices| voices.len() > 1)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn stored(words: Value) -> Vec<StoredTranscriptWord> {
        serde_json::from_value(words).unwrap()
    }

    #[test]
    fn words_keep_what_is_known_of_them() {
        let known = Unseparated {
            transcript: "t".into(),
            started_at: 0.,
            speakers: None,
            noise_cleanup: false,
            words: stored(json!([
                {"id": "a", "text": " Hi", "start_ms": 0, "end_ms": 400, "channel": 0,
                 "metadata": "{\"timing\":\"live\"}"},
                {"id": "b", "text": " there", "channel": 0},
            ])),
        };
        let sent = known.for_model();
        assert_eq!((sent[1].start, sent[1].end), (0.4, 0.401));

        let mut heard = stored(json!([
            {"id": "x", "text": "Hi", "start_ms": 0, "end_ms": 400, "channel": 2,
             "metadata": {"timing": "batch", "shared_mic": true}},
            {"id": "y", "text": " there", "start_ms": 400, "end_ms": 401, "channel": 2},
            {"id": "z", "text": " new", "start_ms": 500, "end_ms": 600, "channel": 2},
        ]));
        let ids = known.keep_words(&mut heard);
        assert_eq!(ids.len(), 2);
        assert_eq!(ids["x"], "a");
        let of = |index: usize| (heard[index].id.as_str(), heard[index].text.as_deref());
        assert_eq!(of(0), ("a", Some(" Hi")));
        assert_eq!(of(1), ("b", Some(" there")));
        assert_eq!(of(2), ("z", Some(" new")));
        assert_eq!(heard[0].channel, Some(2.));
        assert_eq!(
            metadata(heard[0].metadata.as_ref()),
            json!({"timing": "live", "shared_mic": true})
        );
    }
}
