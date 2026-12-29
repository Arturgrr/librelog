//! The figures of the meetings and the dictations, as the current app counts
//! them. Nothing here leaves the computer.

mod card;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Datelike as _, Days, NaiveDate, TimeZone, Timelike as _, Utc};

pub use card::{Card, CardSection};

const TOP_APPS: usize = 5;
const MINUTE: f64 = 60_000.;

/// The typing speeds time saved can assume, in words a minute.
pub const TYPING_SPEEDS: [u32; 9] = [20, 30, 40, 50, 60, 70, 80, 100, 120];
const USUAL_TYPING_SPEED: u32 = 40;

/// What isn't one of the speeds reads as the usual one.
pub fn typing_speed(stored: f64) -> u32 {
    TYPING_SPEEDS
        .into_iter()
        .find(|speed| f64::from(*speed) == stored)
        .unwrap_or(USUAL_TYPING_SPEED)
}

/// A transcript with words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    pub meeting: String,
    pub started_at_ms: i64,
    pub created_at: String,
    pub duration_ms: f64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Range {
    #[default]
    All,
    Month,
    Week,
}

/// A day of the calendar and how much was done in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub conversations: usize,
    pub hours: f64,
    pub active_days: usize,
    /// Weeks in a row with a conversation.
    pub streak: usize,
    /// The last year, from the start of a week.
    pub days: Vec<Day>,
    /// By the day of the week a conversation started, from the first day of the
    /// week. 0 is Sunday.
    pub weekdays: [(u32, usize); 7],
    pub median_minutes: Option<f64>,
    pub timed: usize,
    pub conversation_days: usize,
}

fn week_start(date: NaiveDate, sunday_first: bool) -> NaiveDate {
    let weekday = date.weekday();
    let back = if sunday_first {
        weekday.num_days_from_sunday()
    } else {
        weekday.num_days_from_monday()
    };
    date - Days::new(back.into())
}

fn last_year(today: NaiveDate, sunday_first: bool, count: impl Fn(NaiveDate) -> usize) -> Vec<Day> {
    week_start(today - Days::new(364), sunday_first)
        .iter_days()
        .take_while(|date| *date <= today)
        .map(|date| Day {
            date,
            count: count(date),
        })
        .collect()
}

pub fn activity<Tz: TimeZone>(
    records: &[Conversation],
    now: &DateTime<Tz>,
    sunday_first: bool,
    range: Range,
) -> Activity {
    let today = now.date_naive();
    let now_ms = now.timestamp_millis();
    let cutoff = match range {
        Range::All => NaiveDate::MIN,
        Range::Month => today - Days::new(29),
        Range::Week => today - Days::new(6),
    };
    let mut by_day: BTreeMap<NaiveDate, BTreeSet<&str>> = BTreeMap::new();
    let mut weeks = BTreeSet::new();
    let mut first: HashMap<&str, DateTime<Tz>> = HashMap::new();
    let mut spans: HashMap<&str, Vec<(f64, f64)>> = HashMap::new();
    for record in records {
        let started = if record.started_at_ms > 0 {
            DateTime::from_timestamp_millis(record.started_at_ms)
        } else {
            read(&record.created_at)
        };
        let Some(started) = started.filter(|at| at.timestamp_millis() <= now_ms) else {
            continue;
        };
        let at = started.with_timezone(&now.timezone());
        let (day, meeting) = (at.date_naive(), record.meeting.as_str());
        by_day.entry(day).or_default().insert(meeting);
        weeks.insert(week_start(day, sunday_first));
        if day < cutoff {
            continue;
        }
        let began = first.entry(meeting).or_insert_with(|| at.clone());
        if at < *began {
            *began = at;
        }
        if record.duration_ms > 0. && record.duration_ms.is_finite() {
            let start = started.timestamp_millis() as f64;
            let end = (start + record.duration_ms).min(now_ms as f64);
            spans.entry(meeting).or_default().push((start, end));
        }
    }

    let mut durations: Vec<f64> = spans
        .into_values()
        .map(|mut spans| {
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut whole, mut until) = (0., 0f64);
            for (start, end) in spans {
                whole += (end - start.max(until)).max(0.);
                until = until.max(end);
            }
            whole
        })
        .collect();
    let whole: f64 = durations.iter().sum();
    durations.retain(|duration| *duration > 0.);
    durations.sort_by(f64::total_cmp);
    let middle = durations.len() / 2;
    let median = match durations.len() {
        0 => None,
        count if count % 2 == 1 => Some(durations[middle]),
        _ => Some((durations[middle - 1] + durations[middle]) / 2.),
    };

    let offset = u32::from(!sunday_first);
    let mut weekdays: [(u32, usize); 7] =
        std::array::from_fn(|index| ((index as u32 + offset) % 7, 0));
    for began in first.values() {
        let day = began.weekday().num_days_from_sunday();
        weekdays[((day + 7 - offset) % 7) as usize].1 += 1;
    }

    let mut week = week_start(today, sunday_first);
    if !weeks.contains(&week) {
        week = week - Days::new(7);
    }
    let mut streak = 0;
    while weeks.contains(&week) {
        streak += 1;
        week = week - Days::new(7);
    }

    let conversation_days: BTreeSet<_> = first.values().map(DateTime::date_naive).collect();
    Activity {
        conversations: first.len(),
        hours: whole / (60. * MINUTE),
        active_days: by_day.range(cutoff..).count(),
        streak,
        days: last_year(today, sunday_first, |date| {
            by_day.get(&date).map_or(0, BTreeSet::len)
        }),
        weekdays,
        median_minutes: median.map(|median| median / MINUTE),
        timed: durations.len(),
        conversation_days: conversation_days.len(),
    }
}

fn read(date: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(date)
        .ok()
        .map(|date| date.with_timezone(&Utc))
}

/// A dictation of the history, without its text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    pub created_at: String,
    pub duration_ms: f64,
    pub app: String,
    pub app_id: String,
    pub words: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dictated {
    pub dictations: usize,
    pub words: usize,
    pub words_per_minute: Option<u32>,
    pub streak: usize,
    pub active_days: usize,
    /// What typing the words would have taken, less the time spent speaking
    /// them, of the dictations with a known duration.
    pub saved_ms: f64,
    pub hours: [usize; 24],
    /// The earliest one on a tie.
    pub busiest_hour: Option<usize>,
    pub days: Vec<Day>,
    pub top_apps: Vec<(String, usize)>,
}

pub fn dictated<Tz: TimeZone>(
    rows: &[Spoken],
    now: &DateTime<Tz>,
    sunday_first: bool,
    typing_speed: u32,
) -> Dictated {
    #[derive(Default)]
    struct App<'a> {
        name: &'a str,
        id: &'a str,
        latest: &'a str,
        count: usize,
    }
    let (mut words, mut timed_words, mut timed_ms) = (0, 0, 0.);
    let mut by_day: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    let mut hours = [0; 24];
    let mut apps: HashMap<(bool, &str), App> = HashMap::new();
    for row in rows {
        words += row.words;
        if row.duration_ms > 0. && row.duration_ms.is_finite() {
            timed_words += row.words;
            timed_ms += row.duration_ms;
        }
        if let Some(at) = read(&row.created_at) {
            let at = at.with_timezone(&now.timezone());
            *by_day.entry(at.date_naive()).or_default() += 1;
            hours[at.hour() as usize] += 1;
        }
        let (id, name) = (row.app_id.trim(), row.app.trim());
        let key = match (id, name) {
            ("", "") => continue,
            ("", name) => (false, name),
            (id, _) => (true, id),
        };
        let app = apps.entry(key).or_default();
        app.id = id;
        app.count += 1;
        if !name.is_empty() && row.created_at.as_str() >= app.latest {
            app.name = name;
            app.latest = &row.created_at;
        }
    }

    let today = now.date_naive();
    let mut day = today;
    if !by_day.contains_key(&day) {
        day = day - Days::new(1);
    }
    let mut streak = 0;
    while by_day.contains_key(&day) {
        streak += 1;
        day = day - Days::new(1);
    }

    let busiest = hours.iter().copied().max().filter(|most| *most > 0);
    let mut top_apps: Vec<_> = apps
        .into_values()
        .map(|app| {
            let name = if app.name.is_empty() {
                app.id
            } else {
                app.name
            };
            (name.to_owned(), app.count)
        })
        .collect();
    top_apps.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    top_apps.truncate(TOP_APPS);

    let timed_words = timed_words as f64;
    Dictated {
        dictations: rows.len(),
        words,
        words_per_minute: (timed_ms > 0.)
            .then(|| (timed_words / (timed_ms / MINUTE)).round() as u32),
        streak,
        active_days: by_day.len(),
        saved_ms: (timed_words / f64::from(typing_speed) * MINUTE - timed_ms).max(0.),
        hours,
        busiest_hour: busiest.and_then(|most| hours.iter().position(|count| *count == most)),
        days: last_year(today, sunday_first, |date| {
            by_day.get(&date).copied().unwrap_or(0)
        }),
        top_apps,
    }
}

/// How full a day is drawn against the busiest one, from 0 to 4.
pub fn level(count: usize, peak: usize) -> usize {
    if count == 0 || peak == 0 {
        return 0;
    }
    (count * 4).div_ceil(peak).min(4)
}

/// Also of languages without spaces between words.
pub fn count_words(text: &str) -> usize {
    use icu_segmenter::{WordSegmenter, options::WordBreakInvariantOptions};
    let segmenter = WordSegmenter::new_auto(WordBreakInvariantOptions::default());
    segmenter
        .segment_str(text)
        .iter_with_word_type()
        .filter(|(_, kind)| kind.is_word_like())
        .count()
}
