//! The last seconds of the screen as JPEGs in memory. A picture counts only
//! once a look at the window in front after it, and the one before it, both
//! found nothing excluded; until then it waits, and an excluded window drops
//! it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

/// The most the pictures may take, whatever is on the screen.
const MOST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct Shot {
    /// On the ring's own clock.
    pub at: Duration,
    pub jpeg: Arc<[u8]>,
}

pub struct Ring {
    keep: Duration,
    kept: VecDeque<Shot>,
    waiting: VecDeque<Shot>,
    bytes: usize,
    /// What the last look found.
    clear: bool,
    /// When a look last found nothing excluded.
    clear_at: Duration,
}

impl Ring {
    pub fn new(keep: Duration) -> Self {
        Self {
            keep,
            kept: VecDeque::new(),
            waiting: VecDeque::new(),
            bytes: 0,
            clear: false,
            clear_at: Duration::ZERO,
        }
    }

    /// The screen at `at`; one equal to the last says nothing new.
    pub fn push(&mut self, at: Duration, jpeg: &[u8]) {
        let last = self.waiting.back().or(self.kept.back());
        if last.is_some_and(|last| *last.jpeg == *jpeg) {
            return;
        }
        self.bytes += jpeg.len();
        self.waiting.push_back(Shot {
            at,
            jpeg: jpeg.into(),
        });
        while self.bytes > MOST_BYTES {
            let oldest = self.kept.pop_front().or_else(|| self.waiting.pop_front());
            self.bytes -= oldest.map_or(self.bytes, |shot| shot.jpeg.len());
        }
    }

    /// A look at the window in front that began at `began` ended: `clear`
    /// when nothing excluded was there.
    pub fn looked(&mut self, began: Duration, clear: bool) {
        if !clear {
            self.bytes -= self
                .waiting
                .iter()
                .map(|shot| shot.jpeg.len())
                .sum::<usize>();
            self.waiting.clear();
        } else if self.clear {
            while self.waiting.front().is_some_and(|shot| shot.at <= began) {
                self.kept.extend(self.waiting.pop_front());
            }
        } else {
            // Taken before anything said the window was clear.
            while let Some(shot) = self.waiting.pop_front_if(|shot| shot.at <= began) {
                self.bytes -= shot.jpeg.len();
            }
        }
        self.clear = clear;
        if began.saturating_sub(self.clear_at) > self.keep {
            // All of it is from before a long pause.
            self.bytes -= self
                .kept
                .drain(..)
                .map(|shot| shot.jpeg.len())
                .sum::<usize>();
        }
        if clear {
            self.clear_at = began;
        }
        // The picture on screen when the window opens stays as its first.
        let from = began.saturating_sub(self.keep);
        while self.kept.get(1).is_some_and(|next| next.at <= from) {
            self.bytes -= self.kept.pop_front().map_or(0, |shot| shot.jpeg.len());
        }
    }

    /// The pictures kept, from zero, with how long the whole takes; `None`
    /// when there are none.
    pub fn clip(&self, now: Duration) -> Option<(Vec<Shot>, Duration)> {
        let from = now.saturating_sub(self.keep);
        let length = now - from.max(self.kept.front()?.at);
        let start = now - length;
        let shots = self
            .kept
            .iter()
            .map(|shot| Shot {
                at: shot.at.saturating_sub(start),
                jpeg: shot.jpeg.clone(),
            })
            .collect();
        Some((shots, length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_picture_taken_around_an_excluded_window_is_never_kept() {
        let mut ring = Ring::new(S(15_000));
        ring.push(S(50), b"before the first look");
        ring.looked(S(100), true);
        ring.push(S(200), b"notes");
        ring.looked(S(500), true);
        ring.push(S(700), b"bank, just opened");
        ring.looked(S(900), false);
        ring.push(S(1_000), b"bank");
        ring.push(S(1_100), b"notes again, not confirmed");
        ring.looked(S(1_300), true);
        ring.push(S(1_400), b"notes again");
        ring.looked(S(1_700), true);
        let (shots, _) = ring.clip(S(1_700)).unwrap();
        let kept: Vec<_> = shots.iter().map(|shot| &*shot.jpeg).collect();
        assert_eq!(kept, [&b"notes"[..], &b"notes again"[..]]);
        assert_eq!(ring.bytes, b"notesnotes again".len());
    }

    #[test]
    fn a_still_screen_fills_the_whole_replay_with_its_last_picture() {
        let mut ring = Ring::new(S(15_000));
        ring.looked(S(0), true);
        ring.push(S(100), b"old");
        ring.push(S(200), b"still");
        ring.push(S(300), b"still");
        for at in (400..=60_000).step_by(400) {
            ring.looked(S(at), true);
        }
        let (shots, length) = ring.clip(S(60_000)).unwrap();
        assert_eq!(length, S(15_000));
        assert_eq!(shots.len(), 1);
        assert_eq!((shots[0].at, &*shots[0].jpeg), (S(0), &b"still"[..]));

        ring.looked(S(60_400), false);
        ring.looked(S(80_000), false);
        assert!(
            ring.clip(S(80_000)).is_none(),
            "a minute-old picture is not the last 15 s"
        );
    }
}
