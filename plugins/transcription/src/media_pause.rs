use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anlg_recording_environment::{AudioBehavior, Config, Session};

/// What a meeting recording holds until it stops: the computer kept awake, so a long meeting
/// isn't cut by sleep, and, with "Pause media", the media it paused, resumed when it stops, as a
/// dictation does.
#[derive(Clone, Default)]
pub struct MeetingMediaPause(Arc<Mutex<HashMap<String, Session>>>);

impl MeetingMediaPause {
    pub fn begin(&self, session_id: &str, pause_media: bool) {
        // A browser can be the call itself (Meet, Teams on the web), so only media players
        // are paused, never a browser.
        let behavior = if pause_media {
            AudioBehavior::PauseMedia { browsers: false }
        } else {
            AudioBehavior::Nothing
        };
        let session = anlg_recording_environment::begin(
            Config {
                behavior,
                prevent_sleep: true,
                speakers_only: false,
            },
            Duration::ZERO,
        );
        if let Ok(mut sessions) = self.0.lock() {
            sessions.insert(session_id.to_string(), session);
        }
    }

    pub fn end(&self, session_id: &str) {
        let session = self
            .0
            .lock()
            .ok()
            .and_then(|mut sessions| sessions.remove(session_id));
        if let Some(session) = session {
            session.end();
        }
    }
}
