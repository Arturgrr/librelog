// What the pointer says without ink: clicks, the pointing hold and rests, tied to the words
// spoken around them. The thresholds and the way speech finds its gesture follow Clipy Local
// (Apache-2.0, © 2026 Clipy) at `desktop/src-tauri/crates/clipy-local-moments/src/{evidence,
// fusion}.rs`: click clusters of 1.5 s and 28 px, a hold frame taken 120 ms before the release,
// rests within 28 px, and a window of 3 s before to 5 s after a word in which a gesture just
// after it beats one before. Rewritten for Librelog's annotation clock, cue words and key frames.

use crate::keyframes::spoken_cue;
use crate::model::*;

/// Clicks this close in time and place are one gesture ("clicked 3 times").
const CLICK_GAP_MS: u64 = 1_500;
/// In points of the recorded area.
const SAME_SPOT: f64 = 28.0;
/// A pointing hold shorter than this was a key press, not a gesture.
const MIN_HOLD_MS: u64 = 400;
/// The frame of a hold: just before the release, when the pointer is where it was going.
const HOLD_LEAD_MS: u64 = 120;
/// A rest nobody spoke over counts from this long…
const MIN_REST_MS: u64 = 2_000;
/// …and one with a pointing word inside from this short.
const MIN_SPOKEN_REST_MS: u64 = 250;
/// Past this the pointer was parked, not pointing.
const PARKED_MS: u64 = 10_000;
/// How far around a word its gesture is looked for: (before, after). A weak cue, which is as
/// often filler, looks closer.
const STRONG_WINDOW: (u64, u64) = (3_000, 5_000);
const WEAK_WINDOW: (u64, u64) = (1_500, 2_500);
/// Words quoted from the cue on.
const PHRASE_WORDS: usize = 4;
const MAX_LABEL_CHARS: usize = 80;

/// Where the pointer was: points from the recorded area's top-left corner. One outside the area
/// says the pointer left it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerSample {
    pub t: u64,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerClick {
    pub t: u64,
    pub x: f64,
    pub y: f64,
    pub secondary: bool,
    /// The name of what was clicked, as accessibility gives it. Never what a field holds.
    pub label: Option<String>,
    /// What it is, in words: "button", "link"…
    pub role: Option<String>,
}

/// The pointing key held: the pointer's way, and what it pointed at in the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerHold {
    pub points: Vec<PointerSample>,
    pub label: Option<String>,
    pub role: Option<String>,
}

/// Everything the host saw the pointer do. Samples are taken as it moves: between two of them it
/// was still.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerTrack {
    pub samples: Vec<PointerSample>,
    pub clicks: Vec<PointerClick>,
    pub holds: Vec<PointerHold>,
}

/// The gestures in `track`, in time order and named `g1`…: every click and hold, and the rests
/// worth telling (long ones, and ones a pointing word was said over). `width` and `height` are
/// the recorded area's size in points. Each has the words it was said with, if any, and no
/// frame yet.
pub fn gestures_of(
    track: &PointerTrack,
    strokes: &[Stroke],
    transcript: &Transcript,
    width: f64,
    height: f64,
    duration_ms: u64,
) -> Vec<Gesture> {
    if !(width >= 1.0 && height >= 1.0) {
        return Vec::new();
    }
    let area = Area { width, height };
    let mut gestures = clicks(&track.clicks, area);
    gestures.extend(track.holds.iter().filter_map(|hold| point(hold, area)));
    let cues = cues(transcript);
    let busy: Vec<(u64, u64)> = gestures
        .iter()
        .map(|g| (g.t0, g.t1))
        .chain(strokes.iter().map(|s| (s.t0, s.t1)))
        .collect();
    gestures.extend(
        rests(&track.samples, area, duration_ms)
            .into_iter()
            .filter(|rest| !busy.iter().any(|&(t0, t1)| t0 <= rest.t1 && rest.t0 <= t1))
            .filter(|rest| {
                rest.t1 - rest.t0 >= MIN_REST_MS || cues.iter().any(|cue| over(rest, cue))
            }),
    );
    gestures.sort_by_key(|g| (g.t0, g.t1));
    for cue in &cues {
        let Some(gesture) = nearest(&mut gestures, cue) else {
            continue;
        };
        gesture.said = Some(cue.phrase.clone());
        gesture.said_at = Some(cue.t);
    }
    for (i, gesture) in gestures.iter_mut().enumerate() {
        gesture.id = format!("g{}", i + 1);
        gesture.description = describe_gesture(gesture);
    }
    gestures
}

/// When a gesture's frame should be: what was clicked as it was before the click changed it,
/// and what was pointed at once the pointer got there.
pub(crate) fn frame_time(gesture: &Gesture) -> u64 {
    match gesture.kind {
        GestureKind::Click => gesture.t0,
        GestureKind::Point => gesture.t1.saturating_sub(HOLD_LEAD_MS).max(gesture.t0),
        GestureKind::Rest => gesture
            .said_at
            .unwrap_or((gesture.t0 + gesture.t1) / 2)
            .clamp(gesture.t0, gesture.t1),
    }
}

/// `clicked “Save” (button) at x 0.42, y 0.10 while saying “this button here”`.
pub fn describe_gesture(gesture: &Gesture) -> String {
    let [x, y] = gesture.at;
    let place = format!("x {x:.2}, y {y:.2}");
    let target = match (&gesture.label, &gesture.role) {
        (Some(label), Some(role)) => format!(" “{label}” ({role})"),
        (Some(label), None) => format!(" “{label}”"),
        (None, Some(role)) => format!(" a {role}"),
        (None, None) => String::new(),
    };
    let seconds = (gesture.t1 - gesture.t0) as f64 / 1_000.0;
    let mut text = match gesture.kind {
        GestureKind::Click => {
            let verb = if gesture.secondary {
                "right-clicked"
            } else {
                "clicked"
            };
            let times = match gesture.count {
                0 | 1 => String::new(),
                n => format!(" {n} times"),
            };
            format!("{verb}{target} at {place}{times}")
        }
        GestureKind::Point => {
            let aimed = if target.is_empty() {
                String::new()
            } else {
                format!("{target},")
            };
            format!("pointed at{aimed} {place} for {seconds:.1}s")
        }
        GestureKind::Rest => format!("rested the pointer at {place} for {seconds:.1}s"),
    };
    if let Some(said) = &gesture.said {
        text.push_str(&format!(" while saying “{said}”"));
    }
    text
}

#[derive(Clone, Copy)]
struct Area {
    width: f64,
    height: f64,
}

impl Area {
    fn has(&self, x: f64, y: f64) -> bool {
        (0.0..=self.width).contains(&x) && (0.0..=self.height).contains(&y)
    }

    fn norm(&self, x: f64, y: f64) -> [f32; 2] {
        [
            (x / self.width).clamp(0.0, 1.0) as f32,
            (y / self.height).clamp(0.0, 1.0) as f32,
        ]
    }
}

fn gesture(kind: GestureKind, t0: u64, t1: u64, at: [f32; 2]) -> Gesture {
    Gesture {
        id: String::new(),
        kind,
        t0,
        t1,
        at,
        path: Vec::new(),
        count: 1,
        secondary: false,
        label: None,
        role: None,
        said: None,
        said_at: None,
        description: String::new(),
        frame: None,
    }
}

/// One line, trimmed and cut: names come from other apps.
fn tidy(text: &Option<String>) -> Option<String> {
    let text = text
        .as_deref()?
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= MAX_LABEL_CHARS {
        return Some(text);
    }
    Some(text.chars().take(MAX_LABEL_CHARS - 1).collect::<String>() + "…")
}

fn clicks(clicks: &[PointerClick], area: Area) -> Vec<Gesture> {
    let mut clicks: Vec<&PointerClick> = clicks.iter().filter(|c| area.has(c.x, c.y)).collect();
    clicks.sort_by_key(|c| c.t);
    let mut out: Vec<(Gesture, f64, f64)> = Vec::new();
    for click in clicks {
        if let Some((last, x, y)) = out.last_mut()
            && click.t - last.t1 <= CLICK_GAP_MS
            && click.secondary == last.secondary
            && (click.x - *x).hypot(click.y - *y) <= SAME_SPOT
        {
            last.t1 = click.t;
            last.count += 1;
            continue;
        }
        let mut one = gesture(
            GestureKind::Click,
            click.t,
            click.t,
            area.norm(click.x, click.y),
        );
        one.secondary = click.secondary;
        one.label = tidy(&click.label);
        one.role = tidy(&click.role);
        out.push((one, click.x, click.y));
    }
    out.into_iter().map(|(gesture, _, _)| gesture).collect()
}

fn point(hold: &PointerHold, area: Area) -> Option<Gesture> {
    let points: Vec<(f64, f64, u64)> = hold
        .points
        .iter()
        .filter(|p| area.has(p.x, p.y))
        .map(|p| (p.x, p.y, p.t))
        .collect();
    let path = Stroke::from_points(&points, area.width, area.height)?;
    if path.t1 - path.t0 < MIN_HOLD_MS {
        return None;
    }
    let &(x, y, _) = points.last()?;
    let mut one = gesture(GestureKind::Point, path.t0, path.t1, area.norm(x, y));
    one.path = path.pts;
    one.label = tidy(&hold.label);
    one.role = tidy(&hold.role);
    Some(one)
}

/// Every stretch the pointer stayed within `SAME_SPOT`, long enough to be meant and too short to
/// be parked. Where it was when the recording started was nobody's gesture.
fn rests(samples: &[PointerSample], area: Area, duration_ms: u64) -> Vec<Gesture> {
    let mut samples: Vec<PointerSample> = samples.to_vec();
    samples.sort_by_key(|s| s.t);
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=samples.len() {
        let anchor = samples[start];
        let moved = match samples.get(i) {
            Some(next) => {
                !area.has(next.x, next.y)
                    || (next.x - anchor.x).hypot(next.y - anchor.y) > SAME_SPOT
            }
            None => true,
        };
        if !moved {
            continue;
        }
        let end = samples.get(i).map_or(duration_ms, |next| next.t);
        let long = end.saturating_sub(anchor.t);
        if start > 0
            && area.has(anchor.x, anchor.y)
            && (MIN_SPOKEN_REST_MS..=PARKED_MS).contains(&long)
        {
            let last = samples[i - 1];
            out.push(gesture(
                GestureKind::Rest,
                anchor.t,
                end,
                area.norm(last.x, last.y),
            ));
        }
        start = i;
    }
    out
}

struct Cue {
    t: u64,
    strong: bool,
    phrase: String,
}

fn cues(transcript: &Transcript) -> Vec<Cue> {
    let words = &transcript.words;
    words
        .iter()
        .enumerate()
        .filter_map(|(i, word)| {
            let (_, _, strong) = spoken_cue(&word.text)?;
            let mut phrase: Vec<&str> = Vec::new();
            for next in words[i..].iter().take(PHRASE_WORDS) {
                let text = next.text.trim();
                phrase.push(text.trim_matches(|c: char| !c.is_alphanumeric()));
                if text.ends_with(['.', ',', '!', '?', ';', ':', '…']) {
                    break;
                }
            }
            phrase.retain(|part| !part.is_empty());
            Some(Cue {
                t: word.t0,
                strong,
                phrase: phrase.join(" "),
            })
        })
        .collect()
}

fn over(gesture: &Gesture, cue: &Cue) -> bool {
    gesture.t0 <= cue.t && cue.t <= gesture.t1
}

/// The gesture a cue speaks of: one under way, else the closest just after it, else the closest
/// before. A gesture keeps the first words said with it, unless later ones are closer.
fn nearest<'a>(gestures: &'a mut [Gesture], cue: &Cue) -> Option<&'a mut Gesture> {
    let (before, after) = if cue.strong {
        STRONG_WINDOW
    } else {
        WEAK_WINDOW
    };
    let distance = |g: &Gesture, t: u64| {
        if g.t0 <= t && t <= g.t1 {
            // A hold or click under a word is meant more than a rest.
            u64::from(g.kind == GestureKind::Rest)
        } else if g.t0 > t {
            g.t0 - t
        } else {
            STRONG_WINDOW.1 + (t - g.t1)
        }
    };
    gestures
        .iter_mut()
        .filter(|g| match g.kind {
            GestureKind::Rest => over(g, cue),
            _ => g.t0 <= cue.t + after && cue.t <= g.t1 + before,
        })
        .min_by_key(|g| distance(g, cue.t))
        .filter(|g| {
            g.said_at
                .is_none_or(|t| distance(g, cue.t) < distance(g, t))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(t: u64, x: f64, y: f64) -> PointerClick {
        PointerClick {
            t,
            x,
            y,
            secondary: false,
            label: None,
            role: None,
        }
    }

    fn sample(t: u64, x: f64, y: f64) -> PointerSample {
        PointerSample { t, x, y }
    }

    fn said(words: &[(u64, &str)]) -> Transcript {
        Transcript {
            words: words
                .iter()
                .map(|&(t0, text)| Word {
                    t0,
                    t1: t0 + 200,
                    text: text.into(),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn gestures(track: &PointerTrack, transcript: &Transcript) -> Vec<Gesture> {
        gestures_of(track, &[], transcript, 1_000.0, 500.0, 60_000)
    }

    #[test]
    fn clicks_on_one_spot_are_one_gesture_with_the_name_of_what_was_clicked() {
        let mut first = click(1_000, 420.0, 50.0);
        first.label = Some("  Try\nagain ".into());
        first.role = Some("button".into());
        let track = PointerTrack {
            clicks: vec![
                first,
                click(1_400, 424.0, 52.0),
                click(2_000, 420.0, 50.0),
                // Elsewhere, and then too late.
                click(2_100, 700.0, 50.0),
                click(9_000, 700.0, 50.0),
                click(9_100, 1_700.0, 50.0),
            ],
            ..Default::default()
        };
        let found = gestures(&track, &Transcript::default());
        let told: Vec<_> = found.iter().map(|g| g.description.as_str()).collect();
        assert_eq!(
            told,
            [
                "clicked “Try again” (button) at x 0.42, y 0.10 3 times",
                "clicked at x 0.70, y 0.10",
                "clicked at x 0.70, y 0.10",
            ]
        );
        assert_eq!(
            (found[0].t0, found[0].t1, &*found[0].id),
            (1_000, 2_000, "g1")
        );
    }

    #[test]
    fn a_hold_points_where_it_ended_and_a_tap_of_the_key_does_not() {
        let hold = |points: &[(u64, f64)]| PointerHold {
            points: points.iter().map(|&(t, x)| sample(t, x, 250.0)).collect(),
            ..Default::default()
        };
        let track = PointerTrack {
            holds: vec![
                hold(&[(1_000, 100.0), (2_000, 300.0), (3_500, 500.0)]),
                hold(&[(5_000, 100.0), (5_200, 110.0)]),
            ],
            ..Default::default()
        };
        let found = gestures(&track, &Transcript::default());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].at, [0.5, 0.5]);
        assert_eq!(found[0].path.len(), 9);
        assert_eq!(found[0].description, "pointed at x 0.50, y 0.50 for 2.5s");
        assert_eq!(frame_time(&found[0]), 3_380);
    }

    #[test]
    fn rests_count_when_long_or_spoken_over_but_not_when_parked() {
        let track = PointerTrack {
            samples: vec![
                // Where it was when the recording started.
                sample(0, 10.0, 10.0),
                // 2.5 s.
                sample(3_000, 200.0, 100.0),
                sample(3_100, 205.0, 100.0),
                // 0.6 s, with a word over it.
                sample(5_500, 600.0, 300.0),
                // 0.6 s without.
                sample(6_100, 800.0, 300.0),
                // Parked.
                sample(6_700, 500.0, 400.0),
                sample(30_000, 100.0, 400.0),
                // Out of the area: the rest ends.
                sample(30_100, -1.0, -1.0),
            ],
            ..Default::default()
        };
        let found = gestures(&track, &said(&[(5_700, "aqui,"), (5_900, "olha")]));
        let told: Vec<_> = found.iter().map(|g| g.description.as_str()).collect();
        assert_eq!(
            told,
            [
                "rested the pointer at x 0.20, y 0.20 for 2.5s",
                "rested the pointer at x 0.60, y 0.60 for 0.6s while saying “aqui”",
            ]
        );
    }

    #[test]
    fn a_pointing_word_goes_with_the_gesture_just_after_it_rather_than_the_one_before() {
        let track = PointerTrack {
            clicks: vec![click(1_000, 100.0, 100.0), click(4_000, 900.0, 400.0)],
            ..Default::default()
        };
        let words = said(&[(2_500, "Now"), (2_700, "this"), (2_900, "button.")]);
        let found = gestures(&track, &words);
        assert_eq!(found[0].said, None);
        assert_eq!(found[1].said.as_deref(), Some("this button"));
        assert_eq!(found[1].said_at, Some(2_700));
        assert_eq!(
            found[1].description,
            "clicked at x 0.90, y 0.80 while saying “this button”"
        );
        // Too far from any gesture to mean one.
        let far = gestures(&track, &said(&[(20_000, "here")]));
        assert!(far.iter().all(|g| g.said.is_none()));
    }

    #[test]
    fn a_rest_while_drawing_or_clicking_is_part_of_that() {
        let track = PointerTrack {
            samples: vec![
                sample(0, 10.0, 10.0),
                sample(1_000, 300.0, 100.0),
                sample(4_000, 900.0, 100.0),
            ],
            clicks: vec![click(2_000, 300.0, 100.0)],
            ..Default::default()
        };
        let found = gestures(&track, &Transcript::default());
        assert_eq!(
            found.iter().map(|g| g.kind).collect::<Vec<_>>(),
            [GestureKind::Click]
        );
    }
}
