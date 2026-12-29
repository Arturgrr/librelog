//! Live meeting chapters, ported from Hex's `src/meeting/chapters.rs` (MIT, see
//! THIRD_PARTY_NOTICES.md) as the current app has them. While a meeting is
//! recorded, the model reads each three minutes of new transcript and names its
//! topic; these rules decide when a pass runs and when a topic opens a chapter.
//! After it stops, one question for each boundary labels the lines around it,
//! and the boundary moves to the line where the topic begins.

use std::collections::HashSet;

use crate::store::{Chapter, Line};

pub const PASS_EVERY: i64 = 180_000;
const NEW_WORDS: usize = 40;
const RETRY: i64 = 60_000;
const LONGEST_RETRY: i64 = 5 * 60_000;
const PROMPT_CHARS: usize = 3_600;
/// A chapter lasts at least this long.
const SHORTEST_CHAPTER: i64 = 90_000;
/// A name that shares more than this share of its words with the names heard in
/// the current chapter is the same topic, whatever the model said.
const SAME_TOPIC: f32 = 0.5;
const HEARD_TOPICS: usize = 3;
const MOST_CHAPTERS: usize = 24;
const TOPIC_WORDS: usize = 6;
const SUMMARY_CHARS: usize = 160;
const MOST_TERMS: usize = 30;
const LINE_CHARS: usize = 240;
const EXCERPT_CHARS: usize = 6_000;

pub const PASS: &str = "You split a meeting in progress into chapters by topic. Each transcript line starts with [mm:ss] and the speaker. Name what most of the new lines are about in two to five words, judging them on their own, and say what they cover in one short sentence. Then say whether they are still about the current chapter named after them. Small talk, tangents, and follow-up questions on the same subject stay in the current chapter. Use only what the transcript says; never invent names, dates, or numbers. You MUST name chapters and write their summaries in the language spoken in the transcript, even though these instructions are in English; never translate them.\n\nAnswer with only a JSON object: {\"title\": \"...\", \"summary\": \"...\", \"same_topic\": true or false}";

pub const REFINE: &str = "You find where a finished meeting changed topic. Each line starts with an L number, [mm:ss], and the speaker. The lines run from the end of the chapter before into the chapter after. List the L number of every line about the chapter after, including the line that introduces it. Use only L numbers shown. The transcript may be in a language other than English; that never changes which L numbers you list.\n\nAnswer with only a JSON object with the numbers: {\"lines\": [12, 13]}";

/// What the model says of the new lines.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Named {
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub same_topic: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Chaptering {
    pub chapters: Vec<Chapter>,
    /// The last names given while the current chapter was the current one.
    heard: Vec<String>,
    /// Another topic heard on the last pass. It opens a chapter when the next
    /// one also leaves the current chapter.
    pending: Option<Chapter>,
    /// Up to when the transcript was read.
    pub covered: i64,
}

/// The new lines that are read in a pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub text: String,
    /// Older lines didn't fit.
    pub skipped: bool,
    pub start: i64,
    pub end: i64,
}

/// When a pass may run after others failed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    retry_at: i64,
    pub failures: u32,
}

impl Plan {
    pub fn after(self, worked: bool, now: i64) -> Self {
        if worked {
            return Self::default();
        }
        let failures = self.failures + 1;
        Self {
            failures,
            retry_at: now + (RETRY * i64::from(failures)).min(LONGEST_RETRY),
        }
    }
}

impl Chaptering {
    /// Goes on from the chapters there are, with the transcript read until
    /// `covered`.
    pub fn new(chapters: Vec<Chapter>, covered: i64) -> Self {
        Self {
            heard: chapters
                .last()
                .map(|it| it.title.clone())
                .into_iter()
                .collect(),
            chapters,
            pending: None,
            covered,
        }
    }

    pub fn is_due(&self, plan: Plan, now: i64, new_words: usize) -> bool {
        now >= plan.retry_at && new_words >= NEW_WORDS && now >= self.covered + PASS_EVERY
    }

    /// Takes in what a pass named, and says whether the chapters changed. The
    /// first name opens the first chapter where the meeting starts, or where the
    /// new transcript does when the meeting goes on without chapters. Later, a
    /// departure opens one, named and dated by the first pass away, only when the
    /// next pass departs too.
    pub fn merge(&mut self, named: &Named, start: i64, end: i64) -> bool {
        let first_start = if self.covered > 0 { start } else { 0 };
        self.covered = self.covered.max(end);
        let title = clean_topic(&named.title);
        if title.is_empty() {
            return false;
        }
        let departure = |start| Chapter {
            title: title.clone(),
            summary: clean_summary(&named.summary),
            start,
        };
        if self.chapters.is_empty() {
            self.open(departure(first_start));
            return true;
        }
        if self.stays(&title, named.same_topic) {
            self.remember(title);
            self.pending = None;
            return false;
        }
        let Some(pending) = self.pending.take_if(|it| can_open(&self.chapters, it)) else {
            self.pending = Some(departure(start));
            return false;
        };
        // A pass that names yet another topic still confirms that the current
        // chapter ended, and waits for its own confirmation.
        let goes_on = overlap(&title, &[&pending.title]) > SAME_TOPIC;
        self.open(pending);
        if goes_on {
            self.remember(title);
        } else {
            self.pending = Some(departure(start));
        }
        true
    }

    /// The meeting ended before a pass could confirm a departure, which opens.
    pub fn close(&mut self) -> bool {
        let pending = self.pending.take();
        match pending.filter(|it| !self.chapters.is_empty() && can_open(&self.chapters, it)) {
            Some(pending) => {
                self.open(pending);
                true
            }
            None => false,
        }
    }

    fn open(&mut self, chapter: Chapter) {
        self.heard = vec![chapter.title.clone()];
        self.chapters.push(chapter);
        self.pending = None;
    }

    fn remember(&mut self, title: String) {
        self.heard.push(title);
        let extra = self.heard.len().saturating_sub(HEARD_TOPICS);
        self.heard.drain(..extra);
    }

    /// The model's word alone is not enough: it calls an unrelated name the same
    /// topic too often.
    fn stays(&self, title: &str, same_topic: bool) -> bool {
        let heard: Vec<&str> = self.heard.iter().map(String::as_str).collect();
        let known = overlap(title, &heard);
        known > SAME_TOPIC || same_topic && known > 0.
    }
}

fn can_open(chapters: &[Chapter], pending: &Chapter) -> bool {
    let current = chapters.last().map_or(0, |it| it.start);
    chapters.len() < MOST_CHAPTERS && pending.start >= current + SHORTEST_CHAPTER
}

/// The share of the title's words that are in `names`. A title without words of
/// its own is known.
fn overlap(title: &str, names: &[&str]) -> f32 {
    let words = content_words(title);
    if words.is_empty() {
        return 1.;
    }
    let known: HashSet<String> = names.iter().flat_map(|name| content_words(name)).collect();
    words.intersection(&known).count() as f32 / words.len() as f32
}

pub fn new_words(lines: &[Line], covered: i64) -> usize {
    let fresh = lines.iter().filter(|line| line.end > covered);
    fresh.map(|line| word_count(&line.text)).sum()
}

/// The newest lines after `covered` that fit.
pub fn window(lines: &[Line], covered: i64) -> Option<Window> {
    window_within(lines, covered, PROMPT_CHARS)
}

fn window_within(lines: &[Line], covered: i64, most: usize) -> Option<Window> {
    let mut fresh: Vec<&Line> = lines
        .iter()
        .filter(|line| line.end > covered && !line.text.trim().is_empty())
        .collect();
    fresh.sort_by_key(|line| line.start);
    let first = fresh.first()?;
    let (mut from, mut used) = (fresh.len(), 0);
    for (index, line) in fresh.iter().enumerate().rev() {
        let cost = line.text.chars().count() + 16;
        if used + cost > most && from < fresh.len() {
            break;
        }
        used += cost;
        from = index;
    }
    let text: Vec<String> = fresh[from..]
        .iter()
        .map(|line| written(line, most))
        .collect();
    Some(Window {
        text: text.join("\n"),
        skipped: from > 0,
        start: first.start,
        end: fresh.iter().map(|line| line.end).max()?,
    })
}

fn written(line: &Line, most: usize) -> String {
    let text = cut(line.text.trim(), most);
    format!("[{}] {}: {text}", clock(line.start), line.speaker)
}

/// The vocabulary, the new transcript and only then the current chapter, so that
/// the model names the new lines before it compares them.
pub fn pass_question(window: &Window, current: Option<&str>, terms: &[String]) -> String {
    format!(
        "{}New transcript:\n{}{}\n\nCurrent chapter: {}",
        vocabulary(terms),
        if window.skipped { "[…]\n" } else { "" },
        window.text,
        current.unwrap_or("none yet"),
    )
}

fn vocabulary(terms: &[String]) -> String {
    let terms: Vec<String> = terms
        .iter()
        .map(|term| term.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|term| !term.is_empty())
        .take(MOST_TERMS)
        .map(|term| term.chars().take(40).collect())
        .collect();
    if terms.is_empty() {
        return String::new();
    }
    format!("Names and terms that may appear: {}\n\n", terms.join(", "))
}

struct Numbered {
    number: usize,
    start: i64,
    text: String,
}

/// The lines around the start of a chapter.
pub struct Section {
    pub chapter: usize,
    lines: Vec<Numbered>,
}

/// For each chapter after the first, the lines near its start, between the
/// starts of the ones beside it. The nearest ones when not all fit.
pub fn sections(lines: &[Line], chapters: &[Chapter]) -> Vec<Section> {
    let mut lines: Vec<&Line> = lines
        .iter()
        .filter(|line| !line.text.trim().is_empty())
        .collect();
    lines.sort_by_key(|line| line.start);
    let mut found = Vec::new();
    for chapter in 1..chapters.len() {
        let live = chapters[chapter].start;
        let after = chapters[chapter - 1].start;
        let before = chapters.get(chapter + 1).map_or(i64::MAX, |it| it.start);
        let mut near: Vec<Numbered> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                line.start > after && line.start < before && (line.start - live).abs() <= PASS_EVERY
            })
            .map(|(index, line)| Numbered {
                number: index + 1,
                start: line.start,
                text: format!("L{} {}", index + 1, written(line, LINE_CHARS)),
            })
            .collect();
        near.sort_by_key(|line| (line.start - live).abs());
        let mut used = 0;
        let fits = near.iter().take_while(|line| {
            let first = used == 0;
            used += line.text.chars().count() + 1;
            first || used <= EXCERPT_CHARS
        });
        let fits = fits.count();
        near.truncate(fits);
        near.sort_by_key(|line| line.number);
        if !near.is_empty() {
            found.push(Section {
                chapter,
                lines: near,
            });
        }
    }
    found
}

pub fn refine_question(section: &Section, chapters: &[Chapter], terms: &[String]) -> String {
    let about = |chapter: &Chapter| match &*chapter.summary {
        "" => chapter.title.clone(),
        summary => format!("{} ({summary})", chapter.title),
    };
    let lines: Vec<&str> = section.lines.iter().map(|line| &*line.text).collect();
    format!(
        "{}Chapter before: {}\nChapter after: {}\n\nLines:\n{}\n",
        vocabulary(terms),
        about(&chapters[section.chapter - 1]),
        about(&chapters[section.chapter]),
        lines.join("\n"),
    )
}

/// Where the chapter starts by what the model said is about it: the split that
/// disagrees with the fewest of those lines, the nearest to `live` on a tie, and
/// only later than `after`. An answer that doesn't cover half the lines from
/// `live` on is ignored, for the passes judged them already. None keeps `live`.
pub fn refined_start(section: &Section, about: &[i64], live: i64, after: i64) -> Option<i64> {
    let labels: Vec<bool> = section
        .lines
        .iter()
        .map(|line| about.contains(&(line.number as i64)))
        .collect();
    let now = section.lines.iter().position(|line| line.start >= live);
    let now = now.unwrap_or(labels.len());
    let count = |labels: &[bool], wanted: bool| labels.iter().filter(|it| **it == wanted).count();
    let confirmed = count(&labels[now..], true);
    if confirmed == 0 || confirmed * 2 < labels.len() - now {
        return None;
    }
    let wrong = |split: usize| count(&labels[..split], true) + count(&labels[split..], false);
    let best = (0..labels.len())
        .filter(|index| section.lines[*index].start > after)
        .min_by_key(|index| (wrong(*index), index.abs_diff(now)))?;
    (wrong(best) < wrong(now)).then(|| section.lines[best].start)
}

fn clock(time: i64) -> String {
    let seconds = time.max(0) / 1000;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    match hours {
        0 => format!("{minutes:02}:{:02}", seconds % 60),
        _ => format!("{hours}:{minutes:02}:{:02}", seconds % 60),
    }
}

fn clean_topic(topic: &str) -> String {
    let topic = topic.replace(['*', '#', '_', '`', '"', '“', '”'], "");
    let words: Vec<&str> = topic.split_whitespace().take(TOPIC_WORDS).collect();
    let topic = words.join(" ");
    topic.trim_end_matches(['.', ':', ';', ',']).to_owned()
}

fn clean_summary(summary: &str) -> String {
    let words: Vec<&str> = summary.split_whitespace().collect();
    cut(words.join(" ").trim_matches(['"', '“', '”']), SUMMARY_CHARS)
}

const COMMON: [&str; 21] = [
    "the",
    "and",
    "for",
    "with",
    "about",
    "from",
    "that",
    "this",
    "into",
    "their",
    "our",
    "your",
    "are",
    "was",
    "will",
    "its",
    "discussion",
    "talk",
    "meeting",
    "review",
    "update",
];

fn content_words(text: &str) -> HashSet<String> {
    text.split(|it: char| !it.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3)
        .map(|word| {
            let word = word.to_lowercase();
            match word.strip_suffix('s') {
                Some(one) if one.chars().count() >= 3 => one.to_owned(),
                _ => word,
            }
        })
        .filter(|word| !COMMON.contains(&&**word))
        .collect()
}

/// Chinese and Japanese run the words together.
fn is_unspaced(letter: char) -> bool {
    matches!(letter,
        '\u{3041}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}'
        | '\u{20000}'..='\u{323af}')
}

/// Two characters without spaces count as a word.
fn word_count(text: &str) -> usize {
    let unspaced = text.chars().filter(|it| is_unspaced(*it)).count();
    let spaced = text
        .split(|it: char| it.is_whitespace() || is_unspaced(it))
        .filter(|word| word.contains(char::is_alphanumeric));
    spaced.count() + unspaced / 2
}

fn cut(text: &str, most: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(most) else {
        return text.to_owned();
    };
    let head = &text[..end];
    let head = head
        .rfind(' ')
        .filter(|at| *at > 0)
        .map_or(head, |at| &head[..at]);
    format!("{}…", head.trim_end_matches([',', ';', ':', '.']))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    fn named(title: &str, same_topic: bool) -> Named {
        Named {
            title: title.into(),
            summary: String::new(),
            same_topic,
        }
    }

    fn pass(state: &mut Chaptering, title: &str, start: i64) -> bool {
        state.merge(&named(title, false), start, start + 3 * MINUTE)
    }

    fn line(start: i64, text: &str) -> Line {
        Line {
            start,
            end: start + 5_000,
            speaker: "You".into(),
            text: text.into(),
        }
    }

    fn titles(state: &Chaptering) -> Vec<&str> {
        state.chapters.iter().map(|it| &*it.title).collect()
    }

    #[test]
    fn a_pass_waits_for_time_and_words_and_failures_back_off() {
        let (state, plan) = (Chaptering::default(), Plan::default());
        assert!(!state.is_due(plan, 3 * MINUTE - 1, 100));
        assert!(!state.is_due(plan, 3 * MINUTE, 39));
        assert!(state.is_due(plan, 3 * MINUTE, 40));

        let failed = plan.after(false, 3 * MINUTE);
        assert!(!state.is_due(failed, 3 * MINUTE + 59_000, 100));
        assert!(state.is_due(failed, 4 * MINUTE, 100));
        let again = failed.after(false, 4 * MINUTE);
        assert_eq!(again.retry_at, 6 * MINUTE);
        assert_eq!(again.after(true, 6 * MINUTE), Plan::default());
    }

    #[test]
    fn words_without_spaces_count_too() {
        let chinese = line(0, &"我们今天讨论第三季度的预算和招聘计划。".repeat(5));
        assert!(new_words(&[chinese], 0) >= 40);
        assert_eq!(new_words(&[line(0, "budget, numbers — and plans")], 0), 4);
    }

    #[test]
    fn a_meeting_that_goes_on_without_chapters_opens_one_where_it_goes_on() {
        let mut state = Chaptering::new(Vec::new(), 45 * MINUTE);
        pass(&mut state, "Budget", 45 * MINUTE + 5_000);
        assert_eq!(state.chapters[0].start, 45 * MINUTE + 5_000);
    }

    #[test]
    fn a_topic_opens_a_chapter_on_the_second_pass_dated_at_the_first() {
        let mut state = Chaptering::default();
        assert!(pass(&mut state, "**Budget for Q3.**", 0));
        assert_eq!(titles(&state), ["Budget for Q3"]);
        assert!(!pass(&mut state, "Hiring plan", 3 * MINUTE));
        assert!(pass(&mut state, "Hiring roles", 6 * MINUTE));
        assert_eq!(titles(&state), ["Budget for Q3", "Hiring plan"]);
        assert_eq!(state.chapters[1].start, 3 * MINUTE);
        assert_eq!(state.covered, 9 * MINUTE);
    }

    #[test]
    fn one_pass_away_opens_nothing() {
        let mut state = Chaptering::default();
        pass(&mut state, "Budget", 0);
        pass(&mut state, "Office lunch", 3 * MINUTE);
        state.merge(&named("Budget numbers", true), 6 * MINUTE, 9 * MINUTE);
        pass(&mut state, "Hiring plan", 9 * MINUTE);
        assert_eq!(state.chapters.len(), 1);
    }

    #[test]
    fn a_name_with_the_same_words_stays_and_the_word_of_the_model_is_not_enough() {
        let mut state = Chaptering::default();
        pass(&mut state, "Database migration", 0);
        pass(&mut state, "Database migration rollout", 3 * MINUTE);
        pass(&mut state, "Database migration risks", 6 * MINUTE);
        assert_eq!(state.chapters.len(), 1);
        assert!(state.pending.is_none());
        state.merge(&named("Holiday plans", true), 9 * MINUTE, 12 * MINUTE);
        assert_eq!(state.pending.unwrap().title, "Holiday plans");
    }

    #[test]
    fn a_chapter_lasts_ninety_seconds_at_least() {
        let mut state = Chaptering::default();
        pass(&mut state, "Budget", 0);
        pass(&mut state, "Hiring", MINUTE);
        pass(&mut state, "Hiring", 4 * MINUTE);
        assert_eq!(state.chapters.len(), 1);
        assert_eq!(state.pending.unwrap().start, 4 * MINUTE);
    }

    #[test]
    fn stopping_opens_what_waits_for_a_second_pass() {
        let mut state = Chaptering::default();
        pass(&mut state, "Budget", 0);
        pass(&mut state, "Hiring", 3 * MINUTE);
        assert!(state.close());
        assert_eq!(titles(&state), ["Budget", "Hiring"]);
    }

    #[test]
    fn the_question_has_the_newest_lines_that_fit() {
        let lines = [
            line(0, &"old ".repeat(30)),
            line(10_000, &"covered but long ".repeat(10)),
            line(20_000, "newest words here"),
        ];
        let read = window_within(&lines, 6_000, 60).unwrap();
        assert_eq!((read.skipped, read.start), (true, 10_000));
        assert_eq!(
            pass_question(&read, Some("Budget"), &["Acme".into()]),
            "Names and terms that may appear: Acme\n\nNew transcript:\n[…]\n[00:20] You: newest words here\n\nCurrent chapter: Budget",
        );
    }

    #[test]
    fn a_boundary_moves_to_where_the_model_says_and_only_with_support() {
        let chapter = |title: &str, start| Chapter {
            title: title.into(),
            summary: String::new(),
            start,
        };
        let chapters = [chapter("Budget", 0), chapter("Hiring", 4 * MINUTE)];
        let lines = [
            line(3 * MINUTE, "budget wrap up"),
            line(3 * MINUTE + 30_000, "now about hiring"),
            line(3 * MINUTE + 50_000, "two roles"),
            line(4 * MINUTE, "interviews"),
            line(4 * MINUTE + 30_000, "offers"),
        ];
        let sections = sections(&lines, &chapters);
        let start = |about: &[i64]| refined_start(&sections[0], about, 4 * MINUTE, 0);
        assert_eq!(start(&[2, 3, 4, 5]), Some(3 * MINUTE + 30_000));
        assert_eq!(start(&[1]), None);
        assert_eq!(start(&[]), None);
        let question = refine_question(&sections[0], &chapters, &[]);
        assert!(question.starts_with("Chapter before: Budget\nChapter after: Hiring\n\nLines:\nL1 [03:00] You: budget wrap up\n"));
    }
}
