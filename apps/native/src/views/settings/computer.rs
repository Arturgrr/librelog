//! What the pages ask the computer: its microphones, its speakers and the apps
//! that are open.

use std::{rc::Rc, sync::Arc, time::Duration};

use anlg_audio::{AudioProvider, SpeakerSourceOption, sound_check};
use anlg_dictation_sounds::SoundSet;
use anlg_meeting_detect::detect::{InstalledApp, list_installed_apps};
use futures::{FutureExt as _, StreamExt as _, future::BoxFuture};
use gpui::{Context, Global, Task};

use super::SettingsView;
use crate::store::Store;

/// How often the page looks at what is connected.
const PAUSE: Duration = Duration::from_secs(3);
const RATE: u32 = 16_000;
const LISTEN: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub microphones: Vec<String>,
    pub speakers: Vec<String>,
    pub apps: Vec<String>,
    /// The outputs and the apps that a meeting can record alone.
    pub sources: Vec<SpeakerSourceOption>,
    /// The microphone that would record now, and how many inputs it has.
    pub opened: Option<(String, u16)>,
}

pub trait Computer: Send + Sync {
    /// `microphone` is the chosen one.
    fn look(&self, microphone: Option<String>) -> BoxFuture<'static, Found>;
    fn preview(&self, set: SoundSet, volume: f32);
    /// The loudest moment of the microphone in the next seconds, in dBFS.
    fn hear(&self, _microphone: Option<String>) -> BoxFuture<'static, anyhow::Result<f32>> {
        std::future::ready(Ok(0.)).boxed()
    }
    /// Every app, open or not.
    fn installed(&self) -> BoxFuture<'static, Vec<InstalledApp>>;
}

pub struct ThisComputer(pub Arc<dyn Computer>);

impl Global for ThisComputer {}

pub struct Desktop(pub Arc<dyn AudioProvider>);

impl Computer for Desktop {
    fn look(&self, microphone: Option<String>) -> BoxFuture<'static, Found> {
        let audio = self.0.clone();
        async move {
            let devices = tokio::task::spawn_blocking(move || {
                let mut microphones = audio.list_mic_devices();
                microphones.sort();
                microphones.dedup();
                Found {
                    microphones,
                    speakers: anlg_audio_utils::output_device_names(),
                    apps: Vec::new(),
                    sources: audio.speaker_sources(),
                    opened: audio.mic_channels(microphone).ok(),
                }
            });
            let (devices, apps) =
                tokio::join!(devices, anlg_dictation_engine::target_app::running());
            Found {
                apps: apps.into_iter().map(|app| app.name).collect(),
                ..devices.unwrap_or_default()
            }
        }
        .boxed()
    }

    fn preview(&self, set: SoundSet, volume: f32) {
        anlg_dictation_sounds::preview(set, volume);
    }

    fn hear(&self, microphone: Option<String>) -> BoxFuture<'static, anyhow::Result<f32>> {
        let audio = self.0.clone();
        async move {
            let chunk = anlg_audio_utils::chunk_size_for_stt(RATE);
            let mut stream = audio.open_mic_capture(microphone, RATE, chunk)?;
            let end = tokio::time::Instant::now() + LISTEN;
            let mut samples = Vec::new();
            while let Ok(Some(Ok(frame))) = tokio::time::timeout_at(end, stream.next()).await {
                samples.extend_from_slice(&frame.raw_mic);
            }
            anyhow::ensure!(!samples.is_empty(), "the microphone delivered no sound");
            Ok(sound_check::loudest_dbfs(&samples, RATE))
        }
        .boxed()
    }

    fn installed(&self) -> BoxFuture<'static, Vec<InstalledApp>> {
        async {
            let apps = tokio::task::spawn_blocking(list_installed_apps);
            apps.await.unwrap_or_default()
        }
        .boxed()
    }
}

/// Asked while a page that needs it is open.
#[derive(Default)]
pub struct Looking {
    pub found: Option<Found>,
    task: Option<Task<()>>,
    installed: Rc<Vec<InstalledApp>>,
    list: Option<Task<()>>,
}

impl SettingsView {
    /// Empty until the computer answers.
    pub fn installed_apps(&mut self, cx: &mut Context<Self>) -> Rc<Vec<InstalledApp>> {
        if self.kept.computer.list.is_none()
            && let Some(computer) = cx.try_global::<ThisComputer>()
        {
            let computer = computer.0.clone();
            let list = cx
                .global::<Store>()
                .spawn(|_| async move { computer.installed().await });
            self.kept.computer.list = Some(cx.spawn(async move |this, cx| {
                let found = list.await.unwrap_or_default();
                let _ = this.update(cx, |this, cx| {
                    this.kept.computer.installed = Rc::new(found);
                    cx.notify();
                });
            }));
        }
        self.kept.computer.installed.clone()
    }

    /// Nothing until the computer answers.
    pub fn look_around(&mut self, cx: &mut Context<Self>) -> Option<Found> {
        if self.kept.computer.task.is_none() {
            self.kept.computer.task = Some(cx.spawn(async move |this, cx| {
                loop {
                    let look = this.update(cx, |_, cx| {
                        let computer = cx.try_global::<ThisComputer>()?.0.clone();
                        let microphone = super::form::chosen(cx).text("microphone_device");
                        let microphone = (!microphone.is_empty()).then_some(microphone);
                        Some(
                            cx.global::<Store>()
                                .spawn(|_| async move { computer.look(microphone).await }),
                        )
                    });
                    let Ok(Some(look)) = look else {
                        return;
                    };
                    let Ok(found) = look.await else {
                        return;
                    };
                    let kept = this.update(cx, |this, cx| {
                        if this.kept.computer.found.as_ref() != Some(&found) {
                            this.kept.computer.found = Some(found);
                            cx.notify();
                        }
                    });
                    if kept.is_err() {
                        return;
                    }
                    cx.background_executor().timer(PAUSE).await;
                }
            }));
        }
        self.kept.computer.found.clone()
    }
}
