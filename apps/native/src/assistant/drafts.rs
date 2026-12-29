use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeDelta, TimeZone as _, Utc};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;

/// Mail apps and Windows refuse longer links.
const LONGEST_LINK: usize = 2_000;
const CUT: &str = "\n\n[…]";
/// What `encodeURIComponent` leaves as it is.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');
const ADDRESS: &AsciiSet = &COMPONENT.remove(b'@');

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct EmailDraft {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
}

impl EmailDraft {
    /// A link that opens it in the mail app, and whether its text had to be cut
    /// to fit.
    pub fn link(&self) -> (String, bool) {
        let whole = self.link_with(&self.body);
        if whole.len() <= LONGEST_LINK {
            return (whole, false);
        }
        let ends: Vec<usize> = self.body.char_indices().map(|(at, _)| at).collect();
        let fits = |end: &usize| {
            self.link_with(&format!("{}{CUT}", &self.body[..*end]))
                .len()
                <= LONGEST_LINK
        };
        let count = ends.partition_point(fits);
        let end = ends.get(count.saturating_sub(1)).copied().unwrap_or(0);
        let body = format!("{}{CUT}", self.body[..end].trim_end());
        (self.link_with(&body), true)
    }

    fn link_with(&self, body: &str) -> String {
        let text = |text: &str| {
            let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
            utf8_percent_encode(&text, COMPONENT).to_string()
        };
        let addresses = |list: &[String]| {
            let list = list.iter().map(|it| it.trim()).filter(|it| !it.is_empty());
            let list = list.map(|it| utf8_percent_encode(it, ADDRESS).to_string());
            list.collect::<Vec<_>>().join(",")
        };
        let query: Vec<String> = [
            (!self.cc.is_empty()).then(|| format!("cc={}", addresses(&self.cc))),
            (!self.subject.is_empty()).then(|| format!("subject={}", text(&self.subject))),
            (!body.is_empty()).then(|| format!("body={}", text(body))),
        ]
        .into_iter()
        .flatten()
        .collect();
        let query = if query.is_empty() {
            String::new()
        } else {
            format!("?{}", query.join("&"))
        };
        format!("mailto:{}{query}", addresses(&self.to))
    }

    /// The whole draft as text, to copy.
    pub fn text(&self) -> String {
        if self.subject.trim().is_empty() {
            self.body.clone()
        } else {
            format!("{}\n\n{}", self.subject, self.body)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventDraft {
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub description: String,
    pub location: String,
    pub attendees: Vec<String>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct EventInput {
    title: String,
    start: String,
    duration_minutes: f64,
    description: String,
    location: String,
    attendees: Vec<String>,
}

impl Default for EventInput {
    fn default() -> Self {
        Self {
            title: String::new(),
            start: String::new(),
            duration_minutes: 30.,
            description: String::new(),
            location: String::new(),
            attendees: Vec::new(),
        }
    }
}

/// Without an offset, the time is the person's.
fn read_time(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Some(time.to_utc());
    }
    let local = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok());
    if let Some(local) = local {
        return Some(Local.from_local_datetime(&local).earliest()?.to_utc());
    }
    let day = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc())
}

impl EventDraft {
    /// The event that a tool's input describes, or why it can't be one.
    pub fn read(input: &serde_json::Value) -> Result<Self, String> {
        let input = EventInput::deserialize(input).map_err(|error| error.to_string())?;
        let start = read_time(&input.start).ok_or_else(|| {
            format!(
                "\"{}\" is not a date and time. Use ISO 8601, such as 2026-12-03T15:00.",
                input.start
            )
        })?;
        let minutes = input.duration_minutes;
        if !(minutes > 0. && minutes <= 24. * 60.) {
            return Err("durationMinutes must be between 1 and 1440.".into());
        }
        let title = match input.title.trim() {
            "" => "Follow-up",
            title => title,
        };
        Ok(Self {
            title: title.into(),
            start,
            end: start + TimeDelta::milliseconds((minutes * 60_000.) as i64),
            description: input.description,
            location: input.location,
            attendees: input.attendees,
        })
    }

    /// A file with the event, which calendar apps import.
    pub fn file(&self, now: DateTime<Utc>, id: &str) -> String {
        let date = |time: DateTime<Utc>| time.format("%Y%m%dT%H%M%SZ").to_string();
        let text = |text: &str| {
            text.replace('\\', "\\\\")
                .replace(';', "\\;")
                .replace(',', "\\,")
                .replace("\r\n", "\\n")
                .replace('\n', "\\n")
        };
        let mut lines = vec![
            "BEGIN:VCALENDAR".into(),
            "VERSION:2.0".into(),
            "PRODID:-//Librelog//Follow-up//EN".into(),
            "CALSCALE:GREGORIAN".into(),
            "METHOD:PUBLISH".into(),
            "BEGIN:VEVENT".into(),
            format!("UID:{id}@librelog"),
            format!("DTSTAMP:{}", date(now)),
            format!("DTSTART:{}", date(self.start)),
            format!("DTEND:{}", date(self.end)),
            format!("SUMMARY:{}", text(&self.title)),
        ];
        for (name, value) in [
            ("DESCRIPTION", &self.description),
            ("LOCATION", &self.location),
        ] {
            if !value.is_empty() {
                lines.push(format!("{name}:{}", text(value)));
            }
        }
        let attendees = self.attendees.iter().map(|it| it.trim());
        lines.extend(
            attendees
                .filter(|it| !it.is_empty())
                .map(|address| format!("ATTENDEE;RSVP=TRUE:mailto:{address}")),
        );
        lines.extend(["END:VEVENT".into(), "END:VCALENDAR".into()]);
        lines.iter().map(|line| fold(line) + "\r\n").collect()
    }
}

/// Lines hold at most 75 bytes; a longer one goes on after a space.
fn fold(line: &str) -> String {
    let mut folded = String::new();
    let mut size = 0;
    for letter in line.chars() {
        if size + letter.len_utf8() > 75 {
            folded.push_str("\r\n ");
            size = 1;
        }
        folded.push(letter);
        size += letter.len_utf8();
    }
    folded
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_mail_link_is_cut_to_what_mail_apps_take() {
        let draft = EmailDraft {
            to: vec!["ana+x@example.com ".into()],
            cc: vec!["bia@example.com".into()],
            subject: "Olá & tchau".into(),
            body: "one\ntwo".into(),
        };
        assert_eq!(
            draft.link(),
            (
                "mailto:ana%2Bx@example.com?cc=bia@example.com&subject=Ol%C3%A1%20%26%20tchau&body=one%0D%0Atwo"
                    .into(),
                false
            )
        );
        let long = EmailDraft {
            body: "é ".repeat(3_000),
            ..draft
        };
        let (link, cut) = long.link();
        assert!(cut && link.len() <= LONGEST_LINK && link.len() > LONGEST_LINK - 20);
        assert!(link.ends_with("%5B%E2%80%A6%5D"));
    }

    #[test]
    fn an_event_becomes_a_file_with_folded_lines() {
        let event = EventDraft::read(&json!({
            "title": "Review; plans, more",
            "start": "2026-12-03T15:00:00-03:00",
            "description": "ã".repeat(60),
            "attendees": ["ana@example.com"],
        }))
        .unwrap();
        let file = event.file(DateTime::UNIX_EPOCH, "id");
        assert!(file.contains("DTSTART:20261203T180000Z\r\nDTEND:20261203T183000Z\r\n"));
        assert!(file.contains("SUMMARY:Review\\; plans\\, more\r\n"));
        assert!(file.split("\r\n").all(|line| line.len() <= 75));
        assert!(EventDraft::read(&json!({"title": "x", "start": "soon"})).is_err());
        assert!(
            EventDraft::read(&json!({"start": "2026-12-03T15:00", "durationMinutes": 0})).is_err()
        );
    }
}
