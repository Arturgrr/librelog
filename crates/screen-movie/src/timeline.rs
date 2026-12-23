/// Turns a movie's own times into evenly spaced pictures: picture `k` is the one on screen at
/// `k × period`, however rarely the screen changed.
#[derive(Debug)]
pub struct Cadence {
    period: i64,
    next: usize,
}

impl Cadence {
    pub fn new(period: i64) -> Self {
        Self { period, next: 0 }
    }

    /// How many pictures the one held so far stands for, now that another starts at `t` (or the
    /// movie ends there).
    pub fn until(&mut self, t: i64) -> usize {
        let before = self.next;
        while (self.next as i64) * self.period < t {
            self.next += 1;
        }
        self.next - before
    }
}

/// Averages sound down to `to` samples a second, carrying what is left between pieces.
#[derive(Debug)]
pub struct Downsampler {
    from: u64,
    to: u64,
    channels: usize,
    /// Where the current output sample is, in units of `1 / to` input samples.
    phase: u64,
    sum: f64,
    count: u32,
}

impl Downsampler {
    pub fn new(from: u32, channels: u16, to: u32) -> Self {
        Self {
            from: u64::from(from.max(1)),
            to: u64::from(to.max(1)),
            channels: usize::from(channels.max(1)),
            phase: 0,
            sum: 0.0,
            count: 0,
        }
    }

    /// `samples` are interleaved whole frames.
    pub fn feed(&mut self, samples: &[i16]) -> Vec<i16> {
        let mut out = Vec::new();
        for frame in samples.chunks_exact(self.channels) {
            let mono =
                frame.iter().map(|sample| f64::from(*sample)).sum::<f64>() / self.channels as f64;
            self.sum += mono;
            self.count += 1;
            self.phase += self.to;
            while self.phase >= self.from {
                self.phase -= self.from;
                // A rate below `to` repeats its last sample.
                let value = if self.count > 0 {
                    self.sum / f64::from(self.count)
                } else {
                    mono
                };
                out.push(value.round() as i16);
                self.sum = 0.0;
                self.count = 0;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_screen_keeps_its_place_in_time() {
        // Pictures at 0, 100 and 1 900 ms of a movie that ends at 2 000 ms.
        let mut cadence = Cadence::new(250);
        assert_eq!(cadence.until(100), 1, "the first is on screen at 0");
        assert_eq!(cadence.until(1_900), 7, "the second from 250 to 1 750");
        assert_eq!(cadence.until(2_000), 0, "the third never on a mark");
    }

    #[test]
    fn sound_keeps_its_length_across_uneven_pieces() {
        let mut down = Downsampler::new(44_100, 2, 16_000);
        let heard: usize = (0..441)
            .map(|i| down.feed(&vec![1_000_i16; if i % 2 == 0 { 198 } else { 202 }]))
            .map(|piece| {
                assert!(piece.iter().all(|sample| *sample == 1_000));
                piece.len()
            })
            .sum();
        let frames: usize = (0..441).map(|i| if i % 2 == 0 { 99 } else { 101 }).sum();
        assert_eq!(heard, frames * 16_000 / 44_100);
        assert_eq!(
            Downsampler::new(8_000, 1, 16_000).feed(&[5, 7]),
            [5, 5, 7, 7]
        );
    }
}
