use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anlg_recording_environment::{AudioBehavior, Config, Session};

/// Media that a meeting recording paused, resumed when that recording stops, as a dictation
/// does with "Pause media".
#[derive(Clone, Default)]
pub struct MeetingMediaPause(Arc<Mutex<HashMap<String, Session>>>);

impl MeetingMediaPause {
    pub fn begin(&self, session_id: &str) {
        // A browser can be the call itself (Meet, Teams on the web), so only media players
        // are paused, never a browser.
        let session = anlg_recording_environment::begin(
            Config {
                behavior: AudioBehavior::PauseMedia { browsers: false },
                prevent_sleep: false,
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
