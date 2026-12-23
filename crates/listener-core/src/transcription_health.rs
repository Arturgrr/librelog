use std::time::{Duration, Instant};

/// Smoothed level, of 1000, from which a stream is heard rather than silent.
const AUDIBLE_LEVEL: u16 = 50;
const STALL_AUDIBLE_SECONDS: u32 = 45;
const FINAL_STALL_AUDIBLE_SECONDS: u32 = 90;
const SECOND: Duration = Duration::from_secs(1);

/// Whether a recording's live transcription keeps up with what is said, and so whether its text
/// must be written again from the audio when it stops.
///
/// Live transcription can hang without any error: either nothing arrives, or partial words
/// that never become final do, and only final words are saved. So audible seconds since the
/// last activity of each kind are counted, and past either limit the recording has stalled.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptionHealth {
    /// Recording, and not yet finalizing.
    active: bool,
    paused: bool,
    requested: bool,
    live: bool,
    counted_at: Option<Instant>,
    silent_seconds: u32,
    unfinished_seconds: u32,
    stalled: bool,
    needs_repair: bool,
    partial_words: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptionHealthEvent {
    /// The recording started, or how it transcribes changed.
    Active {
        /// Live transcription was asked for.
        requested: bool,
        /// It is how the recording transcribes now.
        live: bool,
        degraded: bool,
    },
    Finalizing,
    Paused(bool),
    /// How loud each side is, of 1000; several a second while audio is captured.
    Level {
        mic: u16,
        speaker: u16,
    },
    /// What a transcript update brought.
    Transcript {
        final_words: bool,
        partial_words: bool,
    },
}

impl TranscriptionHealth {
    /// Applies `event`, which happened at `now`, and says whether the transcription stalled or
    /// recovered with it.
    pub fn reduce(mut self, event: TranscriptionHealthEvent, now: Instant) -> (Self, Option<bool>) {
        let stalled = self.stalled;
        match event {
            TranscriptionHealthEvent::Active {
                requested,
                live,
                degraded,
            } => {
                if !self.active {
                    self.active = true;
                    self.counted_at = Some(now);
                    self.silent_seconds = 0;
                    self.unfinished_seconds = 0;
                }
                self.requested = requested;
                self.live = live;
                self.needs_repair |= requested && (!live || degraded);
            }
            TranscriptionHealthEvent::Finalizing => self.active = false,
            TranscriptionHealthEvent::Paused(paused) => self.paused = paused,
            TranscriptionHealthEvent::Level { mic, speaker } => {
                self.count_second(mic.max(speaker) >= AUDIBLE_LEVEL, now);
            }
            TranscriptionHealthEvent::Transcript {
                final_words,
                partial_words,
            } => {
                self.partial_words = partial_words;
                if final_words || partial_words {
                    self.silent_seconds = 0;
                }
                if final_words {
                    self.unfinished_seconds = 0;
                    self.stalled = false;
                }
            }
        }
        let changed = (self.stalled != stalled).then_some(self.stalled);
        (self, changed)
    }

    /// A muted microphone doesn't stop the count: the other side is still transcribed.
    fn count_second(&mut self, audible: bool, now: Instant) {
        let Some(elapsed) = self
            .counted_at
            .map(|at| now.saturating_duration_since(at))
            .filter(|elapsed| *elapsed >= SECOND)
        else {
            return;
        };
        // Keeps to whole seconds, but time without any level, as in a sleep, counts as one.
        self.counted_at = Some(now - Duration::from_nanos(u64::from(elapsed.subsec_nanos())));
        if !self.active || self.paused || !self.requested || !self.live || self.stalled || !audible
        {
            return;
        }
        self.silent_seconds += 1;
        self.unfinished_seconds += 1;
        if self.silent_seconds >= STALL_AUDIBLE_SECONDS
            || self.unfinished_seconds >= FINAL_STALL_AUDIBLE_SECONDS
        {
            self.stalled = true;
            self.needs_repair = true;
        }
    }

    pub fn stalled(&self) -> bool {
        self.stalled
    }

    /// Whether the live text misses something, were the recording to end now: words that never
    /// became final are not saved.
    pub fn needs_repair(&self) -> bool {
        self.needs_repair || (self.requested && self.partial_words)
    }
}

#[cfg(test)]
mod tests {
    use super::TranscriptionHealthEvent as E;
    use super::*;

    struct Recording {
        health: TranscriptionHealth,
        now: Instant,
    }

    const LIVE: E = E::Active {
        requested: true,
        live: true,
        degraded: false,
    };
    const LOUD: E = E::Level {
        mic: 0,
        speaker: 50,
    };
    const PARTIAL: E = E::Transcript {
        final_words: false,
        partial_words: true,
    };
    const FINAL: E = E::Transcript {
        final_words: true,
        partial_words: false,
    };

    impl Recording {
        fn started(event: E) -> Self {
            let mut recording = Self {
                health: TranscriptionHealth::default(),
                now: Instant::now(),
            };
            recording.tell(event);
            recording
        }

        fn tell(&mut self, event: E) -> Option<bool> {
            let (health, changed) = std::mem::take(&mut self.health).reduce(event, self.now);
            self.health = health;
            changed
        }

        /// Ten levels a second for `seconds`, and the second it stalled in.
        fn hear(&mut self, level: E, seconds: u32) -> Option<u32> {
            let mut stalled = None;
            for tenth in 1..=seconds * 10 {
                self.now += Duration::from_millis(100);
                if self.tell(level) == Some(true) {
                    assert_eq!(stalled, None, "told twice");
                    stalled = Some(tenth.div_ceil(10));
                }
            }
            stalled
        }
    }

    #[test]
    fn stalls_after_45_audible_seconds_without_words_and_stays_so_until_final_ones() {
        let mut recording = Recording::started(LIVE);
        assert_eq!(recording.hear(LOUD, 100), Some(45));
        assert!(recording.health.stalled() && recording.health.needs_repair());
        assert_eq!(recording.tell(PARTIAL), None);
        assert_eq!(recording.tell(FINAL), Some(false));
        // What was missed while stalled is still missing.
        assert!(recording.health.needs_repair());
        assert_eq!(recording.hear(LOUD, 100), Some(45));
    }

    #[test]
    fn stalls_after_90_seconds_of_partial_words_that_never_become_final() {
        let mut recording = Recording::started(LIVE);
        let stalled = (1..=100).find(|_| {
            recording.tell(PARTIAL);
            recording.hear(LOUD, 1).is_some()
        });
        assert_eq!(stalled, Some(90));
    }

    #[test]
    fn words_start_the_count_again() {
        let mut recording = Recording::started(LIVE);
        for _ in 0..5 {
            assert_eq!(recording.hear(LOUD, 44), None);
            recording.tell(FINAL);
        }
        assert!(!recording.health.needs_repair());
    }

    #[test]
    fn silence_pauses_and_a_recording_not_transcribed_live_never_stall() {
        let quiet = E::Level {
            mic: 49,
            speaker: 0,
        };
        assert_eq!(Recording::started(LIVE).hear(quiet, 200), None);
        for before in [E::Paused(true), E::Finalizing] {
            let mut recording = Recording::started(LIVE);
            recording.tell(before);
            assert_eq!(recording.hear(LOUD, 200), None);
        }
        for (requested, live) in [(false, false), (true, false)] {
            let mut recording = Recording::started(E::Active {
                requested,
                live,
                degraded: false,
            });
            assert_eq!(recording.hear(LOUD, 200), None);
            assert_eq!(recording.health.needs_repair(), requested);
        }
        // A computer that slept heard nothing meanwhile.
        let mut recording = Recording::started(LIVE);
        recording.now += Duration::from_secs(3600);
        assert_eq!(recording.hear(LOUD, 40), None);
    }

    /// Live transcription that failed for a while left a gap even once it works again.
    #[test]
    fn a_failure_is_repaired_even_after_it_recovers_and_keeps_the_count() {
        for (live, degraded) in [(false, false), (true, true)] {
            let mut recording = Recording::started(LIVE);
            recording.hear(LOUD, 40);
            recording.tell(E::Active {
                requested: true,
                live,
                degraded,
            });
            recording.tell(LIVE);
            assert!(recording.health.needs_repair());
            assert_eq!(recording.hear(LOUD, 10), Some(5));
        }
    }

    #[test]
    fn words_still_partial_when_it_stops_are_repaired_only_if_live_was_asked_for() {
        for requested in [true, false] {
            let mut recording = Recording::started(E::Active {
                requested,
                live: requested,
                degraded: false,
            });
            recording.tell(PARTIAL);
            recording.tell(E::Finalizing);
            assert_eq!(recording.health.needs_repair(), requested);
            // The last update may still turn them into final words.
            recording.tell(FINAL);
            assert!(!recording.health.needs_repair());
        }
    }
}
