use crate::local_api::LocalApi;
use crate::{Result, output};

const STATUS_PATH: &str = "/v1/meeting/status";
const EVENTS_PATH: &str = "/v1/meeting/events";

/// Prints what the running app's meeting recorder is doing, or each change
/// to it while `follow`. JSON output while following is one status per line.
pub async fn run(api: &LocalApi, follow: bool, json: bool) -> Result<()> {
    if !follow {
        let answer = api.get_json(STATUS_PATH).await?;
        output::emit(&if json {
            output::json("meetings.status", &answer, None)?
        } else {
            describe(&answer["meeting"])
        });
        return Ok(());
    }
    let mut last = String::new();
    api.events(EVENTS_PATH, |answer| {
        if json {
            println!("{answer}");
            return Ok(());
        }
        // Levels change many times a second; the text only says what changed.
        let line = describe(&answer["meeting"]);
        if line != last {
            output::emit(&line);
            last = line;
        }
        Ok(())
    })
    .await
}

fn describe(meeting: &serde_json::Value) -> String {
    let session = meeting["sessionId"].as_str().unwrap_or_default();
    let mut text = match meeting["phase"].as_str().unwrap_or("inactive") {
        "starting" => "Starting to record a meeting.".to_string(),
        "recording" if meeting["paused"].as_bool().unwrap_or(false) => {
            format!("Recording meeting {session}, paused.")
        }
        "recording" => {
            let seconds = meeting["seconds"].as_u64().unwrap_or(0);
            format!(
                "Recording meeting {session} for {}:{:02}.",
                seconds / 60,
                seconds % 60
            )
        }
        "finalizing" => format!("Finishing the recording of meeting {session}."),
        _ => "Not recording a meeting.".to_string(),
    };
    if meeting["muted"].as_bool().unwrap_or(false) {
        text.push_str(" The microphone is muted.");
    }
    let transcription = &meeting["finalTranscription"];
    if let Some(session) = transcription["sessionId"].as_str() {
        let progress = (transcription["progress"].as_f64().unwrap_or(0.0) * 100.0).round();
        text.push_str(&match transcription["state"].as_str().unwrap_or_default() {
            "pending" => format!("\nFinal transcription of {session} is waiting to start."),
            "running" => format!("\nFinal transcription of {session}: {progress}%."),
            "done" => format!("\nFinal transcription of {session} is done."),
            _ => format!(
                "\nFinal transcription of {session} failed: {}",
                transcription["error"].as_str().unwrap_or("unknown error")
            ),
        });
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn describes_the_recording_and_its_final_transcription() {
        assert_eq!(
            describe(&json!({"phase": "inactive"})),
            "Not recording a meeting."
        );
        assert_eq!(
            describe(&json!({
                "phase": "recording",
                "sessionId": "m1",
                "seconds": 125,
                "muted": true,
                "levels": {"mic": 0.4, "speaker": 0.1},
            })),
            "Recording meeting m1 for 2:05. The microphone is muted."
        );
        assert_eq!(
            describe(&json!({
                "phase": "inactive",
                "finalTranscription": {"sessionId": "m1", "state": "running", "progress": 0.42},
            })),
            "Not recording a meeting.\nFinal transcription of m1: 42%."
        );
    }
}
