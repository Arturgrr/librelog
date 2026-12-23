//! One spoken turn of a voice conversation: nothing is recorded until someone
//! talks, and while an answer is being read aloud the microphone hears the
//! person without the computer's own voice, so talking over it interrupts it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use anlg_audio::{AudioProvider, CaptureChannel, CaptureConfig, CaptureEvent, CaptureFrame};
use futures_util::StreamExt;

use crate::Error;
use crate::recorder::{CHUNK_SIZE, SAMPLE_RATE};
use crate::tail::{Voice, samples_in};
use crate::warm::Samples;

/// Kept from before the speech was noticed, so its first word is whole.
const PRE_ROLL: Duration = Duration::from_millis(500);
/// How long someone must talk to start a turn.
const SPEECH: Duration = Duration::from_millis(120);
/// And to interrupt an answer, which a cough or what is left of the echo
/// must not.
const INTERRUPTION: Duration = Duration::from_millis(400);
/// The computer is playing something above this level (-60 dBFS).
const PLAYING: f32 = 0.001;
/// A room still echoes this long after the sound stops.
const ECHO_TAIL: Duration = Duration::from_millis(300);

/// How a voice conversation listens.
#[derive(Clone, Copy)]
pub(crate) struct VoiceTurn {
    /// The computer is reading an answer aloud meanwhile.
    pub without_echo: bool,
}

/// Waits for someone to talk, keeping only the last moment heard.
pub(crate) struct SpeechWait {
    heard: VecDeque<f32>,
    talked: usize,
    needed: usize,
}

impl SpeechWait {
    pub(crate) fn new(turn: VoiceTurn) -> Self {
        Self {
            heard: VecDeque::new(),
            talked: 0,
            needed: samples_in(if turn.without_echo {
                INTERRUPTION
            } else {
                SPEECH
            }),
        }
    }

    /// Takes `samples` that `voice` has just heard; what the turn starts with
    /// once someone has talked for long enough.
    pub(crate) fn feed(&mut self, samples: &[f32], voice: &Voice) -> Option<Vec<f32>> {
        self.heard.extend(samples);
        self.talked = if voice.talking() {
            self.talked + samples.len()
        } else {
            0
        };
        if self.talked >= self.needed {
            return Some(self.heard.drain(..).collect());
        }
        // The speech being judged is kept on top of what came before it.
        let keep = samples_in(PRE_ROLL) + self.needed;
        let excess = self.heard.len().saturating_sub(keep);
        self.heard.drain(..excess);
        None
    }
}

/// Takes the computer's own sound out of the microphone's.
#[derive(Default)]
struct EchoGuard {
    /// What the computer plays is being captured, so it can be told apart.
    hears_computer: bool,
    /// Samples the room may still echo for.
    tail: usize,
}

impl EchoGuard {
    /// The microphone without the echo. Where it can't be removed, silence:
    /// the conversation must never answer itself.
    fn clean(&mut self, frame: &CaptureFrame) -> Arc<[f32]> {
        if let (true, Some(clean)) = (self.hears_computer, &frame.aec_mic) {
            return clean.clone();
        }
        if !self.hears_computer || crate::events::rms(&frame.raw_speaker) >= PLAYING {
            self.tail = samples_in(ECHO_TAIL);
        }
        if self.tail == 0 {
            return frame.raw_mic.clone();
        }
        self.tail = self.tail.saturating_sub(frame.raw_mic.len());
        vec![0.0; frame.raw_mic.len()].into()
    }
}

/// The microphone without what the computer plays, removed as in meetings.
pub(crate) fn open_without_echo(
    audio: &dyn AudioProvider,
    microphone_device: Option<String>,
) -> Result<Samples, Error> {
    let stream = audio
        .open_capture(CaptureConfig {
            sample_rate: SAMPLE_RATE,
            chunk_size: CHUNK_SIZE,
            mic_device: microphone_device,
            enable_aec: true,
        })
        .map_err(crate::microphone::open_error)?;
    Ok(futures_util::stream::unfold(
        (stream, EchoGuard::default()),
        |(mut stream, mut guard)| async move {
            loop {
                let samples = match stream.next_event().await? {
                    Ok(CaptureEvent::Frame(frame) | CaptureEvent::Gap(frame)) => {
                        Ok(guard.clean(&frame))
                    }
                    Ok(CaptureEvent::ChannelReady {
                        channel: CaptureChannel::Speaker,
                        ..
                    }) => {
                        guard.hears_computer = true;
                        continue;
                    }
                    Ok(CaptureEvent::ChannelFailed {
                        channel: CaptureChannel::Speaker,
                        error,
                    }) => {
                        tracing::warn!(%error, "voice chat can't hear what the computer plays");
                        guard.hears_computer = false;
                        continue;
                    }
                    Ok(CaptureEvent::ChannelFailed {
                        channel: CaptureChannel::Mic,
                        error,
                    })
                    | Err(error) => Err(Error::Capture(error.to_string())),
                    Ok(_) => continue,
                };
                return Some((samples, (stream, guard)));
            }
        },
    )
    .boxed())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 320;

    #[test]
    fn a_turn_starts_with_the_moment_before_the_speech() {
        for (without_echo, spoken) in [(false, 120), (true, 400)] {
            let mut voice = Voice::default();
            let mut wait = SpeechWait::new(VoiceTurn { without_echo });
            let mut feed = |level: f32, ms: usize| {
                (0..ms / 20).find_map(|_| {
                    voice.extend(&[level; FRAME]);
                    wait.feed(&[level; FRAME], &voice)
                })
            };
            assert!(feed(0.0005, 10_000).is_none());
            // A click, or a cough over an answer, is not someone talking.
            assert!(feed(0.1, 80).is_none());
            assert!(feed(0.0005, 1_000).is_none());
            let started = feed(0.1, 1_000).expect("the speech starts the turn");
            let quiet = started.iter().take_while(|sample| **sample < 0.1).count();
            assert!(quiet >= samples_in(Duration::from_millis(400)), "{quiet}");
            let speech = started.len() - quiet;
            assert!(speech >= samples_in(Duration::from_millis(spoken)));
        }
    }

    #[test]
    fn the_computers_own_voice_never_reaches_a_turn() {
        let frame = |speaker: f32, aec: Option<f32>| CaptureFrame {
            raw_mic: vec![0.2; 1_600].into(),
            raw_speaker: vec![speaker; 1_600].into(),
            aec_mic: aec.map(|level| vec![level; 1_600].into()),
        };
        let mut guard = EchoGuard::default();
        // Not capturing what plays: whatever the microphone hears may be it.
        assert_eq!(guard.clean(&frame(0.0, Some(0.2)))[0], 0.0);
        guard.hears_computer = true;
        assert_eq!(guard.clean(&frame(0.1, Some(0.05)))[0], 0.05);
        // Without cancellation it is deaf while something plays, and until
        // the room is quiet again.
        assert_eq!(guard.clean(&frame(0.1, None))[0], 0.0);
        for _ in 0..2 {
            assert_eq!(guard.clean(&frame(0.0, None))[0], 0.0);
        }
        assert_eq!(guard.clean(&frame(0.0, None))[0], 0.2);
    }
}
