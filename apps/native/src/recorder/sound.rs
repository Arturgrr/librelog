//! What a recording takes from the computer and does to it: whose sound it
//! records, which microphone, and what it holds until it ends.

use std::{sync::Arc, time::Duration};

use anlg_audio::{SpeakerSourceKind, SpeakerSourceOption};
use anlg_listener_core::actors::SourceMsg;
use gpui::{App, AppContext as _, Context, Global, SharedString, Task};

use super::{Phase, Recorder, RecorderEvent};
use crate::{
    i18n::{fill, tr},
    preferences::preferences,
    store::Settings,
};

/// How often the microphones are looked at while there is an order to follow.
const PAUSE: Duration = Duration::from_secs(3);
const MISSING: &str = "audio_source_missing: ";
const READY: &str = "audio_source_ready";

type Hold = Arc<dyn Fn(bool) -> Box<dyn FnOnce()>>;

/// Keeps the computer awake and, when asked to, what plays paused, until what it
/// returns is called. Without it recording leaves the computer alone.
pub struct HoldsComputer(pub Hold);

impl Global for HoldsComputer {}

#[derive(Default)]
pub(super) struct Sound {
    /// What was picked for one note until its recording ends.
    choice: Option<(String, String)>,
    /// The chosen source, while it can't be heard and everything is recorded.
    missing: bool,
    /// The microphone that is heard.
    pub(super) microphone: Option<String>,
    watch: Option<Task<()>>,
    release: Option<Box<dyn FnOnce()>>,
}

pub(super) fn first_connected(order: &[String], connected: &[String]) -> Option<String> {
    order.iter().find(|name| connected.contains(name)).cloned()
}

fn order(settings: &Settings) -> Vec<String> {
    let order = settings.list("microphone_priority").into_iter();
    order
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect()
}

/// The microphone that a recording moves to: none while its own is connected,
/// so that a preferred one that comes back waits for the next recording.
fn next_microphone(
    current: &str,
    order: &[String],
    connected: &[String],
    chosen: &str,
) -> Option<String> {
    if current.is_empty() || connected.iter().any(|name| name == current) {
        return None;
    }
    let next = first_connected(order, connected).unwrap_or_else(|| chosen.to_owned());
    (next != current).then_some(next)
}

/// As the settings store it.
pub fn source_key(option: &SpeakerSourceOption) -> String {
    let kind = match option.kind {
        SpeakerSourceKind::Device => "device",
        SpeakerSourceKind::App => "app",
    };
    format!("{kind}:{}", option.id)
}

impl Recorder {
    /// Whose sound is recorded into a note, or an empty one for all of it.
    pub fn source_of(&self, note: &str, cx: &App) -> String {
        match &self.sound.choice {
            Some((of, source)) if of == note => source.clone(),
            _ => preferences(cx)
                .read(cx)
                .settings()
                .text("meeting_audio_source"),
        }
    }

    /// Whether the chosen source can't be heard right now.
    pub fn misses_source(&self) -> bool {
        self.sound.missing
    }

    /// Picks whose sound is recorded, also while it records. It lasts until the
    /// recording ends.
    pub fn choose_source(&mut self, note: String, source: String, cx: &mut Context<Self>) {
        self.sound.choice = Some((note, source));
        self.send_source(cx);
        cx.notify();
    }

    /// The outputs and the apps that can be recorded alone.
    pub fn sources(&self, cx: &App) -> Task<Vec<SpeakerSourceOption>> {
        let audio = self.engine.audio.clone();
        cx.background_spawn(async move { audio.speaker_sources() })
    }

    pub(super) fn follow_the_choices(&mut self, cx: &mut Context<Self>) {
        cx.observe(&preferences(cx), |this, _, cx| this.send_source(cx))
            .detach();
        self.send_source(cx);
    }

    fn send_source(&self, cx: &App) {
        let settings = preferences(cx).read(cx).settings();
        let source = match (&self.sound.choice, &self.note) {
            (Some((of, source)), Some(note)) if of == note => source.clone(),
            (Some((_, source)), None) => source.clone(),
            _ => settings.text("meeting_audio_source"),
        };
        self.engine.audio.set_speaker_source(&source);
        self.engine
            .audio
            .set_system_audio_backend(&settings.text("macos_system_audio"));
    }

    pub(super) fn take_the_computer(&mut self, cx: &mut Context<Self>) {
        self.send_source(cx);
        self.sound.missing = false;
        self.sound.microphone = None;
        let pause = preferences(cx)
            .read(cx)
            .settings()
            .is_on("meeting_pause_media");
        self.sound.release = cx.try_global::<HoldsComputer>().map(|hold| (hold.0)(pause));
    }

    pub(super) fn leave_the_computer(&mut self, cx: &mut Context<Self>) {
        let sound = std::mem::take(&mut self.sound);
        if let Some(release) = sound.release {
            release();
        }
        self.send_source(cx);
    }

    /// Whether what went wrong or right was about the chosen source.
    pub(super) fn heard_of_the_source(&mut self, code: &str, cx: &mut Context<Self>) -> bool {
        if code == READY {
            self.sound.missing = false;
        } else if let Some(source) = code.strip_prefix(MISSING) {
            self.sound.missing = true;
            let why = if source.starts_with("device:") {
                tr(
                    "The output device you chose is not connected. Librelog goes back to it when it returns.",
                )
            } else {
                tr(
                    "The app you chose can't be heard. Librelog goes back to it when it plays again.",
                )
            };
            let text = format!("{}. {why}", tr("Recording all computer audio"));
            cx.emit(RecorderEvent::Trouble(text.into()));
        } else {
            return false;
        }
        cx.notify();
        true
    }

    /// Moves to the next microphone of the order when the one it records from is
    /// gone.
    pub(super) fn watch_the_microphone(&mut self, cx: &mut Context<Self>) {
        self.sound.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PAUSE).await;
                let look = this.update(cx, |this, cx| {
                    let order = order(&preferences(cx).read(cx).settings());
                    let looks = this.phase == Phase::Recording && !order.is_empty();
                    let audio = this.engine.audio.clone();
                    looks.then(|| cx.background_spawn(async move { audio.list_mic_devices() }))
                });
                let connected = match look {
                    Ok(Some(look)) => look.await,
                    Ok(None) => continue,
                    Err(_) => return,
                };
                let moved = this.update(cx, |this, cx| this.move_microphone(&connected, cx));
                if moved.is_err() {
                    return;
                }
            }
        }));
    }

    fn move_microphone(&mut self, connected: &[String], cx: &mut Context<Self>) {
        let settings = preferences(cx).read(cx).settings();
        let Some(current) = &self.sound.microphone else {
            return;
        };
        let chosen = settings.text("microphone_device");
        let Some(next) = next_microphone(current, &order(&settings), connected, &chosen) else {
            return;
        };
        let Some(source) = self.source() else { return };
        let device = Some(next.clone()).filter(|name| !name.is_empty());
        if source.cast(SourceMsg::RetryCapture(device)).is_err() {
            return;
        }
        let now: SharedString = if next.is_empty() {
            tr("Recording from the default microphone")
        } else {
            fill(tr("Recording from {next}"), "next", &next)
        };
        let why = tr("The microphone you were using was disconnected.");
        self.sound.microphone = Some(next);
        cx.emit(RecorderEvent::News(format!("{now}. {why}").into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_leaves_its_microphone_only_when_it_is_gone() {
        let names = |names: &[&str]| names.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>();
        let order = names(&["Headset", "Desk"]);
        let next = |current, connected: &[&str], chosen| {
            next_microphone(current, &order, &names(connected), chosen)
        };
        assert_eq!(next("Desk", &["Headset", "Desk"], ""), None);
        assert_eq!(next("Headset", &["Desk"], ""), Some("Desk".into()));
        assert_eq!(
            next("Headset", &["Built-in"], "Built-in"),
            Some("Built-in".into())
        );
        assert_eq!(next("Headset", &["Built-in"], ""), Some(String::new()));
        assert_eq!(next("", &["Built-in"], ""), None);
    }
}
