//! When a recording ends by itself, decided without touching anything.

use std::time::{Duration, Instant};

use anlg_meeting_detect::detect::InstalledApp;

use super::apps::{carries_calls, is_browser};

/// Says it left the call while it is still in it.
const UNRELIABLE: &str = "com.kakao.KakaoTalkMac";

/// The apps a recording belongs to that say the call may have ended.
pub fn stop_candidates(triggers: &[String], stopped: &[InstalledApp]) -> Vec<String> {
    let of_the_call: Vec<_> = triggers
        .iter()
        .filter(|id| stopped.iter().any(|app| app.id == **id))
        .cloned()
        .collect();
    let mut candidates = if of_the_call.is_empty() {
        triggers.to_vec()
    } else {
        of_the_call
    };
    candidates.retain(|id| id != UNRELIABLE);
    candidates
}

/// The apps that must be quiet for the call to have ended.
pub fn must_be_quiet(triggers: &[String], candidates: &[String]) -> Vec<String> {
    let mut all = candidates.to_vec();
    if triggers.iter().any(|id| id == UNRELIABLE) {
        all.push(UNRELIABLE.to_owned());
    }
    all
}

/// The app that went quiet is not always the one with the call: a browser tab, a
/// recorder or a dictation tool can hold the microphone for part of a meeting.
/// When a meeting app went quiet only another app of the recording counts, so an
/// unrelated tab can't keep a finished call recording.
pub fn still_on_call(
    triggers: &[String],
    quiet: &[InstalledApp],
    using: Vec<InstalledApp>,
) -> Vec<InstalledApp> {
    let meeting_app_left = quiet.iter().any(carries_calls);
    let mut using = using;
    using.retain(|app| {
        !quiet.iter().any(|other| other.id == app.id)
            && carries_calls(app)
            && (!meeting_app_left || triggers.contains(&app.id))
    });
    using
}

/// A tab can leave the call while the browser keeps the microphone, and a
/// recording started by hand may be meant to outlast it.
pub fn asks_before_stopping(candidates: &[String], by_hand: bool) -> bool {
    by_hand || candidates.iter().any(|id| is_browser(id))
}

/// The one of the apps that left to show in the question.
pub fn left_the_call<'a>(
    candidates: &[String],
    stopped: &'a [InstalledApp],
) -> Option<&'a InstalledApp> {
    let of_the_call = || stopped.iter().filter(|app| candidates.contains(&app.id));
    of_the_call()
        .find(|app| is_browser(&app.id))
        .or_else(|| of_the_call().next())
}

pub const COUNTDOWN: Duration = Duration::from_secs(60);
/// From 0 to 1 over 60 dB, about -42 dBFS: over the hum of a quiet room and
/// under speech.
const AUDIBLE: f32 = 0.3;
/// A click or a cough doesn't keep a forgotten recording going.
const SOUND: Duration = Duration::from_secs(2);
/// A computer that slept between two looks heard nothing in between.
const LONGEST_TICK: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reason {
    Silence { minutes: u32 },
    Length { hours: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Countdown {
        reason: Reason,
        seconds: u64,
        first: bool,
    },
    Resumed,
    Stop(Reason),
}

/// What is recording, at one look.
pub struct Live<'a> {
    pub note: &'a str,
    pub elapsed: Duration,
    pub loudest: f32,
}

struct Followed {
    note: String,
    started: Instant,
    last: Instant,
    silent: Duration,
    sound: Duration,
    /// Asked to go on past the longest length.
    kept: bool,
    countdown: Option<(Reason, Instant)>,
}

/// Decides, once a second, when a recording that nobody seems to attend stops:
/// after so long without a sound or after so many hours, each with a countdown
/// that a sound or the person ends. Zero turns either off.
#[derive(Default)]
pub struct Forgotten(Option<Followed>);

impl Forgotten {
    pub fn look(
        &mut self,
        now: Instant,
        live: Option<Live>,
        silence_minutes: u32,
        most_hours: u32,
    ) -> Option<Step> {
        // A pause counts toward neither, and the silence starts over after it.
        let Some(live) = live else {
            let counting = self.0.take().is_some_and(|it| it.countdown.is_some());
            return counting.then_some(Step::Resumed);
        };
        if self.0.as_ref().is_none_or(|it| it.note != live.note) {
            self.0 = Some(Followed {
                note: live.note.to_owned(),
                started: now.checked_sub(live.elapsed).unwrap_or(now),
                last: now,
                silent: Duration::ZERO,
                sound: Duration::ZERO,
                kept: false,
                countdown: None,
            });
        }
        let it = self.0.as_mut().expect("it was just set");
        let passed = (now - it.last).min(LONGEST_TICK);
        it.last = now;
        if live.loudest >= AUDIBLE {
            it.sound += passed;
            if it.sound >= SOUND {
                it.silent = Duration::ZERO;
            }
        } else {
            it.sound = Duration::ZERO;
            it.silent += passed;
        }

        if let Some((reason, ends)) = it.countdown {
            let goes_on = match reason {
                Reason::Silence { .. } => silence_minutes == 0 || it.silent.is_zero(),
                Reason::Length { .. } => most_hours == 0,
            };
            if goes_on {
                it.countdown = None;
                return Some(Step::Resumed);
            }
            if now >= ends {
                it.countdown = None;
                return Some(Step::Stop(reason));
            }
            return Some(Step::Countdown {
                reason,
                seconds: (ends - now).as_secs_f64().ceil() as u64,
                first: false,
            });
        }

        let minutes = |count: u32| Duration::from_secs(u64::from(count) * 60);
        let reason = if silence_minutes > 0 && it.silent >= minutes(silence_minutes) {
            Reason::Silence {
                minutes: silence_minutes,
            }
        } else if most_hours > 0 && !it.kept && now - it.started >= minutes(most_hours * 60) {
            Reason::Length { hours: most_hours }
        } else {
            return None;
        };
        it.countdown = Some((reason, now + COUNTDOWN));
        Some(Step::Countdown {
            reason,
            seconds: COUNTDOWN.as_secs(),
            first: true,
        })
    }

    /// The silence is counted again; a longest length doesn't come back.
    pub fn keep(&mut self) -> bool {
        let Some(it) = &mut self.0 else {
            return false;
        };
        let Some((reason, _)) = it.countdown.take() else {
            return false;
        };
        it.kept |= matches!(reason, Reason::Length { .. });
        it.silent = Duration::ZERO;
        true
    }
}

/// A recording left running after everyone has gone would fill the disk.
pub const LONGEST: Duration = Duration::from_secs(12 * 60 * 60);

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> InstalledApp {
        InstalledApp {
            id: id.into(),
            name: id.into(),
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_apps_of_the_call_say_that_it_ended() {
        let triggers = ids(&["zoom", "slack"]);
        assert_eq!(stop_candidates(&triggers, &[app("zoom")]), ["zoom"]);
        assert_eq!(stop_candidates(&triggers, &[app("other")]), triggers);
        let unreliable = ids(&[UNRELIABLE, "zoom"]);
        let candidates = stop_candidates(&unreliable, &[app(UNRELIABLE)]);
        assert!(candidates.is_empty());
        assert_eq!(
            must_be_quiet(&unreliable, &ids(&["zoom"])),
            ["zoom", UNRELIABLE]
        );
    }

    #[test]
    fn another_meeting_app_on_the_microphone_keeps_the_call() {
        let triggers = ids(&["dictate"]);
        // A tool that was never the call went quiet.
        let on = still_on_call(&triggers, &[app("dictate")], vec![app("chrome")]);
        assert_eq!(on.len(), 1);
        // Zoom left, and the tab was not part of the recording.
        let triggers = ids(&["zoom"]);
        assert!(still_on_call(&triggers, &[app("zoom")], vec![app("chrome")]).is_empty());
        let both = ids(&["zoom", "chrome"]);
        let on = still_on_call(&both, &[app("zoom")], vec![app("chrome")]);
        assert_eq!(on.len(), 1);
    }

    struct Room {
        now: Instant,
        start: Instant,
        watch: Forgotten,
        limits: (u32, u32),
    }

    impl Room {
        fn new(minutes: u32, hours: u32) -> Self {
            let now = Instant::now();
            Self {
                now,
                start: now,
                watch: Forgotten::default(),
                limits: (minutes, hours),
            }
        }

        fn hear(&mut self, seconds: u64, loudest: f32) -> Vec<Step> {
            (0..seconds)
                .filter_map(|_| {
                    self.now += Duration::from_secs(1);
                    let live = Live {
                        note: "note",
                        elapsed: self.now - self.start,
                        loudest,
                    };
                    self.watch
                        .look(self.now, Some(live), self.limits.0, self.limits.1)
                })
                .collect()
        }
    }

    #[test]
    fn silence_counts_down_and_stops() {
        let mut room = Room::new(10, 0);
        assert!(room.hear(600, 0.).is_empty());
        let steps = room.hear(61, 0.);
        let reason = Reason::Silence { minutes: 10 };
        assert_eq!(
            steps[0],
            Step::Countdown {
                reason,
                seconds: 60,
                first: true
            }
        );
        assert_eq!(steps.last(), Some(&Step::Stop(reason)));
        assert_eq!(steps.len(), 61);
    }

    #[test]
    fn talking_ends_the_countdown_and_a_click_does_not() {
        let mut room = Room::new(10, 0);
        room.hear(602, 0.);
        assert!(matches!(
            room.hear(1, 0.9)[..],
            [Step::Countdown { first: false, .. }]
        ));
        assert_eq!(room.hear(1, 0.9), [Step::Resumed]);
        assert!(room.hear(599, 0.).is_empty());
    }

    #[test]
    fn a_length_that_was_kept_does_not_come_back() {
        let mut room = Room::new(0, 1);
        let steps = room.hear(3601, 0.9);
        assert!(matches!(
            steps[0],
            Step::Countdown {
                reason: Reason::Length { hours: 1 },
                ..
            }
        ));
        assert!(room.watch.keep());
        assert!(room.hear(7200, 0.9).is_empty());
        assert!(!room.watch.keep());
    }

    #[test]
    fn a_pause_starts_the_silence_over() {
        let mut room = Room::new(10, 0);
        room.hear(602, 0.);
        assert_eq!(room.watch.look(room.now, None, 10, 0), Some(Step::Resumed));
        assert!(room.hear(599, 0.).is_empty());
    }
}
