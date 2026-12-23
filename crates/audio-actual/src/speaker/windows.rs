use anlg_audio_utils::{pcm_i16_to_f32, pcm_i32_to_f32};
use anyhow::{Context, Result};
use futures_util::Stream;
use futures_util::task::AtomicWaker;
use pin_project::pin_project;
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Observer, Producer, Split},
};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use tracing::error;
use wasapi::{
    AudioCaptureClient, AudioClient, Device, DeviceEnumerator, DeviceState, Direction, Handle,
    SampleType, SessionState, StreamMode, WaveFormat, initialize_mta,
};

use crate::async_ring::RingbufAsyncReader;
use crate::rt_ring::{PushStats, push_f32le_bytes_first_channel_to_ringbuf};

use super::{
    BUFFER_SIZE, CHUNK_SIZE, SpeakerConfig, SpeakerSource, SpeakerSourceKind, SpeakerSourceOption,
};

const DEFAULT_SAMPLE_RATE: u32 = 44_100;
const ENDPOINT_POLL_INTERVAL: Duration = Duration::from_secs(2);
// A meeting app can start rendering to a non-default endpoint after capture began. Requiring two
// consecutive polls keeps a one-off system sound from bouncing the stream.
const ENDPOINT_SWITCH_CONFIRMATIONS: u8 = 2;

pub struct SpeakerInput {
    source: SpeakerSource,
}

impl SpeakerInput {
    pub fn new(config: SpeakerConfig) -> Result<Self> {
        Ok(Self {
            source: config.source,
        })
    }

    pub fn source_identity(source: &SpeakerSource) -> Option<String> {
        match source {
            SpeakerSource::System => None,
            SpeakerSource::Device(id) => {
                let _ = initialize_mta();
                let enumerator = DeviceEnumerator::new().ok()?;
                active_device(&enumerator, id).map(|_| id.clone())
            }
            SpeakerSource::App(name) => find_app_root_pid(name).map(|pid| pid.to_string()),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        DEFAULT_SAMPLE_RATE
    }

    /// Output devices, then the apps playing sound now. Recording one app
    /// uses process loopback (Windows 10 2004 or later), which also hears
    /// the processes it started, as browsers and Electron apps play from a
    /// child process.
    pub fn list_sources() -> Vec<SpeakerSourceOption> {
        let _ = initialize_mta();
        let Ok(enumerator) = DeviceEnumerator::new() else {
            return Vec::new();
        };
        let Ok(collection) = enumerator.get_device_collection(&Direction::Render) else {
            return Vec::new();
        };
        let devices: Vec<Device> = collection
            .into_iter()
            .filter_map(|device| device.ok())
            .collect();
        let mut options: Vec<SpeakerSourceOption> = devices
            .iter()
            .filter_map(|device| {
                Some(SpeakerSourceOption {
                    kind: SpeakerSourceKind::Device,
                    id: device.get_id().ok()?,
                    name: device.get_friendlyname().ok()?,
                })
            })
            .collect();
        let system = process_names();
        let own = std::process::id();
        for device in &devices {
            for pid in render_session_pids(device) {
                if pid == own {
                    continue;
                }
                let Some(name) = system.get(&pid) else {
                    continue;
                };
                if !options.iter().any(|known| {
                    known.kind == SpeakerSourceKind::App && known.id.eq_ignore_ascii_case(name)
                }) {
                    options.push(SpeakerSourceOption {
                        kind: SpeakerSourceKind::App,
                        id: name.clone(),
                        name: name.clone(),
                    });
                }
            }
        }
        options
    }

    pub fn stream(self) -> Result<SpeakerStream> {
        let rb = HeapRb::<f32>::new(BUFFER_SIZE);
        let (producer, consumer) = rb.split();

        let waker = Arc::new(AtomicWaker::new());
        let wake_pending = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let running = Arc::new(AtomicBool::new(true));
        let current_sample_rate = Arc::new(AtomicU32::new(DEFAULT_SAMPLE_RATE));
        let dropped_samples = Arc::new(AtomicUsize::new(0));
        let (init_tx, init_rx) = std::sync::mpsc::channel();

        let capture_thread = {
            let waker = waker.clone();
            let wake_pending = wake_pending.clone();
            let alive = alive.clone();
            let running = running.clone();
            let current_sample_rate = current_sample_rate.clone();
            let dropped_samples = dropped_samples.clone();

            let source = self.source;
            thread::spawn(move || {
                let result = capture_audio_loop(
                    source,
                    producer,
                    waker.clone(),
                    wake_pending.clone(),
                    alive.clone(),
                    running,
                    current_sample_rate,
                    dropped_samples,
                    init_tx,
                );

                if let Err(err) = result {
                    error!("Audio capture loop failed: {}", err);
                }

                alive.store(false, Ordering::Release);
                waker.wake();
            })
        };

        match init_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                running.store(false, Ordering::Release);
                let _ = capture_thread.join();
                return Err(err);
            }
            Err(_) => {
                running.store(false, Ordering::Release);
                let _ = capture_thread.join();
                anyhow::bail!("Timed out initializing WASAPI loopback stream");
            }
        }

        Ok(SpeakerStream {
            reader: RingbufAsyncReader::new(consumer, waker, wake_pending, vec![0.0; CHUNK_SIZE])
                .with_alive(alive)
                .with_dropped_samples(dropped_samples, "samples_dropped"),
            current_sample_rate,
            running,
            capture_thread: Some(capture_thread),
        })
    }
}

#[pin_project(PinnedDrop)]
pub struct SpeakerStream {
    reader: RingbufAsyncReader<HeapCons<f32>>,
    current_sample_rate: Arc<AtomicU32>,
    running: Arc<AtomicBool>,
    capture_thread: Option<thread::JoinHandle<()>>,
}

impl SpeakerStream {
    pub fn sample_rate(&self) -> u32 {
        self.current_sample_rate.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy)]
struct WasapiCaptureFormat {
    sample_rate: u32,
    channels: usize,
    sample_type: SampleType,
    bits_per_sample: u16,
}

struct LoopbackCapture {
    audio_client: AudioClient,
    event: Handle,
    capture_client: AudioCaptureClient,
    format: WasapiCaptureFormat,
    device_id: String,
    device_name: Option<String>,
}

// Tracks which render endpoint `open_render_device` would pick and reports a switch once the pick
// has stayed away from the captured endpoint for `ENDPOINT_SWITCH_CONFIRMATIONS` polls.
struct EndpointFollower {
    current: String,
    pending: Option<(String, u8)>,
}

impl EndpointFollower {
    fn new(current: String) -> Self {
        Self {
            current,
            pending: None,
        }
    }

    fn observe(&mut self, observed: String) -> Option<String> {
        if observed == self.current {
            self.pending = None;
            return None;
        }

        let count = match &self.pending {
            Some((id, count)) if *id == observed => count.saturating_add(1),
            _ => 1,
        };

        if count >= ENDPOINT_SWITCH_CONFIRMATIONS {
            self.pending = None;
            Some(observed)
        } else {
            self.pending = Some((observed, count));
            None
        }
    }

    fn reset(&mut self) {
        self.pending = None;
    }
}

fn capture_audio_loop(
    source: SpeakerSource,
    mut producer: HeapProd<f32>,
    waker: Arc<AtomicWaker>,
    wake_pending: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    current_sample_rate: Arc<AtomicU32>,
    dropped_samples: Arc<AtomicUsize>,
    init_tx: std::sync::mpsc::Sender<Result<()>>,
) -> Result<()> {
    let setup_result = (|| -> Result<_> {
        initialize_mta()
            .ok()
            .context("Failed to initialize WASAPI COM apartment")?;

        let enumerator =
            DeviceEnumerator::new().context("Failed to create WASAPI device enumerator")?;
        // One app's sound when Settings pick it and it is running; else the
        // output device, as before.
        if let SpeakerSource::App(name) = &source {
            match find_app_root_pid(name) {
                Some(pid) => match open_process_loopback_capture(pid, name) {
                    Ok(capture) => return Ok((enumerator, capture, true)),
                    Err(err) => tracing::warn!(
                        error = %err,
                        app = %name,
                        "wasapi_process_loopback_failed_recording_the_device"
                    ),
                },
                None => tracing::warn!(app = %name, "wasapi_process_loopback_app_not_running"),
            }
        }
        let device = open_render_device(&enumerator, &source)?;
        let capture = open_loopback_capture(device)?;

        Ok((enumerator, capture, false))
    })();

    let (enumerator, mut capture, one_app) = match setup_result {
        Ok(values) => values,
        Err(err) => {
            let _ = init_tx.send(Err(anyhow::anyhow!(err.to_string())));
            return Err(err);
        }
    };

    // Every endpoint is opened at DEFAULT_SAMPLE_RATE with WASAPI autoconvert, so the published
    // rate never changes across endpoint switches.
    current_sample_rate.store(capture.format.sample_rate, Ordering::Release);
    tracing::info!(
        anarlog.audio.sample_rate_hz = capture.format.sample_rate,
        device = ?capture.device_name,
        "wasapi_loopback_initialized"
    );
    let _ = init_tx.send(Ok(()));

    let mut follower = EndpointFollower::new(capture.device_id.clone());
    let mut next_endpoint_poll = Instant::now() + ENDPOINT_POLL_INTERVAL;
    let mut temp_queue = VecDeque::new();
    let mut scratch = vec![0.0f32; crate::rt_ring::DEFAULT_SCRATCH_LEN];

    while running.load(Ordering::Acquire) {
        // One app's sound follows the app wherever it plays, not an endpoint.
        if !one_app && Instant::now() >= next_endpoint_poll {
            next_endpoint_poll = Instant::now() + ENDPOINT_POLL_INTERVAL;
            if let Some(device) = poll_render_endpoint_switch(&enumerator, &source, &mut follower) {
                match open_loopback_capture(device) {
                    Ok(next) => {
                        let _ = capture.audio_client.stop_stream();
                        capture = next;
                        follower = EndpointFollower::new(capture.device_id.clone());
                        tracing::info!(
                            anarlog.audio.sample_rate_hz = capture.format.sample_rate,
                            device = ?capture.device_name,
                            "wasapi_loopback_endpoint_switched"
                        );
                    }
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "wasapi_loopback_endpoint_switch_failed_keeping_current"
                        );
                    }
                }
            }
        }

        if capture.event.wait_for_event(250).is_err() {
            continue;
        }

        temp_queue.clear();
        drain_packets(&capture.capture_client, &mut temp_queue);

        if temp_queue.is_empty() {
            continue;
        }

        let stats = push_wasapi_bytes(
            temp_queue.make_contiguous(),
            capture.format,
            &mut scratch,
            &mut producer,
        )?;
        if stats.dropped > 0 {
            dropped_samples.fetch_add(stats.dropped, Ordering::Relaxed);
        }

        if stats.pushed > 0 && wake_pending.load(Ordering::Acquire) {
            wake_pending.store(false, Ordering::Release);
            waker.wake();
        }
    }

    alive.store(false, Ordering::Release);
    waker.wake();
    let _ = capture.audio_client.stop_stream();

    Ok(())
}

fn poll_render_endpoint_switch(
    enumerator: &DeviceEnumerator,
    source: &SpeakerSource,
    follower: &mut EndpointFollower,
) -> Option<Device> {
    let device = match open_render_device(enumerator, source) {
        Ok(device) => device,
        Err(_) => {
            follower.reset();
            return None;
        }
    };
    let device_id = match device.get_id() {
        Ok(device_id) => device_id,
        Err(_) => {
            follower.reset();
            return None;
        }
    };
    follower.observe(device_id).map(|_| device)
}

fn open_loopback_capture(device: Device) -> Result<LoopbackCapture> {
    let device_id = device
        .get_id()
        .context("Failed to get WASAPI render device id")?;
    let device_name = device.get_friendlyname().ok();
    let (mut audio_client, accepted_format, buffer_duration_hns) =
        open_endpoint_loopback_client(&device)?;

    let format = WasapiCaptureFormat {
        sample_rate: accepted_format.get_samplespersec(),
        channels: accepted_format.get_nchannels() as usize,
        sample_type: accepted_format
            .get_subformat()
            .context("Unsupported WASAPI sample type")?,
        bits_per_sample: accepted_format.get_bitspersample(),
    };
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns,
    };

    audio_client
        .initialize_client(&accepted_format, &Direction::Capture, &mode)
        .context("Failed to initialize WASAPI loopback client")?;
    if format.sample_rate != DEFAULT_SAMPLE_RATE {
        return Err(anyhow::anyhow!(
            "WASAPI loopback did not accept {DEFAULT_SAMPLE_RATE} Hz (got {})",
            format.sample_rate
        ));
    }

    let event = audio_client
        .set_get_eventhandle()
        .context("Failed to create WASAPI event handle")?;
    let capture_client = audio_client
        .get_audiocaptureclient()
        .context("Failed to get WASAPI capture client")?;

    audio_client
        .start_stream()
        .context("Failed to start WASAPI loopback stream")?;

    Ok(LoopbackCapture {
        audio_client,
        event,
        capture_client,
        format,
        device_id,
        device_name,
    })
}

/// Process ids with an audio session on `device`, playing or not.
fn render_session_pids(device: &Device) -> Vec<u32> {
    let Ok(manager) = device.get_iaudiosessionmanager() else {
        return Vec::new();
    };
    let Ok(sessions) = manager.get_audiosessionenumerator() else {
        return Vec::new();
    };
    let Ok(count) = sessions.get_count() else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|index| sessions.get_session(index).ok())
        .filter(|session| !matches!(session.get_state(), Ok(SessionState::Expired)))
        .filter_map(|session| session.get_process_id().ok())
        .filter(|pid| *pid != 0)
        .collect()
}

/// Every process's executable stem (`Zoom` for `Zoom.exe`), by id.
fn process_names() -> std::collections::HashMap<u32, String> {
    let mut system = sysinfo::System::new();
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    system
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            let name = process.name().to_string_lossy();
            let stem = name.strip_suffix(".exe").unwrap_or(&name).to_string();
            (!stem.is_empty()).then_some((pid.as_u32(), stem))
        })
        .collect()
}

/// The top process of the app named `name`: one whose parent is not the
/// same app, so its whole tree is heard.
fn find_app_root_pid(name: &str) -> Option<u32> {
    let mut system = sysinfo::System::new();
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let stem = |process: &sysinfo::Process| {
        let name = process.name().to_string_lossy().to_string();
        name.strip_suffix(".exe").unwrap_or(&name).to_string()
    };
    let matching: Vec<(&sysinfo::Pid, &sysinfo::Process)> = system
        .processes()
        .iter()
        .filter(|(_, process)| stem(process).eq_ignore_ascii_case(name))
        .collect();
    matching
        .iter()
        .find(|(_, process)| {
            process
                .parent()
                .and_then(|parent| system.process(parent))
                .is_none_or(|parent| !stem(parent).eq_ignore_ascii_case(name))
        })
        .or_else(|| matching.first())
        .map(|(pid, _)| pid.as_u32())
}

fn open_process_loopback_capture(pid: u32, name: &str) -> Result<LoopbackCapture> {
    let mut audio_client = AudioClient::new_application_loopback_client(pid, true)
        .context("Failed to open WASAPI process loopback")?;
    // Process loopback has no mix format; it converts to the one asked for.
    let format = WaveFormat::new(
        32,
        32,
        &SampleType::Float,
        DEFAULT_SAMPLE_RATE as usize,
        2,
        None,
    );
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 200_000,
    };
    audio_client
        .initialize_client(&format, &Direction::Capture, &mode)
        .context("Failed to initialize WASAPI process loopback")?;
    let event = audio_client
        .set_get_eventhandle()
        .context("Failed to create WASAPI event handle")?;
    let capture_client = audio_client
        .get_audiocaptureclient()
        .context("Failed to get WASAPI capture client")?;
    audio_client
        .start_stream()
        .context("Failed to start WASAPI process loopback")?;
    Ok(LoopbackCapture {
        audio_client,
        event,
        capture_client,
        format: WasapiCaptureFormat {
            sample_rate: DEFAULT_SAMPLE_RATE,
            channels: 2,
            sample_type: SampleType::Float,
            bits_per_sample: 32,
        },
        device_id: format!("process:{pid}"),
        device_name: Some(name.to_string()),
    })
}

fn open_endpoint_loopback_client(device: &Device) -> Result<(AudioClient, WaveFormat, i64)> {
    let audio_client = device
        .get_iaudioclient()
        .context("Failed to get IAudioClient")?;

    let mix_format = audio_client
        .get_mixformat()
        .context("Failed to get WASAPI mix format")?;
    let desired_format = WaveFormat::new(
        32,
        32,
        &SampleType::Float,
        DEFAULT_SAMPLE_RATE as usize,
        mix_format.get_nchannels() as usize,
        Some(mix_format.get_dwchannelmask()),
    );

    let (_default_period, min_period) = audio_client
        .get_device_period()
        .context("Failed to get WASAPI device period")?;

    Ok((audio_client, desired_format, min_period))
}

fn drain_packets(capture_client: &wasapi::AudioCaptureClient, queue: &mut VecDeque<u8>) {
    loop {
        match capture_client.get_next_packet_size() {
            Ok(Some(frames)) if frames > 0 => {
                if let Err(err) = capture_client.read_from_device_to_deque(queue) {
                    error!("Failed to read audio data: {}", err);
                    return;
                }
            }
            Ok(_) => return,
            Err(err) => {
                error!("Failed to query WASAPI packet size: {}", err);
                return;
            }
        }
    }
}

/// The endpoint `id`, while it is connected: Windows still finds unplugged ones by id.
fn active_device(enumerator: &DeviceEnumerator, id: &str) -> Option<Device> {
    enumerator
        .get_device(id)
        .ok()
        .filter(|device| matches!(device.get_state(), Ok(DeviceState::Active)))
}

fn open_render_device(enumerator: &DeviceEnumerator, source: &SpeakerSource) -> Result<Device> {
    // A chosen device that is unplugged falls back to following the meeting, so the call still
    // records.
    if let SpeakerSource::Device(id) = source
        && let Some(device) = active_device(enumerator, id)
    {
        return Ok(device);
    }

    let default = enumerator
        .get_default_device(&Direction::Render)
        .context("Failed to get default render device")?;

    Ok(render_device_in_use(enumerator, &default).unwrap_or(default))
}

// Meeting apps often play through an endpoint that is not the system default. When another process
// is actively rendering somewhere, follow it; the default wins ties so unrelated playback on a
// secondary device does not pull us away from a meeting on the default one.
fn render_device_in_use(enumerator: &DeviceEnumerator, default: &Device) -> Option<Device> {
    if has_foreign_active_session(default) {
        return None;
    }

    let collection = enumerator.get_device_collection(&Direction::Render).ok()?;
    collection
        .into_iter()
        .filter_map(|device| device.ok())
        .find(has_foreign_active_session)
}

fn has_foreign_active_session(device: &Device) -> bool {
    let self_pid = std::process::id();
    let Ok(manager) = device.get_iaudiosessionmanager() else {
        return false;
    };
    let Ok(sessions) = manager.get_audiosessionenumerator() else {
        return false;
    };
    let Ok(count) = sessions.get_count() else {
        return false;
    };

    (0..count).any(|index| {
        sessions.get_session(index).ok().is_some_and(|session| {
            session.get_state().ok() == Some(SessionState::Active)
                && session
                    .get_process_id()
                    .ok()
                    .is_some_and(|pid| pid != 0 && pid != self_pid)
        })
    })
}

fn push_wasapi_bytes(
    data: &[u8],
    format: WasapiCaptureFormat,
    scratch: &mut [f32],
    producer: &mut HeapProd<f32>,
) -> Result<PushStats> {
    match (format.sample_type, format.bits_per_sample) {
        (SampleType::Float, 32) => Ok(push_f32le_bytes_first_channel_to_ringbuf(
            data,
            format.channels,
            scratch,
            producer,
        )),
        (SampleType::Int, 16) => Ok(push_pcm_bytes_first_channel_to_ringbuf(
            data,
            format.channels,
            2,
            scratch,
            producer,
            |bytes| pcm_i16_to_f32(i16::from_le_bytes([bytes[0], bytes[1]])),
        )),
        (SampleType::Int, 32) => Ok(push_pcm_bytes_first_channel_to_ringbuf(
            data,
            format.channels,
            4,
            scratch,
            producer,
            |bytes| pcm_i32_to_f32(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        )),
        (sample_type, bits_per_sample) => anyhow::bail!(
            "Unsupported WASAPI capture format: {:?} {}-bit",
            sample_type,
            bits_per_sample
        ),
    }
}

fn push_pcm_bytes_first_channel_to_ringbuf(
    data: &[u8],
    channels: usize,
    sample_bytes: usize,
    scratch: &mut [f32],
    producer: &mut HeapProd<f32>,
    mut convert: impl FnMut(&[u8]) -> f32,
) -> PushStats {
    if scratch.is_empty() || channels == 0 || sample_bytes == 0 {
        return PushStats::default();
    }

    let frame_size = channels.saturating_mul(sample_bytes);
    if frame_size == 0 {
        return PushStats::default();
    }

    let frame_count = data.len() / frame_size;
    if frame_count == 0 {
        return PushStats::default();
    }

    let mut offset = 0usize;
    let mut pushed_total = 0usize;
    let mut dropped_total = 0usize;

    while offset < frame_count {
        let count = (frame_count - offset).min(scratch.len());

        let vacant = producer.vacant_len();
        if vacant == 0 {
            dropped_total += frame_count - offset;
            break;
        }

        let convert_count = count.min(vacant);

        for i in 0..convert_count {
            let byte_offset = (offset + i) * frame_size;
            scratch[i] = convert(&data[byte_offset..byte_offset + sample_bytes]);
        }

        let pushed = producer.push_slice(&scratch[..convert_count]);
        pushed_total += pushed;
        dropped_total += count - pushed;

        offset += count;
    }

    PushStats {
        pushed: pushed_total,
        dropped: dropped_total,
    }
}

impl Stream for SpeakerStream {
    type Item = Vec<f32>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.reader.poll_next_chunk(cx).poll
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_follower_switches_after_consecutive_confirmations() {
        let mut follower = EndpointFollower::new("speakers".into());
        assert_eq!(follower.observe("headset".into()), None);
        assert_eq!(
            follower.observe("headset".into()),
            Some("headset".to_string())
        );
    }

    #[test]
    fn endpoint_follower_resets_on_one_off_change() {
        let mut follower = EndpointFollower::new("speakers".into());
        assert_eq!(follower.observe("headset".into()), None);
        assert_eq!(follower.observe("speakers".into()), None);
        assert_eq!(follower.observe("headset".into()), None);
        assert_eq!(
            follower.observe("headset".into()),
            Some("headset".to_string())
        );
    }

    #[test]
    fn endpoint_follower_restarts_count_when_candidate_changes() {
        let mut follower = EndpointFollower::new("speakers".into());
        assert_eq!(follower.observe("headset".into()), None);
        assert_eq!(follower.observe("monitor".into()), None);
        assert_eq!(
            follower.observe("monitor".into()),
            Some("monitor".to_string())
        );
    }

    #[test]
    fn endpoint_follower_reset_clears_partial_confirmation() {
        let mut follower = EndpointFollower::new("speakers".into());
        assert_eq!(follower.observe("headset".into()), None);
        follower.reset();
        assert_eq!(follower.observe("headset".into()), None);
        assert_eq!(
            follower.observe("headset".into()),
            Some("headset".to_string())
        );
    }
}

#[pin_project::pinned_drop]
impl PinnedDrop for SpeakerStream {
    fn drop(self: std::pin::Pin<&mut Self>) {
        let this = self.project();
        this.running.store(false, Ordering::Release);

        if let Some(thread) = this.capture_thread.take()
            && let Err(err) = thread.join()
        {
            error!("Failed to join capture thread: {:?}", err);
        }
    }
}
