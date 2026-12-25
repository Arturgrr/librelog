use cpal::{
    SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use dasp::sample::ToSample;
use futures_util::Stream;
use futures_util::task::AtomicWaker;
use ringbuf::{HeapCons, HeapProd, HeapRb, traits::Split};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::AsyncSource;
use crate::async_ring::RingbufAsyncReader;

fn is_tap_device(name: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        name.contains(crate::TAP_DEVICE_NAME)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = name;
        false
    }
}

pub(crate) fn is_unusable_input_device(name: &str) -> bool {
    is_unusable_input_device_with_id(None, name)
}

/// Like `is_unusable_input_device`, but also rejects the ALSA `null` pcm by its stable device id
/// (`cpal::Device::id()`) when the caller has one. `null` accepts writes and produces silence
/// with no real clock, so a capture stream opened on it free-spins the audio callback instead of
/// blocking on hardware timing (see `new_locked`). The id check is the primary signal; the
/// description check below is a defensive fallback for callers that only have a name, such as a
/// device_name string loaded from settings.
pub(crate) fn is_unusable_input_device_with_id(id: Option<&str>, name: &str) -> bool {
    // The filtered microphone for call apps is fed from the real one.
    if is_tap_device(name) || name.starts_with(anlg_audio::voice_filter::VIRTUAL_MICROPHONE_NAME) {
        return true;
    }

    if id.is_some_and(|id| id.eq_ignore_ascii_case("null")) {
        return true;
    }

    let lower = name.to_ascii_lowercase();
    lower.contains(".monitor")
        || lower.contains("monitor of ")
        || lower.starts_with("discard all samples")
}

fn rank_input_devices(
    preferred: Option<&str>,
    default_name: Option<&str>,
    names: &[String],
) -> Vec<String> {
    let mut ordered = Vec::new();
    let mut push = |name: &str| {
        if name.is_empty() || is_unusable_input_device(name) {
            return;
        }
        if ordered.iter().any(|existing| existing == name) {
            return;
        }
        ordered.push(name.to_string());
    };

    if let Some(name) = preferred {
        push(name);
    }
    if let Some(name) = default_name {
        push(name);
    }
    for name in names {
        push(name);
    }
    ordered
}

/// Finds the index in `listed_names` that a ranked candidate should open.
///
/// Candidates are normally matched by description (`name`). The default device is a special
/// case on ALSA: `host.default_input_device()` returns a synthetic device whose description
/// (e.g. "Default Audio Device") never matches the real ALSA hint description carried by its
/// entry in the listed devices, so a plain name match misses it even though `rank_input_devices`
/// ranked it correctly. When `is_default` is set, fall back to matching by stable device id
/// (`cpal::Device::id()`) against `listed_ids` — on ALSA the "default" pcm id also shows up as
/// its own listed hint, with the real description, whenever the system defines one.
fn resolve_ranked_candidate(
    name: &str,
    is_default: bool,
    default_id: Option<&str>,
    listed_names: &[String],
    listed_ids: &[Option<String>],
) -> Option<usize> {
    listed_names
        .iter()
        .position(|listed_name| listed_name == name)
        .or_else(|| {
            if !is_default {
                return None;
            }
            let id = default_id?;
            listed_ids
                .iter()
                .position(|listed_id| listed_id.as_deref() == Some(id))
        })
}

fn with_cpal_host_lock<T>(f: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "linux")]
    {
        use std::cell::Cell;

        thread_local! {
            static LOCK_HELD: Cell<bool> = const { Cell::new(false) };
        }

        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

        LOCK_HELD.with(|held| {
            if held.get() {
                return f();
            }

            let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            struct Reset<'a>(&'a Cell<bool>);
            impl Drop for Reset<'_> {
                fn drop(&mut self) {
                    self.0.set(false);
                }
            }

            held.set(true);
            let _reset = Reset(held);
            f()
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        f()
    }
}

fn drop_quietly<T>(value: T) {
    if std::thread::panicking() {
        std::mem::forget(value);
        return;
    }

    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(value))).is_err() {
        tracing::error!("audio_backend_drop_panicked");
    }
}

fn take_first_matching<T>(
    items: impl IntoIterator<Item = T>,
    mut matches: impl FnMut(&T) -> bool,
    mut drop_unused: impl FnMut(T),
) -> Option<T> {
    let mut found = None;
    for item in items {
        if found.is_none() && matches(&item) {
            found = Some(item);
        } else {
            drop_unused(item);
        }
    }
    found
}

fn take_named_device(
    devices: impl IntoIterator<Item = cpal::Device>,
    name: &str,
    get_device_name: impl Fn(&cpal::Device) -> String,
) -> Option<cpal::Device> {
    take_first_matching(
        devices,
        |device| get_device_name(device) == name,
        drop_quietly,
    )
}

fn drop_quietly_pair<A, B>(first: Option<A>, second: Option<B>) {
    with_cpal_host_lock(|| {
        if let Some(first) = first {
            drop_quietly(first);
        }
        if let Some(second) = second {
            drop_quietly(second);
        }
    });
}

struct CpalHandles {
    host: Option<cpal::Host>,
    device: Option<cpal::Device>,
}

impl CpalHandles {
    fn new(host: cpal::Host, device: cpal::Device) -> Self {
        Self {
            host: Some(host),
            device: Some(device),
        }
    }

    fn device(&self) -> &cpal::Device {
        self.device.as_ref().expect("mic device already dropped")
    }
}

impl Drop for CpalHandles {
    fn drop(&mut self) {
        drop_quietly_pair(self.device.take(), self.host.take());
    }
}

static MIC_STARTING: AtomicBool = AtomicBool::new(false);
static RENEGOTIATE: AtomicBool = AtomicBool::new(false);
static SILENT_STREAMS: AtomicU32 = AtomicU32::new(0);
/// Windows: the microphone opens through WASAPI directly instead of cpal.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
static DIRECT: AtomicBool = AtomicBool::new(false);

/// A stream delivered only digital silence, so the next microphone opened on
/// its own recovers first ([`MicInput::recover_from_silence`]).
pub(crate) fn silent_stream() {
    if recovers_after(SILENT_STREAMS.fetch_add(1, Ordering::AcqRel)) {
        RENEGOTIATE.store(true, Ordering::Release);
    }
}

/// Whether a silent stream after `earlier` silent ones in a row recovers.
/// On macOS only the first does: renegotiating moves the clock of a device
/// other apps may be using. On Windows each one switches the capture path,
/// which disturbs no other app, so the two paths take turns until one hears.
pub(crate) fn recovers_after(earlier: u32) -> bool {
    earlier == 0 || cfg!(target_os = "windows")
}

/// Windows: whether the microphone opens through WASAPI directly.
#[cfg(target_os = "windows")]
pub(crate) fn opens_directly() -> bool {
    DIRECT.load(Ordering::Acquire)
}

/// A stream delivered sound, so a later silent one renegotiates again.
pub(crate) fn heard_stream() {
    SILENT_STREAMS.store(0, Ordering::Release);
}

pub(crate) fn take_renegotiation() -> bool {
    RENEGOTIATE.swap(false, Ordering::AcqRel)
}

/// A sample rate the device lists other than `current`, from its formats'
/// `(min, max)` rates: 44.1 kHz before 48 kHz for a 48 kHz device and the
/// reverse otherwise, then the bounds of the formats it lists.
fn other_sample_rate(current: u32, ranges: &[(u32, u32)]) -> Option<u32> {
    let listed = |rate: u32| ranges.iter().any(|(min, max)| *min <= rate && rate <= *max);
    let preferred = [
        if current == 48_000 { 44_100 } else { 48_000 },
        44_100,
        48_000,
    ];
    preferred
        .into_iter()
        .chain(ranges.iter().flat_map(|(min, max)| [*min, *max]))
        .find(|rate| *rate != current && listed(*rate))
}

pub(crate) fn startup_pending() -> bool {
    MIC_STARTING.load(Ordering::Acquire)
}

struct StartupPermit;

impl StartupPermit {
    /// Waits up to `wait` for another stream's startup to finish. A startup
    /// stuck in the driver keeps the permit, so the wait is bounded.
    fn acquire_within(wait: std::time::Duration) -> Result<Self, crate::Error> {
        let deadline = std::time::Instant::now() + wait;
        loop {
            if MIC_STARTING
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Ok(Self);
            }
            if std::time::Instant::now() >= deadline {
                return Err(crate::Error::MicStreamInitializationFailed(
                    "previous microphone startup is still pending".into(),
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

impl Drop for StartupPermit {
    fn drop(&mut self) {
        MIC_STARTING.store(false, Ordering::Release);
    }
}

struct CaptureDevice<D, A> {
    handles: D,
    bluetooth: Option<A>,
}

impl<D, A> CaptureDevice<D, A> {
    fn new(
        handles: D,
        opened_name: &str,
        default_name: Option<&str>,
        bluetooth: Option<(Option<String>, A)>,
    ) -> Self {
        let bluetooth = bluetooth.and_then(|(prepared_name, activation)| {
            // An unresolved handoff selects the live default. Keep its activation until
            // capture ends, otherwise teardown can restore and silence that input.
            (prepared_name.as_deref().or(default_name) == Some(opened_name)).then_some(activation)
        });
        Self { handles, bluetooth }
    }
}

pub struct MicInput {
    capture: CaptureDevice<CpalHandles, Arc<anlg_audio_device::BluetoothInputActivation>>,
    config: cpal::SupportedStreamConfig,
}

const MIC_READ_CHUNK_SIZE: usize = 256;
const MIC_BUFFER_SIZE: usize = MIC_READ_CHUNK_SIZE * 256;

fn default_stream_config_error_type(error: &cpal::DefaultStreamConfigError) -> &'static str {
    match error {
        cpal::DefaultStreamConfigError::DeviceNotAvailable => "device_not_available",
        cpal::DefaultStreamConfigError::StreamTypeNotSupported => "stream_type_not_supported",
        cpal::DefaultStreamConfigError::BackendSpecific { .. } => "backend_specific",
    }
}

fn build_stream_error_type(error: &cpal::BuildStreamError) -> &'static str {
    match error {
        cpal::BuildStreamError::DeviceNotAvailable => "device_not_available",
        cpal::BuildStreamError::StreamConfigNotSupported => "stream_config_not_supported",
        cpal::BuildStreamError::InvalidArgument => "invalid_argument",
        cpal::BuildStreamError::StreamIdOverflow => "stream_id_overflow",
        cpal::BuildStreamError::BackendSpecific { .. } => "backend_specific",
    }
}

impl MicInput {
    pub fn device_name(&self) -> String {
        self.capture
            .handles
            .device()
            .description()
            .map(|d| d.name().to_string())
            .unwrap_or("Unknown Microphone".to_string())
    }

    pub fn list_devices() -> Vec<String> {
        with_cpal_host_lock(|| {
            let host = cpal::default_host();
            let names = host
                .input_devices()
                .map_err(|err| {
                    tracing::error!(error = %err, "mic_list_devices_failed");
                    err
                })
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|d| {
                    let id = d.id().ok().map(|id| id.1);
                    let name = d
                        .description()
                        .map(|desc| desc.name().to_string())
                        .unwrap_or("Unknown Microphone".to_string());
                    let keep = !is_unusable_input_device_with_id(id.as_deref(), &name);
                    drop_quietly(d);
                    keep.then_some(name)
                })
                .collect();
            drop_quietly(host);
            names
        })
    }

    pub fn default_device_name() -> String {
        with_cpal_host_lock(|| {
            let host = cpal::default_host();
            let name = host
                .default_input_device()
                .and_then(|device| {
                    let id = device.id().ok().map(|id| id.1);
                    let name = device
                        .description()
                        .map(|d| d.name().to_string())
                        .unwrap_or_default();
                    drop_quietly(device);
                    (!name.is_empty() && !is_unusable_input_device_with_id(id.as_deref(), &name))
                        .then_some(name)
                })
                .unwrap_or_else(|| "Unknown Microphone".to_string());
            drop_quietly(host);
            name
        })
    }

    pub fn new(device_name: Option<String>) -> Result<Self, crate::Error> {
        Self::new_excluding(device_name, &[])
    }

    pub(crate) fn new_excluding(
        device_name: Option<String>,
        excluded: &[String],
    ) -> Result<Self, crate::Error> {
        with_cpal_host_lock(|| Self::new_locked(device_name, excluded))
    }

    fn new_locked(device_name: Option<String>, excluded: &[String]) -> Result<Self, crate::Error> {
        let bluetooth = device_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(anlg_audio_device::default_input_device_name)
            .and_then(|name| anlg_audio_device::prepare_bluetooth_input_for_capture(&name))
            .map(Arc::new);
        let preferred = match bluetooth.as_ref() {
            Some(activation) => activation.name.clone(),
            None => device_name,
        };

        let host = cpal::default_host();

        let get_device_name = |d: &cpal::Device| {
            d.description()
                .map(|desc| desc.name().to_string())
                .unwrap_or_default()
        };
        let get_device_id = |d: &cpal::Device| d.id().ok().map(|id| id.1);

        let listed: Vec<cpal::Device> = host
            .input_devices()
            .map(|devices| devices.collect())
            .unwrap_or_else(|_| Vec::new());
        let listed_names: Vec<String> = listed.iter().map(get_device_name).collect();
        let listed_ids: Vec<Option<String>> = listed.iter().map(get_device_id).collect();
        let default_device = host.default_input_device();
        let default_id = default_device.as_ref().and_then(get_device_id);
        let default_name = default_device.map(|d| {
            let name = get_device_name(&d);
            drop_quietly(d);
            name
        });
        let ranked =
            rank_input_devices(preferred.as_deref(), default_name.as_deref(), &listed_names);

        let opened = if ranked.is_empty() {
            None
        } else {
            let mut opened = None;
            for name in ranked {
                if excluded.contains(&name) {
                    continue;
                }
                let is_default = default_name.as_deref() == Some(name.as_str());

                let device = resolve_ranked_candidate(
                    &name,
                    is_default,
                    default_id.as_deref(),
                    &listed_names,
                    &listed_ids,
                )
                .map(|index| listed[index].clone())
                .or_else(|| {
                    host.input_devices()
                        .ok()
                        .and_then(|devices| take_named_device(devices, &name, get_device_name))
                })
                .or_else(|| {
                    // Nothing in `listed` matches this candidate by name or id. For the default
                    // candidate, open the live default device directly rather than silently
                    // skipping the user's actual default input device — see
                    // `resolve_ranked_candidate` for why name matching alone misses it.
                    is_default.then(|| host.default_input_device()).flatten()
                });

                let Some(device) = device else {
                    tracing::warn!(device_name = name, "mic_candidate_device_unresolved");
                    continue;
                };

                if is_unusable_input_device_with_id(
                    get_device_id(&device).as_deref(),
                    &get_device_name(&device),
                ) {
                    drop_quietly(device);
                    continue;
                }

                match device.default_input_config() {
                    Ok(config) => {
                        opened = Some((device, config, name));
                        break;
                    }
                    Err(err) => {
                        tracing::error!(
                            error = %err,
                            error.type = default_stream_config_error_type(&err),
                            device_name = name,
                            "mic_default_input_config_failed"
                        );
                        drop_quietly(device);
                    }
                }
            }
            opened
        };

        for leftover in listed {
            drop_quietly(leftover);
        }

        match opened {
            Some((device, config, name)) => {
                let capture = CaptureDevice::new(
                    CpalHandles::new(host, device),
                    &name,
                    default_name.as_deref(),
                    bluetooth.map(|activation| (activation.name.clone(), activation)),
                );
                tracing::info!(
                    anarlog.audio.sample_rate_hz = ?config.sample_rate(),
                    device_name = name,
                    "mic_input_initialized"
                );
                Ok(Self { capture, config })
            }
            None => {
                drop_quietly(host);
                Err(if default_name.is_none() && listed_names.is_empty() {
                    crate::Error::NoInputDevice
                } else {
                    crate::Error::MicOpenFailed
                })
            }
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate()
    }

    /// How many input channels the device delivers.
    pub fn channels(&self) -> u16 {
        self.config.channels()
    }

    /// Opens and stops a stream at another rate the device lists, so a device
    /// left on a clock that delivers only zeros (a call app let go of it)
    /// renegotiates it; the real stream then opens in the format read before,
    /// which sets the device back. A failure only logs. Only CoreAudio moves a
    /// shared device's clock for one stream, so elsewhere this does nothing.
    /// After a stream that delivered only digital silence: on macOS the
    /// device's sample rate is renegotiated; on Windows the microphone opens
    /// through the other capture path (cpal's stream, or WASAPI directly in
    /// the mix format) and stays there while it hears.
    pub(crate) fn recover_from_silence(&self) {
        #[cfg(target_os = "windows")]
        {
            let direct = !DIRECT.fetch_xor(true, Ordering::AcqRel);
            tracing::warn!(direct, "mic_capture_path_switched");
        }
        self.renegotiate_sample_rate();
    }

    /// Opens the device through WASAPI directly, in shared mode and its mix
    /// format ([`crate::wasapi_mic`]).
    #[cfg(target_os = "windows")]
    pub(crate) fn direct_stream(&self) -> Result<crate::wasapi_mic::DirectMicStream, crate::Error> {
        let id = self
            .capture
            .handles
            .device()
            .id()
            .map_err(|error| crate::Error::MicStreamInitializationFailed(error.to_string()))?;
        crate::wasapi_mic::open(id.1, self.device_name(), self.capture.bluetooth.clone())
    }

    fn renegotiate_sample_rate(&self) {
        if !cfg!(target_os = "macos") {
            return;
        }
        with_cpal_host_lock(|| {
            let device = self.capture.handles.device();
            let current = self.config.sample_rate();
            let ranges: Vec<(u32, u32)> = match device.supported_input_configs() {
                Ok(configs) => configs
                    .filter(|config| config.sample_format() == self.config.sample_format())
                    .map(|config| (config.min_sample_rate(), config.max_sample_rate()))
                    .collect(),
                Err(error) => {
                    tracing::warn!(%error, "mic_renegotiation_formats_failed");
                    return;
                }
            };
            let Some(via) = other_sample_rate(current, &ranges) else {
                tracing::info!(current, "mic_renegotiation_no_other_rate");
                return;
            };
            let config = cpal::StreamConfig {
                channels: self.config.channels(),
                sample_rate: via,
                buffer_size: cpal::BufferSize::Default,
            };
            let throwaway = device.build_input_stream_raw(
                &config,
                self.config.sample_format(),
                |_: &cpal::Data, _: &cpal::InputCallbackInfo| {},
                |error| tracing::warn!(%error, "mic_renegotiation_stream_error"),
                None,
            );
            match throwaway {
                Ok(stream) => {
                    if let Err(error) = stream.play() {
                        tracing::warn!(%error, via, "mic_renegotiation_start_failed");
                    } else {
                        tracing::info!(current, via, "mic_sample_rate_renegotiated");
                    }
                    drop_quietly(stream);
                }
                Err(error) => tracing::warn!(%error, via, "mic_renegotiation_failed"),
            }
        });
    }
}

impl MicInput {
    /// Fails at once while another stream is starting.
    pub fn stream(&self) -> Result<MicStream, crate::Error> {
        self.stream_within(std::time::Duration::ZERO)
    }

    /// Waits up to `wait` for another stream's startup to finish first: one
    /// capture may open while another, such as a meeting's, is starting.
    pub(crate) fn stream_within(
        &self,
        wait: std::time::Duration,
    ) -> Result<MicStream, crate::Error> {
        let startup_permit = StartupPermit::acquire_within(wait)?;
        let config = self.config.clone();
        let device = self.capture.handles.device().clone();
        let pick = crate::input_channel::picked(&self.device_name(), config.channels().into());
        let (drop_tx, drop_rx) = std::sync::mpsc::channel();
        let (init_tx, init_rx) = std::sync::mpsc::channel();

        let rb = HeapRb::<f32>::new(MIC_BUFFER_SIZE);
        let (producer, consumer) = rb.split();

        let waker = Arc::new(AtomicWaker::new());
        let wake_pending = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let dropped_samples = Arc::new(AtomicUsize::new(0));

        let waker_for_thread = waker.clone();
        let wake_pending_for_thread = wake_pending.clone();
        let alive_for_thread = alive.clone();
        let dropped_for_thread = dropped_samples.clone();

        let capture_thread = std::thread::spawn(move || {
            #[allow(clippy::too_many_arguments)]
            fn build_stream<S: ToSample<f32> + SizedSample>(
                device: &cpal::Device,
                config: &cpal::SupportedStreamConfig,
                pick: Option<usize>,
                mut producer: HeapProd<f32>,
                waker: Arc<AtomicWaker>,
                wake_pending: Arc<AtomicBool>,
                dropped_samples: Arc<AtomicUsize>,
                alive: Arc<AtomicBool>,
            ) -> Result<cpal::Stream, cpal::BuildStreamError> {
                let channels = config.channels() as usize;
                let mut scratch = vec![0.0f32; crate::rt_ring::DEFAULT_SCRATCH_LEN];
                let mut mix = crate::channel_mix::ChannelMix::microphone(
                    pick,
                    channels,
                    config.sample_rate(),
                );
                let waker_for_err = waker.clone();
                let alive_for_err = alive.clone();
                device.build_input_stream::<S, _, _>(
                    &config.config(),
                    move |data: &[S], _input_callback_info: &_| {
                        let stats = crate::rt_ring::push_interleaved_downmix_to_mono_ringbuf(
                            data,
                            channels,
                            &mut mix,
                            &mut scratch,
                            &mut producer,
                        );

                        if stats.dropped > 0 {
                            dropped_samples.fetch_add(stats.dropped, Ordering::Relaxed);
                        }

                        if stats.pushed > 0 && wake_pending.load(Ordering::Acquire) {
                            wake_pending.store(false, Ordering::Release);
                            waker.wake();
                        }
                    },
                    move |err| {
                        tracing::error!(error = %err, "mic_stream_error");
                        alive_for_err.store(false, Ordering::Release);
                        waker_for_err.wake();
                    },
                    None,
                )
            }

            let start_stream = || -> Result<cpal::Stream, String> {
                let stream = match config.sample_format() {
                    cpal::SampleFormat::I8 => build_stream::<i8>(
                        &device,
                        &config,
                        pick,
                        producer,
                        waker_for_thread.clone(),
                        wake_pending_for_thread.clone(),
                        dropped_for_thread.clone(),
                        alive_for_thread.clone(),
                    ),
                    cpal::SampleFormat::I16 => build_stream::<i16>(
                        &device,
                        &config,
                        pick,
                        producer,
                        waker_for_thread.clone(),
                        wake_pending_for_thread.clone(),
                        dropped_for_thread.clone(),
                        alive_for_thread.clone(),
                    ),
                    cpal::SampleFormat::I32 => build_stream::<i32>(
                        &device,
                        &config,
                        pick,
                        producer,
                        waker_for_thread.clone(),
                        wake_pending_for_thread.clone(),
                        dropped_for_thread.clone(),
                        alive_for_thread.clone(),
                    ),
                    cpal::SampleFormat::F32 => build_stream::<f32>(
                        &device,
                        &config,
                        pick,
                        producer,
                        waker_for_thread.clone(),
                        wake_pending_for_thread.clone(),
                        dropped_for_thread.clone(),
                        alive_for_thread.clone(),
                    ),
                    sample_format => {
                        tracing::error!(sample_format = ?sample_format, "unsupported");
                        return Err(format!(
                            "unsupported microphone sample format: {sample_format:?}"
                        ));
                    }
                };

                let stream = stream.map_err(|err| {
                    tracing::error!(
                        error = %err,
                        error.type = build_stream_error_type(&err),
                        "mic_stream_build_failed"
                    );
                    format!("failed to build microphone stream: {err}")
                })?;

                stream.play().map_err(|err| {
                    tracing::error!(error = %err, "mic_stream_start_failed");
                    format!("failed to start microphone stream: {err}")
                })?;

                Ok(stream)
            };

            let result = with_cpal_host_lock(start_stream);
            drop(startup_permit);
            let stream = match result {
                Ok(stream) => stream,
                Err(error) => {
                    let _ = init_tx.send(Err(error));
                    alive_for_thread.store(false, Ordering::Release);
                    waker_for_thread.wake();
                    with_cpal_host_lock(|| drop_quietly(device));
                    return;
                }
            };

            let _ = init_tx.send(Ok(()));
            let _ = drop_rx.recv();

            alive_for_thread.store(false, Ordering::Release);
            waker_for_thread.wake();
            with_cpal_host_lock(|| {
                drop_quietly(stream);
                drop_quietly(device);
            });
        });

        match init_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            // The thread returns right after reporting a failure, so joining here is
            // immediate and guarantees the cpal stream is dropped before we return.
            Ok(Err(error)) => {
                let _ = capture_thread.join();
                return Err(crate::Error::MicStreamInitializationFailed(error));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Deliberately not joined: a timeout means the thread is still inside
                // build_input_stream, and waiting on it would reintroduce exactly the
                // block this timeout exists to avoid. The drop signal is queued, so it
                // tears down as soon as the driver returns.
                let _ = drop_tx.send(());
                return Err(crate::Error::MicStreamInitializationFailed(
                    "timed out while starting the microphone stream".to_string(),
                ));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = capture_thread.join();
                return Err(crate::Error::MicStreamInitializationFailed(
                    "microphone capture stopped during initialization".to_string(),
                ));
            }
        }

        Ok(MicStream {
            drop_tx,
            config: self.config.clone(),
            _bluetooth: self.capture.bluetooth.clone(),
            reader: RingbufAsyncReader::new(
                consumer,
                waker,
                wake_pending,
                vec![0.0f32; MIC_READ_CHUNK_SIZE],
            )
            .with_alive(alive)
            .with_dropped_samples(dropped_samples, "mic_samples_dropped"),
        })
    }
}

pub struct MicStream {
    drop_tx: std::sync::mpsc::Sender<()>,
    config: cpal::SupportedStreamConfig,
    _bluetooth: Option<Arc<anlg_audio_device::BluetoothInputActivation>>,
    reader: RingbufAsyncReader<HeapCons<f32>>,
}

impl Drop for MicStream {
    fn drop(&mut self) {
        let _ = self.drop_tx.send(());
    }
}

impl Stream for MicStream {
    type Item = f32;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let this = self.as_mut().get_mut();
        this.reader.poll_next_sample(cx).poll
    }
}

impl AsyncSource for MicStream {
    fn as_stream(&mut self) -> impl Stream<Item = f32> + '_ {
        self
    }

    fn sample_rate(&self) -> u32 {
        self.config.sample_rate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[serial_test::serial]
    fn only_the_first_of_several_silent_streams_in_a_row_renegotiates() {
        heard_stream();
        take_renegotiation();
        silent_stream();
        assert!(take_renegotiation());
        silent_stream();
        assert_eq!(take_renegotiation(), cfg!(target_os = "windows"));
        heard_stream();
        silent_stream();
        assert!(take_renegotiation());
    }

    #[test]
    #[serial_test::serial]
    fn a_stream_opened_while_another_starts_waits_for_it_instead_of_failing() {
        let first = StartupPermit::acquire_within(std::time::Duration::ZERO).unwrap();
        let finishes = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(first);
        });
        let second = StartupPermit::acquire_within(std::time::Duration::from_secs(5));
        finishes.join().unwrap();
        let _second = second.unwrap();
        // A startup that never finishes is still given up on.
        assert!(StartupPermit::acquire_within(std::time::Duration::from_millis(30)).is_err());
    }

    #[test]
    fn capture_keeps_default_handoff_active_until_the_last_stream_stops() {
        struct RestoreInput(Arc<std::sync::atomic::AtomicUsize>);
        impl Drop for RestoreInput {
            fn drop(&mut self) {
                self.0.store(0, Ordering::SeqCst);
            }
        }

        for prepared_name in [None, Some("AirPods Hands-Free".to_string())] {
            let default = Arc::new(std::sync::atomic::AtomicUsize::new(1));
            let activation = Arc::new(RestoreInput(default.clone()));
            let capture = CaptureDevice::new(
                (),
                "AirPods Hands-Free",
                Some("AirPods Hands-Free"),
                Some((prepared_name, activation)),
            );
            assert_eq!(default.load(Ordering::SeqCst), 1);
            let stream = capture.bluetooth.clone();
            drop(capture);
            assert_eq!(default.load(Ordering::SeqCst), 1);
            drop(stream);
            assert_eq!(default.load(Ordering::SeqCst), 0);
        }
    }

    type RankInputDevicesCase<'a> = (
        &'a str,
        Option<&'a str>,
        Option<&'a str>,
        &'a [&'a str],
        &'a [&'a str],
    );
    type ResolveRankedCandidateCase<'a> = (
        &'a str,
        &'a str,
        bool,
        Option<&'a str>,
        &'a [&'a str],
        &'a [Option<&'a str>],
        Option<usize>,
    );

    #[test]
    fn renegotiation_moves_the_device_to_another_rate_it_lists() {
        assert_eq!(other_sample_rate(48_000, &[(8_000, 96_000)]), Some(44_100));
        assert_eq!(other_sample_rate(44_100, &[(8_000, 96_000)]), Some(48_000));
        // A device without either standard rate goes to the bound it lists.
        assert_eq!(
            other_sample_rate(16_000, &[(16_000, 16_000), (24_000, 24_000)]),
            Some(24_000)
        );
        assert_eq!(other_sample_rate(48_000, &[(48_000, 48_000)]), None);
    }

    #[test]
    fn unusable_input_devices_are_detected_by_id_or_description() {
        for (id, description, expected) in [
            (None, "alsa_output.pci.analog-stereo.monitor", true),
            (None, "Monitor of Built-in Audio", true),
            (None, "Built-in Audio Analog Stereo", false),
            (None, "USB Microphone", false),
            (Some("null"), "Some Innocuous Description", true),
            (Some("NULL"), "Some Innocuous Description", true),
            (
                None,
                "Discard all samples (playback) or generate zero samples (capture)",
                true,
            ),
            (Some("hw:CARD=0,DEV=0"), "USB Microphone", false),
            (
                Some("default"),
                "Default ALSA Output (currently PipeWire Media Server)",
                false,
            ),
        ] {
            assert_eq!(
                is_unusable_input_device_with_id(id, description),
                expected,
                "id={id:?}, description={description:?}"
            );
        }

        assert!(is_unusable_input_device("Monitor of Built-in Audio"));
        assert!(is_unusable_input_device(
            "Discard all samples (playback) or generate zero samples (capture)"
        ));
    }

    #[test]
    fn rank_input_devices_cases() {
        // ALSA's synthetic default description is absent from the listed hint descriptions.
        let cases: [RankInputDevicesCase<'_>; 5] = [
            (
                "prefers named then default and skips monitors",
                Some("USB Microphone"),
                Some("Built-in Audio"),
                &[
                    "alsa_output.pci.analog-stereo.monitor",
                    "Built-in Audio",
                    "USB Microphone",
                    "Headset",
                ],
                &["USB Microphone", "Built-in Audio", "Headset"],
            ),
            (
                "skips empty names",
                Some(""),
                Some(""),
                &["", "USB Microphone", ""],
                &["USB Microphone"],
            ),
            (
                "falls back when preferred is a monitor",
                Some("Monitor of Built-in Audio"),
                Some("Built-in Audio"),
                &["Monitor of Built-in Audio", "Built-in Audio"],
                &["Built-in Audio"],
            ),
            (
                "excludes the null device like a monitor",
                None,
                Some("Built-in Audio"),
                &[
                    "Discard all samples (playback) or generate zero samples (capture)",
                    "Built-in Audio",
                    "USB Microphone",
                ],
                &["Built-in Audio", "USB Microphone"],
            ),
            (
                "ranks default even when its description is not listed",
                None,
                Some("Default Audio Device"),
                &[
                    "Default ALSA Output (currently PipeWire Media Server)",
                    "USB Microphone",
                ],
                &[
                    "Default Audio Device",
                    "Default ALSA Output (currently PipeWire Media Server)",
                    "USB Microphone",
                ],
            ),
        ];

        for (label, preferred, default, listed, expected) in cases {
            let listed = listed
                .iter()
                .map(|name| (*name).to_string())
                .collect::<Vec<_>>();
            let ranked = rank_input_devices(preferred, default, &listed);
            let expected = expected
                .iter()
                .map(|name| (*name).to_string())
                .collect::<Vec<_>>();
            assert_eq!(ranked, expected, "{label}");
        }
    }

    #[test]
    fn take_first_matching_quiet_drops_skipped_and_leftover_items() {
        struct Boom {
            keep: bool,
        }
        impl Drop for Boom {
            fn drop(&mut self) {
                if !self.keep {
                    panic!("drop boom");
                }
            }
        }

        let kept = take_first_matching(
            vec![
                Boom { keep: false },
                Boom { keep: true },
                Boom { keep: false },
            ],
            |item| item.keep,
            drop_quietly,
        );

        assert!(kept.is_some());
    }

    #[test]
    fn resolve_ranked_candidate_cases() {
        let cases: [ResolveRankedCandidateCase<'_>; 4] = [
            (
                "matches default by id when description differs",
                "Default Audio Device",
                true,
                Some("default"),
                &[
                    "Discard all samples (playback) or generate zero samples (capture)",
                    "Default ALSA Output (currently PipeWire Media Server)",
                    "USB Microphone",
                ],
                &[Some("null"), Some("default"), Some("hw:CARD=1,DEV=0")],
                Some(1),
            ),
            (
                "prefers name match over id match",
                "USB Microphone",
                false,
                Some("default"),
                &["USB Microphone", "Built-in Audio"],
                &[Some("hw:CARD=1,DEV=0"), Some("default")],
                Some(0),
            ),
            (
                "does not id-match non-default candidates",
                "Some Other Name",
                false,
                Some("default"),
                &["Default ALSA Output"],
                &[Some("default")],
                None,
            ),
            (
                "returns none when default id is unavailable",
                "Default Audio Device",
                true,
                None,
                &["USB Microphone"],
                &[Some("hw:CARD=1,DEV=0")],
                None,
            ),
        ];

        for (label, name, is_default, default_id, names, ids, expected) in cases {
            let names = names
                .iter()
                .map(|name| (*name).to_string())
                .collect::<Vec<_>>();
            let ids = ids
                .iter()
                .map(|id| id.map(str::to_string))
                .collect::<Vec<_>>();
            assert_eq!(
                resolve_ranked_candidate(name, is_default, default_id, &names, &ids),
                expected,
                "{label}"
            );
        }
    }

    #[test]
    fn drop_quietly_pair_drops_second_after_first_panics() {
        struct Boom;
        impl Drop for Boom {
            fn drop(&mut self) {
                panic!("drop boom");
            }
        }

        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        struct Mark(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Mark {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }

        drop_quietly_pair(Some(Boom), Some(Mark(dropped.clone())));
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn drop_quietly_forgets_values_during_unwind() {
        struct Boom;
        impl Drop for Boom {
            fn drop(&mut self) {
                panic!("drop boom");
            }
        }

        let result = std::panic::catch_unwind(|| {
            struct Guard;
            impl Drop for Guard {
                fn drop(&mut self) {
                    drop_quietly(Boom);
                }
            }

            let _guard = Guard;
            panic!("first");
        });

        assert!(result.is_err());
    }
}
