//! The microphone's live level for Settings, so the person can check that it
//! hears them. Nothing is recorded: the audio is only measured, with
//! [`anlg_audio::level::measure`].

use std::time::Duration;

use anlg_audio::level::measure;
use futures_util::StreamExt;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::warm::Samples;

/// 25 levels a second.
pub(crate) const LEVEL_INTERVAL: Duration = Duration::from_millis(40);
/// A meter nobody stops (a closed window) still lets go of the microphone.
pub const MAX_LEVEL_MONITOR: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LevelUpdate {
    /// The last window's RMS and peak, 0 to 1.
    Level { rms: f32, peak: f32 },
    /// The meter let go of the microphone: stopped, timed out, a dictation
    /// took the microphone, or the microphone stopped.
    Ended,
}

/// Where the meter reads its level from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LevelSource {
    /// A stream opened for the meter.
    Microphone,
    /// The microphone kept open for dictation.
    OpenMicrophone,
    /// A dictation is recording, so no meter opened.
    InUse,
}

/// A running meter; dropping it stops it.
pub(crate) struct LevelMonitor {
    stop: CancellationToken,
    _task: JoinHandle<()>,
    /// Whether it opened its own stream, which a dictation must not share.
    pub(crate) owns_stream: bool,
}

impl LevelMonitor {
    /// Measures `stream` every [`LEVEL_INTERVAL`] until stopped, `max` has
    /// passed, the stream ends, or `emit` reports nobody is listening.
    pub(crate) fn start(
        mut stream: Samples,
        owns_stream: bool,
        emit: impl Fn(LevelUpdate) -> bool + Send + 'static,
        max: Duration,
    ) -> Self {
        let stop = CancellationToken::new();
        let task_stop = stop.clone();
        let task = tokio::spawn(async move {
            let deadline = tokio::time::sleep(max);
            tokio::pin!(deadline);
            let mut tick = tokio::time::interval(LEVEL_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut window = Vec::new();
            loop {
                tokio::select! {
                    _ = task_stop.cancelled() => break,
                    _ = &mut deadline => break,
                    _ = tick.tick() => {
                        if window.is_empty() {
                            continue;
                        }
                        let (rms, peak) = measure(&window);
                        window.clear();
                        if !emit(LevelUpdate::Level { rms, peak }) {
                            break;
                        }
                    }
                    next = stream.next() => match next {
                        Some(Ok(samples)) => window.extend_from_slice(&samples),
                        Some(Err(error)) => {
                            tracing::warn!(%error, "the microphone level meter stopped");
                            break;
                        }
                        None => break,
                    },
                }
            }
            drop(stream);
            emit(LevelUpdate::Ended);
        });
        Self {
            stop,
            _task: task,
            owns_stream,
        }
    }
}

impl Drop for LevelMonitor {
    fn drop(&mut self) {
        self.stop.cancel();
    }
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
}
