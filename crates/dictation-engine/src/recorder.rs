use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use futures_util::{FutureExt, StreamExt};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use anlg_voiceprint::own_voice::OwnVoiceGate;

use crate::Error;
use crate::environment::{Quiet, RecordingEnvironment};
use crate::level::{LevelMonitor, LevelSource, LevelUpdate};
use crate::pieces::{Pieces, PiecesConfig};
use crate::preview::{Preview, PreviewConfig, RecordingUpdate, Updates};
use crate::speech::{Levels, Speech};
use crate::tail::{
    MAX_RELEASE_TAIL, RELEASE_TAIL, ReleaseTail, SilenceStop, TAIL_DELIVERY_GRACE, Voice,
};
use crate::voice_turn::{SpeechWait, VoiceTurn};
use crate::warm::{Reading, Samples, Warm, WarmRequest, Window};

pub const SAMPLE_RATE: u32 = 16_000;
/// 20 ms buffers, so the HUD meters the voice as often as Hex does.
pub(crate) const CHUNK_SIZE: usize = 320;
/// The live preview streams 100 ms packets, as it always has.
const PREVIEW_CHUNK_SIZE: usize = 1_600;
/// Faster live text: 50 ms packets, the shortest every live provider takes.
const FAST_PREVIEW_CHUNK_SIZE: usize = 800;
/// Only a safety net for a capture nobody stops: the WAV streams to disk at
/// 64 KB/s (about 460 MB in two hours) and nothing grows in memory, and long
/// clips are transcribed in chunks.
const MAX_RECORDING: std::time::Duration = std::time::Duration::from_secs(2 * 60 * 60);
/// How long before [`MAX_RECORDING`] the HUD warns that the dictation will stop.
const LIMIT_WARNING: std::time::Duration = std::time::Duration::from_secs(60);
/// How long a recording that reached [`MAX_RECORDING`] waits to be stopped, keeping what it
/// hears, before it ends on its own.
const LIMIT_GRACE: std::time::Duration = std::time::Duration::from_secs(30);
/// Less audio than this from a microphone that failed is not worth
/// transcribing, so the dictation fails as a whole.
const MIN_INTERRUPTED: u64 = SAMPLE_RATE as u64 * 300 / 1_000;
/// A recording that never gets louder than this (-60 dBFS) heard nothing.
const SILENCE: f32 = 0.001;
/// Long enough that someone dictating has started speaking: a microphone
/// silent for all of it is muted.
const MUTED_START: std::time::Duration = std::time::Duration::from_secs(3);

/// Receives the RMS of each captured buffer.
pub type Meter = Arc<dyn Fn(f32) + Send + Sync>;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecordedAudio {
    pub file_path: String,
    pub duration_ms: u64,
    pub transcript: Option<String>,
    /// The microphone failed or stopped before the recording was stopped;
    /// this is what it captured until then.
    pub interrupted: bool,
    /// Whether it is worth transcribing.
    pub speech: Speech,
}

/// What a capture reports while it records, and what it asks of the
/// computer's other audio.
#[derive(Default)]
pub struct Feedback {
    pub preview: Option<PreviewConfig>,
    /// Transcribes a long recording a piece at a time while it records, for
    /// a model without live text.
    pub pieces: Option<PiecesConfig>,
    pub updates: Option<Updates>,
    pub meter: Option<Meter>,
    pub environment: Option<RecordingEnvironment>,
    /// When the shortcut that started this capture went down. From the open
    /// microphone, the recording then starts a pre-roll before it; without
    /// one it starts now.
    pub pressed_at: Option<std::time::SystemTime>,
    /// When the start cue began and stopped playing; the open microphone
    /// silences it unless someone talks over it.
    pub start_cue: Option<(std::time::SystemTime, std::time::SystemTime)>,
    /// After speech, quiet this long sends [`RecordingUpdate::Silence`].
    pub silence_stop: Option<std::time::Duration>,
    /// A voice conversation's turn: it records from when someone talks, and
    /// gives the microphone up to a dictation.
    pub voice_turn: Option<VoiceTurn>,
}

struct ActiveRecording {
    owner: String,
    cancellation: CancellationToken,
    /// Ends the recording after its release tail.
    release: CancellationToken,
    task: JoinHandle<Result<RecordedAudio, Error>>,
    finalize: Arc<AtomicBool>,
    /// Its hold on the open microphone, when it reads it.
    reading: Option<Reading>,
    /// Told that a dictation took the microphone; none where it can't.
    yields: Option<Option<Updates>>,
}

impl ActiveRecording {
    /// Ends it for a dictation, throwing its audio away.
    fn give_way(self) {
        if let Some(reading) = &self.reading {
            reading.discard();
        }
        self.cancellation.cancel();
        tokio::spawn(async move {
            if let Ok(Ok(recorded)) = self.task.await {
                let _ = std::fs::remove_file(recorded.file_path);
            }
        });
        if let Some(Some(updates)) = &self.yields {
            updates(RecordingUpdate::Yielded);
        }
    }
}

/// How dictation holds the microphone between dictations.
#[derive(Default)]
struct Policy {
    /// "Keep microphone ready": always open.
    always: Option<WarmRequest>,
    /// Open this long after each dictation, so the next starts at once.
    keep_open: Option<std::time::Duration>,
    voice_isolation: bool,
    /// Cuts background noise from dictations (Linux and Windows).
    noise_reduction: bool,
    /// Cuts other people's voices from dictations.
    own_voice_only: bool,
    /// Counts dictations started and ended, so a close due after one gives
    /// way to the next.
    generation: u64,
}

pub struct Recorder {
    /// Where recordings run, so a call may come from a thread outside the runtime.
    runtime: Handle,
    active: Mutex<Option<ActiveRecording>>,
    completed: Mutex<HashSet<PathBuf>>,
    warm: Warm,
    level: Mutex<Option<LevelMonitor>>,
    policy: Arc<Mutex<Policy>>,
    /// The recording drops what the microphone hears while this is set.
    muted: Arc<AtomicBool>,
}

impl Recorder {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            active: Mutex::new(None),
            completed: Mutex::new(HashSet::new()),
            warm: Warm::default(),
            level: Mutex::new(None),
            policy: Arc::default(),
            muted: Arc::default(),
        }
    }

    /// Keeps the chosen microphone open between dictations, or closes it.
    /// A change waits for a recording reading the open microphone to end.
    pub fn set_warm_microphone(
        &self,
        audio: Arc<dyn anlg_audio::AudioProvider>,
        microphone_device: Option<String>,
        avoid_bluetooth: bool,
        enabled: bool,
    ) -> Result<(), Error> {
        let _context = self.runtime.enter();
        let mut policy = lock(&self.policy);
        policy.always = enabled.then(|| WarmRequest {
            audio,
            device: microphone_device,
            avoid_bluetooth,
            chunk_size: CHUNK_SIZE,
            voice_isolation: policy.voice_isolation,
        });
        policy.generation += 1;
        self.warm.set(policy.always.clone())
    }

    /// Keeps the microphone open for `keep_open` after each dictation (none
    /// closes it as the dictation ends), and records dictations through the
    /// system's voice processing with `voice_isolation`. "Keep microphone
    /// ready" keeps it open regardless.
    pub fn set_microphone_options(
        &self,
        keep_open: Option<std::time::Duration>,
        voice_isolation: bool,
        noise_reduction: bool,
        own_voice_only: bool,
    ) -> Result<(), Error> {
        let _context = self.runtime.enter();
        let mut policy = lock(&self.policy);
        policy.noise_reduction = noise_reduction;
        policy.own_voice_only = own_voice_only;
        if policy.voice_isolation != voice_isolation {
            crate::microphone::forget_voice_processing_failures();
        }
        policy.keep_open = keep_open.filter(|keep_open| !keep_open.is_zero());
        policy.voice_isolation = voice_isolation;
        if let Some(always) = &mut policy.always {
            always.voice_isolation = voice_isolation;
            return self.warm.set(Some(always.clone()));
        }
        if policy.keep_open.is_none() {
            policy.generation += 1;
            return self.warm.set(None);
        }
        Ok(())
    }

    /// Closes a microphone kept open, and opens it again when it stays open
    /// regardless, so a change in what it records takes effect now.
    pub fn reopen_microphone(&self) -> Result<(), Error> {
        let _context = self.runtime.enter();
        let mut policy = lock(&self.policy);
        policy.generation += 1;
        self.warm.set(None)?;
        match &policy.always {
            Some(always) => self.warm.set(Some(always.clone())),
            None => Ok(()),
        }
    }

    /// With the microphone kept open after dictations, opens it on
    /// `microphone_device` for this one, or keeps the one still open, and
    /// cancels its close.
    fn hold_open(&self, audio: &Arc<dyn anlg_audio::AudioProvider>, device: &Option<String>) {
        let mut policy = lock(&self.policy);
        if policy.always.is_some() || policy.keep_open.is_none() {
            return;
        }
        policy.generation += 1;
        let request = WarmRequest {
            audio: audio.clone(),
            device: device.clone(),
            // Already chosen for this dictation.
            avoid_bluetooth: false,
            chunk_size: CHUNK_SIZE,
            voice_isolation: policy.voice_isolation,
        };
        if let Err(error) = self.warm.set(Some(request)) {
            tracing::warn!(%error, "the dictation microphone could not stay open");
        }
    }

    /// Mutes or unmutes the dictation that records: muted, what the
    /// microphone hears is left out of it. Each dictation starts unmuted.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::SeqCst);
    }

    /// The open microphone's audio for the wake word; `None` while none is open.
    pub fn wake_audio(&self) -> Option<Samples> {
        self.warm.wake()
    }

    pub fn is_recording(&self) -> bool {
        lock(&self.active).is_some()
    }

    fn generation(&self) -> u64 {
        lock(&self.policy).generation
    }

    /// Closes a microphone kept open after a dictation once its time is up,
    /// unless another dictation started meanwhile, since the one that ended
    /// at `ended` (a [`Self::generation`]).
    fn release_later(&self, ended: u64) {
        let (keep_open, generation) = {
            let mut policy = lock(&self.policy);
            if policy.generation != ended {
                return;
            }
            let Some(keep_open) = policy.keep_open.filter(|_| policy.always.is_none()) else {
                return;
            };
            policy.generation += 1;
            (keep_open, policy.generation)
        };
        let policy = self.policy.clone();
        let warm = self.warm.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(keep_open).await;
            let _ = tokio::task::spawn_blocking(move || {
                let policy = lock(&policy);
                if policy.generation == generation && policy.always.is_none() {
                    let _ = warm.set(None);
                }
            })
            .await;
        });
    }

    /// The open microphone's audio through `window`, when it is open on
    /// `microphone_device`; otherwise the microphone opened now.
    fn open_source(
        &self,
        audio: &dyn anlg_audio::AudioProvider,
        microphone_device: Option<String>,
        window: &Window,
    ) -> Result<(Samples, Option<Reading>), Error> {
        if let Some((samples, reading)) = self.warm.listen(audio, &microphone_device, window) {
            return Ok((samples, Some(reading)));
        }
        let voice_isolation = lock(&self.policy).voice_isolation;
        Ok((open_cold(audio, microphone_device, voice_isolation)?, None))
    }

    /// Measures `microphone_device` for the Settings level meter until
    /// [`Self::stop_level`], `max`, or a dictation that needs its stream.
    /// Reads the open microphone when it is open on that device, and opens
    /// nothing while a dictation records. Opening a microphone blocks, so
    /// call it off the async runtime.
    pub fn monitor_level(
        &self,
        audio: &dyn anlg_audio::AudioProvider,
        microphone_device: Option<String>,
        emit: impl Fn(LevelUpdate) -> bool + Send + 'static,
        max: std::time::Duration,
    ) -> Result<LevelSource, Error> {
        let _context = self.runtime.enter();
        self.stop_level();
        {
            // Held until the meter is in place, so a dictation starting
            // meanwhile still finds and closes it.
            let active = self
                .active
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if active.is_some() {
                emit(LevelUpdate::Ended);
                return Ok(LevelSource::InUse);
            }
            if let Some(stream) = self.warm.meter(&microphone_device) {
                self.set_level(LevelMonitor::start(stream, false, emit, max));
                return Ok(LevelSource::OpenMicrophone);
            }
        }
        // Opened without the lock, so a dictation never waits for it; one
        // that started meanwhile keeps the microphone.
        let stream = open_cold(audio, microphone_device, false)?;
        let active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if active.is_some() {
            drop(stream);
            emit(LevelUpdate::Ended);
            return Ok(LevelSource::InUse);
        }
        self.set_level(LevelMonitor::start(stream, true, emit, max));
        Ok(LevelSource::Microphone)
    }

    fn set_level(&self, monitor: LevelMonitor) {
        *self.level.lock().unwrap_or_else(|error| error.into_inner()) = Some(monitor);
    }

    pub fn stop_level(&self) {
        self.level
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }

    #[cfg(test)]
    pub fn start(
        &self,
        audio: Arc<dyn anlg_audio::AudioProvider>,
        microphone_device: Option<String>,
        owner: String,
    ) -> Result<(), Error> {
        self.start_with_feedback(audio, microphone_device, owner, Feedback::default())
    }

    pub fn start_with_feedback(
        &self,
        audio: Arc<dyn anlg_audio::AudioProvider>,
        microphone_device: Option<String>,
        owner: String,
        Feedback {
            preview,
            pieces,
            updates,
            meter,
            environment,
            pressed_at,
            start_cue,
            silence_stop,
            voice_turn,
        }: Feedback,
    ) -> Result<(), Error> {
        let _context = self.runtime.enter();
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(turn) = active.take_if(|active| active.yields.is_some() && voice_turn.is_none())
        {
            turn.give_way();
        }
        if active.is_some() {
            return Err(Error::AlreadyRecording);
        }
        // A meter on its own stream gives the microphone back to dictation.
        {
            let mut level = self.level.lock().unwrap_or_else(|error| error.into_inner());
            if level.as_ref().is_some_and(|level| level.owns_stream) {
                *level = None;
            }
        }

        let lookback = pressed_at.map_or(std::time::Duration::ZERO, |pressed_at| {
            crate::warm::lookback(
                pressed_at.elapsed().unwrap_or_default(),
                environment
                    .as_ref()
                    .map(|environment| &environment.config.behavior),
            )
        });
        let window = Window {
            lookback,
            cue: start_cue.map(|(start, end)| Window::cue_between(start, end)),
        };
        let quiet = Quiet::new(environment, updates.clone());
        self.muted.store(false, Ordering::SeqCst);
        let (noise_reduction, own_voice_only) = {
            let policy = lock(&self.policy);
            (policy.noise_reduction, policy.own_voice_only)
        };
        let shaping = Shaping {
            muted: self.muted.clone(),
            denoiser: noise_reduction.then(anlg_denoise::Denoiser::new),
        };
        let own_voice = own_voice_only
            .then(anlg_voiceprint::own_voice::gate)
            .flatten();
        self.hold_open(&audio, &microphone_device);
        let source = if voice_turn.is_some_and(|turn| turn.without_echo) {
            crate::voice_turn::open_without_echo(audio.as_ref(), microphone_device)
                .map(|stream| (stream, None))
        } else {
            self.open_source(audio.as_ref(), microphone_device, &window)
        };
        let opened = source.and_then(|source| {
            let (_, path) = tempfile::Builder::new()
                .prefix("librelog-dictation-")
                .suffix(".wav")
                .tempfile()
                .and_then(|file| file.keep().map_err(|error| error.error))
                .map_err(|error| Error::Recording(error.to_string()))?;
            Ok((source, path))
        });
        let ((stream, reading), path) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                self.release_later(self.generation());
                return Err(error);
            }
        };

        let cancellation = CancellationToken::new();
        let task_cancellation = cancellation.clone();
        let release = CancellationToken::new();
        let task_release = release.clone();
        let task_path = path.clone();
        let finalize = Arc::new(AtomicBool::new(false));
        let task_finalize = finalize.clone();
        let task_reading = reading.clone();
        let yields = voice_turn.map(|_| updates.clone());
        let task = tokio::spawn(async move {
            let stop_updates = updates.clone();
            let piece_updates = updates.clone();
            let packet = match &preview {
                Some(config) if config.faster => FAST_PREVIEW_CHUNK_SIZE,
                _ => PREVIEW_CHUNK_SIZE,
            };
            let preview = preview
                .zip(updates)
                .map(|(config, updates)| Preview::start(config, updates));
            let pieces = pieces
                .filter(|_| preview.is_none())
                .map(|config| Pieces::start(config, piece_updates));
            let result = record_to_file(
                stream,
                Stop {
                    cancel: task_cancellation,
                    release: task_release,
                    reading: task_reading,
                    updates: stop_updates,
                    silence: silence_stop.map(SilenceStop::new),
                    turn: voice_turn.map(SpeechWait::new),
                },
                &task_path,
                Live {
                    preview,
                    packet,
                    pieces,
                    own_voice,
                },
                meter,
                task_finalize,
                quiet,
                shaping,
            )
            .await;
            if result.is_err() {
                let _ = std::fs::remove_file(&task_path);
            }
            result
        });

        *active = Some(ActiveRecording {
            owner,
            cancellation,
            release,
            task,
            finalize,
            reading,
            yields,
        });
        Ok(())
    }

    pub async fn stop(&self, owner: &str) -> Result<RecordedAudio, Error> {
        let active = self.take_active(owner, false)?.ok_or(Error::NotRecording)?;
        let ended = self.generation();
        active.finalize.store(true, Ordering::SeqCst);
        active.release.cancel();
        let recorded = active.task.await;
        self.release_later(ended);
        let recorded = recorded.map_err(|error| Error::Task(error.to_string()))??;
        self.completed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(PathBuf::from(&recorded.file_path));
        Ok(recorded)
    }

    pub async fn cancel(&self, owner: &str) -> Result<(), Error> {
        self.cancel_keeping(owner, false).await.map(drop)
    }

    /// Cancels as [`Self::cancel`] does, at once and without its tail or live text, but with
    /// `keep` the audio recorded so far is kept, to be discarded like a stopped recording.
    pub async fn cancel_keeping(
        &self,
        owner: &str,
        keep: bool,
    ) -> Result<Option<RecordedAudio>, Error> {
        let Some(active) = self.take_active(owner, true)? else {
            return Ok(None);
        };
        let ended = self.generation();

        active.cancellation.cancel();
        let finished = active.task.await;
        self.release_later(ended);
        match finished {
            Ok(Ok(recorded)) if keep => {
                self.completed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(PathBuf::from(&recorded.file_path));
                Ok(Some(recorded))
            }
            Ok(Ok(recorded)) => {
                let _ = std::fs::remove_file(recorded.file_path);
                Ok(None)
            }
            Ok(Err(_)) => Ok(None),
            Err(error) => Err(Error::Task(error.to_string())),
        }
    }

    /// A copy of the completed recording at `file_path` with its long pauses
    /// cut, to be discarded like a recording; `None` when nothing was cut.
    pub fn skip_long_pauses(&self, file_path: &str) -> Result<Option<String>, Error> {
        let input = PathBuf::from(file_path);
        if !self
            .completed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(&input)
        {
            return Err(Error::UnknownRecording);
        }
        let (_, output) = tempfile::Builder::new()
            .prefix("librelog-dictation-")
            .suffix(".wav")
            .tempfile()
            .and_then(|file| file.keep().map_err(|error| error.error))
            .map_err(|error| Error::Recording(error.to_string()))?;
        match crate::speech::skip_long_pauses(&input, &output) {
            Ok(true) => {
                self.completed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(output.clone());
                Ok(Some(output.to_string_lossy().into_owned()))
            }
            result => {
                let _ = std::fs::remove_file(&output);
                result
                    .map(|_| None)
                    .map_err(|error| Error::Recording(error.to_string()))
            }
        }
    }

    pub fn discard(&self, file_path: String) -> Result<(), Error> {
        let path = PathBuf::from(file_path);
        let removed = self
            .completed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&path);
        if !removed {
            return Err(Error::UnknownRecording);
        }

        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(Error::Recording(error.to_string())),
        }
    }

    /// The recording `owner` runs; a `discard`ed one is thrown away before
    /// another can start, so that one may reuse its audio.
    fn take_active(&self, owner: &str, discard: bool) -> Result<Option<ActiveRecording>, Error> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if active
            .as_ref()
            .is_some_and(|recording| recording.owner != owner)
        {
            return Err(Error::AlreadyRecording);
        }
        if discard && let Some(reading) = active.as_ref().and_then(|active| active.reading.as_ref())
        {
            reading.discard();
        }
        Ok(active.take())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn open_cold(
    audio: &dyn anlg_audio::AudioProvider,
    microphone_device: Option<String>,
    voice_isolation: bool,
) -> Result<Samples, Error> {
    let stream = crate::microphone::open(
        audio,
        microphone_device,
        SAMPLE_RATE,
        CHUNK_SIZE,
        voice_isolation,
    )
    .map_err(crate::microphone::open_error)?;
    Ok(stream
        .map(|frame| {
            frame
                .map(|frame| frame.preferred_mic())
                .map_err(|error| Error::Capture(error.to_string()))
        })
        .boxed())
}

/// How a recording ends: cancelled at once, or released, keeping its tail;
/// or on its own when the microphone fails, which `updates` hears of, as it
/// hears of a long quiet (`silence`) and of the time limit.
struct Stop {
    cancel: CancellationToken,
    release: CancellationToken,
    reading: Option<Reading>,
    updates: Option<Updates>,
    silence: Option<SilenceStop>,
    /// Nothing is recorded until it hears someone talk.
    turn: Option<SpeechWait>,
}

impl Stop {
    fn stopping(&self) -> bool {
        self.cancel.is_cancelled() || self.release.is_cancelled()
    }
}

/// Where a recording's audio goes: the WAV, the HUD meter and the live
/// preview.
struct Output {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    sample_count: u64,
    /// The loudest buffer's RMS.
    loudest: f32,
    levels: Levels,
    meter: Option<Meter>,
    preview: Option<Preview>,
    packet: usize,
    pending: Vec<f32>,
    pieces: Option<Pieces>,
    /// Holds back about a second while it judges whose voice it is.
    own_voice: Option<OwnVoiceGate>,
}

/// What transcribes a recording while it records.
struct Live {
    preview: Option<Preview>,
    /// The preview's packet size, in samples.
    packet: usize,
    pieces: Option<Pieces>,
    own_voice: Option<OwnVoiceGate>,
}

impl Output {
    fn write(&mut self, samples: &[f32]) -> Result<(), Error> {
        self.sample_count += samples.len() as u64;
        let rms = crate::level::rms(samples);
        self.loudest = self.loudest.max(rms);
        self.levels.extend(samples);
        if let Some(meter) = &self.meter {
            meter(rms);
        }
        match &mut self.own_voice {
            Some(gate) => {
                let kept = gate.process(samples);
                self.keep(&kept)
            }
            None => self.keep(samples),
        }
    }

    /// Keeps what is still being judged, once the recording ended.
    fn finish_voices(&mut self) -> Result<(), Error> {
        match &mut self.own_voice {
            Some(gate) => {
                let kept = gate.flush();
                self.keep(&kept)
            }
            None => Ok(()),
        }
    }

    fn keep(&mut self, samples: &[f32]) -> Result<(), Error> {
        for sample in samples {
            self.writer
                .write_sample(*sample)
                .map_err(|error| Error::Recording(error.to_string()))?;
        }
        if let Some(pieces) = &mut self.pieces {
            pieces.push(samples);
        }
        if self.preview.is_some() {
            self.pending.extend_from_slice(samples);
            while self.pending.len() >= self.packet {
                if self
                    .preview
                    .as_ref()
                    .is_some_and(|preview| !preview.send(&self.pending[..self.packet]))
                {
                    self.preview = None;
                }
                self.pending.drain(..self.packet);
            }
        }
        Ok(())
    }
}

/// What a recording does to the microphone's audio before keeping it.
struct Shaping {
    /// Muted, the audio is dropped: the recording has no gap of silence, it
    /// goes on from where it was.
    muted: Arc<AtomicBool>,
    denoiser: Option<anlg_denoise::Denoiser>,
}

impl Shaping {
    /// `samples` as kept; none while muted.
    fn shape(&mut self, samples: Arc<[f32]>) -> Option<Arc<[f32]>> {
        if self.muted.load(Ordering::SeqCst) {
            return None;
        }
        Some(match &mut self.denoiser {
            Some(denoiser) => denoiser.process(&samples).into(),
            None => samples,
        })
    }
}

#[allow(clippy::too_many_arguments)]
async fn record_to_file(
    mut stream: Samples,
    mut stop: Stop,
    path: &Path,
    Live {
        preview,
        packet,
        pieces,
        own_voice,
    }: Live,
    meter: Option<Meter>,
    finalize: Arc<AtomicBool>,
    quiet: Quiet,
    mut shaping: Shaping,
) -> Result<RecordedAudio, Error> {
    let specification = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let writer = hound::WavWriter::create(path, specification)
        .map_err(|error| Error::Recording(error.to_string()))?;
    let mut output = Output {
        writer,
        sample_count: 0,
        loudest: 0.0,
        levels: Levels::default(),
        meter,
        preview,
        packet,
        pending: Vec::with_capacity(packet),
        pieces,
        own_voice,
    };
    let deadline = tokio::time::sleep(MAX_RECORDING);
    tokio::pin!(deadline);
    let warning = tokio::time::sleep(MAX_RECORDING - LIMIT_WARNING);
    tokio::pin!(warning);
    let mut warned = false;
    let mut limited = false;
    // A microphone that stalls during the tail still ends the recording.
    let tail_deadline = tokio::time::sleep(MAX_RECORDING);
    tokio::pin!(tail_deadline);
    let mut released: Option<(tokio::time::Instant, ReleaseTail)> = None;
    let mut voice = Voice::default();
    let mut muted = anlg_audio::silence::MutedStart::new(SAMPLE_RATE, MUTED_START);
    let mut interruption: Option<Error> = None;

    loop {
        tokio::select! {
            _ = stop.cancel.cancelled() => break,
            _ = stop.release.cancelled(), if released.is_none() => {
                if let Some(reading) = &stop.reading {
                    reading.released();
                }
                // What was heard before the release and is still on its way
                // belongs to the recording, not to its tail.
                let mut ended = false;
                while let Some(next) = stream.next().now_or_never() {
                    // A microphone failing now only shortens the tail.
                    let Some(Ok(samples)) = next else {
                        ended = true;
                        break;
                    };
                    let Some(samples) = shaping.shape(samples) else {
                        continue;
                    };
                    voice.extend(&samples);
                    output.write(&samples)?;
                }
                if ended {
                    break;
                }
                let now = tokio::time::Instant::now();
                tail_deadline.as_mut().reset(now + RELEASE_TAIL + TAIL_DELIVERY_GRACE);
                released = Some((now, ReleaseTail::default()));
            }
            _ = &mut tail_deadline, if released.is_some() => break,
            _ = &mut warning, if !warned => {
                warned = true;
                if let Some(updates) = &stop.updates {
                    updates(RecordingUpdate::EndingSoon {
                        seconds_left: LIMIT_WARNING.as_secs() as u32,
                    });
                }
            }
            _ = &mut deadline => {
                // Asked to stop, the recording ends as if released, keeping
                // its live text; one nobody stops ends here.
                match &stop.updates {
                    Some(updates) if !limited && released.is_none() => {
                        limited = true;
                        updates(RecordingUpdate::TimeLimit);
                        deadline.as_mut().reset(tokio::time::Instant::now() + LIMIT_GRACE);
                    }
                    _ => break,
                }
            }
            next = stream.next() => {
                let mut samples = match next {
                    Some(Ok(samples)) => samples,
                    // Ending before it was stopped, the microphone keeps
                    // what it heard: the recording goes on as stopped.
                    failed => {
                        if released.is_none() && !stop.stopping() {
                            interruption = Some(match failed {
                                Some(Err(error)) => error,
                                _ => Error::Capture("the microphone stopped".into()),
                            });
                        }
                        break;
                    }
                };
                let mut done = false;
                match &mut released {
                    None => {
                        // The raw audio: a quiet room cleaned up reads as a
                        // muted microphone.
                        if muted.observe(&samples)
                            && let Some(updates) = &stop.updates
                        {
                            updates(RecordingUpdate::MicrophoneSilent);
                        }
                        let Some(shaped) = shaping.shape(samples) else {
                            continue;
                        };
                        samples = shaped;
                        voice.extend(&samples);
                        if let Some(turn) = &mut stop.turn {
                            let Some(heard) = turn.feed(&samples, &voice) else {
                                continue;
                            };
                            samples = heard.into();
                            stop.turn = None;
                            if let Some(updates) = &stop.updates {
                                updates(RecordingUpdate::SpeechStarted);
                            }
                        }
                        if let (Some(silence), Some(updates)) = (&mut stop.silence, &stop.updates)
                            && silence.feed(samples.len(), &voice)
                        {
                            updates(RecordingUpdate::Silence);
                        }
                    }
                    Some((at, tail)) => {
                        let Some(shaped) = shaping.shape(samples) else {
                            continue;
                        };
                        samples = shaped;
                        let extending = tail.extending();
                        let fed = tail.feed(&samples, &mut voice);
                        if !extending && tail.extending() {
                            tail_deadline
                                .as_mut()
                                .reset(*at + MAX_RELEASE_TAIL + TAIL_DELIVERY_GRACE);
                        }
                        if fed.keep < samples.len() {
                            samples = samples[..fed.keep].into();
                        }
                        done = fed.done;
                    }
                }
                output.write(&samples)?;
                if done {
                    break;
                }
            }
        }
    }
    if let (Some(error), Some(updates)) = (&interruption, &stop.updates) {
        tracing::warn!(%error, "the dictation microphone failed mid-recording");
        // Ahead of `Ended`, so the stop this asks for is under way by then.
        updates(RecordingUpdate::Interrupted);
    }
    // The live transcript can take seconds to finish; the next dictation may
    // open the microphone meanwhile, and other audio comes back now.
    drop(stream);
    drop(quiet);
    output.finish_voices()?;
    let Output {
        writer,
        sample_count,
        loudest,
        levels,
        mut preview,
        pending,
        pieces,
        ..
    } = output;
    if !pending.is_empty()
        && preview
            .as_ref()
            .is_some_and(|preview| !preview.send(&pending))
    {
        preview = None;
    }

    writer
        .finalize()
        .map_err(|error| Error::Recording(error.to_string()))?;
    let interrupted = match interruption {
        Some(error) if sample_count < MIN_INTERRUPTED || loudest < SILENCE => {
            return Err(error);
        }
        Some(_) => true,
        None => false,
    };
    let speech = if stop.cancel.is_cancelled() {
        Speech::None
    } else {
        let gate = levels.gate();
        let detected = path.to_path_buf();
        tokio::task::spawn_blocking(move || gate.judge(|| crate::speech::detect_speech(&detected)))
            .await
            .unwrap_or(Speech::Unconfirmed)
    };

    // An interrupted recording is finished as if stopped now, unless it is
    // cancelled first.
    let finished = interrupted || finalize.load(Ordering::SeqCst);
    let transcript = match (preview, pieces) {
        (Some(preview), _) if finished => {
            tokio::select! {
                transcript = preview.finish() => transcript,
                _ = stop.cancel.cancelled() => None,
            }
        }
        (None, Some(pieces)) if finished && speech != Speech::None => {
            tokio::select! {
                transcript = pieces.finish() => transcript,
                _ = stop.cancel.cancelled() => None,
            }
        }
        _ => None,
    };
    Ok(RecordedAudio {
        transcript,
        file_path: path.to_string_lossy().into_owned(),
        duration_ms: sample_count.saturating_mul(1_000) / u64::from(SAMPLE_RATE),
        interrupted,
        speech,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use anlg_audio::{AudioProvider, CaptureConfig, CaptureFrame, CaptureStream};
    use futures_util::{SinkExt, stream};
    use tokio_tungstenite::tungstenite::Message;

    use super::*;

    /// A microphone of steady frames that counts its open streams.
    #[derive(Default)]
    struct TestAudio {
        open: Arc<AtomicUsize>,
        opened: AtomicUsize,
        /// The first stream fails after its first frame.
        fail_first: AtomicBool,
        /// Every stream fails after its first frame.
        fail_every: AtomicBool,
        /// When not zero, each stream fails after this many frames.
        fail_after: AtomicUsize,
        /// The system default input, `test-mic` unless set.
        default: Mutex<Option<String>>,
        /// Streams deliver only digital silence.
        zeros: AtomicBool,
    }

    struct OpenStream(Arc<AtomicUsize>);

    impl Drop for OpenStream {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl AudioProvider for TestAudio {
        fn open_capture(&self, _config: CaptureConfig) -> Result<CaptureStream, anlg_audio::Error> {
            unreachable!()
        }

        fn open_speaker_capture(
            &self,
            _sample_rate: u32,
            _chunk_size: usize,
        ) -> Result<CaptureStream, anlg_audio::Error> {
            unreachable!()
        }

        fn open_mic_capture(
            &self,
            _device: Option<String>,
            _sample_rate: u32,
            _chunk_size: usize,
        ) -> Result<CaptureStream, anlg_audio::Error> {
            self.open.fetch_add(1, Ordering::SeqCst);
            self.opened.fetch_add(1, Ordering::SeqCst);
            let open = OpenStream(self.open.clone());
            if self.fail_first.swap(false, Ordering::SeqCst)
                || self.fail_every.load(Ordering::SeqCst)
            {
                let frame = CaptureFrame {
                    raw_mic: Arc::from([0.25_f32; CHUNK_SIZE]),
                    raw_speaker: Arc::from([]),
                    aec_mic: None,
                };
                return Ok(CaptureStream::new(
                    stream::iter([Ok(frame), Err(anlg_audio::Error::MicOpenFailed)]).map(
                        move |item| {
                            let _open = &open;
                            item
                        },
                    ),
                ));
            }
            let fail_after = self.fail_after.load(Ordering::SeqCst);
            if fail_after > 0 {
                let frame = CaptureFrame {
                    raw_mic: Arc::from([0.25_f32; CHUNK_SIZE]),
                    raw_speaker: Arc::from([]),
                    aec_mic: None,
                };
                let frames = std::iter::repeat_n(Ok(frame), fail_after)
                    .chain([Err(anlg_audio::Error::MicOpenFailed)]);
                return Ok(CaptureStream::new(stream::iter(frames).map(move |item| {
                    let _open = &open;
                    item
                })));
            }
            let level = if self.zeros.load(Ordering::SeqCst) {
                0.0
            } else {
                0.25
            };
            let frame = CaptureFrame {
                raw_mic: Arc::from([level; CHUNK_SIZE]),
                raw_speaker: Arc::from([]),
                aec_mic: None,
            };
            Ok(CaptureStream::new(stream::unfold(
                (frame, open),
                |(frame, open)| async move {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                    Some((Ok(frame.clone()), (frame, open)))
                },
            )))
        }

        fn default_device_name(&self) -> String {
            self.default
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "test-mic".to_string())
        }

        fn list_mic_devices(&self) -> Vec<String> {
            vec![self.default_device_name()]
        }

        fn play_silence(&self) -> std::sync::mpsc::Sender<()> {
            std::sync::mpsc::channel().0
        }

        fn play_bytes(&self, _bytes: &'static [u8]) -> std::sync::mpsc::Sender<()> {
            std::sync::mpsc::channel().0
        }

        fn probe_mic(&self, _device: Option<String>) -> Result<(), anlg_audio::Error> {
            Ok(())
        }

        fn probe_speaker(&self) -> Result<(), anlg_audio::Error> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn records_and_discards_a_temporary_wav() {
        let recorder = Recorder::new(Handle::current());
        recorder
            .start(Arc::new(TestAudio::default()), None, "test".into())
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;

        let recorded = recorder.stop("test").await.unwrap();
        let path = PathBuf::from(&recorded.file_path);
        let reader = hound::WavReader::open(&path).unwrap();

        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().sample_rate, SAMPLE_RATE);
        assert!(recorded.duration_ms > 0);
        assert!(path.exists());

        recorder.discard(recorded.file_path).unwrap();
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn a_thread_outside_the_runtime_can_record() {
        let recorder = Arc::new(Recorder::new(Handle::current()));
        let audio = Arc::new(TestAudio::default());
        std::thread::spawn({
            let recorder = recorder.clone();
            move || {
                recorder.set_warm_microphone(audio.clone(), None, true, true)?;
                recorder.start(audio, None, "test".into())
            }
        })
        .join()
        .unwrap()
        .unwrap();
        recorder.cancel("test").await.unwrap();
    }

    /// Holding the mute key leaves what the microphone hears out of the
    /// dictation, and the next dictation starts unmuted.
    #[tokio::test]
    async fn a_muted_dictation_keeps_nothing_and_the_next_starts_unmuted() {
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        recorder.start(audio.clone(), None, "test".into()).unwrap();
        recorder.set_muted(true);
        tokio::time::sleep(Duration::from_millis(20)).await;
        let muted = recorder.stop("test").await.unwrap();
        assert_eq!(muted.duration_ms, 0);
        recorder.discard(muted.file_path).unwrap();

        recorder.start(audio, None, "test".into()).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let heard = recorder.stop("test").await.unwrap();
        assert!(heard.duration_ms > 0);
        recorder.discard(heard.file_path).unwrap();
    }

    /// A microphone failing mid-dictation used to abort it and lose its
    /// audio: the recording now ends there, says so, and stops as usual with
    /// what was captured. Too little of it still fails the dictation.
    #[tokio::test]
    async fn a_failing_microphone_keeps_what_it_captured() {
        let interrupted = Arc::new(AtomicBool::new(false));
        let heard = interrupted.clone();
        let audio = Arc::new(TestAudio::default());
        audio.fail_after.store(20, Ordering::SeqCst);
        let recorder = Recorder::new(Handle::current());
        recorder
            .start_with_feedback(
                audio.clone(),
                None,
                "test".into(),
                Feedback {
                    updates: Some(Arc::new(move |update| {
                        if matches!(update, RecordingUpdate::Interrupted) {
                            heard.store(true, Ordering::SeqCst);
                        }
                        true
                    })),
                    ..Feedback::default()
                },
            )
            .unwrap();
        until(|| interrupted.load(Ordering::SeqCst)).await;

        let recorded = recorder.stop("test").await.unwrap();
        assert!(recorded.interrupted);
        assert_eq!(
            hound::WavReader::open(&recorded.file_path)
                .unwrap()
                .duration(),
            20 * CHUNK_SIZE as u32
        );
        recorder.discard(recorded.file_path).unwrap();

        audio.fail_after.store(1, Ordering::SeqCst);
        recorder.start(audio.clone(), None, "test".into()).unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
        assert!(matches!(
            recorder.stop("test").await,
            Err(Error::Capture(_))
        ));
    }

    #[tokio::test]
    async fn another_owner_cannot_stop_or_cancel_a_recording() {
        let recorder = Recorder::new(Handle::current());
        recorder
            .start(Arc::new(TestAudio::default()), None, "chat".into())
            .unwrap();
        assert!(matches!(
            recorder.stop("system").await,
            Err(Error::AlreadyRecording)
        ));
        assert!(matches!(
            recorder.cancel("system").await,
            Err(Error::AlreadyRecording)
        ));
        recorder.cancel("chat").await.unwrap();
        recorder
            .start(Arc::new(TestAudio::default()), None, "system".into())
            .unwrap();
        recorder.cancel("system").await.unwrap();
    }

    #[tokio::test]
    async fn a_dictation_takes_the_microphone_from_a_voice_conversation() {
        let yielded = Arc::new(AtomicBool::new(false));
        let received = yielded.clone();
        let updates = Arc::new(move |update| {
            if matches!(update, RecordingUpdate::Yielded) {
                received.store(true, Ordering::SeqCst);
            }
            true
        });
        let turn = |updates| Feedback {
            updates,
            voice_turn: Some(VoiceTurn {
                without_echo: false,
            }),
            ..Feedback::default()
        };
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        recorder
            .start_with_feedback(audio.clone(), None, "voice".into(), turn(Some(updates)))
            .unwrap();
        recorder.start(audio.clone(), None, "test".into()).unwrap();
        assert!(yielded.load(Ordering::SeqCst));
        assert!(matches!(
            recorder.start_with_feedback(audio, None, "voice".into(), turn(None)),
            Err(Error::AlreadyRecording)
        ));
        recorder.cancel("test").await.unwrap();
    }

    #[tokio::test]
    async fn preview_failure_does_not_interrupt_wav_capture() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let failed = Arc::new(AtomicBool::new(false));
        let received = failed.clone();
        let updates = Arc::new(move |update| {
            if matches!(update, RecordingUpdate::PreviewUnavailable) {
                received.store(true, Ordering::SeqCst);
            }
            true
        });
        let recorder = Recorder::new(Handle::current());
        recorder
            .start_with_feedback(
                Arc::new(TestAudio::default()),
                None,
                "test".into(),
                Feedback {
                    preview: Some(PreviewConfig {
                        provider: "unsupported".into(),
                        base_url: "http://localhost".into(),
                        api_key: String::new(),
                        params: Default::default(),
                        stop_phrase: None,
                        faster: false,
                    }),
                    updates: Some(updates),
                    ..Feedback::default()
                },
            )
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while !failed.load(Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let recorded = recorder.stop("test").await.unwrap();
        assert!(recorded.duration_ms > 0);
        recorder.discard(recorded.file_path).unwrap();
    }

    /// The HUD's auto level reads raw loudness; the old feed scaled the RMS
    /// by 8 and pinned ordinary speech at full.
    #[tokio::test]
    async fn the_hud_meter_gets_each_buffers_raw_rms() {
        let levels = Arc::new(Mutex::new(Vec::new()));
        let heard = levels.clone();
        let recorder = Recorder::new(Handle::current());
        recorder
            .start_with_feedback(
                Arc::new(TestAudio::default()),
                None,
                "test".into(),
                Feedback {
                    meter: Some(Arc::new(move |rms| heard.lock().unwrap().push(rms))),
                    ..Feedback::default()
                },
            )
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        recorder.cancel("test").await.unwrap();
        let levels = levels.lock().unwrap();
        assert!(!levels.is_empty());
        assert!(levels.iter().all(|rms| (rms - 0.25).abs() < 1e-6));
    }

    /// Dictations overlap: the next capture opens the microphone while the
    /// last one still waits on its live transcript, other audio comes back
    /// before that transcript does, and no capture touches a recording
    /// another one left for transcription.
    #[tokio::test]
    async fn a_new_capture_starts_while_earlier_recordings_are_pending() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (reply, replied) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            ws.next().await.unwrap().unwrap();
            ws.send(Message::Text(r#"{"status":"auth"}"#.into()))
                .await
                .unwrap();
            while let Some(Ok(message)) = ws.next().await {
                if message
                    .into_text()
                    .is_ok_and(|text| text.contains("commit"))
                {
                    break;
                }
            }
            replied.await.unwrap();
            ws.send(Message::Text(
                r#"{"status":"text","final":true,"body":{"text":"First."}}"#.into(),
            ))
            .await
            .unwrap();
        });
        let audio = Arc::new(TestAudio::default());
        let recorder = Arc::new(Recorder::new(Handle::current()));
        let ended = Arc::new(AtomicBool::new(false));
        let heard = ended.clone();
        recorder
            .start_with_feedback(
                audio.clone(),
                None,
                "system".into(),
                Feedback {
                    preview: Some(PreviewConfig {
                        provider: "wisprflow".into(),
                        base_url: format!("http://{address}"),
                        api_key: "test".into(),
                        params: Default::default(),
                        stop_phrase: None,
                        faster: false,
                    }),
                    updates: Some(Arc::new(move |update| {
                        if matches!(update, RecordingUpdate::Ended) {
                            heard.store(true, Ordering::SeqCst);
                        }
                        true
                    })),
                    environment: Some(RecordingEnvironment {
                        config: anlg_recording_environment::Config {
                            behavior: anlg_recording_environment::AudioBehavior::Nothing,
                            prevent_sleep: false,
                            speakers_only: false,
                        },
                        delay_ms: 0,
                    }),
                    ..Feedback::default()
                },
            )
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let first = tokio::spawn({
            let recorder = recorder.clone();
            async move { recorder.stop("system").await }
        });
        tokio::time::timeout(Duration::from_secs(1), async {
            while audio.open.load(Ordering::SeqCst) > 0 || !ended.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(!first.is_finished());

        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let second = recorder.stop("system").await.unwrap();
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        recorder.cancel("system").await.unwrap();

        reply.send(()).unwrap();
        let first = tokio::time::timeout(Duration::from_secs(3), first)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(first.transcript.as_deref(), Some("First."));
        assert_ne!(first.file_path, second.file_path);
        recorder.discard(first.file_path.clone()).unwrap();
        assert!(!Path::new(&first.file_path).exists());
        assert!(
            hound::WavReader::open(&second.file_path)
                .unwrap()
                .duration()
                > 0
        );
        recorder.discard(second.file_path).unwrap();
        server.await.unwrap();
    }

    async fn until(condition: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(1), async {
            while !condition() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
    }

    fn meter() -> (
        Arc<Mutex<Vec<LevelUpdate>>>,
        impl Fn(LevelUpdate) -> bool + Send + 'static,
    ) {
        let updates = Arc::new(Mutex::new(Vec::new()));
        let heard = updates.clone();
        (updates, move |update| {
            heard.lock().unwrap().push(update);
            true
        })
    }

    /// The Settings meter measures the microphone and lets go of it when
    /// stopped, when nobody stops it, and when a dictation needs it.
    #[tokio::test]
    async fn the_level_meter_releases_the_microphone() {
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        let ended = |updates: &Arc<Mutex<Vec<LevelUpdate>>>| {
            updates.lock().unwrap().last() == Some(&LevelUpdate::Ended)
        };

        let (updates, emit) = meter();
        let source = recorder
            .monitor_level(audio.as_ref(), None, emit, Duration::from_secs(60))
            .unwrap();
        assert_eq!(source, LevelSource::Microphone);
        until(|| {
            updates
                .lock()
                .unwrap()
                .iter()
                .any(|update| matches!(update, LevelUpdate::Level { .. }))
        })
        .await;
        recorder.stop_level();
        until(|| ended(&updates) && audio.open.load(Ordering::SeqCst) == 0).await;

        let (updates, emit) = meter();
        recorder
            .monitor_level(audio.as_ref(), None, emit, Duration::from_millis(20))
            .unwrap();
        until(|| ended(&updates) && audio.open.load(Ordering::SeqCst) == 0).await;

        let (updates, emit) = meter();
        recorder
            .monitor_level(audio.as_ref(), None, emit, Duration::from_secs(60))
            .unwrap();
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        until(|| ended(&updates) && audio.open.load(Ordering::SeqCst) == 1).await;
        let (updates, emit) = meter();
        assert_eq!(
            recorder
                .monitor_level(audio.as_ref(), None, emit, Duration::from_secs(60))
                .unwrap(),
            LevelSource::InUse
        );
        assert!(ended(&updates));
        recorder.cancel("system").await.unwrap();

        recorder
            .set_warm_microphone(audio.clone(), None, true, true)
            .unwrap();
        let (_, emit) = meter();
        assert_eq!(
            recorder
                .monitor_level(audio.as_ref(), None, emit, Duration::from_secs(60))
                .unwrap(),
            LevelSource::OpenMicrophone
        );
        assert_eq!(audio.open.load(Ordering::SeqCst), 1);
        recorder.stop_level();
    }

    /// Turning "Keep microphone ready" off or changing the microphone while
    /// dictating waits for the dictation to end instead of cutting it off.
    #[tokio::test]
    async fn closing_the_open_microphone_mid_dictation_waits_for_it_to_end() {
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_warm_microphone(audio.clone(), None, true, true)
            .unwrap();
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        recorder
            .set_warm_microphone(audio.clone(), None, true, false)
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(audio.open.load(Ordering::SeqCst), 1);
        let recorded = recorder.stop("system").await.unwrap();
        assert!(recorded.duration_ms > 0);
        recorder.discard(recorded.file_path).unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
    }

    /// An open microphone whose stream fails opens again on its own.
    #[tokio::test]
    async fn the_open_microphone_opens_again_after_a_stream_error() {
        let audio = Arc::new(TestAudio::default());
        audio.fail_first.store(true, Ordering::SeqCst);
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_warm_microphone(audio.clone(), None, true, true)
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while audio.opened.load(Ordering::SeqCst) < 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        recorder
            .set_warm_microphone(audio.clone(), None, true, false)
            .unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
    }

    /// A microphone that keeps failing but works again in between keeps
    /// opening again: only failures in a row give up.
    #[tokio::test]
    async fn the_open_microphone_keeps_recovering_from_stream_errors() {
        let audio = Arc::new(TestAudio::default());
        audio.fail_every.store(true, Ordering::SeqCst);
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_warm_microphone(audio.clone(), None, true, true)
            .unwrap();
        let attempts = crate::warm::MAX_REOPENS as usize + 3;
        tokio::time::timeout(Duration::from_secs(3), async {
            while audio.opened.load(Ordering::SeqCst) < attempts {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        recorder
            .set_warm_microphone(audio.clone(), None, true, false)
            .unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
    }

    /// A microphone left delivering only zeros opens again, so its device
    /// can renegotiate its sample rate.
    #[tokio::test]
    async fn the_open_microphone_opens_again_after_digital_silence() {
        let audio = Arc::new(TestAudio::default());
        audio.zeros.store(true, Ordering::SeqCst);
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_warm_microphone(audio.clone(), None, true, true)
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while audio.opened.load(Ordering::SeqCst) < 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        recorder
            .set_warm_microphone(audio.clone(), None, true, false)
            .unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
    }

    /// Kept open after a dictation, the microphone serves the next one
    /// without opening again and closes once its time is up. Voice isolation
    /// the system can't give records the normal way.
    #[tokio::test]
    async fn the_microphone_stays_open_for_a_while_after_a_dictation() {
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_microphone_options(Some(Duration::from_millis(200)), true, false, false)
            .unwrap();
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let first = recorder.stop("system").await.unwrap();
        assert!(first.duration_ms > 0);
        recorder.discard(first.file_path).unwrap();
        assert_eq!(audio.open.load(Ordering::SeqCst), 1);

        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        assert_eq!(audio.opened.load(Ordering::SeqCst), 1);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(audio.open.load(Ordering::SeqCst), 1);
        recorder.cancel("system").await.unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
    }

    #[tokio::test]
    async fn a_dictation_started_while_the_last_one_finishes_keeps_the_microphone_open() {
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_microphone_options(Some(Duration::from_millis(100)), false, false, false)
            .unwrap();
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        // The next dictation starts while the last one's text is still being
        // transcribed.
        let first = recorder.active.lock().unwrap().take().unwrap();
        let ended = recorder.generation();
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        first.cancellation.cancel();
        let _ = first.task.await;
        recorder.release_later(ended);
        tokio::time::sleep(Duration::from_millis(200)).await;

        recorder.cancel("system").await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(audio.open.load(Ordering::SeqCst), 1);
        until(|| audio.open.load(Ordering::SeqCst) == 0).await;
    }

    /// Windows reports no change of default input, so a dictation finds it
    /// itself: it records from the new default and the open microphone
    /// moves there for the next one.
    #[tokio::test]
    async fn the_open_microphone_follows_a_new_default_input() {
        let audio = Arc::new(TestAudio::default());
        let recorder = Recorder::new(Handle::current());
        recorder
            .set_warm_microphone(audio.clone(), None, true, true)
            .unwrap();
        *audio.default.lock().unwrap() = Some("headset".into());
        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        until(|| audio.opened.load(Ordering::SeqCst) == 3).await;
        recorder.cancel("system").await.unwrap();
        until(|| audio.open.load(Ordering::SeqCst) == 1).await;

        recorder
            .start(audio.clone(), None, "system".into())
            .unwrap();
        assert_eq!(audio.opened.load(Ordering::SeqCst), 3);
        recorder.cancel("system").await.unwrap();
    }

    #[tokio::test]
    async fn rejects_parallel_recordings() {
        let recorder = Recorder::new(Handle::current());
        recorder
            .start(Arc::new(TestAudio::default()), None, "test".into())
            .unwrap();

        assert!(matches!(
            recorder.start(Arc::new(TestAudio::default()), None, "test".into()),
            Err(Error::AlreadyRecording)
        ));

        recorder.cancel("test").await.unwrap();
    }

    #[tokio::test]
    async fn faster_live_text_streams_50_ms_packets() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            loop {
                if let Message::Binary(bytes) = ws.next().await.unwrap().unwrap() {
                    break bytes.len();
                }
            }
        });
        let recorder = Recorder::new(Handle::current());
        recorder
            .start_with_feedback(
                Arc::new(TestAudio::default()),
                None,
                "test".into(),
                Feedback {
                    preview: Some(PreviewConfig {
                        provider: "deepgram".into(),
                        base_url: format!("http://{address}"),
                        api_key: "test".into(),
                        params: Default::default(),
                        stop_phrase: None,
                        faster: true,
                    }),
                    updates: Some(Arc::new(|_| true)),
                    ..Feedback::default()
                },
            )
            .unwrap();
        let bytes = tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bytes, FAST_PREVIEW_CHUNK_SIZE * 2);
        recorder.cancel("test").await.unwrap();
    }
}
