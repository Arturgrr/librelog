use serde::{Deserialize, Serialize};

const MAX_CUES: usize = 100;
const MAX_PEOPLE: usize = 200;
const MAX_TEXT_CHARS: usize = 120;
const MAX_CHAT_MESSAGES: usize = 80;
const MAX_CHAT_TEXT_CHARS: usize = 2_000;
const MAX_CHAT_LINKS: usize = 20;

/// What the extension says. Fields it sends beyond these are dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BrowserMeetingMessage {
    /// The toolbar button was clicked on this call.
    MeetingStart {
        url: String,
    },
    MeetingPause,
    MeetingResume,
    MeetingStop,
    /// The tab left the call, or the extension is gone.
    MeetingDetach,
    MeetingCues {
        events: Vec<BrowserMeetingCue>,
    },
    /// How posting the recording notice in the call's chat went.
    MeetingChat {
        outcome: String,
    },
    /// Everything the call's open chat panel shows, oldest first.
    MeetingChatMessages {
        messages: Vec<BrowserMeetingChatMessage>,
    },
    /// How choosing the camera in the call went.
    MeetingCamera {
        outcome: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserMeetingCue {
    Speaker {
        /// Unix milliseconds.
        at: f64,
        #[serde(rename = "participantId")]
        participant_id: Option<String>,
    },
    Roster {
        at: f64,
        #[serde(rename = "selfId")]
        self_id: Option<String>,
        participants: Vec<BrowserMeetingPerson>,
    },
    Heartbeat {
        at: f64,
        #[serde(rename = "meetingCode")]
        meeting_code: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserMeetingPerson {
    pub participant_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BrowserMeetingChatMessage {
    pub sender: Option<String>,
    /// As Meet shows it, such as `10:42 AM`.
    pub timestamp: Option<String>,
    pub text: String,
    pub links: Vec<String>,
}

/// What the app answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BrowserMeetingEvent {
    Started {
        pausable: bool,
        /// Whether to report the call's chat.
        chat: bool,
        /// A message to post in the call's chat.
        #[serde(skip_serializing_if = "Option::is_none")]
        notice: Option<String>,
        /// The camera to choose in the call.
        #[serde(skip_serializing_if = "Option::is_none")]
        camera: Option<String>,
    },
    Paused,
    Resumed,
    /// The recording is over.
    Ended,
    /// The recording goes on without this tab.
    Detached,
    /// The last request can't be done; the recording goes on.
    Refused {
        message: String,
    },
    Error {
        message: String,
    },
}

impl BrowserMeetingEvent {
    /// Whether the connection has nothing left to say after this.
    pub(super) fn is_last(&self) -> bool {
        matches!(self, Self::Ended | Self::Detached | Self::Error { .. })
    }
}

/// A message from one tab, for the main window. `connection` names the tab
/// until it leaves, which arrives as `MeetingDetach`.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct BrowserMeetingReceived {
    pub connection: String,
    pub message: BrowserMeetingMessage,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BrowserMeetingStatus {
    pub running: bool,
    /// The browsers that were told where Librelog is.
    pub browsers: Vec<String>,
    pub error: Option<String>,
}

/// Reads a message and cuts it to what a real call needs. `None` for
/// anything else.
pub(super) fn read_message(body: &[u8]) -> Option<BrowserMeetingMessage> {
    let mut message = serde_json::from_slice(body).ok()?;
    match &mut message {
        BrowserMeetingMessage::MeetingStart { url } => *url = meet_call(url)?,
        BrowserMeetingMessage::MeetingCues { events } => {
            events.truncate(MAX_CUES);
            for event in events {
                bound_cue(event);
            }
        }
        BrowserMeetingMessage::MeetingChatMessages { messages } => {
            messages.retain(|message| !message.text.trim().is_empty());
            messages.drain(..messages.len().saturating_sub(MAX_CHAT_MESSAGES));
            for message in messages {
                message.sender.iter_mut().for_each(cut);
                message.timestamp.iter_mut().for_each(cut);
                cut_to(&mut message.text, MAX_CHAT_TEXT_CHARS);
                message.links.retain(|link| {
                    link.len() <= MAX_CHAT_TEXT_CHARS
                        && (link.starts_with("https://") || link.starts_with("http://"))
                });
                message.links.truncate(MAX_CHAT_LINKS);
            }
        }
        BrowserMeetingMessage::MeetingChat { outcome }
        | BrowserMeetingMessage::MeetingCamera { outcome } => cut(outcome),
        _ => {}
    }
    Some(message)
}

fn bound_cue(cue: &mut BrowserMeetingCue) {
    match cue {
        BrowserMeetingCue::Speaker { participant_id, .. } => {
            participant_id.iter_mut().for_each(cut);
        }
        BrowserMeetingCue::Roster {
            self_id,
            participants,
            ..
        } => {
            self_id.iter_mut().for_each(cut);
            participants.truncate(MAX_PEOPLE);
            for person in participants {
                cut(&mut person.participant_id);
                cut(&mut person.name);
            }
        }
        BrowserMeetingCue::Heartbeat { meeting_code, .. } => {
            meeting_code.iter_mut().for_each(cut);
        }
    }
}

fn cut(text: &mut String) {
    cut_to(text, MAX_TEXT_CHARS);
}

fn cut_to(text: &mut String, max: usize) {
    if let Some((end, _)) = text.char_indices().nth(max) {
        text.truncate(end);
    }
}

/// The plain address of a Google Meet call, without account or query.
fn meet_call(url: &str) -> Option<String> {
    let path = url.strip_prefix("https://meet.google.com/")?;
    let code = path.split(['?', '#']).next()?.trim_end_matches('/');
    let mut parts = code.split('-');
    let ok = [3, 4, 3].iter().all(|len| {
        parts
            .next()
            .is_some_and(|part| part.len() == *len && part.bytes().all(|b| b.is_ascii_lowercase()))
    }) && parts.next().is_none();
    ok.then(|| format!("https://meet.google.com/{code}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_google_meet_call_starts_a_recording() {
        let start = |url: &str| {
            read_message(
                serde_json::json!({"type": "meeting_start", "url": url})
                    .to_string()
                    .as_bytes(),
            )
        };
        assert_eq!(
            start("https://meet.google.com/abc-defg-hij?authuser=1"),
            Some(BrowserMeetingMessage::MeetingStart {
                url: "https://meet.google.com/abc-defg-hij".into()
            })
        );
        for other in [
            "https://meet.google.com.evil.example/abc-defg-hij",
            "http://meet.google.com/abc-defg-hij",
            "https://meet.google.com/landing",
            "https://meet.google.com/abc-defg-hij/../x",
        ] {
            assert_eq!(start(other), None, "{other}");
        }
    }

    #[test]
    fn cues_from_the_extension_are_read_and_bounded() {
        // The shape browser-extension/extension/meeting-speakers.js sends.
        let people = (0..300)
            .map(|index| serde_json::json!({"participantId": format!("p{index}"), "name": "é".repeat(500)}))
            .collect::<Vec<_>>();
        let body = serde_json::json!({
            "type": "meeting_cues",
            "events": [
                {"kind": "roster", "at": 1.0, "selfId": "p1", "participants": people, "count": 3},
                {"kind": "speaker", "at": 2.0, "participantId": null, "name": null},
                {"kind": "heartbeat", "at": 3.0, "meetingCode": "abc-defg-hij"},
            ],
        });
        let Some(BrowserMeetingMessage::MeetingCues { events }) =
            read_message(body.to_string().as_bytes())
        else {
            panic!("the cues were not read");
        };
        assert_eq!(events.len(), 3);
        let BrowserMeetingCue::Roster { participants, .. } = &events[0] else {
            panic!("no roster");
        };
        assert_eq!(participants.len(), MAX_PEOPLE);
        assert_eq!(participants[0].name.chars().count(), MAX_TEXT_CHARS);
    }

    #[test]
    fn chat_from_the_extension_is_bounded_and_typed() {
        let mut messages = (0..100)
            .map(|index| {
                serde_json::json!({
                    "sender": null, "timestamp": "10:42", "text": format!("m{index}"), "links": []
                })
            })
            .collect::<Vec<_>>();
        messages.push(serde_json::json!({
            "sender": "é".repeat(500), "timestamp": null, "text": "é".repeat(5_000),
            "links": ["javascript:alert(1)", "https://example.com"],
        }));
        messages
            .push(serde_json::json!({"sender": null, "timestamp": null, "text": " ", "links": []}));
        let read = |messages: serde_json::Value| {
            let body = serde_json::json!({"type": "meeting_chat_messages", "messages": messages});
            read_message(body.to_string().as_bytes())
        };
        let Some(BrowserMeetingMessage::MeetingChatMessages { messages }) = read(messages.into())
        else {
            panic!("the chat was not read");
        };
        assert_eq!(messages.len(), MAX_CHAT_MESSAGES);
        let last = messages.last().unwrap();
        assert_eq!(last.text.chars().count(), MAX_CHAT_TEXT_CHARS);
        assert_eq!(
            last.sender.as_ref().unwrap().chars().count(),
            MAX_TEXT_CHARS
        );
        assert_eq!(last.links, ["https://example.com"]);
        assert_eq!(read(serde_json::json!([{"text": 1, "links": []}])), None);
    }
}
