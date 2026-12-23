//! The replay on Linux: the desktop's sharing dialog and a GStreamer
//! pipeline that writes JPEGs into a pipe, with Capture's runner.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri_plugin_capture::recorder::{
    Cancel, Cast, CastRequest, CastSession, Desktop, Encoder, Gst, INSTALL_BASE, Process, Source,
    Tools, encoders, finish, pipe, wait,
};
use tokio_util::sync::CancellationToken;

use super::ring::{Ring, Shot};
use super::{FPS, KEEP, LONGEST, Recorder, decode};

const TOKEN_FILE: &str = "screencast-token";
/// How long writing 15 seconds may take.
const ENCODE_WITHIN: Duration = Duration::from_secs(90);

struct Kept {
    gst: Arc<Tools>,
    session: Mutex<Box<dyn CastSession>>,
    process: Mutex<Box<dyn Process>>,
    ring: Arc<Mutex<Ring>>,
    since: Instant,
}

/// The pipeline: `FPS` JPEGs a second of the shared screen, no longer than
/// `LONGEST`, on `output`.
fn args(remote: i32, node: u32, output: i32) -> Vec<String> {
    format!(
        "-q pipewiresrc fd={remote} path={node} do-timestamp=true keepalive-time=1000 \
         ! videorate ! video/x-raw,framerate={FPS}/1 ! videoscale \
         ! video/x-raw,width=[16,{LONGEST}],height=[16,{LONGEST}],pixel-aspect-ratio=1/1 \
         ! videoconvert ! video/x-raw,format=I420 ! jpegenc quality=75 ! fdsink fd={output}"
    )
    .split_whitespace()
    .map(str::to_owned)
    .collect()
}

/// Splits JPEGs written back to back: a marker never shows up inside one's
/// data, and `jpegenc` embeds no thumbnail.
#[derive(Default)]
struct Split(Vec<u8>);

impl Split {
    fn feed(&mut self, bytes: &[u8], mut jpeg: impl FnMut(&[u8])) {
        let mut from = self.0.len().saturating_sub(1);
        self.0.extend_from_slice(bytes);
        while let Some(end) = self.0[from..]
            .windows(2)
            .position(|pair| pair == [0xff, 0xd9])
            .map(|at| from + at + 2)
        {
            jpeg(&self.0[..end]);
            self.0.drain(..end);
            from = 0;
        }
    }
}

fn token(file: &Path) -> Option<String> {
    let token = std::fs::read_to_string(file).ok()?;
    Some(token.trim().to_owned()).filter(|token| !token.is_empty())
}

pub(super) fn start(dir: &Path, run: &CancellationToken) -> Result<Arc<dyn Recorder>, String> {
    let gst = Arc::new(Tools::default());
    if !gst.installed()
        || [
            "pipewiresrc",
            "videorate",
            "videoscale",
            "jpegenc",
            "rawvideoparse",
        ]
        .iter()
        .any(|element| !gst.has(element))
    {
        return Err(INSTALL_BASE.into());
    }
    encoders(|element| gst.has(element))?;
    let desktop = Desktop::new().map_err(|error| error.to_string())?;
    crate::private_dir(dir).map_err(|error| error.to_string())?;
    let file = dir.join(TOKEN_FILE);
    // Turning the replay off takes the desktop's dialog down.
    let cancel = Cancel::default();
    let (asking, over) = (cancel.clone(), run.clone());
    let done = CancellationToken::new();
    let _done = done.clone().drop_guard();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            () = over.cancelled() => asking.cancel(),
            () = done.cancelled() => {}
        }
    });
    let request = CastRequest {
        source: Source::Monitor,
        cursor: true,
        restore: token(&file),
    };
    let mut session = desktop
        .start(&request, &cancel)
        .map_err(|error| error.message)?
        .ok_or("No screen was shared, so the replay is not running.")?;
    if let Some(token) = session.restore_token()
        && let Err(error) = crate::write_private(&file, token.as_bytes())
    {
        tracing::warn!(%error, "replay screencast token");
    }
    let remote = session.open_remote().map_err(|error| error.message)?;
    let (read, write) = pipe().map_err(|error| error.to_string())?;
    let process = gst
        .launch(
            &args(remote.as_raw_fd(), session.stream().node, write.as_raw_fd()),
            &[remote.as_raw_fd(), write.as_raw_fd()],
        )
        .map_err(|error| error.to_string())?;
    drop((remote, write));
    let since = Instant::now();
    let ring = Arc::new(Mutex::new(Ring::new(KEEP)));
    let into = ring.clone();
    std::thread::spawn(move || {
        let mut from = std::fs::File::from(read);
        let mut split = Split::default();
        let mut buffer = vec![0; 256 * 1024];
        while let Ok(read @ 1..) = from.read(&mut buffer) {
            split.feed(&buffer[..read], |jpeg| {
                lock(&into).push(since.elapsed(), jpeg);
            });
        }
    });
    Ok(Arc::new(Kept {
        gst,
        session: Mutex::new(session),
        process: Mutex::new(process),
        ring,
        since,
    }))
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Recorder for Kept {
    fn looked(&self, ago: Duration, clear: bool) {
        lock(&self.ring).looked(self.since.elapsed().saturating_sub(ago), clear);
    }

    fn save(&self, out: &Path) -> Result<Option<PathBuf>, String> {
        let Some((shots, length)) = lock(&self.ring).clip(self.since.elapsed()) else {
            return Ok(None);
        };
        write(self.gst.as_ref(), &shots, length, out).map(Some)
    }

    fn ended(&self) -> Option<String> {
        if lock(&self.session).closed() {
            return Some("The desktop stopped sharing the screen.".into());
        }
        let mut process = lock(&self.process);
        process.try_wait().map(|_| {
            format!(
                "GStreamer stopped capturing the screen: {}",
                process.errors()
            )
        })
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        finish(lock(&self.process).as_mut(), Duration::from_millis(500));
        lock(&self.session).close();
    }
}

/// The movie of `shots`, with the first encoder that works, as `out` or with
/// that encoder's extension.
fn write(gst: &dyn Gst, shots: &[Shot], length: Duration, out: &Path) -> Result<PathBuf, String> {
    let mut failures = Vec::new();
    for encoder in encoders(|element| gst.has(element))? {
        let out = out.with_extension(encoder.extension());
        match write_with(gst, encoder, shots, length, &out) {
            Ok(()) => return Ok(out),
            Err(error) => {
                let _ = std::fs::remove_file(&out);
                failures.push(format!("{encoder:?}: {error}"));
            }
        }
    }
    Err(format!(
        "GStreamer could not write the replay: {}",
        failures.join("; ")
    ))
}

fn write_with(
    gst: &dyn Gst,
    encoder: Encoder,
    shots: &[Shot],
    length: Duration,
    out: &Path,
) -> Result<(), String> {
    let first = decode(&shots.first().ok_or("nothing was held")?.jpeg)?;
    let (width, height) = (first.width() & !1, first.height() & !1);
    let file = crate::create_private(out).map_err(|error| error.to_string())?;
    let (read, write) = pipe().map_err(|error| error.to_string())?;
    let mut args: Vec<String> = format!(
        "-q fdsrc fd={} ! rawvideoparse format=rgba width={width} height={height} \
         framerate={FPS}/1 ! videoconvert n-threads=0 !",
        read.as_raw_fd()
    )
    .split_whitespace()
    .map(str::to_owned)
    .collect();
    // Nothing is live here: a slow encoder waits instead of losing pictures.
    args.extend(
        encoder
            .chain()
            .into_iter()
            .filter(|part| part != "leaky=downstream"),
    );
    args.extend([
        "!".into(),
        "fdsink".into(),
        format!("fd={}", file.as_raw_fd()),
    ]);
    let mut process = gst
        .launch(&args, &[read.as_raw_fd(), file.as_raw_fd()])
        .map_err(|error| error.to_string())?;
    drop(read);
    let mut into = std::fs::File::from(write);
    let mut feed = || -> Result<(), String> {
        let mut shown = first;
        let mut next = 1;
        let ticks = (length.as_millis() as u64 * u64::from(FPS))
            .div_ceil(1000)
            .max(1);
        for tick in 0..ticks {
            let now = Duration::from_millis(tick * 1000 / u64::from(FPS));
            let due = shots[next..]
                .iter()
                .take_while(|shot| shot.at <= now)
                .count();
            if due > 0 {
                next += due;
                shown = decode(&shots[next - 1].jpeg)?;
            }
            // A screen that changed size keeps the movie's.
            if (shown.width() & !1, shown.height() & !1) != (width, height) {
                shown = image::imageops::thumbnail(&shown, width, height);
            }
            for row in shown.rows().take(height as usize) {
                let row: Vec<u8> = row.take(width as usize).flat_map(|pixel| pixel.0).collect();
                into.write_all(&row).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    };
    let fed = feed();
    drop(into);
    match wait(process.as_mut(), ENCODE_WITHIN) {
        Some(true) => fed,
        Some(false) => Err(process.errors()),
        None => {
            process.kill();
            Err("it took too long".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(shade: u8, size: (u32, u32)) -> Vec<u8> {
        let picture = image::RgbImage::from_pixel(size.0, size.1, image::Rgb([shade; 3]));
        let mut out = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut out, image::ImageFormat::Jpeg)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn jpegs_cut_anywhere_by_the_pipe_come_out_whole() {
        let (first, second) = (jpeg(10, (40, 30)), jpeg(200, (40, 30)));
        let bytes = [first.clone(), second.clone()].concat();
        for size in [1, 7, bytes.len()] {
            let mut split = Split::default();
            let mut out = Vec::new();
            for part in bytes.chunks(size) {
                split.feed(part, |jpeg| out.push(jpeg.to_vec()));
            }
            assert_eq!(out, [first.clone(), second.clone()]);
        }
    }

    /// Needs GStreamer with an encoder, which CI's Linux runner may not have.
    #[test]
    fn a_replay_is_written_at_its_real_length_through_a_change_of_screen_size() {
        let gst = Tools::default();
        if !gst.installed() || encoders(|element| gst.has(element)).is_err() {
            return;
        }
        let shots: Vec<Shot> = [
            (0, 20, (321, 200)),
            (1_000, 120, (321, 200)),
            (2_500, 220, (640, 480)),
        ]
        .into_iter()
        .map(|(at, shade, size)| Shot {
            at: Duration::from_millis(at),
            jpeg: jpeg(shade, size).into(),
        })
        .collect();
        let dir = tempfile::tempdir().unwrap();
        let out = write(
            &gst,
            &shots,
            Duration::from_secs(4),
            &dir.path().join("r.mp4"),
        )
        .unwrap();
        let (mut read, end) = pipe().map(|(r, w)| (std::fs::File::from(r), w)).unwrap();
        let movie = std::fs::File::open(&out).unwrap();
        let args: Vec<String> = format!(
            "-q fdsrc fd={} ! decodebin ! videoconvert ! video/x-raw,format=GRAY8,width=320 ! fdsink fd={}",
            movie.as_raw_fd(),
            end.as_raw_fd()
        )
        .split_whitespace()
        .map(str::to_owned)
        .collect();
        let _process = gst
            .launch(&args, &[movie.as_raw_fd(), end.as_raw_fd()])
            .unwrap();
        drop(end);
        let mut grey = Vec::new();
        read.read_to_end(&mut grey).unwrap();
        let shades: Vec<u8> = grey
            .chunks_exact(320 * 200)
            .map(|frame| frame[320 * 100 + 160])
            .collect();
        assert_eq!(shades.len(), 4 * FPS as usize);
        for (at, shade) in [(2, 20_u32), (12, 120), (28, 220)] {
            // The movie's greys run from 16 to 235.
            let shade = (16 + shade * 219 / 255) as u8;
            assert!(
                shades[at].abs_diff(shade) < 12,
                "frame {at} is {}",
                shades[at]
            );
        }
    }
}
