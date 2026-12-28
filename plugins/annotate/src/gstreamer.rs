//! Reading movies on Linux with `gst-launch-1.0` children; files reach a
//! pipeline as inherited descriptors, never as paths.

use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

use anlg_annotate_engine::overlay::{Decoder, PERIOD_MS, SOUND_HZ};
use tauri_plugin_capture::recorder::{Gst, first_frame_args, pipe, wait};

const SIZE_WITHIN: Duration = Duration::from_secs(15);
/// More than any one frame's PNG.
const PNG_LIMIT: u64 = 256 * 1024 * 1024;

/// `gst-launch-1.0` arguments: the movie on `input` as raw RGBA frames at
/// `size`, `PERIOD_MS` apart, on `output`. The rate drops frames before
/// they are converted.
pub fn frames_args(input: RawFd, output: RawFd, (width, height): (u32, u32)) -> Vec<String> {
    [
        "-q".to_owned(),
        "fdsrc".to_owned(),
        format!("fd={input}"),
        "!".to_owned(),
        "decodebin".to_owned(),
        "!".to_owned(),
        "videorate".to_owned(),
        "!".to_owned(),
        format!("video/x-raw,framerate={}/1", 1000 / PERIOD_MS),
        "!".to_owned(),
        "videoconvert".to_owned(),
        "!".to_owned(),
        "videoscale".to_owned(),
        "!".to_owned(),
        format!("video/x-raw,format=RGBA,width={width},height={height},pixel-aspect-ratio=1/1"),
        "!".to_owned(),
        "fdsink".to_owned(),
        format!("fd={output}"),
    ]
    .into()
}

/// `gst-launch-1.0` arguments: the sound of the movie on `input` as raw
/// 16-bit mono samples on `output`.
pub fn sound_args(input: RawFd, output: RawFd) -> Vec<String> {
    let caps = format!("audio/x-raw,format=S16LE,layout=interleaved,rate={SOUND_HZ},channels=1");
    [
        "-q".to_owned(),
        "fdsrc".to_owned(),
        format!("fd={input}"),
        "!".to_owned(),
        // Only the sound is decoded; without any the pipeline fails.
        "decodebin".to_owned(),
        "expose-all-streams=false".to_owned(),
        "caps=audio/x-raw".to_owned(),
        "!".to_owned(),
        "audioconvert".to_owned(),
        "!".to_owned(),
        "audioresample".to_owned(),
        "!".to_owned(),
        caps,
        "!".to_owned(),
        "fdsink".to_owned(),
        format!("fd={output}"),
    ]
    .into()
}

pub struct Gstreamer(pub Arc<dyn Gst>);

fn missing() -> String {
    "Reading the recording back needs GStreamer's gst-launch-1.0 and a decoder for the movie: on Fedora `sudo dnf install gstreamer1 gstreamer1-plugins-base gstreamer1-plugin-openh264`, on Debian or Ubuntu `sudo apt install gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-libav`.".into()
}

impl Gstreamer {
    fn launch(
        &self,
        video: &Path,
        args: impl FnOnce(RawFd, RawFd) -> Vec<String>,
    ) -> Result<
        (
            Box<dyn tauri_plugin_capture::recorder::Process>,
            std::fs::File,
        ),
        String,
    > {
        if !self.0.installed() {
            return Err(missing());
        }
        let input = std::fs::File::open(video).map_err(|error| error.to_string())?;
        let (read, write) = pipe().map_err(|error| error.to_string())?;
        let args = args(input.as_raw_fd(), write.as_raw_fd());
        let process = self
            .0
            .launch(&args, &[input.as_raw_fd(), write.as_raw_fd()])
            .map_err(|error| format!("could not start GStreamer: {error}"))?;
        Ok((process, std::fs::File::from(read)))
    }
}

impl Decoder for Gstreamer {
    fn size(&self, video: &Path) -> Result<(u32, u32), String> {
        let (mut process, output) = self.launch(video, first_frame_args)?;
        let reader = std::thread::spawn(move || {
            let mut png = Vec::new();
            let _ = output.take(PNG_LIMIT).read_to_end(&mut png);
            png
        });
        if wait(process.as_mut(), SIZE_WITHIN).is_none() {
            process.kill();
        }
        let png = reader.join().unwrap_or_default();
        image::ImageReader::new(std::io::Cursor::new(png))
            .with_guessed_format()
            .ok()
            .and_then(|reader| reader.into_dimensions().ok())
            .filter(|&(width, height)| width > 0 && height > 0)
            .ok_or_else(|| {
                format!(
                    "GStreamer could not read the recording: {} {}",
                    process.errors(),
                    missing()
                )
            })
    }

    fn frames(
        &self,
        video: &Path,
        size: (u32, u32),
        within: Duration,
        frame: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<usize, String> {
        let (mut process, mut output) =
            self.launch(video, |input, out| frames_args(input, out, size))?;
        let len = size.0 as usize * size.1 as usize * 4;
        let (send, frames) = sync_channel::<Vec<u8>>(2);
        let reader = std::thread::spawn(move || {
            loop {
                let mut buffer = vec![0; len];
                if output.read_exact(&mut buffer).is_err() || send.send(buffer).is_err() {
                    return;
                }
            }
        });
        let deadline = Instant::now() + within;
        let mut count = 0;
        let mut whole = true;
        loop {
            match frames.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(buffer) => {
                    count += 1;
                    if !frame(&buffer) {
                        whole = false;
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    tracing::warn!("annotate: reading the movie took too long");
                    whole = false;
                    break;
                }
            }
        }
        drop(frames);
        if whole && wait(process.as_mut(), Duration::from_secs(5)) != Some(true) {
            tracing::warn!(
                errors = process.errors(),
                "annotate: GStreamer ended with an error"
            );
        }
        process.kill();
        let _ = reader.join();
        if count == 0 {
            return Err(format!(
                "GStreamer read no frame of the recording: {}",
                process.errors()
            ));
        }
        Ok(count)
    }

    fn sound(&self, video: &Path, wav: &Path, within: Duration) -> Result<bool, String> {
        let (mut process, mut output) = self.launch(video, sound_args)?;
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SOUND_HZ,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(wav, spec).map_err(|error| error.to_string())?;
        let reader = std::thread::spawn(move || -> Result<bool, String> {
            let mut buffer = [0_u8; 32 * 1024];
            let mut held = 0;
            loop {
                match output.read(&mut buffer[held..]) {
                    Ok(0) => break,
                    Ok(read) => held += read,
                    Err(error) => return Err(error.to_string()),
                }
                let whole = held - held % 2;
                for sample in buffer[..whole].as_chunks::<2>().0 {
                    writer
                        .write_sample(i16::from_le_bytes(*sample))
                        .map_err(|error| error.to_string())?;
                }
                buffer.copy_within(whole..held, 0);
                held -= whole;
            }
            let heard = writer.len() > 0;
            writer.finalize().map_err(|error| error.to_string())?;
            Ok(heard)
        });
        if wait(process.as_mut(), within).is_none() {
            process.kill();
        }
        reader
            .join()
            .map_err(|_| "reading the sound panicked".to_owned())?
    }
}
