use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 48 kHz mono samples, about 341 ms.
const CAPACITY: usize = 16_384;
const MASK: usize = CAPACITY - 1;
/// What may wait besides one read before the reader skips ahead: two 10 ms
/// chunks that arrive together, and room for the clocks to differ.
const MAX_WAITING: usize = 1_440;
const KEEP_WAITING: usize = 960;

/// Hands audio from one writer to one real-time reader without a lock or an
/// allocation. The oldest audio goes when the reader falls behind.
pub(crate) struct Ring {
    buffer: [UnsafeCell<f32>; CAPACITY],
    written: AtomicUsize,
    read: AtomicUsize,
}

// SAFETY: `push` is called by one writer and `pop` by one reader at a time;
// the positions order their accesses.
unsafe impl Sync for Ring {}

impl Ring {
    pub(crate) const fn new() -> Self {
        Self {
            buffer: [const { UnsafeCell::new(0.0) }; CAPACITY],
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    pub(crate) fn push(&self, samples: &[f32]) {
        let samples = &samples[samples.len().saturating_sub(CAPACITY / 2)..];
        let written = self.written.load(Ordering::Relaxed);
        for (index, sample) in samples.iter().enumerate() {
            // SAFETY: the index is masked, and only the writer writes.
            unsafe { *self.buffer[written.wrapping_add(index) & MASK].get() = *sample };
        }
        self.written
            .store(written.wrapping_add(samples.len()), Ordering::Release);
    }

    /// Fills `out`, with silence where nothing is waiting.
    pub(crate) fn pop(&self, out: &mut [f32]) {
        let written = self.written.load(Ordering::Acquire);
        let mut read = self.read.load(Ordering::Relaxed);
        let mut waiting = written.wrapping_sub(read);
        // Also after the writer went a whole turn ahead.
        if waiting > MAX_WAITING + out.len() {
            waiting = (KEEP_WAITING + out.len()).min(CAPACITY / 2);
            read = written.wrapping_sub(waiting);
        }
        let count = waiting.min(out.len());
        for (index, sample) in out[..count].iter_mut().enumerate() {
            // SAFETY: the index is masked, and the writer is at least half a
            // turn away from the samples kept above.
            *sample = unsafe { *self.buffer[read.wrapping_add(index) & MASK].get() };
        }
        out[count..].fill(0.0);
        self.read.store(read.wrapping_add(count), Ordering::Release);
    }

    /// Forgets what waits. Only for the reader's side.
    #[cfg(target_os = "macos")]
    pub(crate) fn clear(&self) {
        self.read
            .store(self.written.load(Ordering::Acquire), Ordering::Release);
    }

    #[cfg(any(test, target_os = "linux"))]
    pub(crate) fn waiting(&self) -> usize {
        self.written
            .load(Ordering::Acquire)
            .wrapping_sub(self.read.load(Ordering::Acquire))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_comes_out_in_order_and_a_gap_is_silence() {
        let ring = Ring::new();
        ring.push(&[1.0, 2.0, 3.0]);
        let mut out = [9.0; 5];
        ring.pop(&mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 0.0, 0.0]);
    }

    #[test]
    fn a_reader_that_stopped_skips_to_recent_audio() {
        let ring = Ring::new();
        for chunk in 0..200 {
            ring.push(&[chunk as f32; 480]);
        }
        let mut out = [0.0; 256];
        ring.pop(&mut out);
        assert!(out[0] >= 196.0, "{}", out[0]);
        assert!(ring.waiting() <= MAX_WAITING);
        // Steady reads and writes from there lose nothing.
        let mut last = out[255];
        for chunk in 200..260 {
            ring.push(&[chunk as f32; 480]);
            for _ in 0..2 {
                let mut out = [0.0; 240];
                ring.pop(&mut out);
                for sample in out {
                    assert!(sample == last || sample == last + 1.0);
                    last = sample;
                }
            }
        }
    }
}
