//! Sentences a Whisper model writes over the silence after the last word, told by the model's own
//! doubt: each segment of a `verbose_json` response says how likely it holds no speech and how
//! sure the model was of the words.

use owhisper_interface::batch::Word;

/// A segment of the response, as far as judging it needs.
pub(crate) struct JudgedSegment<'a> {
    pub text: &'a str,
    /// 0 where the provider doesn't say, which counts as speech.
    pub no_speech_prob: f64,
    pub avg_logprob: f64,
}

impl JudgedSegment<'_> {
    /// Both signs have to agree, since either alone is also true of a quiet or mumbled sentence.
    /// OpenAI calls a segment silent when its words' average log probability is below -1; Groq
    /// calls one doubtful from -0.5, which takes a surer sign of silence here.
    fn is_silent(&self) -> bool {
        (self.no_speech_prob >= 0.6 && self.avg_logprob <= -1.0)
            || (self.no_speech_prob >= 0.8 && self.avg_logprob <= -0.5)
    }
}

/// The letters and digits of `text`, which its words and its segments share whatever spaces and
/// punctuation each writes.
fn letters(text: &str) -> impl DoubleEndedIterator<Item = char> + '_ {
    text.chars().filter(|character| character.is_alphanumeric())
}

/// Cuts the silent segments at the end of `transcript`, and their `words`. A silent one followed by
/// speech stays, a transcript that is silent throughout stays whole, and so does one whose words
/// don't line up with its segments.
pub(crate) fn cut(transcript: &mut String, words: &mut Vec<Word>, segments: &[JudgedSegment<'_>]) {
    let mut kept = transcript.trim_end();
    for segment in segments.iter().rev() {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        if !segment.is_silent() {
            break;
        }
        let Some(before) = kept.strip_suffix(text) else {
            return;
        };
        kept = before.trim_end();
    }
    if letters(kept).next().is_none() {
        return;
    }

    let mut last = words.len();
    if last > 0 {
        let mut cut = letters(&transcript[kept.len()..]).rev().peekable();
        while cut.peek().is_some() {
            let Some(index) = last.checked_sub(1) else {
                return;
            };
            if letters(&words[index].word)
                .rev()
                .any(|letter| cut.next() != Some(letter))
            {
                return;
            }
            last = index;
        }
    }
    words.truncate(last);
    let kept = kept.len();
    transcript.truncate(kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENT: (f64, f64) = (0.92, -0.8);
    const SPOKEN: (f64, f64) = (0.02, -0.15);

    fn run(segments: &[(&str, (f64, f64))], words: &[&str]) -> (String, Vec<String>) {
        let mut transcript = segments
            .iter()
            .map(|(text, _)| text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        let mut words = words
            .iter()
            .map(|word| Word {
                word: word.to_string(),
                start: 0.0,
                end: 0.0,
                confidence: 1.0,
                channel: 0,
                speaker: None,
                punctuated_word: None,
            })
            .collect();
        let judged: Vec<_> = segments
            .iter()
            .map(|(text, (no_speech_prob, avg_logprob))| JudgedSegment {
                text,
                no_speech_prob: *no_speech_prob,
                avg_logprob: *avg_logprob,
            })
            .collect();
        cut(&mut transcript, &mut words, &judged);
        (
            transcript,
            words.into_iter().map(|word| word.word).collect(),
        )
    }

    #[test]
    fn a_sentence_invented_over_the_final_silence_goes_with_its_words() {
        assert_eq!(
            run(
                &[
                    (" Manda o relatório.", SPOKEN),
                    (" Até a próxima!", SILENT),
                    (" Tchau.", (0.7, -1.3)),
                ],
                &["Manda", "o", "relatório.", "Até", "a", "próxima", "Tchau"],
            ),
            (
                "Manda o relatório.".into(),
                vec!["Manda".into(), "o".into(), "relatório.".into()]
            )
        );
        assert_eq!(
            run(&[("Send it.", SPOKEN), ("See you.", SILENT)], &[]).0,
            "Send it."
        );
    }

    #[test]
    fn what_someone_may_have_said_stays() {
        for segments in [
            // One sign alone: a quiet sentence, a mumbled one, a provider that reports neither.
            [("Send it.", SPOKEN), ("See you.", (0.95, -0.2))],
            [("Send it.", SPOKEN), ("See you.", (0.1, -1.5))],
            [("Send it.", SPOKEN), ("See you.", (0.0, 0.0))],
            // Silence before speech, and a dictation judged silent throughout.
            [("Send it.", SILENT), ("See you.", SPOKEN)],
            [("Send it.", SILENT), ("See you.", SILENT)],
        ] {
            let words = ["Send", "it.", "See", "you."];
            assert_eq!(
                run(&segments, &words),
                ("Send it. See you.".into(), words.map(str::to_owned).into())
            );
        }
        // Words that don't line up with the segments.
        assert_eq!(
            run(
                &[("Send it.", SPOKEN), ("See you.", SILENT)],
                &["Send", "it", "Bye"]
            )
            .0,
            "Send it. See you."
        );
    }
}
