use std::{
    collections::VecDeque,
    num::NonZero,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use anlg_audio_utils::Source;

/// How much of the voice each step writes, and how far around its place the
/// next piece is looked for. The lowest voices repeat every 12 ms.
const STEP: Duration = Duration::from_millis(15);
const SEARCH: Duration = Duration::from_millis(10);

/// What the interface and the thread of the sound card share.
pub struct Controls {
    playing: AtomicBool,
    stopped: AtomicBool,
    finished: AtomicBool,
    failed: AtomicBool,
    rate: AtomicU32,
    /// In microseconds of the recording.
    position: AtomicU64,
}

impl Controls {
    pub fn new(from: Duration, playing: bool, rate: f32) -> Arc<Self> {
        Arc::new(Self {
            playing: AtomicBool::new(playing),
            stopped: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            rate: AtomicU32::new(rate.to_bits()),
            position: AtomicU64::new(from.as_micros() as u64),
        })
    }

    pub fn play(&self, playing: bool) {
        self.playing.store(playing, Ordering::Relaxed);
    }

    pub fn set_rate(&self, rate: f32) {
        self.rate.store(rate.to_bits(), Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn fail(&self) {
        self.failed.store(true, Ordering::Relaxed);
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub fn position(&self) -> Duration {
        Duration::from_micros(self.position.load(Ordering::Relaxed))
    }

    fn rate(&self) -> f32 {
        f32::from_bits(self.rate.load(Ordering::Relaxed)).clamp(0.25, 4.)
    }
}

/// A recording in one channel, so that each voice comes from both sides, at the
/// chosen rate and with its own pitch: pieces of it are laid closer together or
/// further apart, each where it best continues the one before.
pub struct Stretched<S> {
    input: S,
    controls: Arc<Controls>,
    rate_of_samples: NonZero<u32>,
    step: usize,
    search: usize,
    /// What was read and may still be used. `first` is the place of its start.
    heard: Vec<f32>,
    first: usize,
    /// How many samples there are, once the end was read.
    end: Option<usize>,
    /// Where the piece being played should have come from.
    place: f64,
    /// Where the sound would go on by itself.
    next: usize,
    ready: VecDeque<f32>,
    from: Duration,
}

impl<S: Source> Stretched<S> {
    /// `input` starts at `from` of the recording.
    pub fn new(input: S, from: Duration, controls: Arc<Controls>) -> Self {
        let rate = input.sample_rate();
        let samples = |time: Duration| (time.as_secs_f64() * f64::from(rate.get())) as usize;
        Self {
            rate_of_samples: rate,
            step: samples(STEP).max(1),
            search: samples(SEARCH),
            input,
            controls,
            heard: Vec::new(),
            first: 0,
            end: None,
            place: 0.,
            next: 0,
            ready: VecDeque::new(),
            from,
        }
    }

    fn read_to(&mut self, place: usize) {
        let channels = self.input.channels().get();
        while self.end.is_none() && self.first + self.heard.len() < place {
            let mut sum = 0.;
            for _ in 0..channels {
                match self.input.next() {
                    Some(sample) => sum += sample,
                    None => {
                        self.end = Some(self.first + self.heard.len());
                        return;
                    }
                }
            }
            self.heard.push(sum / f32::from(channels));
        }
    }

    fn piece(&self, place: usize) -> impl Iterator<Item = f32> + '_ {
        let start = place - self.first;
        (start..start + self.step).map(|at| self.heard.get(at).copied().unwrap_or(0.))
    }

    /// How alike two pieces are. One sample in four is enough for a voice.
    fn likeness(&self, one: usize, other: usize) -> f32 {
        let (mut product, mut energy) = (0., 1e-9);
        for (a, b) in self.piece(one).zip(self.piece(other)).step_by(4) {
            product += a * b;
            energy += b * b;
        }
        product / energy.sqrt()
    }

    /// Says whether there was something left to play.
    fn advance(&mut self) -> bool {
        let rate = self.controls.rate();
        if rate == 1. {
            self.place = self.next as f64;
            self.read_to(self.next + self.step);
            let piece: Vec<f32> = self.piece(self.next).collect();
            self.ready.extend(piece);
            self.next += self.step;
        } else {
            self.place += f64::from(rate) * self.step as f64;
            let place = self.place as usize;
            self.read_to((place + self.search).max(self.next) + self.step);
            let around = place.saturating_sub(self.search).max(self.first)..=place + self.search;
            let best = around
                .step_by(2)
                .map(|at| (at, self.likeness(self.next, at)))
                .max_by(|(_, one), (_, other)| one.total_cmp(other))
                .map_or(place, |(at, _)| at);
            let blended: Vec<f32> = self
                .piece(self.next)
                .zip(self.piece(best))
                .enumerate()
                .map(|(index, (old, new))| {
                    let part = index as f32 / self.step as f32;
                    old + (new - old) * part
                })
                .collect();
            self.ready.extend(blended);
            self.next = best + self.step;
        }
        let used = (self.place as usize)
            .saturating_sub(self.search)
            .min(self.next)
            .max(self.first)
            - self.first;
        // Not at every step: moving what is left has a cost.
        if used > self.step * 16 {
            self.heard.drain(..used.min(self.heard.len()));
            self.first += used;
        }
        let seconds = self.place / f64::from(self.rate_of_samples.get());
        let position = self.from + Duration::from_secs_f64(seconds);
        self.controls
            .position
            .store(position.as_micros() as u64, Ordering::Relaxed);
        self.end.is_none_or(|end| (self.place as usize) < end)
    }
}

impl<S: Source> Iterator for Stretched<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.controls.is_stopped() {
            return None;
        }
        if !self.controls.playing.load(Ordering::Relaxed) {
            return Some(0.);
        }
        if self.ready.is_empty() && !self.advance() {
            self.controls.finished.store(true, Ordering::Relaxed);
            return None;
        }
        self.ready.pop_front()
    }
}

impl<S: Source> Source for Stretched<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZero<u16> {
        NonZero::<u16>::MIN
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.rate_of_samples
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use rodio::buffer::SamplesBuffer;

    use super::*;

    const RATE: u32 = 16_000;

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(RATE as f32 * seconds) as usize)
            .map(|at| (at as f32 / RATE as f32 * 200. * std::f32::consts::TAU).sin() * 0.5)
            .collect()
    }

    fn played(samples: Vec<f32>, channels: u16, rate: f32) -> (Vec<f32>, Arc<Controls>) {
        let controls = Controls::new(Duration::ZERO, true, rate);
        let input = SamplesBuffer::new(
            NonZero::new(channels).unwrap(),
            NonZero::new(RATE).unwrap(),
            samples,
        );
        let output = Stretched::new(input, Duration::ZERO, controls.clone()).collect();
        (output, controls)
    }

    /// How often the sound goes up through zero in a second.
    fn pitch(samples: &[f32]) -> f32 {
        let rises = samples
            .windows(2)
            .filter(|pair| pair[0] <= 0. && pair[1] > 0.)
            .count();
        rises as f32 / (samples.len() as f32 / RATE as f32)
    }

    #[test]
    fn the_usual_rate_changes_nothing() {
        let sound = tone(1.);
        let (output, controls) = played(sound.clone(), 1, 1.);
        assert_eq!(output[..sound.len()], sound[..]);
        assert!(controls.finished());
    }

    #[test]
    fn another_rate_changes_the_length_and_not_the_pitch() {
        for rate in [0.5, 1.5, 3.] {
            let (output, controls) = played(tone(4.), 1, rate);
            let seconds = output.len() as f32 / RATE as f32;
            assert!((seconds - 4. / rate).abs() < 0.1, "{rate}: {seconds}");
            assert!(
                (pitch(&output) - 200.).abs() < 6.,
                "{rate}: {}",
                pitch(&output)
            );
            let loudest = output.iter().copied().fold(0., f32::max);
            assert!((0.45..0.56).contains(&loudest), "{rate}: {loudest}");
            assert!((controls.position().as_secs_f32() - 4.).abs() < 0.1);
        }
    }

    #[test]
    fn both_sides_of_a_call_come_together() {
        let sound: Vec<f32> = [0.4, 0.2].repeat(RATE as usize / 2);
        let (output, _) = played(sound, 2, 1.);
        assert!((output[100] - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_pause_is_silence_and_a_stop_ends_it() {
        let controls = Controls::new(Duration::ZERO, false, 1.);
        let input = SamplesBuffer::new(NonZero::<u16>::MIN, NonZero::new(RATE).unwrap(), tone(1.));
        let mut sound = Stretched::new(input, Duration::ZERO, controls.clone());
        assert_eq!(sound.next(), Some(0.));
        assert_eq!(controls.position(), Duration::ZERO);
        controls.stop();
        assert_eq!(sound.next(), None);
        assert!(!controls.finished());
    }
}
