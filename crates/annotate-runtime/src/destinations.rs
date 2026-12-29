// Which agent session the last annotation of an app or website was pasted
// into, so the next one of the same place suggests it first. Ported from Hex
// (MIT, © 2026 Christopher Langton) at 96d8ed31:
// `src/capture_host/routing/last_pick.rs`. Only a suggestion: nothing is ever
// sent without a click. Librelog's sessions are the windows annotations are
// pasted into; whether one is still open is checked as it is pasted into.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEPT_MS: i64 = 24 * 60 * 60_000;
const MOST: usize = 200;
const TITLE_CHARS: usize = 40;

/// What is in front, and the window to come back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// `site:<host>` in a browser, `app:<id or name>` elsewhere.
    pub key: String,
    pub app: String,
    pub title: Option<String>,
    pub target: PlaceTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceTarget {
    pub pid: u32,
    pub window: Option<String>,
}

impl Place {
    /// A Linux desktop that names no window (GNOME on Wayland) can't bring it back, so there is
    /// nothing to remember.
    pub fn can_come_back(&self) -> bool {
        !cfg!(target_os = "linux") || self.target.window.is_some()
    }

    /// The app and, where it has one, the window's title, short enough to read.
    pub fn name(&self) -> String {
        let Some(title) = self
            .title
            .as_deref()
            .filter(|title| !title.is_empty() && *title != self.app)
        else {
            return self.app.clone();
        };
        if title.chars().count() <= TITLE_CHARS {
            return format!("{} ({title})", self.app);
        }
        let start: String = title.chars().take(TITLE_CHARS - 1).collect();
        format!("{} ({start}…)", self.app)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Pick {
    at: i64,
    destination: Place,
}

/// Where annotations went, by the place each was recorded in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LastDestinations(HashMap<String, Pick>);

impl LastDestinations {
    /// What [`Self::to_json`] wrote; what can't be read is left out.
    pub fn from_json(json: &str) -> Self {
        let picks: HashMap<String, Value> = serde_json::from_str(json).unwrap_or_default();
        Self(
            picks
                .into_iter()
                .filter_map(|(source, pick)| Some((source, serde_json::from_value(pick).ok()?)))
                .collect(),
        )
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_default()
    }

    /// An annotation of `source` went into `destination`.
    pub fn remember(&mut self, source: &str, destination: Place, now_ms: i64) {
        // Pasting back into the app annotated says nothing about a session.
        if source == destination.key {
            return;
        }
        self.0.retain(|_, pick| now_ms - pick.at < KEPT_MS);
        let pick = Pick {
            at: now_ms,
            destination,
        };
        self.0.insert(source.to_owned(), pick);
        while self.0.len() > MOST {
            let oldest = self.0.iter().min_by_key(|(_, pick)| pick.at);
            let Some(oldest) = oldest.map(|(source, _)| source.clone()) else {
                return;
            };
            self.0.remove(&oldest);
        }
    }

    pub fn suggest(&self, source: &str, now_ms: i64) -> Option<&Place> {
        let pick = self.0.get(source)?;
        (now_ms - pick.at < KEPT_MS).then_some(&pick.destination)
    }

    /// The window is gone: it is not suggested for any place again.
    pub fn forget(&mut self, destination: &Place) {
        self.0
            .retain(|_, pick| pick.destination.target != destination.target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(window: &str) -> Place {
        Place {
            key: "app:org.gnome.ptyxis".into(),
            app: "Terminal".into(),
            title: Some(format!("claude — {window}")),
            target: PlaceTarget {
                pid: 7,
                window: Some(window.into()),
            },
        }
    }

    #[test]
    fn suggests_a_places_last_session_for_a_day_and_never_one_that_is_gone() {
        let now = 1_000;
        let mut picks = LastDestinations::default();
        picks.remember("site:github.com", session("1"), now);
        picks.remember("site:localhost", session("2"), now);
        picks.remember("app:org.gnome.ptyxis", session("1"), now);
        let mut picks = LastDestinations::from_json(&picks.to_json());
        assert_eq!(picks.suggest("app:org.gnome.ptyxis", now), None);
        assert_eq!(picks.suggest("site:github.com", now), Some(&session("1")));

        picks.forget(&session("1"));
        assert_eq!(picks.suggest("site:github.com", now), None);
        assert_eq!(picks.suggest("site:localhost", now), Some(&session("2")));
        assert_eq!(picks.suggest("site:localhost", now + KEPT_MS), None);
    }

    #[test]
    fn keeps_the_newest_and_starts_afresh_from_what_it_cannot_read() {
        let mut picks = LastDestinations::from_json("{");
        for n in 0..=MOST {
            picks.remember(&format!("site:{n}"), session("1"), n as i64);
        }
        let now = MOST as i64;
        assert_eq!(picks.suggest("site:0", now), None);
        assert!(picks.suggest("site:1", now).is_some());
    }

    #[test]
    fn a_long_title_is_cut() {
        let mut place = session("1");
        assert_eq!(place.name(), "Terminal (claude — 1)");
        place.title = Some("é".repeat(41));
        assert_eq!(place.name(), format!("Terminal ({}…)", "é".repeat(39)));
        place.title = Some("Terminal".into());
        assert_eq!(place.name(), "Terminal");
    }
}
