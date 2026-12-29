use anlg_template_app::{Segment, Transcript};

use crate::{is_js_whitespace, trim_js};

/// Below this a part holds too little of the meeting to be worth a call.
pub const MIN_PART_TOKENS: usize = 512;
const MIN_OUTPUT_RESERVE_TOKENS: usize = 512;
const MAX_OUTPUT_RESERVE_TOKENS: usize = 4_096;

#[derive(Clone, Copy, Default)]
struct Size {
    narrow: usize,
    wide: usize,
}

impl Size {
    fn of(text: &str) -> Self {
        let wide = text.chars().filter(|c| is_wide(*c)).count();
        Self {
            narrow: text.chars().count() - wide,
            wide,
        }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            narrow: self.narrow + other.narrow,
            wide: self.wide + other.wide,
        }
    }

    fn tokens(self) -> usize {
        (self.narrow * 2).div_ceil(7) + self.wide
    }
}

/// A deliberately high estimate: about 3.5 characters per token, and one per
/// character for Chinese, Japanese and Korean.
pub fn estimate_tokens(text: &str) -> usize {
    Size::of(text).tokens()
}

/// Room kept for the answer when deciding how much of the meeting fits.
pub fn output_reserve_tokens(context_window: usize, max_tokens: Option<usize>) -> usize {
    match max_tokens {
        Some(max_tokens) if max_tokens > 0 => max_tokens.min(context_window / 2),
        _ => (context_window / 4).clamp(MIN_OUTPUT_RESERVE_TOKENS, MAX_OUTPUT_RESERVE_TOKENS),
    }
}

/// Consecutive parts of similar size whose lines each fit in `budget` tokens.
/// A line too long for one part is split at spaces and keeps its source id.
pub fn split_transcripts(transcripts: &[Transcript], budget: usize) -> Vec<Vec<Transcript>> {
    let limit = budget.max(MIN_PART_TOKENS);
    let total = transcripts
        .iter()
        .flat_map(|transcript| &transcript.segments)
        .map(segment_tokens)
        .sum::<usize>();
    if total == 0 {
        return Vec::new();
    }
    let target = total.div_ceil(total.div_ceil(limit));

    let mut parts = Vec::new();
    let mut current = Vec::new();
    let mut current_tokens = 0;
    for transcript in transcripts {
        for segment in &transcript.segments {
            for piece in split_long_segment(segment, limit) {
                let tokens = segment_tokens(&piece);
                if current_tokens > 0 && current_tokens + tokens > target {
                    parts.push(std::mem::take(&mut current));
                    current_tokens = 0;
                }
                push_segment(&mut current, transcript, piece);
                current_tokens += tokens;
            }
        }
    }
    parts.push(current);
    parts
}

/// Consecutive groups of texts that each fit in `budget` tokens.
pub fn group_by_budget(texts: Vec<String>, budget: usize) -> Vec<Vec<String>> {
    let mut groups = Vec::new();
    let mut current = Vec::new();
    let mut current_tokens = 0;
    for text in texts {
        let tokens = estimate_tokens(&text);
        if !current.is_empty() && current_tokens + tokens > budget {
            groups.push(std::mem::take(&mut current));
            current_tokens = 0;
        }
        current.push(text);
        current_tokens += tokens;
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

fn is_wide(character: char) -> bool {
    matches!(
        character,
        '\u{1100}'..='\u{11FF}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn segment_tokens(segment: &Segment) -> usize {
    line_overhead(segment)
        .plus(Size::of(&segment.text))
        .tokens()
}

fn line_overhead(segment: &Segment) -> Size {
    let id = match segment.id.as_deref() {
        Some(id) if !id.is_empty() => format!("[{id}] "),
        _ => String::new(),
    };
    Size::of(&format!("{id}{}: \n", segment.speaker))
}

fn push_segment(part: &mut Vec<Transcript>, transcript: &Transcript, segment: Segment) {
    match part.last_mut() {
        Some(last) if last.started_at == transcript.started_at => last.segments.push(segment),
        _ => part.push(Transcript {
            segments: vec![segment],
            started_at: transcript.started_at,
            ended_at: transcript.ended_at,
            now_ms: transcript.now_ms,
        }),
    }
}

fn split_long_segment(segment: &Segment, limit: usize) -> Vec<Segment> {
    if segment_tokens(segment) <= limit {
        return vec![segment.clone()];
    }

    let piece = |text: &str| Segment {
        text: trim_js(text).to_owned(),
        speaker: segment.speaker.clone(),
        start_ms: segment.start_ms,
        id: segment.id.clone(),
    };
    let overhead = line_overhead(segment);
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut size = overhead;
    for run in whitespace_runs(&segment.text) {
        let run_size = Size::of(run);
        if !text.is_empty() && size.plus(run_size).tokens() > limit && !trim_js(run).is_empty() {
            pieces.push(piece(&text));
            text.clear();
            size = overhead;
        }
        text.push_str(run);
        size = size.plus(run_size);
    }
    if !trim_js(&text).is_empty() {
        pieces.push(piece(&text));
    }
    pieces
}

/// The words of `text` and the whitespace between them, in order.
fn whitespace_runs(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let in_whitespace = is_js_whitespace(rest.chars().next()?);
        let end = rest
            .find(|c| is_js_whitespace(c) != in_whitespace)
            .unwrap_or(rest.len());
        let (run, remaining) = rest.split_at(end);
        rest = remaining;
        Some(run)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(started_at: u64, texts: &[String]) -> Transcript {
        Transcript {
            segments: texts
                .iter()
                .enumerate()
                .map(|(index, text)| Segment {
                    text: text.clone(),
                    speaker: "Alice".to_owned(),
                    start_ms: Some(index as i64),
                    id: Some(format!("s{}", index + 1)),
                })
                .collect(),
            started_at: Some(started_at),
            ended_at: None,
            now_ms: None,
        }
    }

    #[test]
    fn estimates_one_token_per_cjk_character_and_fewer_for_other_text() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("1234567"), 2);
        assert_eq!(estimate_tokens("12345678"), 3);
        assert_eq!(estimate_tokens("회의 요약"), 5);
    }

    #[test]
    fn reserves_a_quarter_of_the_window_unless_the_answer_is_capped() {
        assert_eq!(output_reserve_tokens(1_000, None), 512);
        assert_eq!(output_reserve_tokens(8_192, Some(0)), 2_048);
        assert_eq!(output_reserve_tokens(128_000, None), 4_096);
        assert_eq!(output_reserve_tokens(8_192, Some(1_000)), 1_000);
        assert_eq!(output_reserve_tokens(8_192, Some(100_000)), 4_096);
    }

    #[test]
    fn splits_a_meeting_into_even_parts_that_keep_every_line_in_order() {
        let texts = (0..60)
            .map(|index| format!("line {index} {}", "word ".repeat(20)))
            .collect::<Vec<_>>();
        let parts = split_transcripts(
            &[transcript(1, &texts[..30]), transcript(2, &texts[30..])],
            700,
        );

        assert!(parts.len() > 1);
        let sizes = parts
            .iter()
            .map(|part| {
                part.iter()
                    .flat_map(|transcript| &transcript.segments)
                    .map(segment_tokens)
                    .sum::<usize>()
            })
            .collect::<Vec<_>>();
        assert!(sizes.iter().all(|size| *size <= 700));
        let lines = parts
            .iter()
            .flatten()
            .flat_map(|transcript| &transcript.segments)
            .map(|segment| segment.text.clone())
            .collect::<Vec<_>>();
        assert_eq!(lines, texts);
    }

    #[test]
    fn splits_a_line_too_long_for_a_part_at_spaces_and_keeps_its_source() {
        let text = vec!["word"; 1_000].join(" ");
        let parts = split_transcripts(&[transcript(1, std::slice::from_ref(&text))], 0);

        let pieces = parts
            .iter()
            .flatten()
            .flat_map(|transcript| &transcript.segments)
            .collect::<Vec<_>>();
        assert!(pieces.len() > 1);
        assert!(pieces.iter().all(|piece| {
            piece.id.as_deref() == Some("s1") && segment_tokens(piece) <= MIN_PART_TOKENS
        }));
        let joined = pieces
            .iter()
            .map(|piece| piece.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(joined, text);
    }

    #[test]
    fn a_meeting_without_lines_has_no_parts() {
        assert!(split_transcripts(&[transcript(1, &[])], 1_000).is_empty());
    }

    #[test]
    fn groups_texts_by_budget_and_leaves_an_oversized_text_alone() {
        let texts = ["1234567", "1234567", "12345671234567", "1"].map(str::to_owned);
        assert_eq!(
            group_by_budget(texts.to_vec(), 4),
            [
                vec!["1234567", "1234567"],
                vec!["12345671234567"],
                vec!["1"]
            ]
        );
        assert_eq!(group_by_budget(texts.to_vec(), 1).len(), 4);
    }
}
