//! `librelog meetings dashboard`: a live view of the meeting being recorded,
//! redrawn in the terminal as it goes: how long it has been recording, the
//! last turns heard and the end of its note. A line typed and sent with Enter
//! becomes a timestamped note (`add_live_note`), to mark a moment. Plain ANSI
//! redraws rather than a TUI library, which the CLI doesn't depend on.

use std::io::{IsTerminal, Write};
use std::time::Duration;

use anlg_agent_access::{LiveNoteInput, LiveTranscript, LiveTranscriptInput};
use anlg_db_core::Db;

use crate::{Error, Result};

const TURNS: usize = 12;
const NOTE_LINES: usize = 6;
const WIDTH: usize = 100;

pub struct View {
    pub live: Option<LiveTranscript>,
    pub note: Vec<String>,
    pub now_ms: i64,
    pub message: Option<String>,
}

pub async fn run(db: &Db, interval: Duration) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        return Err(Error::InvalidRequest(
            "the dashboard draws in a terminal; use `meetings live --follow` to print the transcript elsewhere".into(),
        ));
    }
    let (lines, mut typed) = tokio::sync::mpsc::unbounded_channel::<String>();
    // Blocking stdin reads stay off the runtime; the thread ends with the process.
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(std::io::Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let pool = db.pool();
    let mut message = None;
    let mut drawn = String::new();
    loop {
        let live = match anlg_agent_access::live_transcript(
            pool,
            LiveTranscriptInput { minutes: Some(5) },
        )
        .await
        {
            Ok(live) => Some(live),
            Err(anlg_agent_access::Error::NotFound(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let note = match &live {
            Some(live) => note_tail(db, &live.meeting_id).await?,
            None => Vec::new(),
        };
        let frame = render(&View {
            live,
            note,
            now_ms: now_ms(),
            message: message.clone(),
        });
        if frame != drawn {
            let mut stdout = std::io::stdout().lock();
            stdout
                .write_all(format!("\x1b[2J\x1b[H{frame}\n> ").as_bytes())
                .and_then(|()| stdout.flush())
                .map_err(|error| Error::operation("write output", error.to_string()))?;
            drawn = frame;
        }
        tokio::select! {
            () = tokio::time::sleep(interval) => {}
            Some(line) = typed.recv() => {
                if line.trim().is_empty() {
                    continue;
                }
                message = Some(match anlg_agent_access::add_live_note(
                    pool,
                    LiveNoteInput { text: line, author: None },
                )
                .await
                {
                    Ok(note) => format!("Noted: {}", note.markdown),
                    Err(anlg_agent_access::Error::NotFound(_)) => {
                        "Nothing is recording; the note was not saved.".into()
                    }
                    Err(error) => format!("The note was not saved: {error}"),
                });
            }
        }
    }
}

async fn note_tail(db: &Db, meeting_id: &str) -> Result<Vec<String>> {
    let meeting = anlg_agent_access::get_meeting(
        db.pool(),
        anlg_agent_access::GetMeetingInput {
            meeting_id: meeting_id.to_string(),
        },
    )
    .await?;
    let lines: Vec<String> = meeting
        .note
        .map(|note| note.markdown)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    Ok(lines[lines.len().saturating_sub(NOTE_LINES)..].to_vec())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

fn clip(text: &str) -> String {
    if text.chars().count() <= WIDTH {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(WIDTH - 1).collect();
    clipped.push('…');
    clipped
}

pub fn render(view: &View) -> String {
    let rule = "─".repeat(40);
    let mut out = Vec::new();
    match &view.live {
        None => out.push("○ Not recording. Waiting for Librelog to record a meeting…".to_string()),
        Some(live) => {
            let seconds = (view.now_ms - live.recording_started_at_ms).max(0) / 1_000;
            let title = match live.title.trim() {
                "" => "Untitled meeting",
                title => title,
            };
            out.push(format!(
                "● Recording  {}  {}:{:02}:{:02}",
                clip(title),
                seconds / 3_600,
                seconds / 60 % 60,
                seconds % 60
            ));
            out.push(rule.clone());
            if live.turns.is_empty() {
                out.push("Nothing has been said yet.".into());
            }
            for turn in &live.turns[live.turns.len().saturating_sub(TURNS)..] {
                out.push(clip(&match &turn.speaker {
                    Some(speaker) => format!("{speaker}: {}", turn.text),
                    None => turn.text.clone(),
                }));
            }
            out.push(rule.clone());
            out.push("Note".into());
            if view.note.is_empty() {
                out.push("(empty)".into());
            }
            out.extend(view.note.iter().map(|line| clip(line)));
        }
    }
    out.push(rule);
    out.push("Type a note and press Enter to add it, stamped with the time. Ctrl+C quits.".into());
    if let Some(message) = &view.message {
        out.push(clip(message));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_recording_time_the_last_turns_and_the_note() {
        let live = LiveTranscript {
            meeting_id: "m".into(),
            title: "Weekly sync".into(),
            recording_started_at_ms: 0,
            minutes: 5,
            last_word_end_ms: Some(1),
            text: String::new(),
            turns: (0..20)
                .map(|n| anlg_agent_access::LiveTurn {
                    speaker: Some("Ana".into()),
                    text: format!("point {n}"),
                    start_ms: n,
                    end_ms: n,
                })
                .collect(),
        };
        let frame = render(&View {
            live: Some(live),
            note: vec!["**[01:00]** Decision".into()],
            now_ms: 3_725_000,
            message: Some("Noted".into()),
        });
        assert!(
            frame.contains("● Recording  Weekly sync  1:02:05"),
            "{frame}"
        );
        assert!(frame.contains("Ana: point 19"));
        assert!(!frame.contains("Ana: point 7\n"));
        assert!(frame.contains("**[01:00]** Decision"));
        assert!(frame.ends_with("Noted"));

        let idle = render(&View {
            live: None,
            note: Vec::new(),
            now_ms: 0,
            message: None,
        });
        assert!(idle.starts_with("○ Not recording"));
    }
}
