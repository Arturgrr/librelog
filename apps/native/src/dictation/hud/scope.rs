//! The dictation HUD's scope: a braided pair of oscilloscope traces that follow
//! the voice, drawn as smooth lines across the plate. The motion (springs, auto
//! level, voices, traces and the enter/work/clear scans) is ported from Hex's
//! Dot scope (MIT, © 2026 Christopher Langton): `src/rune_hud/dot_scope.rs`
//! and `src/rune_hud/dot_scope/scope.rs`, with Hex's default tuning and its
//! default processing look (Flow). The macOS HUD runs the same simulation in
//! Swift (`crates/dictation-ui-macos`), and the current app's page in
//! TypeScript (`apps/desktop/src/dictation/hud/scope.ts`).

use std::f64::consts::{PI, TAU};

use super::spring::{REDUCED_FADE, Spring, SpringSpec};

/// Points sampled along each trace.
pub const SAMPLES: usize = 127;
/// Half the sampled span, pt: a little inside the recording plate.
pub const SPAN: f64 = 54.6;
/// The farthest a trace swings from the middle, pt.
const SWING: f64 = 9.;
/// The front trace's stroke, pt; the back one is a little thinner.
pub const LINE_WIDTH: f64 = 1.5;
const WIDTH: f64 = 112.;
const PROCESSING_WIDTH: f64 = 76.;
pub const HEIGHT: f64 = 26.;
const BRAID_SPEED: f64 = 1.;
const HELIX_CYCLES: f64 = 1.6;
const GAIN: f64 = 1.;
const RESPONSE: f64 = 6.5;
const RELEASE: f64 = 0.15;
const HISTORY_SPEED: f64 = 150.;
const SHIMMER_PASS: f64 = 0.55;
const SHIMMER: f64 = 1.;
const TRANSITION: f64 = 0.3;
const BOUNCE: f64 = 0.15;
const AUTO_RELEASE: f64 = 3.;
const NOISE_FLOOR: f64 = -60.;

const STEP: f64 = 1. / 240.;
const HISTORY: usize = 512;
const SPEEDS: [f64; 4] = [0.8, 1.25, 1.85, 2.6];
const BASE: [f64; 4] = [0.55, 0.42, 0.3, 0.2];
const SPATIAL: [f64; 4] = [1.4, 2.4, 3.8, 5.6];
const START_WIDTH: f64 = 30.;
const ENTER: f64 = 0.42;
const WIPE: f64 = 0.3;
const BREATH_PERIOD: f64 = 5.5;
const HIDDEN_SCALE: f64 = 0.9;
const HIDDEN_SOFTNESS: f64 = 3.;
/// How much the resting helix swells while Flow works.
const WORK_HELIX: f64 = 2.6;
/// Flow's bands sit this far apart, as a share of the processing width.
const FLOW_SPACING: f64 = 0.7;
/// The recording carrier's slowest turn, Hz.
const CARRIER_REST: f64 = 0.14;

/// One band per this many seconds.
const WORK_PERIOD: f64 = 2. * SHIMMER_PASS;
const FLOW_GAP: f64 = FLOW_SPACING * PROCESSING_WIDTH;
const FLOW_SPEED: f64 = FLOW_GAP / WORK_PERIOD;
const PULSE_SPEED: f64 = (PROCESSING_WIDTH / 2. + 12.) / (1.4 * WORK_PERIOD);

/// A meter's RMS as dBFS.
pub fn loudness(rms: f32) -> f64 {
    20. * (f64::from(rms).max(0.) + 1e-6).log10()
}

/// A slow auto level: the loudest the speaker has recently been reads as full
/// and the room as silent, so a quiet microphone and a loud one move the scope
/// alike. The peak never sits less than 16 dB above the room or the noise
/// floor, so silence is never boosted to full.
#[derive(Clone, Copy)]
struct AutoLevel {
    peak: f64,
    room: f64,
}

impl AutoLevel {
    fn new() -> Self {
        Self {
            peak: -30.,
            room: -55.,
        }
    }

    fn step(&mut self, loudness: f64, h: f64, release: f64, noise_floor: f64) -> f64 {
        let db = loudness.max(-120.);
        let follow = |value: f64, target: f64, time: f64| {
            value + (target - value) * (1. - (-h / time.max(1e-3)).exp())
        };
        self.room = follow(self.room, db, if db < self.room { 0.3 } else { 6. });
        let lowest = self.room.max(noise_floor) + 16.;
        self.peak = if db > self.peak {
            follow(self.peak, db, 0.04)
        } else {
            follow(self.peak, lowest, release)
        };
        self.peak = self.peak.max(lowest);
        let low = (self.room.max(noise_floor) + 5.).max(self.peak - 24.);
        ((db - low) / (self.peak - low).max(1.)).clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Recording,
    Processing,
    Done,
    Failed,
}

#[derive(Default)]
struct Voice {
    level: f64,
    reservoir: f64,
    energy: f64,
    band: f64,
}

impl Voice {
    fn step(&mut self, raw: f64, h: f64) {
        let rise = if raw > self.level { 0.035 } else { 0.095 };
        self.level += (raw - self.level) * (1. - (-h / rise).exp());
        self.reservoir += (1.75 * self.level * self.level - self.reservoir / 1.8) * h;
        self.energy = 1. - (-self.reservoir * 1.45).exp();
        let rise = if raw > self.band { 0.025 } else { 0.14 };
        self.band += (raw - self.band) * (1. - (-h / rise).exp());
    }
}

struct Trace {
    phases: [f64; 4],
    envelope: f64,
    amplitude: f64,
    amplitude_velocity: f64,
    /// The amplitude and each component's, one entry for each step.
    history: Box<[[f64; 5]]>,
    head: usize,
}

impl Trace {
    fn new(phases: [f64; 4]) -> Self {
        Self {
            phases,
            envelope: 0.,
            amplitude: 0.,
            amplitude_velocity: 0.,
            history: vec![[0.; 5]; HISTORY].into(),
            head: 0,
        }
    }

    fn tick(&mut self, voice: &Voice, live: f64, speed: f64, h: f64) {
        let rise = if voice.level > self.envelope {
            0.022
        } else {
            RELEASE
        };
        self.envelope += (voice.level - self.envelope) * (1. - (-h / rise).exp());
        let w = TAU * RESPONSE;
        let z = 0.52;
        self.amplitude_velocity +=
            (-w * w * (self.amplitude - self.envelope) - 2. * z * w * self.amplitude_velocity) * h;
        self.amplitude += self.amplitude_velocity * h;
        let go = 0.6 + 1.1 * (self.envelope * 1.6).min(1.);
        for (phase, lane) in self.phases.iter_mut().zip(SPEEDS) {
            *phase = (*phase + h * TAU * lane * go * speed) % TAU;
        }
        // With flat bands each group is the mean, so the prototype's
        // `g / (mean + 0.06)` emphasis is the same for every component.
        let emphasis = 0.35 + 0.65 * (voice.band / (voice.band + 0.06)).min(2.);
        let amplitude = self.amplitude.max(0.) * live;
        let entry = &mut self.history[self.head];
        entry[0] = amplitude;
        for (part, base) in entry[1..].iter_mut().zip(BASE) {
            *part = amplitude * base * emphasis;
        }
        self.head = (self.head + 1) % HISTORY;
    }

    /// The amplitude and each component's, `delay` seconds ago.
    fn past(&self, delay: f64) -> [f64; 5] {
        let d = (delay / STEP).min((HISTORY - 2) as f64);
        let i = d.floor();
        let k = d - i;
        let a = (self.head + 2 * HISTORY - 1 - i as usize) % HISTORY;
        let b = (a + HISTORY - 1) % HISTORY;
        std::array::from_fn(|channel| {
            self.history[a][channel] * (1. - k) + self.history[b][channel] * k
        })
    }
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn bump(d: f64, w: f64) -> f64 {
    (-(d / w) * (d / w)).exp()
}

enum Envelope {
    Enter {
        reach: f64,
        head: f64,
        unfold: f64,
    },
    Work {
        head: f64,
        swell: f64,
    },
    Clear {
        front: f64,
        head: f64,
        shine: f64,
        swell: f64,
    },
}

/// The x of trace sample `s`, pt from the plate's middle.
fn sample_x(s: usize) -> f64 {
    (s as f64 / (SAMPLES - 1) as f64 - 0.5) * 2. * SPAN
}

/// How the plate stands in one frame.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub width: f64,
    pub opacity: f64,
    pub scale: f64,
    pub softness: f64,
    pub cool: f64,
    pub fail: f64,
}

/// What the scope follows in one frame.
#[derive(Clone, Copy)]
pub struct Frame {
    pub stage: Stage,
    pub visible: bool,
    pub loudness: f64,
    pub reduce_motion: bool,
}

/// Each sample's (y, intensity): y in pt from the plate's middle, down;
/// intensity 0–1 for the stroke, above 1 where a light passes.
pub type Line = [(f32, f32); SAMPLES];

/// The scope simulation, stepped at a fixed 240 Hz so any frame rate draws the
/// same picture.
pub struct Scope {
    pub stage: Stage,
    /// The front trace, then the back one.
    pub lines: [Line; 2],
    elapsed: f64,
    speed_at_done: f64,
    flow_offset: f64,
    flow_turn: f64,
    auto: AutoLevel,
    voices: [Voice; 2],
    traces: [Trace; 2],
    live: f64,
    carrier: f64,
    time: f64,
    steps: u64,
    pending: f64,
    reduce_motion: bool,
    width: Spring,
    opacity: Spring,
    scale: Spring,
    softness: Spring,
    cool: Spring,
    fail: Spring,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            stage: Stage::Recording,
            lines: [[(0., 0.); SAMPLES]; 2],
            elapsed: 0.,
            speed_at_done: 0.,
            flow_offset: 0.,
            flow_turn: 0.,
            auto: AutoLevel::new(),
            voices: Default::default(),
            traces: [
                Trace::new([0.1, 1.7, 3.3, 4.6]),
                Trace::new([2.4, 0.6, 5.1, 1.9]),
            ],
            live: 0.,
            carrier: 0.,
            time: 0.,
            steps: 0,
            pending: 0.,
            reduce_motion: false,
            width: Spring::new(START_WIDTH),
            opacity: Spring::new(0.),
            scale: Spring::new(HIDDEN_SCALE),
            softness: Spring::new(HIDDEN_SOFTNESS),
            cool: Spring::new(0.),
            fail: Spring::new(0.),
        }
    }
}

impl Scope {
    /// Starts a recording from nothing: the scanner unfolds the trace again.
    /// The auto level remembers the speaker.
    pub fn restart(&mut self, reduce_motion: bool) {
        *self = Self {
            auto: self.auto,
            ..Self::default()
        };
        if reduce_motion {
            self.scale.jump(1.);
            self.softness.jump(0.);
            self.width.jump(WIDTH);
        }
    }

    pub fn pose(&self) -> Pose {
        Pose {
            width: self.width.x.max(HEIGHT),
            opacity: self.opacity.x.clamp(0., 1.),
            scale: self.scale.x.max(0.01),
            softness: self.softness.x.clamp(0., HIDDEN_SOFTNESS),
            cool: self.cool.x.clamp(0., 1.),
            fail: self.fail.x.clamp(0., 1.),
        }
    }

    /// Whether the scope has faded out after being hidden.
    pub fn settled(&self) -> bool {
        self.opacity.target == 0. && self.opacity.x < 0.002
    }

    /// Advances by `dt` seconds in fixed 240 Hz steps.
    pub fn advance(&mut self, dt: f64, frame: Frame) {
        if frame.stage != self.stage {
            match frame.stage {
                Stage::Done => self.speed_at_done = 1.5 * PULSE_SPEED,
                Stage::Processing => self.flow_offset = -self.width.x / 2. - 4.,
                Stage::Recording | Stage::Failed => {}
            }
            self.stage = frame.stage;
            self.elapsed = 0.;
        }
        self.reduce_motion = frame.reduce_motion;
        self.pending += dt.clamp(0., 0.25);
        while self.pending >= STEP {
            self.pending -= STEP;
            self.step(frame);
        }
    }

    /// The carrier turn that moves the helix at Flow's band speed, Hz.
    fn flow_turn_hz(&self) -> f64 {
        FLOW_SPEED * HELIX_CYCLES / self.width.x.max(1.)
    }

    fn step(&mut self, frame: Frame) {
        let h = STEP;
        let recording = self.stage == Stage::Recording && frame.visible;
        let level = if recording {
            let level = self.auto.step(frame.loudness, h, AUTO_RELEASE, NOISE_FLOOR);
            (level * GAIN).clamp(0., 1.)
        } else {
            0.
        };
        self.voices[0].step(level, h);
        self.voices[1].step(level * 0.85, h);
        let live = if recording { 1. } else { 0. };
        self.live += (live - self.live) * (1. - (-h / 0.55_f64).exp());
        let speed = if frame.reduce_motion { 0. } else { BRAID_SPEED };
        for (trace, voice) in self.traces.iter_mut().zip(&self.voices) {
            trace.tick(voice, self.live, speed, h);
        }
        let energy = self.voices[0].energy.max(self.voices[1].energy);
        let working = matches!(self.stage, Stage::Processing | Stage::Done);
        let cool = if working { 1. } else { 0. };
        self.flow_turn += (cool - self.flow_turn) * (1. - (-h / 0.25_f64).exp());
        if working {
            self.flow_offset += FLOW_SPEED * h;
        }
        let rest = CARRIER_REST + 0.22 * energy;
        let turn = rest + (self.flow_turn_hz() - rest) * self.flow_turn;
        self.carrier = (self.carrier + h * TAU * turn * speed) % TAU;

        let width = match self.stage {
            Stage::Recording => WIDTH,
            Stage::Failed => self.width.target,
            Stage::Processing | Stage::Done => PROCESSING_WIDTH,
        };
        let fail = if self.stage == Stage::Failed { 1. } else { 0. };
        let shown = if frame.visible { 1. } else { 0. };
        if frame.reduce_motion {
            self.width.jump(width);
            self.scale.jump(1.);
            self.softness.jump(0.);
            self.opacity.step_to(shown, REDUCED_FADE, h);
            self.cool.step_to(cool, REDUCED_FADE, h);
            self.fail.step_to(fail, REDUCED_FADE, h);
        } else {
            let fade = SpringSpec {
                duration: TRANSITION,
                bounce: 0.,
            };
            let bouncy = SpringSpec {
                duration: TRANSITION,
                bounce: BOUNCE,
            };
            let (scale, softness) = if frame.visible {
                (1., 0.)
            } else {
                (HIDDEN_SCALE, HIDDEN_SOFTNESS)
            };
            self.width.step_to(width, bouncy, h);
            self.opacity.step_to(shown, fade, h);
            self.scale.step_to(scale, bouncy, h);
            self.softness.step_to(softness, fade, h);
            self.cool.step_to(cool, fade, h);
            self.fail.step_to(fail, fade, h);
        }

        self.elapsed += h;
        self.time += h;
        self.steps += 1;
        if self.steps.is_multiple_of(2) {
            self.trace();
        }
    }

    fn flow_light(&self, x: f64) -> f64 {
        let half = FLOW_GAP / 2.;
        bump(
            (x - self.flow_offset + half).rem_euclid(FLOW_GAP) - half,
            7.,
        )
    }

    /// How much the helix swells, and the scan passing over the traces.
    fn scan(&self, width: f64) -> (f64, Envelope) {
        let e = self.elapsed;
        if self.stage == Stage::Failed || self.reduce_motion {
            return (
                1.,
                Envelope::Enter {
                    reach: 1e4,
                    head: 0.,
                    unfold: 1.,
                },
            );
        }
        match self.stage {
            Stage::Recording | Stage::Failed => {
                let pass = 0.5 - 0.5 * (PI * (e / ENTER).clamp(0., 1.)).cos();
                (
                    1.,
                    Envelope::Enter {
                        reach: (width / 2. + 12.) * pass,
                        head: 2.8 * (1. - smoothstep(0.08, ENTER, e)),
                        unfold: smoothstep(0., 0.1, e),
                    },
                )
            }
            Stage::Processing => {
                let enter = smoothstep(0., 0.35, e);
                (
                    1. + (WORK_HELIX - 1.) * enter,
                    Envelope::Work {
                        head: 2.5 * smoothstep(0.05, 0.3, e) * SHIMMER,
                        swell: 0.9 * enter,
                    },
                )
            }
            // A front clears the traces from the middle out as the plate
            // collapses, while the light ahead of it fades.
            Stage::Done => {
                let t = (e / WIPE).clamp(0., 1.);
                let front = (t * t * t - 2. * t * t + t) * WIPE * self.speed_at_done
                    + (3. * t * t - 2. * t * t * t) * (width / 2. + 8.);
                (
                    WORK_HELIX,
                    Envelope::Clear {
                        front,
                        head: 2.8 * smoothstep(0., 0.04, e) * (1. - smoothstep(0.22, 0.32, e)),
                        shine: 2.5 * SHIMMER * (1. - smoothstep(0., 0.18, e)),
                        swell: 0.9,
                    },
                )
            }
        }
    }

    /// (amplitude, intensity, swell) at `x`.
    fn scan_at(&self, envelope: &Envelope, x: f64) -> (f64, f64, f64) {
        let d = x.abs();
        match *envelope {
            Envelope::Enter {
                reach,
                head,
                unfold,
            } => {
                let edge = |from: f64, to: f64| {
                    1. - smoothstep((reach - from).max(0.), (reach - to).max(0.001), d)
                };
                let amplitude = unfold * edge(14., 0.) * edge(22., 3.);
                let beam = head * bump(d - reach, 6.);
                let swell = 1.8 * unfold * (head / 2.8) * bump(d - (reach - 14.).max(0.), 14.);
                (amplitude, amplitude + beam, swell)
            }
            Envelope::Work { head, swell } => {
                let light = self.flow_light(x);
                (1., 1. + head * light, swell * light)
            }
            Envelope::Clear {
                front,
                head,
                shine,
                swell,
            } => {
                let light = self.flow_light(x);
                let keep = smoothstep(front - 12., front - 2., d);
                (
                    keep,
                    keep * (1. + shine * light) + head * bump(d - front, 6.),
                    keep * swell * light,
                )
            }
        }
    }

    /// Samples both traces into `lines`.
    fn trace(&mut self) {
        let width = self.width.x.max(HEIGHT);
        let (helix, envelope) = self.scan(width);
        let breath = if self.reduce_motion {
            0.5
        } else {
            0.5 + 0.5 * (self.time * TAU / BREATH_PERIOD).sin()
        };
        let rest = (0.55 + 0.35 * breath) * (0.4 + 0.6 * self.live) * helix;
        let half_width = width / 2.;
        let mut lines = [[(0., 0.); SAMPLES]; 2];
        for s in 0..SAMPLES {
            let x = sample_x(s);
            let own = x.abs();
            if own > half_width {
                continue;
            }
            let (amplitude, bright, swell) = self.scan_at(&envelope, x);
            let xn = (x + half_width) / width;
            let ends = smoothstep(-half_width + 3., -half_width + 17., x).min(smoothstep(
                -half_width + 3.,
                -half_width + 17.,
                -x,
            ));
            let reach = 1. - 0.8 * smoothstep(14., half_width, own);
            for ((line, trace), sign) in lines.iter_mut().zip(&self.traces).zip([1., -1.]) {
                let past = trace.past(own / HISTORY_SPEED);
                let a = past[0];
                let spread: f64 = (0..4)
                    .map(|c| past[1 + c] * (TAU * SPATIAL[c] * xn - trace.phases[c]).sin())
                    .sum();
                let helix = (rest + swell + SWING * 0.55 * a * reach)
                    * (TAU * HELIX_CYCLES * xn - self.carrier).sin();
                let y = SWING
                    * ((helix + SWING * 0.7 * spread * reach) / SWING).tanh()
                    * ends
                    * amplitude;
                let voiced = 0.45 + 0.55 * (a * 1.8).min(1.);
                let intensity =
                    voiced * amplitude * (0.35 + 0.65 * ends) + 0.36 * (bright - amplitude).max(0.);
                line[s] = ((-sign * y) as f32, intensity as f32);
            }
        }
        self.lines = lines;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Syllables peaking at `peak` dB over a room at `room` dB, 4 a second.
    fn speak(auto: &mut AutoLevel, peak: f64, room: f64, seconds: f64) -> Vec<f64> {
        (0..(seconds / STEP) as u32)
            .map(|i| {
                let syllable = (TAU * 4. * f64::from(i) * STEP).sin().max(0.);
                let db = room + (peak - room) * syllable.sqrt();
                auto.step(db, STEP, 3., -60.)
            })
            .collect()
    }

    fn high(mut levels: Vec<f64>) -> f64 {
        levels.sort_by(f64::total_cmp);
        levels[levels.len() * 9 / 10]
    }

    #[test]
    fn moves_a_quiet_microphone_as_far_as_a_loud_one_without_boosting_the_room() {
        let mut quiet = AutoLevel::new();
        speak(&mut quiet, -36., -58., 4.);
        let mut loud = AutoLevel::new();
        speak(&mut loud, -14., -50., 4.);
        assert!(high(speak(&mut quiet, -36., -58., 2.)) > 0.8);
        assert!(high(speak(&mut loud, -14., -50., 2.)) > 0.8);

        let mut fan = 1.;
        for _ in 0..(20. / STEP) as u32 {
            fan = loud.step(-48., STEP, 3., -60.);
        }
        assert!(fan < 0.05);
        assert!(loud.peak >= loud.room + 16. - 0.01);
    }
}
