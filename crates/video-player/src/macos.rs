//! `AVPlayer`, asked for its pictures. All of it is on the main thread, except
//! copying the pixels.

use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{AnyThread, MainThreadMarker};
use objc2_av_foundation::{AVPlayer, AVPlayerItem, AVPlayerItemStatus, AVPlayerItemVideoOutput};
use objc2_core_foundation::CFString;
use objc2_core_media::{CMTime, kCMTimeZero};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::{Movie, Options, Picture, Problem, Shot, State, Update};

/// Polls without the picture of a place after which it is taken to have none.
const PATIENCE: u32 = 60;
/// How near the end counts as the end, in seconds.
const END: f64 = 0.1;

pub struct Player {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    options: Options,
    output: Option<Retained<AVPlayerItemVideoOutput>>,
    size: (u32, u32),
    ready: bool,
    plays: bool,
    ended: bool,
    wanted: Option<Duration>,
    /// Set by AVFoundation when it got to a place, or gave up.
    arrived: Arc<AtomicBool>,
    /// The place it was last told to go to.
    going: Option<Duration>,
    /// Polls left to wait for the picture of the place it got to.
    waiting: u32,
}

fn seconds(time: CMTime) -> Option<f64> {
    // SAFETY: it only reads the time.
    let seconds = unsafe { time.seconds() };
    (seconds.is_finite() && seconds >= 0.).then_some(seconds)
}

fn moment(at: Duration) -> CMTime {
    // SAFETY: it only makes a time. Movies count at most in these parts.
    unsafe { CMTime::with_seconds(at.as_secs_f64(), 90_000) }
}

impl Player {
    /// None outside the main thread.
    pub fn open(path: &Path, options: Options) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        // SAFETY: on the main thread, as both ask. Neither reads the file yet.
        let (player, item) = unsafe {
            let item = AVPlayerItem::playerItemWithURL(&url, main);
            let player = AVPlayer::playerWithPlayerItem(Some(&item), main);
            player.setMuted(!options.sound);
            (player, item)
        };
        Some(Self {
            player,
            item,
            options,
            output: None,
            size: (0, 0),
            ready: false,
            plays: false,
            ended: false,
            wanted: None,
            arrived: Arc::default(),
            going: None,
            waiting: 0,
        })
    }

    /// Once it knows the size of the movie: asks for pictures no larger than
    /// wanted, and for the first one.
    fn prepare(&mut self) {
        self.ready = true;
        // SAFETY: on the main thread, and it only reads.
        let size = unsafe { self.item.presentationSize() };
        self.size = (size.width.round() as u32, size.height.round() as u32);
        if let Some(largest) = self.options.largest
            && self.size.0 > 0
            && self.size.1 > 0
        {
            let output = pictures(fit(self.size, largest));
            // SAFETY: on the main thread.
            unsafe { self.item.addOutput(&output) };
            self.output = Some(output);
        }
        if self.wanted.is_none() {
            self.wanted = Some(Duration::ZERO);
        }
    }

    fn go(&mut self, to: Duration) {
        self.arrived.store(false, Ordering::Release);
        self.going = Some(to);
        let arrived = self.arrived.clone();
        let done = RcBlock::new(move |_: Bool| arrived.store(true, Ordering::Release));
        // SAFETY: on the main thread; the block may be sent to another.
        unsafe {
            self.player
                .seekToTime_toleranceBefore_toleranceAfter_completionHandler(
                    moment(to),
                    kCMTimeZero,
                    kCMTimeZero,
                    &done,
                );
        }
    }

    fn position(&self) -> Option<Duration> {
        // SAFETY: on the main thread.
        seconds(unsafe { self.player.currentTime() }).map(Duration::from_secs_f64)
    }

    fn duration(&self) -> Duration {
        // SAFETY: on the main thread.
        let length = seconds(unsafe { self.item.duration() });
        Duration::from_secs_f64(length.unwrap_or_default())
    }

    fn shot(&self) -> Option<Shot> {
        let output = self.output.as_ref()?;
        // SAFETY: the output belongs to this thread too, and the place of the
        // time to show it at may be null.
        let buffer = unsafe {
            let now = self.player.currentTime();
            if !output.hasNewPixelBufferForItemTime(now) {
                return None;
            }
            output.copyPixelBufferForItemTime_itemTimeForDisplay(now, null_mut())?
        };
        let buffer = Buffer(buffer);
        Some(Shot::new(move || buffer.read()))
    }

    fn trouble(&self) -> Problem {
        // SAFETY: on the main thread.
        let error = unsafe { self.item.error() };
        Problem::Broken(error.map_or_else(
            || "AVFoundation could not open the movie".into(),
            |error| error.localizedDescription().to_string(),
        ))
    }
}

/// The same shape, with even sides, no longer than `largest`.
fn fit((width, height): (u32, u32), largest: u32) -> (u32, u32) {
    let share = (f64::from(largest) / f64::from(width.max(height))).min(1.);
    let side = |length: u32| (((f64::from(length) * share).round() as u32) & !1).max(2);
    (side(width), side(height))
}

fn pictures((width, height): (u32, u32)) -> Retained<AVPlayerItemVideoOutput> {
    fn name(key: &'static CFString) -> &'static NSString {
        // SAFETY: Core Foundation's strings are Foundation's.
        unsafe { &*std::ptr::from_ref(key).cast::<NSString>() }
    }
    // SAFETY: the names are constants of Core Video, and it takes numbers for
    // these three.
    unsafe {
        let names = [
            name(kCVPixelBufferPixelFormatTypeKey),
            name(kCVPixelBufferWidthKey),
            name(kCVPixelBufferHeightKey),
        ];
        let values: [Retained<AnyObject>; 3] = [
            NSNumber::new_u32(kCVPixelFormatType_32BGRA).into(),
            NSNumber::new_u32(width).into(),
            NSNumber::new_u32(height).into(),
        ];
        let wanted = NSDictionary::from_retained_objects(&names, &values);
        AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
            AVPlayerItemVideoOutput::alloc(),
            Some(&wanted),
        )
    }
}

struct Buffer(Retained<CVPixelBuffer>);

// SAFETY: a pixel buffer is counted and locked safely from any thread, and
// nobody writes in one that AVFoundation gave away.
unsafe impl Send for Buffer {}

impl Buffer {
    fn read(self) -> Option<Picture> {
        let (width, height) = (
            CVPixelBufferGetWidth(&self.0),
            CVPixelBufferGetHeight(&self.0),
        );
        let row = width * 4;
        // SAFETY: the pixels are read only while they are locked, and each row
        // has at least the ones of the picture, four bytes each as was asked.
        let pixels = unsafe {
            if CVPixelBufferLockBaseAddress(&self.0, CVPixelBufferLockFlags::ReadOnly) != 0 {
                return None;
            }
            let from = CVPixelBufferGetBaseAddress(&self.0).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRow(&self.0);
            let mut pixels = Vec::with_capacity(row * height);
            if !from.is_null() && stride >= row {
                for line in 0..height {
                    let line = std::slice::from_raw_parts(from.add(line * stride), row);
                    pixels.extend_from_slice(line);
                }
            }
            CVPixelBufferUnlockBaseAddress(&self.0, CVPixelBufferLockFlags::ReadOnly);
            pixels
        };
        (pixels.len() == row * height && !pixels.is_empty()).then_some(Picture {
            width: width as u32,
            height: height as u32,
            pixels,
        })
    }
}

impl Movie for Player {
    fn play(&mut self) {
        self.plays = true;
        self.ended = false;
        // SAFETY: on the main thread. It begins once it can.
        unsafe { self.player.play() };
    }

    fn pause(&mut self) {
        self.plays = false;
        // SAFETY: on the main thread.
        unsafe { self.player.pause() };
    }

    fn seek(&mut self, to: Duration) {
        self.wanted = Some(to);
        self.ended = false;
    }

    fn set_volume(&mut self, volume: f64) {
        // SAFETY: on the main thread.
        unsafe { self.player.setVolume(volume.clamp(0., 1.) as f32) };
    }

    fn poll(&mut self) -> Update {
        // SAFETY: on the main thread.
        let status = unsafe { self.item.status() };
        if status == AVPlayerItemStatus::Failed {
            return Update {
                problem: Some(self.trouble()),
                ..Update::default()
            };
        }
        if status != AVPlayerItemStatus::ReadyToPlay {
            return Update {
                state: State {
                    busy: true,
                    ..State::default()
                },
                ..Update::default()
            };
        }
        if !self.ready {
            self.prepare();
        }
        if self.going.is_some() && self.arrived.load(Ordering::Acquire) {
            self.going = None;
            self.waiting = if self.output.is_some() { PATIENCE } else { 0 };
        }
        // One at a time, so that a hand that moves along the movie sees pictures
        // on the way.
        if self.going.is_none()
            && let Some(to) = self.wanted.take()
        {
            self.go(to);
        }
        let shot = self.shot();
        self.waiting = if shot.is_some() {
            0
        } else {
            self.waiting.saturating_sub(1)
        };
        let duration = self.duration();
        let heading = self.wanted.or(self.going);
        let position = heading.or_else(|| self.position()).unwrap_or_default();
        // It stops by itself at the end.
        // SAFETY: on the main thread.
        let stopped = unsafe { self.player.rate() } == 0.;
        if self.plays
            && heading.is_none()
            && stopped
            && position.as_secs_f64() + END >= duration.as_secs_f64()
        {
            self.ended = true;
        }
        Update {
            state: State {
                ready: true,
                duration,
                size: self.size,
                position,
                ended: self.ended,
                busy: heading.is_some() || self.waiting > 0,
            },
            shot,
            problem: None,
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: on the main thread, which it never leaves.
        unsafe {
            self.player.pause();
            self.player.replaceCurrentItemWithPlayerItem(None);
        }
    }
}
