use std::io::Write;
use std::time::Duration;

use anlg_agent_access::{LiveTranscript, LiveTranscriptInput, LiveTurn};
use anlg_db_core::Db;

use crate::{Error, Result, output};

pub async fn run(db: &Db, minutes: u32, follow: bool, interval: u64, json: bool) -> Result<()> {
    if !follow {
        let live = anlg_agent_access::live_transcript(
            db.pool(),
            LiveTranscriptInput {
                minutes: Some(minutes),
            },
        )
        .await?;
        output::emit(&if json {
            output::json("meetings.live", &live, None)?
        } else {
            render(&live)
        });
        return Ok(());
    }
    follow_meeting(db, minutes, Duration::from_secs(interval), json).await
}

fn render(live: &LiveTranscript) -> String {
    let title = display_title(&live.title);
    if live.text.is_empty() {
        format!("# {title}\n\nNothing has been said yet.")
    } else {
        format!("# {title}\n\n{}", live.text)
    }
}

fn display_title(title: &str) -> &str {
    match title.trim() {
        "" => "Untitled meeting",
        title => title,
    }
}

/// Prints the last `minutes`, then each new turn as it is heard, until the
/// recording stops. JSON output is one turn per line.
async fn follow_meeting(db: &Db, minutes: u32, interval: Duration, json: bool) -> Result<()> {
    let pool = db.pool();
    let mut waiting = false;
    let first = loop {
        match anlg_agent_access::live_transcript(
            pool,
            LiveTranscriptInput {
                minutes: Some(minutes),
            },
        )
        .await
        {
            Ok(live) => break live,
            Err(anlg_agent_access::Error::NotFound(_)) => {
                if !waiting {
                    eprintln!("Waiting for Librelog to start recording a meeting...");
                    waiting = true;
                }
                tokio::time::sleep(interval).await;
            }
            Err(error) => return Err(error.into()),
        }
    };
    let meeting_id = first.meeting_id.clone();
    if !json {
        output::emit(&format!("# {}\n", display_title(&first.title)));
    }
    let mut printer = Printer::new(json, &meeting_id);
    printer.print(&first.turns)?;
    let mut after = first.last_word_end_ms.unwrap_or(0);

    loop {
        tokio::time::sleep(interval).await;
        match anlg_agent_access::live_transcript_since(pool, after).await {
            Ok(live) if live.meeting_id == meeting_id => {
                printer.print(&live.turns)?;
                after = live.last_word_end_ms.unwrap_or(after).max(after);
            }
            Ok(_) | Err(anlg_agent_access::Error::NotFound(_)) => {
                eprintln!("The recording stopped.");
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        }
    }
}

struct Printer<'a> {
    json: bool,
    meeting_id: &'a str,
    speaker: Option<Option<String>>,
}

impl<'a> Printer<'a> {
    fn new(json: bool, meeting_id: &'a str) -> Self {
        Self {
            json,
            meeting_id,
            speaker: None,
        }
    }

    /// A turn by the speaker printed last goes on without their name again.
    fn print(&mut self, turns: &[LiveTurn]) -> Result<()> {
        let mut stdout = std::io::stdout().lock();
        for turn in turns {
            let line = if self.json {
                let mut value = serde_json::to_value(turn)
                    .map_err(|error| Error::operation("serialize output", error.to_string()))?;
                value["meeting_id"] = self.meeting_id.into();
                format!("{value}\n")
            } else if self.speaker.as_ref() == Some(&turn.speaker) {
                format!("{}\n", turn.text)
            } else {
                match &turn.speaker {
                    Some(speaker) => format!("\n{speaker}: {}\n", turn.text),
                    None => format!("\n{}\n", turn.text),
                }
            };
            self.speaker = Some(turn.speaker.clone());
            stdout
                .write_all(line.as_bytes())
                .and_then(|()| stdout.flush())
                .map_err(|error| Error::operation("write output", error.to_string()))?;
        }
        Ok(())
    }
}
