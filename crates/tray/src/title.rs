const MAX_MENU_BAR_LABEL_WIDTH: usize = 30;

use std::time::{Duration, Instant};

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn menu_bar_title(
    is_recording: bool,
    recording_title: Option<&str>,
    elapsed: Option<Duration>,
) -> Option<String> {
    if !is_recording {
        return None;
    }

    let title = recording_title
        .map(|title| title.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|title| !title.is_empty())
        .map(|title| compact_title(&title, MAX_MENU_BAR_LABEL_WIDTH));

    match (elapsed.map(format_elapsed), title) {
        (Some(elapsed), Some(title)) => Some(format!("{elapsed} · {title}")),
        (Some(elapsed), None) => Some(elapsed),
        (None, title) => title,
    }
}

/// `4:05` under an hour, `1:02:03` after.
pub fn format_elapsed(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// When the recording the menu bar times started.
#[derive(Default)]
pub struct RecordingClock {
    session: Option<String>,
    started_at: Option<Instant>,
    paused_at: Option<Instant>,
}

impl RecordingClock {
    pub const fn new() -> Self {
        Self {
            session: None,
            started_at: None,
            paused_at: None,
        }
    }

    /// The time stands still while the recording is paused.
    pub fn set_paused(&mut self, paused: bool, now: Instant) {
        match (paused, self.paused_at) {
            (true, None) => self.paused_at = Some(now),
            (false, Some(paused_at)) => {
                self.paused_at = None;
                if let Some(started_at) = self.started_at.as_mut() {
                    *started_at += now.saturating_duration_since(paused_at);
                }
            }
            _ => {}
        }
    }

    /// A recording runs, of `session` when known: the time keeps running
    /// for the same one and starts again for another.
    pub fn start(&mut self, session: Option<&str>, now: Instant) {
        let another = session
            .zip(self.session.as_deref())
            .is_some_and(|(session, current)| session != current);
        if self.started_at.is_none() || another {
            self.started_at = Some(now);
            self.paused_at = None;
        }
        if let Some(session) = session {
            self.session = Some(session.to_owned());
        }
    }

    pub fn stop(&mut self) {
        *self = Self::new();
    }

    pub fn elapsed(&self, now: Instant) -> Option<Duration> {
        let now = self.paused_at.unwrap_or(now);
        self.started_at
            .map(|started_at| now.saturating_duration_since(started_at))
    }
}

fn compact_title(title: &str, max_width: usize) -> String {
    if title.width() <= max_width {
        return title.to_string();
    }

    let mut compact = String::new();
    let mut width = 0;
    for character in title.chars() {
        let character_width = character.width().unwrap_or(0);
        if width + character_width >= max_width {
            break;
        }
        compact.push(character);
        width += character_width;
    }

    format!("{compact}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_recording_title_only_while_recording() {
        assert_eq!(
            menu_bar_title(true, Some("  Customer   call "), None),
            Some("Customer call".to_string())
        );
        assert_eq!(menu_bar_title(false, Some("Customer call"), None), None);
        assert_eq!(menu_bar_title(true, None, None), None);
        assert_eq!(menu_bar_title(true, Some("  "), None), None);

        assert_eq!(
            menu_bar_title(
                true,
                Some("Sprint retrospective and planning session"),
                None
            ),
            Some("Sprint retrospective and plan…".to_string())
        );
    }

    #[test]
    fn shows_the_elapsed_recording_time_before_the_title() {
        assert_eq!(
            menu_bar_title(true, Some("Customer call"), Some(Duration::from_secs(245))),
            Some("4:05 · Customer call".to_string())
        );
        assert_eq!(
            menu_bar_title(true, None, Some(Duration::from_secs(3723))),
            Some("1:02:03".to_string())
        );
        assert_eq!(
            menu_bar_title(false, None, Some(Duration::from_secs(5))),
            None
        );
    }

    #[test]
    fn the_time_starts_again_when_another_recording_starts() {
        let start = Instant::now();
        let mut clock = RecordingClock::new();
        clock.start(Some("session-1"), start);
        clock.start(Some("session-1"), start + Duration::from_secs(60));
        assert_eq!(
            clock.elapsed(start + Duration::from_secs(90)),
            Some(Duration::from_secs(90))
        );

        clock.start(Some("session-2"), start + Duration::from_secs(100));
        assert_eq!(
            clock.elapsed(start + Duration::from_secs(105)),
            Some(Duration::from_secs(5))
        );

        clock.stop();
        assert_eq!(clock.elapsed(start + Duration::from_secs(110)), None);
    }

    #[test]
    fn the_time_stands_still_while_the_recording_is_paused() {
        let start = Instant::now();
        let mut clock = RecordingClock::new();
        clock.start(Some("session-1"), start);
        clock.set_paused(true, start + Duration::from_secs(60));
        assert_eq!(
            clock.elapsed(start + Duration::from_secs(600)),
            Some(Duration::from_secs(60))
        );

        clock.set_paused(false, start + Duration::from_secs(600));
        assert_eq!(
            clock.elapsed(start + Duration::from_secs(630)),
            Some(Duration::from_secs(90))
        );
    }
}
