//! A Windows microphone opened through WASAPI directly, in shared mode and
//! in the endpoint's exact mix format, as Hex's fallback capture does (Hex
//! `src/audio/wasapi_capture.rs`, MIT). cpal's stream is the usual path; a
//! microphone that delivers only digital silence through it opens this way
//! next, and the other way round. Exclusive mode is never used: it would take
//! the microphone from the call app still holding it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::Stream;
use futures_util::task::AtomicWaker;
use ringbuf::{HeapCons, HeapProd, HeapRb, traits::Split};
use wasapi::{
    AudioCaptureClient, AudioClient, DeviceEnumerator, Direction, Handle, SampleType, StreamMode,
    WaveFormat, initialize_mta,
};

use crate::AsyncSource;
use crate::async_ring::RingbufAsyncReader;

const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// The polling fallback's buffer: one second, which drivers that refuse
/// event callbacks accept (Hex #988).
const POLLING_BUFFER_HNS: i64 = 10_000_000;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const EVENT_WAIT_MS: u32 = 100;
const READ_CHUNK_SIZE: usize = 256;
const BUFFER_SIZE: usize = READ_CHUNK_SIZE * 256;

struct Format {
    sample_rate: u32,
    channels: usize,
    sample_type: SampleType,
    bits_per_sample: u16,
    block_align: usize,
}

struct Opened {
    client: AudioClient,
    capture: AudioCaptureClient,
    format: Format,
    /// None when polling.
    event: Option<Handle>,
}

pub struct DirectMicStream {
    stop: Arc<AtomicBool>,
    _bluetooth: Option<Arc<anlg_audio_device::BluetoothInputActivation>>,
    sample_rate: u32,
    reader: RingbufAsyncReader<HeapCons<f32>>,
}

impl Drop for DirectMicStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Stream for DirectMicStream {
    type Item = f32;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.as_mut().get_mut().reader.poll_next_sample(cx).poll
    }
}

impl AsyncSource for DirectMicStream {
    fn as_stream(&mut self) -> impl Stream<Item = f32> + '_ {
        self
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

/// Opens the capture endpoint `id` (cpal's WASAPI device id), named `name`, and starts it.
pub(crate) fn open(
    id: String,
    name: String,
    bluetooth: Option<Arc<anlg_audio_device::BluetoothInputActivation>>,
) -> Result<DirectMicStream, crate::Error> {
    let (producer, consumer) = HeapRb::<f32>::new(BUFFER_SIZE).split();
    let waker = Arc::new(AtomicWaker::new());
    let wake_pending = Arc::new(AtomicBool::new(false));
    let alive = Arc::new(AtomicBool::new(true));
    let dropped = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);

    let thread_waker = waker.clone();
    let thread_pending = wake_pending.clone();
    let thread_alive = alive.clone();
    let thread_dropped = dropped.clone();
    let thread_stop = stop.clone();
    std::thread::Builder::new()
        .name("wasapi-mic-capture".into())
        .spawn(move || {
            // Balanced implicitly as the thread exits.
            let _ = initialize_mta();
            let opened = open_client(&id);
            let opened = match opened {
                Ok(opened) => {
                    let _ = ready_tx.send(Ok(opened.format.sample_rate));
                    opened
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            let pick = crate::input_channel::picked(&name, opened.format.channels);
            if let Err(error) = capture(
                &opened,
                pick,
                producer,
                &thread_waker,
                &thread_pending,
                &thread_dropped,
                &thread_stop,
            ) {
                tracing::error!(%error, "wasapi_mic_capture_failed");
            }
            let _ = opened.client.stop_stream();
            thread_alive.store(false, Ordering::Release);
            thread_waker.wake();
        })
        .map_err(|error| crate::Error::MicStreamInitializationFailed(error.to_string()))?;

    let sample_rate = match ready_rx.recv_timeout(OPEN_TIMEOUT) {
        Ok(Ok(rate)) => rate,
        Ok(Err(error)) => return Err(crate::Error::MicStreamInitializationFailed(error)),
        Err(_) => {
            // The thread is stuck in the driver; it stops once it returns.
            stop.store(true, Ordering::Release);
            return Err(crate::Error::MicStreamInitializationFailed(
                "the microphone did not open through WASAPI in time".into(),
            ));
        }
    };
    tracing::info!(sample_rate, "wasapi_mic_opened_directly");
    Ok(DirectMicStream {
        stop,
        _bluetooth: bluetooth,
        sample_rate,
        reader: RingbufAsyncReader::new(consumer, waker, wake_pending, vec![0.0; READ_CHUNK_SIZE])
            .with_alive(alive)
            .with_dropped_samples(dropped, "wasapi_mic_samples_dropped"),
    })
}

/// Event callbacks first, then polling with a long buffer, both in the mix
/// format as the endpoint reports it.
fn open_client(id: &str) -> Result<Opened, String> {
    let enumerator = DeviceEnumerator::new().map_err(|error| error.to_string())?;
    let device = enumerator
        .get_device(id)
        .map_err(|error| format!("could not find the microphone: {error}"))?;
    let mut last_error = String::new();
    for events in [true, false] {
        let mut client = device
            .get_iaudioclient()
            .map_err(|error| error.to_string())?;
        let mix = client
            .get_mixformat()
            .map_err(|error| format!("could not read the mix format: {error}"))?;
        let mode = if events {
            StreamMode::EventsShared {
                autoconvert: false,
                buffer_duration_hns: 0,
            }
        } else {
            StreamMode::PollingShared {
                autoconvert: false,
                buffer_duration_hns: POLLING_BUFFER_HNS,
            }
        };
        if let Err(error) = client.initialize_client(&mix, &Direction::Capture, &mode) {
            last_error = format!("could not open the microphone in its mix format: {error}");
            continue;
        }
        let event = if events {
            match client.set_get_eventhandle() {
                Ok(event) => Some(event),
                Err(error) => {
                    last_error = error.to_string();
                    continue;
                }
            }
        } else {
            None
        };
        let capture = client
            .get_audiocaptureclient()
            .map_err(|error| error.to_string())?;
        let format = format_of(&mix)?;
        client
            .start_stream()
            .map_err(|error| format!("could not start the microphone: {error}"))?;
        return Ok(Opened {
            client,
            capture,
            format,
            event,
        });
    }
    Err(last_error)
}

fn format_of(mix: &WaveFormat) -> Result<Format, String> {
    Ok(Format {
        sample_rate: mix.get_samplespersec(),
        channels: usize::from(mix.get_nchannels()).max(1),
        sample_type: mix
            .get_subformat()
            .map_err(|error| format!("unsupported mix format: {error}"))?,
        bits_per_sample: mix.get_bitspersample(),
        block_align: mix.get_blockalign() as usize,
    })
}

fn capture(
    opened: &Opened,
    pick: Option<usize>,
    mut producer: HeapProd<f32>,
    waker: &AtomicWaker,
    wake_pending: &AtomicBool,
    dropped: &AtomicUsize,
    stop: &AtomicBool,
) -> Result<(), String> {
    let mut bytes = VecDeque::new();
    let mut interleaved = Vec::new();
    let mut scratch = vec![0.0f32; crate::rt_ring::DEFAULT_SCRATCH_LEN];
    let mut mix = crate::channel_mix::ChannelMix::microphone(
        pick,
        opened.format.channels,
        opened.format.sample_rate,
    );
    while !stop.load(Ordering::Acquire) {
        match &opened.event {
            Some(event) => {
                if event.wait_for_event(EVENT_WAIT_MS).is_err() {
                    continue;
                }
            }
            None => std::thread::sleep(POLL_INTERVAL),
        }
        loop {
            match opened.capture.get_next_packet_size() {
                Ok(Some(frames)) if frames > 0 => {
                    opened
                        .capture
                        .read_from_device_to_deque(&mut bytes)
                        .map_err(|error| error.to_string())?;
                }
                Ok(_) => break,
                Err(error) => return Err(error.to_string()),
            }
        }
        if bytes.is_empty() {
            continue;
        }
        interleaved.clear();
        decode(bytes.make_contiguous(), &opened.format, &mut interleaved)?;
        bytes.clear();
        let stats = crate::rt_ring::push_interleaved_downmix_to_mono_ringbuf(
            &interleaved,
            opened.format.channels,
            &mut mix,
            &mut scratch,
            &mut producer,
        );
        if stats.dropped > 0 {
            dropped.fetch_add(stats.dropped, Ordering::Relaxed);
        }
        if stats.pushed > 0 && wake_pending.load(Ordering::Acquire) {
            wake_pending.store(false, Ordering::Release);
            waker.wake();
        }
    }
    Ok(())
}

/// Interleaved samples from the mix format's bytes, as floats.
fn decode(data: &[u8], format: &Format, out: &mut Vec<f32>) -> Result<(), String> {
    let width = format.block_align / format.channels;
    match (&format.sample_type, format.bits_per_sample, width) {
        (SampleType::Float, 32, 4) => out.extend(
            data.chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        ),
        (SampleType::Int, 16, 2) => out.extend(
            data.chunks_exact(2)
                .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0),
        ),
        (SampleType::Int, 24, 3) => out.extend(
            data.chunks_exact(3)
                .map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0),
        ),
        (SampleType::Int, _, 4) => out.extend(
            data.chunks_exact(4)
                .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0),
        ),
        (sample_type, bits, _) => {
            return Err(format!(
                "unsupported mix format: {sample_type:?} {bits}-bit"
            ));
        }
    }
    Ok(())
}
