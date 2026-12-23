//! The computer's audio through ScreenCaptureKit, for Macs where the Core
//! Audio tap delivers only silence. It needs the Screen Recording permission.
//! No picture leaves the system: the stream has only an audio output.

use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};
use cidre::{
    arc, cm, define_obj_type, dispatch, ns, objc,
    sc::{
        self,
        stream::{Output, OutputImpl},
    },
};

use super::{Ctx, SpeakerSource, process_audio_data_rt_safe, read_samples};

pub(super) const SAMPLE_RATE: u32 = 48_000;
const START_TIMEOUT: Duration = Duration::from_secs(4);

define_obj_type!(AudioOutput + OutputImpl, Box<Ctx>, LIBRELOG_AUDIO_OUTPUT);

impl Output for AudioOutput {}

#[objc::add_methods]
impl OutputImpl for AudioOutput {
    extern "C" fn impl_stream_did_output_sample_buf(
        &mut self,
        _cmd: Option<&cidre::objc::Sel>,
        _stream: &sc::Stream,
        sample_buf: &mut cm::SampleBuf,
        kind: sc::OutputType,
    ) {
        if kind != sc::OutputType::Audio {
            return;
        }
        let Ok(buffers) = sample_buf.audio_buf_list::<1>() else {
            return;
        };
        if let Some(samples) = read_samples::<f32>(&buffers.list().buffers[0]) {
            process_audio_data_rt_safe(self.inner_mut(), samples);
        }
    }
}

pub(super) struct ScreenAudio {
    stream: arc::R<sc::Stream>,
    _output: arc::R<AudioOutput>,
    _queue: arc::R<dispatch::Queue>,
}

// SAFETY: SCStream may be started, stopped and released from any thread, and
// the output object is only used by the stream's own serial queue.
unsafe impl Send for ScreenAudio {}

impl Drop for ScreenAudio {
    fn drop(&mut self) {
        self.stream.stop_with_ch(|_| {});
    }
}

impl ScreenAudio {
    /// Starts capturing into `ctx`. Blocks until the stream runs or fails.
    pub(super) fn start(source: &SpeakerSource, ctx: Box<Ctx>) -> Result<Self> {
        let content = shareable_content()?;
        let displays = content.displays();
        let display = displays.first().context("no display to capture through")?;
        let filter = match source {
            SpeakerSource::App(id) => {
                let apps = content.apps();
                let chosen: Vec<&sc::RunningApp> = apps
                    .iter()
                    .filter(|app| app.bundle_id().to_string() == *id)
                    .collect();
                anyhow::ensure!(!chosen.is_empty(), "the chosen app cannot be captured");
                sc::ContentFilter::with_display_including_apps_excepting_windows(
                    display,
                    &ns::Array::from_slice(&chosen),
                    &ns::Array::new(),
                )
            }
            _ => sc::ContentFilter::with_display_excluding_windows(display, &ns::Array::new()),
        };

        let mut cfg = sc::StreamCfg::new();
        cfg.set_captures_audio(true);
        cfg.set_excludes_current_process_audio(true);
        cfg.set_sample_rate(i64::from(SAMPLE_RATE));
        cfg.set_channel_count(1);
        // A stream always has a picture side; keep it as small and slow as allowed.
        cfg.set_width(2);
        cfg.set_height(2);
        cfg.set_minimum_frame_interval(cm::Time::new(1, 1));

        let queue = dispatch::Queue::serial_with_ar_pool();
        let output = AudioOutput::with(ctx);
        let stream = sc::Stream::new(&filter, &cfg);
        stream
            .add_stream_output(output.as_ref(), sc::OutputType::Audio, Some(&queue))
            .map_err(|error| anyhow::anyhow!("could not add the audio output: {error}"))?;

        let (tx, rx) = mpsc::channel();
        stream.start_with_ch(move |error| {
            let _ = tx.send(error.map(|error| error.to_string()));
        });
        // From here the drop stops a stream that starts late.
        let capture = Self {
            stream,
            _output: output,
            _queue: queue,
        };
        match rx.recv_timeout(START_TIMEOUT) {
            Ok(None) => Ok(capture),
            Ok(Some(error)) => anyhow::bail!("ScreenCaptureKit did not start: {error}"),
            Err(_) => anyhow::bail!("ScreenCaptureKit did not start in time"),
        }
    }
}

fn shareable_content() -> Result<arc::R<sc::ShareableContent>> {
    struct Content(arc::R<sc::ShareableContent>);
    // SAFETY: the content is an immutable snapshot, handed over once.
    unsafe impl Send for Content {}

    let (tx, rx) = mpsc::channel();
    sc::ShareableContent::current_with_ch(move |content, error| {
        let _ = tx.send(match (content, error) {
            (Some(content), _) => Ok(Content(content.retained())),
            (None, error) => Err(error.map(|error| error.to_string()).unwrap_or_default()),
        });
    });
    match rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(content)) => Ok(content.0),
        Ok(Err(error)) => anyhow::bail!("Screen Recording is not allowed: {error}"),
        Err(_) => anyhow::bail!("ScreenCaptureKit did not answer in time"),
    }
}
