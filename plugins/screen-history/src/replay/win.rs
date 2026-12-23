//! The replay on Windows: Windows.Graphics.Capture's pictures of the monitor
//! under the pointer, with the windows of excluded apps painted over, and
//! Media Foundation for the movie.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anlg_dictation_core::context::{ContextExclusions, DenyReason, WindowFacts, known_exclusion};
use anlg_screen_movie::{Encoder, Error, Grabber, Media, Monitor, Rect, TopWindow};
use tokio_util::sync::CancellationToken;

use super::ring::Ring;
use super::{FPS, KEEP, LONGEST, Recorder, decode};

/// How long the first picture may take.
const START_WITHIN: Duration = Duration::from_secs(10);

struct Kept {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    ring: Mutex<Ring>,
    since: Instant,
    exclusions: Mutex<ContextExclusions>,
    ended: Mutex<Option<String>>,
    stop: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a window behind the one in front is known to be excluded.
fn excluded(window: &TopWindow, exclusions: &ContextExclusions) -> bool {
    let facts = WindowFacts {
        bundle_id: window.executable.clone(),
        app_name: window
            .executable
            .as_deref()
            .map(|name| name.strip_suffix(".exe").unwrap_or(name).to_owned()),
        title: Some(window.title.clone()),
        ..WindowFacts::default()
    };
    known_exclusion(&facts, exclusions).is_some_and(|reason| reason != DenyReason::UnknownApp)
}

/// What shows of the excluded windows on `monitor`, in its own pixels.
fn hidden(monitor: &Monitor, exclusions: &ContextExclusions) -> Vec<Rect> {
    let mut above = Vec::new();
    let mut hidden = Vec::new();
    for window in anlg_screen_movie::windows_in_front() {
        if excluded(&window, exclusions) {
            hidden.extend(
                anlg_screen_movie::uncovered(window.bounds, &above)
                    .into_iter()
                    .filter_map(|part| part.within(monitor.bounds)),
            );
        }
        above.push(window.bounds);
    }
    for part in &mut hidden {
        part.x -= monitor.bounds.x;
        part.y -= monitor.bounds.y;
    }
    hidden
}

fn picture(bgra: &[u8], (width, height): (u32, u32), hide: &[Rect]) -> Option<Vec<u8>> {
    let mut bgra = bgra.to_vec();
    let all = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };
    for part in hide.iter().filter_map(|part| part.within(all)) {
        anlg_screen_movie::blacken(&mut bgra, width, part);
    }
    let rgb = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
        .collect();
    let mut picture = image::RgbImage::from_raw(width, height, rgb)?;
    let longest = width.max(height);
    if longest > LONGEST {
        let size = |side: u32| (side * LONGEST / longest).max(1);
        picture = image::imageops::thumbnail(&picture, size(width), size(height));
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75)
        .encode_image(&picture)
        .ok()?;
    Some(jpeg)
}

fn record(shared: &Shared, started: impl FnOnce()) -> Result<(), Error> {
    let _media = Media::enter()?;
    let at = anlg_screen_movie::pointer().unwrap_or_default();
    let monitor = anlg_screen_movie::monitor_at(at.x, at.y)
        .ok_or_else(|| Error("no screen was found".into()))?;
    let mut grabber = Grabber::monitor(&monitor)?;
    let mut started = Some(started);
    // A window that just moved may still be where it was in the picture.
    let mut before = Vec::new();
    while !shared.stop.load(Ordering::SeqCst) {
        let tick = Instant::now();
        let changed = grabber.refresh()?;
        let now = hidden(&monitor, &lock(&shared.exclusions));
        if changed || now != before {
            let (bgra, size) = grabber.picture();
            let hide = [before.as_slice(), now.as_slice()].concat();
            if size.0 > 0
                && let Some(jpeg) = picture(bgra, size, &hide)
            {
                lock(&shared.ring).push(shared.since.elapsed(), &jpeg);
            }
        }
        before = now;
        if let Some(started) = started.take() {
            started();
        }
        std::thread::sleep(
            Duration::from_millis(1000 / u64::from(FPS)).saturating_sub(tick.elapsed()),
        );
    }
    Ok(())
}

pub(super) fn start(_dir: &Path, _run: &CancellationToken) -> Result<Arc<dyn Recorder>, String> {
    if !anlg_screen_movie::supported() {
        return Err("This version of Windows can't capture the screen.".into());
    }
    let shared = Arc::new(Shared {
        ring: Mutex::new(Ring::new(KEEP)),
        since: Instant::now(),
        exclusions: Mutex::default(),
        ended: Mutex::default(),
        stop: AtomicBool::new(false),
    });
    let (send, begun) = channel();
    let own = shared.clone();
    let thread = std::thread::spawn(move || {
        if let Err(error) = record(&own, move || {
            let _ = send.send(());
        }) {
            *lock(&own.ended) = Some(error.to_string());
        }
    });
    let kept = Kept {
        shared,
        thread: Some(thread),
    };
    match begun.recv_timeout(START_WITHIN) {
        Ok(()) => Ok(Arc::new(kept)),
        Err(RecvTimeoutError::Timeout) => Err("Windows didn't start capturing the screen.".into()),
        Err(RecvTimeoutError::Disconnected) => Err(kept
            .ended()
            .unwrap_or_else(|| "The screen can't be captured.".into())),
    }
}

impl Recorder for Kept {
    fn looked(&self, ago: Duration, clear: bool) {
        lock(&self.shared.ring).looked(self.shared.since.elapsed().saturating_sub(ago), clear);
    }

    fn exclude(&self, exclusions: &ContextExclusions) {
        *lock(&self.shared.exclusions) = exclusions.clone();
    }

    fn save(&self, out: &Path) -> Result<Option<PathBuf>, String> {
        let clip = lock(&self.shared.ring).clip(self.shared.since.elapsed());
        let Some((shots, length)) = clip else {
            return Ok(None);
        };
        let written = (|| -> Result<(), String> {
            let text = |error: Error| error.to_string();
            let _media = Media::enter().map_err(text)?;
            let mut movie = None;
            for shot in &shots {
                let shown = decode(&shot.jpeg)?;
                let of = (shown.width() & !1, shown.height() & !1);
                if movie.is_none() {
                    movie = Some((of, Encoder::create(out, of, FPS).map_err(text)?));
                }
                let Some((size, encoder)) = &mut movie else {
                    continue;
                };
                // A screen that changed size keeps the movie's.
                let shown = if of == *size {
                    image::imageops::crop_imm(&shown, 0, 0, size.0, size.1).to_image()
                } else {
                    image::imageops::thumbnail(&shown, size.0, size.1)
                };
                let mut bgra = shown.into_raw();
                for pixel in bgra.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                encoder
                    .show(bgra, shot.at.as_millis() as i64)
                    .map_err(text)?;
            }
            match movie {
                Some((_, encoder)) => encoder.finish(length.as_millis() as i64).map_err(text),
                None => Err("nothing was held".into()),
            }
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(out);
            return Err(error);
        }
        Ok(Some(out.to_owned()))
    }

    fn ended(&self) -> Option<String> {
        lock(&self.shared.ended).clone()
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
