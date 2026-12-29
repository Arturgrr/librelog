//! The sound of something that finished. The notes are those of cuelume (MIT,
//! Daniel Belyi), which the current app plays through Web Audio.

use std::f32::consts::TAU;

use anlg_dictation_sounds::speaker::to_speaker;
use gpui::{App, Global};

use crate::preferences::preferences;

const RATE: u32 = 48_000;
/// What stops being heard.
const QUIET: f32 = 0.0001;
const FADED: f32 = 0.001;
/// The volume, the gain of the output and what its limiter makes up for.
const LOUDNESS: f32 = 0.7 * 4. * 1.6;
const PADDING: f32 = 0.05;

pub const NAMES: [&str; 5] = ["ready", "success", "chime", "sparkle", "bloom"];

/// How a sound reaches the speakers.
#[derive(Clone, Copy)]
pub struct Speaker(pub fn(Vec<u8>));

impl Global for Speaker {}

impl Speaker {
    pub fn of_the_computer() -> Self {
        Self(|wav| {
            // Without the sender the sound would stop at once.
            let long = std::time::Duration::from_secs(3);
            let (hold, _) = to_speaker(wav, false, 1., std::time::Duration::ZERO, None);
            std::thread::spawn(move || {
                std::thread::sleep(long);
                drop(hold);
            });
        })
    }
}

/// Plays the one that was chosen, unless it is off.
pub fn play_chosen(cx: &App) {
    let settings = preferences(cx).read(cx).settings();
    if settings.is_on("notification_completion_sound") && !settings.is_on("notification_disabled") {
        play(&settings.text("notification_completion_sound_name"), cx);
    }
}

pub fn play(name: &str, cx: &App) {
    if let Some(speaker) = cx.try_global::<Speaker>() {
        speaker.0(wav(&render(&Recipe::of(name))));
    }
}

/// The name of a sound that exists.
pub fn known(name: &str) -> &'static str {
    NAMES
        .into_iter()
        .find(|known| *known == name)
        .unwrap_or(NAMES[0])
}

struct Layer {
    kind: Kind,
    offset: f32,
    attack: f32,
    decay: f32,
    peak: f32,
}

enum Kind {
    Sine(f32),
    /// A triangle that slides from a note to another within a time.
    Glide(f32, f32, f32),
    /// Noise through a band around a frequency, this narrow.
    Noise(f32, f32),
}

struct Echo {
    delay: f32,
    feedback: f32,
    wet: f32,
    lowpass: f32,
}

struct Recipe {
    gain: f32,
    layers: Vec<Layer>,
    echo: Echo,
}

fn layer(kind: Kind, offset: f32, attack: f32, decay: f32, peak: f32) -> Layer {
    Layer {
        kind,
        offset,
        attack,
        decay,
        peak,
    }
}

impl Recipe {
    fn of(name: &str) -> Self {
        use Kind::*;

        let (gain, layers, [delay, feedback, wet, lowpass]) = match known(name) {
            "success" => (
                0.5,
                vec![
                    layer(Sine(880.), 0., 0.004, 0.09, 0.06),
                    layer(Sine(1108.73), 0.06, 0.004, 0.1, 0.06),
                    layer(Sine(1318.51), 0.12, 0.004, 0.18, 0.07),
                ],
                [0.1, 0.22, 0.16, 4500.],
            ),
            "chime" => (
                0.5,
                vec![
                    layer(Sine(1046.5), 0., 0.006, 0.22, 0.09),
                    layer(Sine(1568.), 0.09, 0.006, 0.26, 0.08),
                ],
                [0.12, 0.25, 0.18, 4000.],
            ),
            "sparkle" => (
                0.5,
                vec![
                    layer(Sine(1760.), 0., 0.003, 0.09, 0.045),
                    layer(Sine(2217.), 0.045, 0.003, 0.09, 0.04),
                    layer(Sine(2637.), 0.09, 0.003, 0.1, 0.038),
                    layer(Sine(3520.), 0.135, 0.003, 0.12, 0.032),
                ],
                [0.07, 0.35, 0.22, 6000.],
            ),
            "bloom" => (
                0.5,
                vec![
                    layer(Sine(528.), 0., 0.06, 0.32, 0.06),
                    // Twelve cents above.
                    layer(Sine(531.67), 0., 0.06, 0.34, 0.05),
                ],
                [0.15, 0.2, 0.12, 2500.],
            ),
            _ => (
                0.48,
                vec![
                    layer(Noise(3600., 1.8), 0., 0.001, 0.02, 0.11),
                    layer(Glide(330., 660., 0.12), 0.012, 0.004, 0.16, 0.055),
                    layer(Sine(990.), 0.13, 0.004, 0.22, 0.06),
                ],
                [0.1, 0.16, 0.1, 4200.],
            ),
        };
        Self {
            gain,
            layers,
            echo: Echo {
                delay,
                feedback,
                wet,
                lowpass,
            },
        }
    }

    fn seconds(&self) -> f32 {
        let sound = self
            .layers
            .iter()
            .map(|it| it.offset + it.attack + it.decay + PADDING)
            .fold(0., f32::max);
        let echoes = (FADED.ln() / self.echo.feedback.ln()).ceil() + 1.;
        sound + self.echo.delay * echoes
    }
}

impl Layer {
    /// Up to the peak and down again, each in the same proportion every instant.
    fn loudness(&self, at: f32) -> f32 {
        let rise = self.peak / QUIET;
        if at < self.attack {
            QUIET * rise.powf(at / self.attack)
        } else {
            let fall = ((at - self.attack) / self.decay).min(1.);
            self.peak * rise.recip().powf(fall)
        }
    }

    fn add_to(&self, sound: &mut [f32]) {
        let start = (self.offset * RATE as f32) as usize;
        let length = ((self.attack + self.decay + PADDING) * RATE as f32) as usize;
        let mut phase = 0_f32;
        let mut noise = 0x9E37_79B9_u32;
        let mut band = match self.kind {
            Kind::Noise(frequency, narrow) => Filter::band(frequency, narrow),
            _ => Filter::default(),
        };
        for (at, sample) in sound.iter_mut().skip(start).take(length).enumerate() {
            let at = at as f32 / RATE as f32;
            let wave = match self.kind {
                Kind::Sine(frequency) => {
                    phase += frequency / RATE as f32;
                    (phase * TAU).sin()
                }
                Kind::Glide(from, to, within) => {
                    phase += from * (to / from).powf((at / within).min(1.)) / RATE as f32;
                    (phase * TAU).sin().asin() * 4. / TAU
                }
                Kind::Noise(..) => {
                    noise ^= noise << 13;
                    noise ^= noise >> 17;
                    noise ^= noise << 5;
                    band.pass(noise as f32 / u32::MAX as f32 * 2. - 1.)
                }
            };
            phase = phase.fract();
            *sample += wave * self.loudness(at);
        }
    }
}

/// A second order filter, as Web Audio defines them.
#[derive(Default)]
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Filter {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self {
            b: b.map(|it| it / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            ..Self::default()
        }
    }

    fn band(frequency: f32, narrow: f32) -> Self {
        let turn = TAU * frequency / RATE as f32;
        let alpha = turn.sin() / (2. * narrow);
        Self::new(
            [alpha, 0., -alpha],
            [1. + alpha, -2. * turn.cos(), 1. - alpha],
        )
    }

    fn low(frequency: f32) -> Self {
        let turn = TAU * frequency / RATE as f32;
        // Its default Q is one decibel.
        let alpha = turn.sin() / (2. * 10_f32.powf(1. / 20.));
        let side = (1. - turn.cos()) / 2.;
        Self::new(
            [side, 2. * side, side],
            [1. + alpha, -2. * turn.cos(), 1. - alpha],
        )
    }

    fn pass(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

fn render(recipe: &Recipe) -> Vec<f32> {
    let mut sound = vec![0.; (recipe.seconds() * RATE as f32) as usize];
    for layer in &recipe.layers {
        layer.add_to(&mut sound);
    }
    let echo = &recipe.echo;
    let mut late = vec![0.; (echo.delay * RATE as f32) as usize];
    let mut low = Filter::low(echo.lowpass);
    for (at, sample) in sound.iter_mut().enumerate() {
        let at = at % late.len();
        let heard = low.pass(late[at]);
        late[at] = *sample + heard * echo.feedback;
        *sample = (*sample + heard * echo.wet) * recipe.gain * LOUDNESS;
    }
    sound
}

fn wav(sound: &[f32]) -> Vec<u8> {
    let size = sound.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    for sample in sound {
        let sample = (sample.clamp(-1., 1.) * f32::from(i16::MAX)) as i16;
        file.extend(sample.to_le_bytes());
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_heard_and_fades_out() {
        for name in NAMES {
            let sound = render(&Recipe::of(name));
            let loudest = |part: &[f32]| part.iter().fold(0_f32, |most, it| most.max(it.abs()));
            let peak = loudest(&sound);
            assert!((0.05..0.6).contains(&peak), "{name}: {peak}");
            assert!(loudest(&sound[sound.len() - 480..]) < 0.002, "{name}");
            let file = std::io::Cursor::new(wav(&sound));
            let played = rodio::Decoder::new_wav(file).unwrap().count();
            assert_eq!(played, sound.len(), "{name}");
        }
        assert_eq!(known("gone"), "ready");
    }
}
