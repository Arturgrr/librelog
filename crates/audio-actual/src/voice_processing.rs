//! The microphone through Apple's voice processing (the VoiceProcessingIO
//! audio unit), which lets Control Center's Mic Mode offer Voice Isolation for
//! Librelog and reduces background noise. Only dictation opens it; meetings
//! keep the raw input, which their echo cancellation expects. Port of Hex's
//! Labs > Voice isolation (MIT, Christopher Langton), on the C audio unit
//! instead of Hex's AVAudioEngine bridge.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anlg_audio_interface::AsyncSource;
use cidre::{at::au, cat, core_audio as ca, os};
use futures_util::Stream;
use futures_util::task::AtomicWaker;
use ringbuf::{HeapCons, HeapProd, HeapRb, traits::Split};

use crate::async_ring::RingbufAsyncReader;

const INPUT_BUS: u32 = 1;
const OUTPUT_BUS: u32 = 0;
/// The most frames one render callback asks for; larger slices are dropped
/// rather than allocating on the audio thread.
const MAX_FRAMES: usize = 8_192;
const READ_CHUNK: usize = 256;
const BUFFER_SIZE: usize = READ_CHUNK * 256;
const FALLBACK_RATE: f64 = 48_000.0;
const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// What the input callback writes into; it outlives the audio unit.
struct Ctx {
    unit: *mut au::Unit,
    scratch: Vec<f32>,
    producer: HeapProd<f32>,
    waker: Arc<AtomicWaker>,
    wake_pending: Arc<AtomicBool>,
    dropped_samples: Arc<AtomicUsize>,
}

pub struct VoiceProcessingStream {
    drop_tx: std::sync::mpsc::Sender<()>,
    sample_rate: u32,
    reader: RingbufAsyncReader<HeapCons<f32>>,
    _bluetooth: Option<anlg_audio_device::BluetoothInputActivation>,
}

impl Drop for VoiceProcessingStream {
    fn drop(&mut self) {
        let _ = self.drop_tx.send(());
    }
}

impl Stream for VoiceProcessingStream {
    type Item = f32;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.as_mut().get_mut().reader.poll_next_sample(cx).poll
    }
}

impl AsyncSource for VoiceProcessingStream {
    fn as_stream(&mut self) -> impl Stream<Item = f32> + '_ {
        self
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

fn os_error(step: &str, error: os::Error) -> String {
    format!("voice processing could not {step}: {error:?}")
}

/// The CoreAudio device cpal names `name`, or the default input.
fn input_device(name: Option<&str>) -> Result<ca::Device, String> {
    let Some(name) = name else {
        return ca::System::default_input_device()
            .map_err(|error| os_error("find the default input", error));
    };
    ca::System::devices()
        .map_err(|error| os_error("list the devices", error))?
        .into_iter()
        .find(|device| device.name().is_ok_and(|found| found.to_string() == name))
        .ok_or_else(|| format!("voice processing could not find the microphone {name}"))
}

extern "C-unwind" fn deliver(
    ctx: *mut Ctx,
    _flags: &mut au::RenderActionFlags,
    timestamp: &cat::AudioTimeStamp,
    _bus: u32,
    frames: u32,
    _data: *mut cat::AudioBufList<1>,
) -> os::Status {
    // SAFETY: the context is installed with the callback and freed only
    // after the unit has stopped and been disposed.
    let Some(ctx) = (unsafe { ctx.as_mut() }) else {
        return os::Status::NO_ERR;
    };
    let frames = frames as usize;
    if frames == 0 || frames > ctx.scratch.len() {
        return os::Status::NO_ERR;
    }
    let mut buffers = cat::AudioBufList::<1> {
        number_buffers: 1,
        buffers: [cat::AudioBuf {
            number_channels: 1,
            data_bytes_size: (frames * std::mem::size_of::<f32>()) as u32,
            data: ctx.scratch.as_mut_ptr().cast(),
        }],
    };
    // SAFETY: the unit pointer stays valid while its callbacks run.
    let unit = unsafe { &mut *ctx.unit };
    if unit
        .render(timestamp, INPUT_BUS, frames as u32, &mut buffers)
        .is_err()
    {
        return os::Status::NO_ERR;
    }
    let stats = crate::rt_ring::push_f32_to_ringbuf(&ctx.scratch[..frames], &mut ctx.producer);
    if stats.dropped > 0 {
        ctx.dropped_samples
            .fetch_add(stats.dropped, Ordering::Relaxed);
    }
    if stats.pushed > 0 && ctx.wake_pending.load(Ordering::Acquire) {
        ctx.wake_pending.store(false, Ordering::Release);
        ctx.waker.wake();
    }
    os::Status::NO_ERR
}

/// Voice processing is duplex: its output, the echo reference, plays silence.
extern "C-unwind" fn silence(
    _ctx: *mut std::ffi::c_void,
    flags: &mut au::RenderActionFlags,
    _timestamp: &cat::AudioTimeStamp,
    _bus: u32,
    _frames: u32,
    data: *mut cat::AudioBufList<1>,
) -> os::Status {
    // SAFETY: the unit hands a valid buffer list for the frames it asks for.
    if let Some(list) = unsafe { data.as_mut() } {
        let count = (list.number_buffers as usize).min(list.buffers.len());
        for buffer in &mut list.buffers[..count] {
            if !buffer.data.is_null() {
                // SAFETY: `data` holds `data_bytes_size` bytes.
                unsafe { std::ptr::write_bytes(buffer.data, 0, buffer.data_bytes_size as usize) };
            }
        }
    }
    flags.0 |= au::RenderActionFlags::OUTPUT_IS_SILENCE.0;
    os::Status::NO_ERR
}

type Started = (
    au::Output<cidre::at::audio::component::InitializedState>,
    u32,
);

fn start_unit(device: Option<&str>, ctx: &mut Ctx) -> Result<Started, String> {
    let mut output =
        au::Output::new_apple_vp().map_err(|error| os_error("open its audio unit", error))?;
    output
        .set_io_enabled(au::Scope::INPUT, INPUT_BUS, true)
        .map_err(|error| os_error("enable input", error))?;
    let device = input_device(device)?;
    output
        .set_input_device(&device)
        .map_err(|error| os_error("use the microphone", error))?;
    let rate = output
        .input_stream_format(INPUT_BUS)
        .map(|format| format.sample_rate)
        .ok()
        .filter(|rate| *rate > 0.0)
        .unwrap_or(FALLBACK_RATE);
    let format = cat::AudioStreamBasicDesc::common_f32(rate, 1, false);
    output
        .set_input_stream_format(&format)
        .map_err(|error| os_error("set its input format", error))?;
    output
        .set_output_stream_format(&format)
        .map_err(|error| os_error("set its output format", error))?;
    // The least ducking of other audio macOS offers; older systems refuse it.
    let _ = output.vp_set_other_audio_ducking_cfg(&au::VoiceIoOtherAudioDuckingCfg {
        enable_advanced_ducking: true,
        ducking_level: au::voice_io_other_audio_ducking_level::MIN,
    });
    ctx.unit = output.unit_mut() as *mut au::Unit;
    output
        .set_input_cb(deliver, ctx as *const Ctx)
        .map_err(|error| os_error("install its input callback", error))?;
    output
        .set_render_cb(au::Scope::INPUT, OUTPUT_BUS, silence, std::ptr::null())
        .map_err(|error| os_error("install its output callback", error))?;
    let mut output = output
        .allocate_resources()
        .map_err(|error| os_error("initialize", error))?;
    output.start().map_err(|error| os_error("start", error))?;
    // A unit that quietly fell back to another device is not what was asked.
    if output.input_device().ok() != Some(device) {
        let _ = output.stop();
        return Err("voice processing opened another microphone".into());
    }
    Ok((output, rate as u32))
}

/// Opens `device` (the default input for `None`) through voice processing.
/// A Bluetooth headset is first handed off to its microphone, as
/// [`crate::MicInput`] does.
pub(crate) fn open(device: Option<String>) -> Result<VoiceProcessingStream, crate::Error> {
    let bluetooth = device
        .as_deref()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(anlg_audio_device::default_input_device_name)
        .and_then(|name| anlg_audio_device::prepare_bluetooth_input_for_capture(&name));
    let device = match &bluetooth {
        Some(activation) => activation.name.clone(),
        None => device,
    };
    let (producer, consumer) = HeapRb::<f32>::new(BUFFER_SIZE).split();
    let waker = Arc::new(AtomicWaker::new());
    let wake_pending = Arc::new(AtomicBool::new(false));
    let alive = Arc::new(AtomicBool::new(true));
    let dropped_samples = Arc::new(AtomicUsize::new(0));
    let (drop_tx, drop_rx) = std::sync::mpsc::channel::<()>();
    let (init_tx, init_rx) = std::sync::mpsc::channel();

    let thread_alive = alive.clone();
    let thread_waker = waker.clone();
    let thread_wake_pending = wake_pending.clone();
    let thread_dropped = dropped_samples.clone();
    std::thread::Builder::new()
        .name("voice-processing".into())
        .spawn(move || {
            // Built here: the unit and its callbacks stay on this thread.
            let mut ctx = Box::new(Ctx {
                unit: std::ptr::null_mut(),
                scratch: vec![0.0; MAX_FRAMES],
                producer,
                waker: thread_waker.clone(),
                wake_pending: thread_wake_pending,
                dropped_samples: thread_dropped,
            });
            let mut output = match start_unit(device.as_deref(), &mut ctx) {
                Ok((output, rate)) => {
                    let _ = init_tx.send(Ok(rate));
                    output
                }
                Err(error) => {
                    let _ = init_tx.send(Err(error));
                    thread_alive.store(false, Ordering::Release);
                    thread_waker.wake();
                    return;
                }
            };
            let _ = drop_rx.recv();
            let _ = output.stop();
            drop(output);
            drop(ctx);
            thread_alive.store(false, Ordering::Release);
            thread_waker.wake();
        })
        .map_err(|error| crate::Error::MicStreamInitializationFailed(error.to_string()))?;

    let sample_rate = match init_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(rate)) => rate,
        Ok(Err(error)) => return Err(crate::Error::MicStreamInitializationFailed(error)),
        Err(_) => {
            let _ = drop_tx.send(());
            return Err(crate::Error::MicStreamInitializationFailed(
                "voice processing did not start in time".into(),
            ));
        }
    };
    tracing::info!(sample_rate, "mic_voice_processing_started");
    Ok(VoiceProcessingStream {
        drop_tx,
        sample_rate,
        reader: RingbufAsyncReader::new(consumer, waker, wake_pending, vec![0.0; READ_CHUNK])
            .with_alive(alive)
            .with_dropped_samples(dropped_samples, "mic_samples_dropped"),
        _bluetooth: bluetooth,
    })
}
