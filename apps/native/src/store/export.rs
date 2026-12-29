use std::path::{Path, PathBuf};

use anlg_agent_access::{SubtitleFormat, SubtitleTurn, subtitles};
use anlg_db_core::Db;
use anlg_export_core::{ExportInput, ExportMetadata, Transcript as Said, TranscriptItem};
use anyhow::Context as _;
use regex::Regex;

use super::{Transcript, summary::read_document};
use crate::i18n::{date_text, time_text, tr, whole_weekday_name};

/// A file that a note can become.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FileKind {
    Pdf,
    Docx,
    Txt,
    Md,
    Org,
    Srt,
    Vtt,
}

impl FileKind {
    pub const ALL: [Self; 7] = [
        Self::Pdf,
        Self::Docx,
        Self::Txt,
        Self::Md,
        Self::Org,
        Self::Srt,
        Self::Vtt,
    ];

    /// How the settings and the name of the file say it.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Txt => "txt",
            Self::Md => "md",
            Self::Org => "org",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Docx => "Word",
            Self::Txt => "TXT",
            Self::Md => "Markdown",
            Self::Org => "Org",
            Self::Srt => "SRT",
            Self::Vtt => "WebVTT",
        }
    }

    pub fn is_subtitles(self) -> bool {
        matches!(self, Self::Srt | Self::Vtt)
    }
}

/// What goes in the file.
#[derive(Clone, Debug)]
pub struct Export {
    pub kind: FileKind,
    pub memo: bool,
    /// The page that is exported as the summary.
    pub summary: Option<String>,
    pub transcript: bool,
    /// Whether subtitles say who speaks.
    pub speakers: bool,
}

struct Note {
    title: String,
    date: String,
    people: Vec<String>,
    duration: Option<String>,
    memo: String,
    summary: String,
    said: Vec<(Option<String>, String)>,
}

/// Writes the note in `folder` and says which file it is.
pub async fn export_note(
    db: &Db,
    id: &str,
    transcript: &Transcript,
    export: Export,
    folder: &Path,
) -> anyhow::Result<PathBuf> {
    let note = load(db, id, transcript, &export).await?;
    let stamp = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S-%3fZ");
    let extension = export.kind.extension();
    let path = folder.join(format!("{}_{stamp}.{extension}", file_name(&note.title)));
    let text = match export.kind {
        FileKind::Pdf | FileKind::Docx => {
            let (kind, file) = (export.kind, path.clone());
            tokio::task::spawn_blocking(move || match kind {
                FileKind::Pdf => anlg_export_core::export_pdf(&file, document(note)),
                _ => anlg_export_core::export_docx(&file, document(note)),
            })
            .await??;
            return Ok(path);
        }
        FileKind::Srt => cues(transcript, SubtitleFormat::Srt, export.speakers),
        FileKind::Vtt => cues(transcript, SubtitleFormat::Vtt, export.speakers),
        FileKind::Txt => plain(&note),
        FileKind::Org => org(&note),
        FileKind::Md => frontmatter(db, id).await + &markdown(&note),
    };
    tokio::fs::write(&path, text).await?;
    Ok(path)
}

/// Fields for Obsidian and scripts. A file without them is still a file.
async fn frontmatter(db: &Db, id: &str) -> String {
    let input = anlg_agent_access::GetMeetingInput {
        meeting_id: id.to_owned(),
    };
    match anlg_agent_access::get_meeting(db.pool(), input).await {
        Ok(meeting) => meeting.frontmatter(),
        Err(_) => String::new(),
    }
}

pub fn file_name(title: &str) -> String {
    let title = match title.trim() {
        "" => tr("Untitled").to_string(),
        title => title.to_owned(),
    };
    title.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_")
}

async fn load(db: &Db, id: &str, transcript: &Transcript, export: &Export) -> anyhow::Result<Note> {
    let (title, created): (String, String) = sqlx::query_as(
        "SELECT title, created_at FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(db.pool())
    .await?
    .context("the note is gone")?;
    let people: Vec<String> = sqlx::query_scalar(
        "SELECT COALESCE(NULLIF(human.name, ''), person.display_name) AS name
         FROM session_participants AS person
         LEFT JOIN humans AS human
           ON human.id = person.human_id AND human.deleted_at IS NULL
         WHERE person.session_id = ? AND person.deleted_at IS NULL
           AND person.source <> 'excluded' AND name <> ''
         ORDER BY name",
    )
    .bind(id)
    .fetch_all(db.pool())
    .await?;
    let (began, ended): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT MIN(started_at_ms), MAX(ended_at_ms) FROM transcripts
         WHERE session_id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_one(db.pool())
    .await?;
    let memo = if export.memo {
        text_of(db, id, "kind = 'note'", "").await?
    } else {
        String::new()
    };
    let summary = match &export.summary {
        Some(page) => text_of(db, id, "id = ?2", page).await?,
        None => String::new(),
    };
    let date = chrono::DateTime::parse_from_rfc3339(&created).map(|date| {
        let date = date.with_timezone(&chrono::Local).naive_local();
        let (day, time) = (date.date(), date.time());
        let weekday = whole_weekday_name(day);
        format!("{weekday}, {} {}", date_text(day), time_text(time))
    });
    let said = if export.transcript {
        let turns = transcript.turns.iter();
        turns
            .map(|turn| {
                let speaker = turn.speaker.as_ref();
                (speaker.map(|one| one.name().to_string()), turn.text.clone())
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(Note {
        title: match title.trim() {
            "" => tr("Untitled").to_string(),
            _ => title,
        },
        date: date.unwrap_or_default(),
        people,
        duration: began
            .zip(ended)
            .filter(|(began, ended)| ended > began)
            .map(|(began, ended)| length(ended - began)),
        memo,
        summary,
        said,
    })
}

async fn text_of(db: &Db, note: &str, which: &str, page: &str) -> anyhow::Result<String> {
    let query = if which.starts_with("kind") {
        "SELECT body, body_format FROM session_documents
         WHERE session_id = ?1 AND kind = 'note' AND deleted_at IS NULL"
    } else {
        "SELECT body, body_format FROM session_documents
         WHERE session_id = ?1 AND id = ?2 AND deleted_at IS NULL"
    };
    let found: Option<(String, String)> = sqlx::query_as(query)
        .bind(note)
        .bind(page)
        .fetch_optional(db.pool())
        .await?;
    let text = found.map(|(body, format)| read_document(&body, &format).1);
    Ok(text.unwrap_or_default().trim().to_owned())
}

fn length(milliseconds: i64) -> String {
    let minutes = milliseconds / 60_000;
    match minutes / 60 {
        0 => format!("{minutes}m"),
        hours => format!("{hours}h {}m", minutes % 60),
    }
}

fn document(note: Note) -> ExportInput {
    let items: Vec<_> = note
        .said
        .into_iter()
        .map(|(speaker, text)| TranscriptItem { speaker, text })
        .collect();
    ExportInput {
        enhanced_md: note.summary,
        memo_md: Some(note.memo).filter(|memo| !memo.is_empty()),
        transcript: (!items.is_empty()).then_some(Said { items }),
        metadata: Some(ExportMetadata {
            title: note.title,
            created_at: note.date,
            participants: note.people,
            event_title: None,
            duration: note.duration,
        }),
    }
}

fn cues(transcript: &Transcript, format: SubtitleFormat, speakers: bool) -> String {
    let turns = transcript.turns.iter().filter_map(|turn| {
        let (first, last) = (turn.words.first()?, turn.words.last()?);
        Some(SubtitleTurn {
            speaker: turn.speaker.as_ref().map(|one| one.name().to_string()),
            text: turn.text.clone(),
            start_ms: first.start,
            end_ms: last.end,
            words: turn
                .words
                .iter()
                .map(|word| {
                    let text = format!(" {}", &turn.text[word.range.clone()]);
                    (text, word.start, word.end)
                })
                .collect(),
        })
    });
    subtitles(turns.collect(), 0, format, speakers)
}

impl Note {
    fn spoken(&self) -> String {
        let turns = self.said.iter().map(|(speaker, text)| match speaker {
            Some(speaker) => format!("{speaker}: {text}"),
            None => text.clone(),
        });
        turns.collect::<Vec<_>>().join("\n\n")
    }

    /// The parts that have a text, with their names.
    fn parts(&self, shape: impl Fn(&str) -> String) -> Vec<(String, String)> {
        let parts = [
            (tr("Memo"), shape(&self.memo)),
            (tr("Summary"), shape(&self.summary)),
            (tr("Transcript"), self.spoken()),
        ];
        parts
            .into_iter()
            .filter(|(_, text)| !text.is_empty())
            .map(|(name, text)| (name.to_string(), text))
            .collect()
    }

    /// What is known of the meeting, each with its name.
    fn facts(&self) -> Vec<(String, String)> {
        let mut facts = Vec::new();
        if !self.date.is_empty() {
            facts.push((tr("Created").to_string(), self.date.clone()));
        }
        if !self.people.is_empty() {
            facts.push((tr("Participants").to_string(), self.people.join(", ")));
        }
        if let Some(duration) = &self.duration {
            facts.push((tr("Duration").to_string(), duration.clone()));
        }
        facts
    }
}

fn markdown(note: &Note) -> String {
    let mut lines = vec![format!("# {}", note.title)];
    lines.extend(
        note.facts()
            .iter()
            .map(|(name, fact)| format!("- {name}: {fact}")),
    );
    for (name, text) in note.parts(str::to_owned) {
        lines.extend([String::new(), format!("## {name}"), text]);
    }
    lines.join("\n")
}

fn plain(note: &Note) -> String {
    let mut lines = vec![
        note.title.clone(),
        "=".repeat(note.title.chars().count()),
        note.date.clone(),
    ];
    lines.retain(|line| !line.is_empty());
    let facts = note.facts();
    let more = facts.iter().filter(|(_, fact)| *fact != note.date);
    lines.extend(more.map(|(name, fact)| format!("{name}: {fact}")));
    for (name, text) in note.parts(without_marks) {
        let line = "-".repeat(name.chars().count());
        lines.extend([String::new(), name, line, text]);
    }
    lines.join("\n")
}

fn org(note: &Note) -> String {
    let mut lines = vec![format!("#+TITLE: {}", note.title)];
    if !note.date.is_empty() {
        lines.push(format!("#+DATE: {}", note.date));
    }
    lines.extend([String::new(), format!("* {}", tr("Metadata"))]);
    lines.extend(
        note.facts()
            .iter()
            .map(|(name, fact)| format!("- {name} :: {fact}")),
    );
    for (name, text) in note.parts(org_marks) {
        lines.extend([String::new(), format!("* {name}"), text]);
    }
    lines.join("\n")
}

fn replaced(text: &str, rules: &[(&str, &str)]) -> String {
    let mut text = text.to_owned();
    for (find, with) in rules {
        let find = Regex::new(find).expect("a rule that is always the same");
        text = find.replace_all(&text, *with).into_owned();
    }
    text.trim().to_owned()
}

fn without_marks(text: &str) -> String {
    replaced(
        text,
        &[
            (r"(?m)^#{1,6}\s+", ""),
            (r"\[([^\]]+)\]\(([^)]+)\)", "$1 ($2)"),
            (r"(?m)^[ \t]*[-*+]\s+", "• "),
            (r"(?m)^[ \t]*\d+\.\s+", ""),
            (r"\*\*(.*?)\*\*", "$1"),
            (r"\*(.*?)\*", "$1"),
            (r"__(.*?)__", "$1"),
            (r"\b_(.*?)_\b", "$1"),
            (r"`([^`]+)`", "$1"),
            (r"\n{3,}", "\n\n"),
        ],
    )
}

fn org_marks(text: &str) -> String {
    let headings = Regex::new(r"(?m)^(#{1,6})\s+").expect("a rule that is always the same");
    let text = headings.replace_all(text, |found: &regex::Captures| {
        format!("{} ", "*".repeat(found[1].len()))
    });
    replaced(
        &text,
        &[
            (r"\[([^\]]+)\]\(([^)]+)\)", "[[$2][$1]]"),
            (r"\*\*(.*?)\*\*", "*$1*"),
            (r"__(.*?)__", "*$1*"),
            (r"`([^`]+)`", "~$1~"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, create_note, load_transcript, rename_note};

    #[test]
    fn a_note_becomes_each_kind_of_file() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let out = folder.path().to_owned();
        store.block_on(|db| async move {
            let id = create_note(&db, "").await.unwrap();
            rename_note(&db, &id, "Weekly: a/b").await.unwrap();
            sqlx::query("UPDATE session_documents SET body = ?, body_format = 'markdown' WHERE session_id = ?")
                .bind("## Plan\n\n- **Ship** it")
                .bind(&id)
                .execute(db.pool())
                .await
                .unwrap();
            sqlx::query(
                r#"INSERT INTO transcripts (id, session_id, started_at_ms, ended_at_ms, words_json)
                   VALUES ('t1', ?, 1000, 3661000, '[
                     {"id":"a","text":"Good","start_ms":0,"end_ms":400,"channel":1},
                     {"id":"b","text":"morning.","start_ms":500,"end_ms":900,"channel":1}]')"#,
            )
            .bind(&id)
            .execute(db.pool())
            .await
            .unwrap();
            let said = load_transcript(&db, &id, true, "en").await.unwrap();
            let mut texts = Vec::new();
            for kind in FileKind::ALL {
                let export = Export {
                    kind,
                    memo: true,
                    summary: None,
                    transcript: true,
                    speakers: true,
                };
                let path = export_note(&db, &id, &said, export, &out).await.unwrap();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                assert!(name.starts_with("Weekly_ a_b_"), "{name}");
                texts.push(std::fs::read(path).unwrap());
            }
            let text = |at: usize| String::from_utf8(texts[at].clone()).unwrap();
            assert!(texts[0].starts_with(b"%PDF"));
            assert!(texts[1].starts_with(b"PK"));
            assert!(text(2).contains("• Ship it"));
            assert!(text(2).contains("Duration: 1h 1m"));
            assert!(text(3).starts_with("---\n"));
            assert!(text(3).contains("## Plan"));
            assert!(text(3).contains("## Transcript\nSpeaker 1: Good morning."));
            assert!(text(4).contains("** Plan"));
            assert!(text(4).contains("*Ship* it"));
            assert_eq!(
                text(5),
                "1\n00:00:00,000 --> 00:00:00,900\nSpeaker 1: Good morning.\n\n"
            );
            assert!(text(6).starts_with("WEBVTT\n\n00:00:00.000 --> 00:00:00.900\n<v Speaker 1>"));
        });
    }
}
