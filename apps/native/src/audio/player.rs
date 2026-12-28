use std::{
    any::Any,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};

use anlg_audio_utils::{Source as _, open_default_playback_sink, source_from_path};
use anlg_fs_sync_core::audio::{AudioPeaks, PEAKS_PER_CHANNEL, cached_peaks, compute_peaks};
use gpui::{Context, EventEmitter, Global, Task};
use rodio::mixer::Mixer;

use super::stretch::{Controls, Stretched};
use crate::store::Store;

const TICK: Duration = Duration::from_millis(50);

/// Where sounds are played, open for as long as this lives.
pub struct Output {
    pub mixer: Mixer,
    pub stream: Box<dyn Any>,
}

/// Opens the sound card. It is a setting of the app so that tests need none.
#[derive(Clone, Copy)]
pub struct OutputOf(pub fn() -> anyhow::Result<Output>);

impl Global for OutputOf {}

impl OutputOf {
    pub fn the_computer() -> Self {
        Self(|| {
            let stream = open_default_playback_sink()?;
            Ok(Output {
                mixer: stream.mixer().clone(),
                stream: Box::new(stream),
            })
        })
    }
}

struct Start {
    path: PathBuf,
    from: Duration,
    controls: Arc<Controls>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum State {
    #[default]
    Stopped,
    Playing,
    Paused,
}

pub enum PlayerEvent {
    Failed,
}

/// Plays the recording of a meeting.
pub struct Player {
    path: PathBuf,
    peaks: Option<AudioPeaks>,
    state: State,
    position: Duration,
    rate: f32,
    sound: Option<Arc<Controls>>,
    /// Opens files and the sound card, which can take a while.
    starts: Option<mpsc::Sender<Start>>,
    ticks: Task<()>,
    _peaks: Task<()>,
}

impl EventEmitter<PlayerEvent> for Player {}

impl Player {
    /// The shape of the recording is kept in the `waveform` file, if there is one.
    pub fn new(
        path: PathBuf,
        waveform: impl Into<Option<PathBuf>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let waveform = waveform.into();
        let recording = path.clone();
        let read = cx.global::<Store>().spawn(move |_| async move {
            tokio::task::spawn_blocking(move || match waveform {
                Some(waveform) => cached_peaks(&recording, &waveform),
                None => compute_peaks(&recording, PEAKS_PER_CHANNEL),
            })
            .await
        });
        Self {
            path,
            peaks: None,
            state: State::Stopped,
            position: Duration::ZERO,
            rate: 1.,
            sound: None,
            starts: None,
            ticks: Task::ready(()),
            _peaks: cx.spawn(async move |player, cx| match read.await {
                Ok(Ok(Ok(peaks))) => {
                    let _ = player.update(cx, |player, cx| {
                        player.peaks = Some(peaks);
                        cx.notify();
                    });
                }
                failed => tracing::warn!(?failed, "could not read the shape of a recording"),
            }),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn position(&self) -> Duration {
        self.position
    }

    pub fn duration(&self) -> Duration {
        self.peaks.as_ref().map_or(Duration::ZERO, |peaks| {
            Duration::try_from_secs_f64(peaks.duration).unwrap_or_default()
        })
    }

    pub fn peaks(&self) -> Option<&AudioPeaks> {
        self.peaks.as_ref()
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    pub fn set_rate(&mut self, rate: f32, cx: &mut Context<Self>) {
        self.rate = rate;
        if let Some(sound) = &self.sound {
            sound.set_rate(rate);
        }
        cx.notify();
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.state == State::Playing {
            self.pause(cx);
        } else {
            self.play(cx);
        }
    }

    pub fn play(&mut self, cx: &mut Context<Self>) {
        match &self.sound {
            Some(sound) => sound.play(true),
            None => {
                if self.peaks.is_some() && self.position >= self.duration() {
                    self.position = Duration::ZERO;
                }
                self.start(true, cx);
            }
        }
        self.state = State::Playing;
        self.watch(cx);
        cx.notify();
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if self.state == State::Playing
            && let Some(sound) = &self.sound
        {
            sound.play(false);
            self.state = State::Paused;
            self.ticks = Task::ready(());
            cx.notify();
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.end_sound();
        self.position = Duration::ZERO;
        cx.notify();
    }

    pub fn seek(&mut self, position: Duration, cx: &mut Context<Self>) {
        self.position = self.within(position);
        if self.sound.is_some() {
            self.start(self.state == State::Playing, cx);
        }
        cx.notify();
    }

    pub fn play_from(&mut self, position: Duration, cx: &mut Context<Self>) {
        self.seek(position, cx);
        self.play(cx);
    }

    /// The length is only known after the whole file was read once.
    fn within(&self, position: Duration) -> Duration {
        match self.peaks {
            Some(_) => position.min(self.duration()),
            None => position,
        }
    }

    fn end_sound(&mut self) {
        if let Some(sound) = self.sound.take() {
            sound.stop();
        }
        self.state = State::Stopped;
        self.ticks = Task::ready(());
        // Lets go of the sound card.
        self.starts = None;
    }

    fn start(&mut self, playing: bool, cx: &mut Context<Self>) {
        if let Some(sound) = self.sound.take() {
            sound.stop();
        }
        let controls = Controls::new(self.position, playing, self.rate);
        let output = *cx.global::<OutputOf>();
        let starts = self.starts.get_or_insert_with(|| {
            let (sender, receiver) = mpsc::channel();
            std::thread::spawn(move || run(output, receiver));
            sender
        });
        let start = Start {
            path: self.path.clone(),
            from: self.position,
            controls: controls.clone(),
        };
        if starts.send(start).is_err() {
            controls.fail();
        }
        self.sound = Some(controls);
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        self.ticks = cx.spawn(async move |player, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if player.update(cx, Self::tick).is_err() {
                    return;
                }
            }
        });
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(sound) = &self.sound else {
            return;
        };
        if sound.failed() {
            self.end_sound();
            cx.emit(PlayerEvent::Failed);
        } else if sound.finished() {
            self.end_sound();
            self.position = self.duration();
        } else {
            self.position = self.within(sound.position());
        }
        cx.notify();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.end_sound();
    }
}

fn run(output: OutputOf, starts: mpsc::Receiver<Start>) {
    let mut open: Option<Output> = None;
    while let Ok(mut start) = starts.recv() {
        // Only the last of several places asked for in a row.
        while let Ok(later) = starts.try_recv() {
            start = later;
        }
        if start.controls.is_stopped() {
            continue;
        }
        if let Err(error) = begin(output, &mut open, &start) {
            tracing::error!(%error, "could not play a recording");
            start.controls.fail();
        }
    }
}

fn begin(output: OutputOf, open: &mut Option<Output>, start: &Start) -> anyhow::Result<()> {
    if open.is_none() {
        *open = Some((output.0)()?);
    }
    let mut recording = source_from_path(&start.path)?;
    if !start.from.is_zero()
        && let Err(error) = recording.try_seek(start.from)
    {
        tracing::warn!(%error, "reading a recording up to the chosen place");
        recording = source_from_path(&start.path)?;
        let channels = u64::from(recording.channels().get());
        let frames = start.from.as_secs_f64() * f64::from(recording.sample_rate().get());
        let samples = frames as u64 * channels;
        for _ in 0..samples {
            if recording.next().is_none() {
                break;
            }
        }
    }
    let sound = Stretched::new(recording, start.from, start.controls.clone());
    if let Some(output) = open {
        output.mixer.add(sound);
    }
    Ok(())
}
