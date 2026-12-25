use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Poll;

use anlg_audio_interface::AsyncSource;
use anlg_audio_utils::{pcm_f64_to_f32, pcm_i16_to_f32, pcm_i32_to_f32};
use anyhow::{Context, Result};
use dasp::sample::ToSample;
use futures_util::Stream;
use futures_util::task::AtomicWaker;
use pin_project::pin_project;

use crate::async_ring::RingbufAsyncReader;
use ringbuf::{HeapCons, HeapProd, HeapRb, traits::Split};

use ca::aggregate_device_keys as agg_keys;
use cidre::{arc, av, cat, cf, core_audio as ca, ns, os};

#[path = "macos_apps.rs"]
mod apps;
#[path = "macos_screen.rs"]
mod screen;

pub struct SpeakerInput {
    source: SpeakerSource,
    backend: SystemAudioBackend,
    sample_rate: u32,
}

struct TapInput {
    tap: ca::TapGuard,
    agg_desc: arc::Retained<cf::DictionaryOf<cf::String, cf::Type>>,
}

#[pin_project(PinnedDrop)]
pub struct SpeakerStream {
    reader: RingbufAsyncReader<HeapCons<f32>>,
    backend: Backend,
    current_sample_rate: u32,
    sample_rate_probe_counter: u32,
    buffer_rate: u32,
}

// Dropped in field order: the device stops before its context and tap go.
enum Backend {
    Tap {
        _device: ca::hardware::StartedDevice<ca::AggregateDevice>,
        _ctx: Box<Ctx>,
        tap: ca::TapGuard,
    },
    Screen {
        _capture: screen::ScreenAudio,
    },
}

impl SpeakerStream {
    pub fn sample_rate(&self) -> u32 {
        self.buffer_rate
    }
}

struct Ctx {
    common_format: av::audio::CommonFormat,
    // Interleaved channels per frame, mixed down to one.
    channels: usize,
    producer: HeapProd<f32>,
    waker: Arc<AtomicWaker>,
    wake_pending: Arc<AtomicBool>,
    dropped_samples: Arc<AtomicUsize>,
    conversion_buffer: Vec<f32>,
}

use super::{
    BUFFER_SIZE, CHUNK_SIZE, SpeakerConfig, SpeakerSource, SpeakerSourceKind, SpeakerSourceOption,
    SystemAudioBackend,
};

fn tap_description(source: &SpeakerSource) -> arc::Retained<ca::TapDesc> {
    match source {
        SpeakerSource::System => {
            ca::TapDesc::with_mono_global_tap_excluding_processes(&ns::Array::new())
        }
        SpeakerSource::App(id) => {
            let processes: Vec<_> = apps::app_processes(id)
                .iter()
                .map(|process| ns::Number::with_u32(process.0.0))
                .collect();
            ca::TapDesc::with_mono_mixdown_of_processes(&ns::Array::from_slice_retained(&processes))
        }
        SpeakerSource::Device(uid) => ca::TapDesc::alloc().init_excluding_processes_and_device(
            &ns::Array::new(),
            &ns::String::with_str(uid),
            0,
        ),
    }
}

impl TapInput {
    fn new(source: &SpeakerSource) -> Result<Self> {
        let tap_desc = tap_description(source);
        let tap = tap_desc.create_process_tap()?;
        let tap_uid = tap.uid()?;

        let sub_tap = cf::DictionaryOf::with_keys_values(
            &[ca::sub_device_keys::uid()],
            &[tap_uid.as_type_ref()],
        );

        let agg_desc = cf::DictionaryOf::with_keys_values(
            &[
                agg_keys::is_private(),
                agg_keys::tap_auto_start(),
                agg_keys::name(),
                agg_keys::uid(),
                agg_keys::tap_list(),
            ],
            &[
                cf::Boolean::value_true().as_type_ref(),
                cf::Boolean::value_false(),
                cf::String::from_str(crate::TAP_DEVICE_NAME).as_ref(),
                &cf::Uuid::new().to_cf_string(),
                &cf::ArrayOf::from_slice(&[sub_tap.as_ref()]),
            ],
        );

        Ok(Self { tap, agg_desc })
    }

    fn start_device(
        &self,
        ctx: &mut Box<Ctx>,
    ) -> Result<ca::hardware::StartedDevice<ca::AggregateDevice>> {
        extern "C" fn proc(
            _device: ca::Device,
            _now: &cat::AudioTimeStamp,
            input_data: &cat::AudioBufList<1>,
            _input_time: &cat::AudioTimeStamp,
            _output_data: &mut cat::AudioBufList<1>,
            _output_time: &cat::AudioTimeStamp,
            ctx: Option<&mut Ctx>,
        ) -> os::Status {
            let Some(ctx) = ctx else {
                return os::Status::NO_ERR;
            };

            let first_buffer = &input_data.buffers[0];

            if first_buffer.data_bytes_size == 0 || first_buffer.data.is_null() {
                return os::Status::NO_ERR;
            }

            match ctx.common_format {
                av::audio::CommonFormat::PcmF32 => {
                    if let Some(samples) = read_samples::<f32>(first_buffer) {
                        process_audio_data_rt_safe(ctx, samples);
                    }
                }
                av::audio::CommonFormat::PcmF64 => {
                    process_samples_rt_safe::<f64>(ctx, first_buffer, pcm_f64_to_f32);
                }
                av::audio::CommonFormat::PcmI32 => {
                    process_samples_rt_safe::<i32>(ctx, first_buffer, pcm_i32_to_f32);
                }
                av::audio::CommonFormat::PcmI16 => {
                    process_samples_rt_safe::<i16>(ctx, first_buffer, pcm_i16_to_f32);
                }
                _ => {}
            }

            os::Status::NO_ERR
        }

        let agg_device = ca::AggregateDevice::with_desc(&self.agg_desc)?;
        let proc_id = agg_device.create_io_proc_id(proc, Some(ctx))?;
        let started_device = ca::device_start(agg_device, Some(proc_id))?;

        Ok(started_device)
    }

    fn stream(self) -> Result<SpeakerStream> {
        let asbd = self.tap.asbd()?;
        let format =
            av::AudioFormat::with_asbd(&asbd).context("unsupported system audio format")?;
        // A tap on one device keeps the device's channels.
        let channels = if asbd
            .format_flags
            .contains(cat::AudioFormatFlags::IS_NON_INTERLEAVED)
        {
            1
        } else {
            asbd.channels_per_frame.max(1) as usize
        };
        tracing::info!(init = asbd.sample_rate, channels, "sample_rate");

        let (mut ctx, reader) = capture_buffer(format.common_format(), channels);
        let device = self.start_device(&mut ctx)?;
        Ok(SpeakerStream::new(
            reader,
            Backend::Tap {
                _device: device,
                _ctx: ctx,
                tap: self.tap,
            },
            asbd.sample_rate as u32,
        ))
    }
}

impl SpeakerInput {
    pub fn new(config: SpeakerConfig) -> Result<Self> {
        let mut input = Self {
            source: config.source,
            backend: config.backend,
            sample_rate: screen::SAMPLE_RATE,
        };
        // ScreenCaptureKit cannot record one output device.
        if matches!(input.source, SpeakerSource::Device(_)) {
            input.backend = SystemAudioBackend::CoreAudio;
        }
        if input.backend == SystemAudioBackend::CoreAudio {
            input.sample_rate = TapInput::new(&input.source)?.tap.asbd()?.sample_rate as u32;
        }
        Ok(input)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn list_sources() -> Vec<SpeakerSourceOption> {
        apps::list_sources()
    }

    pub fn source_identity(source: &SpeakerSource) -> Option<String> {
        apps::source_identity(source)
    }

    pub fn stream(self) -> Result<SpeakerStream> {
        if self.backend == SystemAudioBackend::ScreenCaptureKit {
            let (ctx, reader) = capture_buffer(av::audio::CommonFormat::PcmF32, 1);
            match screen::ScreenAudio::start(&self.source, ctx) {
                Ok(capture) => {
                    return Ok(SpeakerStream::new(
                        reader,
                        Backend::Screen { _capture: capture },
                        screen::SAMPLE_RATE,
                    ));
                }
                // Without the permission, the tap still records the meeting.
                Err(error) => {
                    tracing::warn!(%error, "screen_capture_kit_audio_failed_using_core_audio");
                }
            }
        }
        TapInput::new(&self.source)?.stream()
    }
}

type Reader = RingbufAsyncReader<HeapCons<f32>>;

fn capture_buffer(common_format: av::audio::CommonFormat, channels: usize) -> (Box<Ctx>, Reader) {
    let (producer, consumer) = HeapRb::<f32>::new(BUFFER_SIZE).split();
    let waker = Arc::new(AtomicWaker::new());
    let wake_pending = Arc::new(AtomicBool::new(false));
    let dropped_samples = Arc::new(AtomicUsize::new(0));
    let ctx = Box::new(Ctx {
        common_format,
        channels,
        producer,
        waker: waker.clone(),
        wake_pending: wake_pending.clone(),
        dropped_samples: dropped_samples.clone(),
        conversion_buffer: vec![0.0f32; crate::rt_ring::DEFAULT_SCRATCH_LEN],
    });
    let reader = RingbufAsyncReader::new(consumer, waker, wake_pending, vec![0.0f32; CHUNK_SIZE])
        .with_dropped_samples(dropped_samples, "samples_dropped");
    (ctx, reader)
}

impl SpeakerStream {
    fn new(reader: Reader, backend: Backend, sample_rate: u32) -> Self {
        Self {
            reader,
            backend,
            current_sample_rate: sample_rate,
            sample_rate_probe_counter: 0,
            buffer_rate: sample_rate,
        }
    }
}

fn read_samples<T: Copy>(buffer: &cat::AudioBuf) -> Option<&[T]> {
    let byte_count = buffer.data_bytes_size as usize;

    if byte_count == 0 || buffer.data.is_null() {
        return None;
    }

    let data = buffer.data as *const T;
    if !(data as usize).is_multiple_of(std::mem::align_of::<T>()) {
        return None;
    }

    let sample_count = byte_count / std::mem::size_of::<T>();
    if sample_count == 0 {
        return None;
    }

    Some(unsafe { std::slice::from_raw_parts(data, sample_count) })
}

fn process_samples_rt_safe<T>(ctx: &mut Ctx, buffer: &cat::AudioBuf, convert: impl FnMut(T) -> f32)
where
    T: Copy + ToSample<f32> + 'static,
{
    let Some(samples) = read_samples::<T>(buffer) else {
        return;
    };

    let stats = if ctx.channels == 1 {
        crate::rt_ring::convert_and_push_to_ringbuf(
            samples,
            &mut ctx.conversion_buffer,
            &mut ctx.producer,
            convert,
        )
    } else {
        mix_down(ctx, samples)
    };
    report_push(ctx, stats);
}

fn process_audio_data_rt_safe(ctx: &mut Ctx, data: &[f32]) {
    let stats = if ctx.channels == 1 {
        crate::rt_ring::push_f32_to_ringbuf(data, &mut ctx.producer)
    } else {
        mix_down(ctx, data)
    };
    report_push(ctx, stats);
}

fn mix_down<T: Copy + ToSample<f32>>(ctx: &mut Ctx, samples: &[T]) -> crate::rt_ring::PushStats {
    crate::rt_ring::push_interleaved_downmix_to_mono_ringbuf(
        samples,
        ctx.channels,
        &mut crate::channel_mix::ChannelMix::Average,
        &mut ctx.conversion_buffer,
        &mut ctx.producer,
    )
}

fn report_push(ctx: &mut Ctx, stats: crate::rt_ring::PushStats) {
    if stats.dropped > 0 {
        ctx.dropped_samples
            .fetch_add(stats.dropped, Ordering::Relaxed);
    }

    if stats.pushed > 0 && ctx.wake_pending.load(Ordering::Acquire) {
        ctx.wake_pending.store(false, Ordering::Release);
        ctx.waker.wake();
    }
}

impl Stream for SpeakerStream {
    type Item = f32;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<Option<Self::Item>> {
        let this = self.as_mut().get_mut();

        if !this.reader.has_buffered_samples() {
            const SAMPLE_RATE_PROBE_INTERVAL: u32 = 128;
            this.sample_rate_probe_counter = this.sample_rate_probe_counter.wrapping_add(1);
            if this
                .sample_rate_probe_counter
                .is_multiple_of(SAMPLE_RATE_PROBE_INTERVAL)
            {
                if let Backend::Tap { tap, .. } = &this.backend
                    && let Ok(asbd) = tap.asbd()
                {
                    let after = asbd.sample_rate as u32;
                    if this.current_sample_rate != after {
                        this.current_sample_rate = after;
                    }
                }
            }
        }

        let res = this.reader.poll_next_sample(cx);
        if res.did_pop_chunk {
            this.buffer_rate = this.current_sample_rate;
        }

        res.poll
    }
}

impl AsyncSource for SpeakerStream {
    fn as_stream(&mut self) -> impl Stream<Item = f32> + '_ {
        self
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate()
    }
}

#[pin_project::pinned_drop]
impl PinnedDrop for SpeakerStream {
    fn drop(self: std::pin::Pin<&mut Self>) {
        tracing::debug!("SpeakerStream dropping");
    }
}
