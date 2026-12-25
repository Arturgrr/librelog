use serde::{Deserialize, Serialize};

/// What the dictation HUD is told, as Hex's indicator events: the HUD keeps
/// its own clock for how long each look shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum HudEvent {
    /// A recording starts: the HUD appears where `position` says and follows
    /// the microphone. Builds that send no position mean the top.
    Started {
        #[serde(default)]
        position: HudPosition,
        /// Beside the pointer instead of at `position`'s edge; Hidden still
        /// hides it.
        #[serde(default, rename = "followPointer")]
        follow_pointer: bool,
        /// Points between the HUD and the Dock, taskbar or screen edge at
        /// the bottom; none keeps the usual gap.
        #[serde(default, rename = "bottomGap")]
        bottom_gap: Option<u16>,
        /// How the HUD looks; none keeps its usual look.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        appearance: Option<HudAppearance>,
    },
    /// The recording ended and its text is on the way.
    Processing,
    /// The text arrived; the HUD clears and folds away.
    Completed,
    /// The text went to the clipboard rather than into a field: done, with `label` shown beside
    /// the HUD for a moment.
    Copied {
        label: String,
    },
    /// The dictation failed, with `reason` shown beside the HUD for a few
    /// seconds when there is one: a short, localized line, never a
    /// provider's error text.
    Failed {
        #[serde(default)]
        reason: Option<String>,
    },
    Cancelled,
    /// The dictation ended with nothing to type, and `text` says what to do
    /// next time, beside the HUD for a few seconds.
    Hint {
        text: String,
    },
    /// The live preview's words so far, shown beside the HUD while recording.
    Preview {
        stable: String,
        tentative: String,
    },
    /// A notice in the live text's place while recording, for a few
    /// seconds: a long dictation's first cancel asking for a second.
    Notice {
        text: String,
    },
}

/// How the dictation HUD looks, from the dictation settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HudAppearance {
    /// Percent of its usual size.
    pub scale: u8,
    /// Percent opaque.
    pub opacity: u8,
    /// The scope's line as 0xRRGGBB; none keeps the system's look.
    pub color: Option<u32>,
    /// Still, as with the system's reduced motion, whatever the system says.
    pub reduce_motion: bool,
}

/// Where the dictation HUD shows, from the dictation settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HudPosition {
    /// Below the menu bar, or at the top of the work area.
    #[default]
    Top,
    /// Above the Dock, or at the bottom of the work area.
    Bottom,
    /// Nothing shows, not even the live text.
    Hidden,
    /// Out of a MacBook's notch; as `Top` on a screen without one and off
    /// macOS.
    Notch,
}

/// RMS of a buffer of samples, the level the HUD's scope follows. Samples
/// that are not finite count as silence: the HUD's auto level keeps what it
/// heard across dictations, and one NaN would stay in it for good.
pub(crate) fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples
        .iter()
        .filter(|sample| sample.is_finite())
        .map(|sample| f64::from(*sample).powi(2))
        .sum();
    (sum / samples.len() as f64).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NaN or infinite sample made the meter NaN, which latched the HUD's
    /// auto level, and so its traces, at silence until the app restarted.
    #[test]
    fn a_non_finite_sample_meters_as_silence() {
        let level = rms(&[0.5, f32::NAN, f32::INFINITY, -0.5]);
        assert!((level - 0.125_f32.sqrt()).abs() < 1e-6, "{level}");
    }

    /// A build that predates the setting sends `{"type":"started"}`; the HUD
    /// must still start, at the top.
    #[test]
    fn started_without_a_position_is_top_and_round_trips_with_one() {
        let event: HudEvent = serde_json::from_str(r#"{"type":"started"}"#).unwrap();
        assert_eq!(
            event,
            HudEvent::Started {
                position: HudPosition::Top,
                follow_pointer: false,
                bottom_gap: None,
                appearance: None,
            }
        );
        let bottom = HudEvent::Started {
            position: HudPosition::Bottom,
            follow_pointer: true,
            bottom_gap: Some(80),
            appearance: None,
        };
        let json = serde_json::to_string(&bottom).unwrap();
        assert_eq!(
            json,
            r#"{"type":"started","position":"bottom","followPointer":true,"bottomGap":80}"#
        );
        assert_eq!(serde_json::from_str::<HudEvent>(&json).unwrap(), bottom);
    }
}
