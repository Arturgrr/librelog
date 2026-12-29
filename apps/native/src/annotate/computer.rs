use std::{path::PathBuf, sync::Arc, time::Duration};

use anlg_annotate_engine::{
    Annotate, AnnotateEvent, Finalized, Host, InkMode, Listed, Microphone, Started, Status,
    Stopped, TranscriptInput, VideoImport,
};
use anlg_annotate_runtime::{
    Event, Failure, Place, PlaceTarget, ScreenAccess, narration_microphone,
};
use anlg_audio::AudioProvider;
use anlg_dictation_core::context::ContextExclusions;
use anlg_dictation_engine::{
    front_place::{self, FrontPlace},
    insertion,
    return_to_app::ReturnTarget,
};
use anlg_global_shortcuts::ActionShortcut;
use anlg_listener_core::actors::{RootActor, RootMsg, SourceActor, SourceMsg};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
    future::BoxFuture,
};
use ractor::{ActorRef, registry, rpc::CallResult};
use tokio::runtime::Handle;

use super::{
    Message,
    outside::{Answer, Hold, Outside, Recording},
    stopped,
};
use crate::{
    dictation::{Desktop as _, ThisComputer},
    hotkeys::Hotkeys,
    store::{AnnotateKeys, AnnotateMicrophone, Kept},
};

/// How long the recorder of meetings may take to say which microphone it has.
const MEETING_ANSWERS: Duration = Duration::from_secs(1);

/// The computer that this runs on.
pub struct Computer {
    engine: Annotate,
    audio: Arc<dyn AudioProvider>,
    holds: UnboundedSender<Hold>,
}

impl Computer {
    /// Has to be called on the main thread.
    pub fn new(
        audio: Arc<dyn AudioProvider>,
        root: PathBuf,
        hotkeys: &Arc<Hotkeys>,
        runtime: &Handle,
        messages: UnboundedSender<Message>,
        #[cfg(target_os = "linux")] windows: Arc<super::windows::AppWindows>,
    ) -> Arc<Self> {
        let heard = messages.clone();
        hotkeys.listen(move |event| {
            let _ = heard.unbounded_send(Message::Shortcut(event.clone()));
        });
        let (holds, mut asked) = unbounded();
        let (keys, answers) = (hotkeys.clone(), messages.clone());
        let (let_go, mut let_goes) = unbounded();
        hotkeys.on_let_go(move |on, done| {
            let _ = let_go.unbounded_send((on, done));
        });
        runtime.spawn(async move {
            let (mut chosen, mut is_let_go) = (AnnotateKeys::default(), false);
            loop {
                let change = futures::select! {
                    asked = let_goes.next() => {
                        let Some((on, done)) = asked else { return };
                        is_let_go = on;
                        let held = if on { Default::default() } else { chosen.clone() };
                        if let Err(problem) = apply(&keys, Hold::Keys(held)).await {
                            let _ = answers.unbounded_send(Message::NotHeld(problem));
                        }
                        let _ = done.send(());
                        continue;
                    }
                    change = asked.next() => change,
                };
                let Some(change) = change else { return };
                if let Hold::Keys(new) = &change {
                    chosen = new.clone();
                    if is_let_go {
                        continue;
                    }
                }
                let is_new = matches!(change, Hold::Keys(_));
                match apply(&keys, change).await {
                    Err(problem) if is_new => {
                        let _ = answers.unbounded_send(Message::NotHeld(problem));
                    }
                    Err(error) => tracing::warn!(error, "a key of an annotation"),
                    Ok(()) => {}
                }
            }
        });
        let host = EngineHost {
            messages,
            holds: holds.clone(),
            #[cfg(target_os = "linux")]
            windows: windows.clone(),
        };
        let engine = Annotate::new(host, root, runtime);
        #[cfg(target_os = "linux")]
        if let Some(overlay) = engine.overlay() {
            windows.draw(overlay.clone());
        }
        Arc::new(Self {
            engine,
            audio,
            holds,
        })
    }

    fn ask<T, F>(&self, work: impl FnOnce(Annotate) -> F + Send + 'static) -> Answer<T>
    where
        F: Future<Output = Result<T, anlg_annotate_engine::Error>> + Send,
    {
        let engine = self.engine.clone();
        async move { work(engine).await.map_err(|error| error.to_string()) }.boxed()
    }
}

async fn apply(hotkeys: &Hotkeys, change: Hold) -> Result<(), String> {
    let shortcuts = &hotkeys.shortcuts;
    match change {
        Hold::Keys(keys) => {
            let more = |id: &str, keys: &[String]| {
                let id = id.to_owned();
                let more = keys.iter().skip(1).map(move |shortcut| ActionShortcut {
                    id: id.clone(),
                    shortcut: shortcut.clone(),
                });
                more.collect::<Vec<_>>()
            };
            let mut actions = more("alternative:annotate", &keys.start);
            actions.extend(more("alternative:annotate-paste", &keys.paste));
            let first = |keys: Vec<String>| keys.into_iter().next();
            let main = shortcuts
                .configure_annotate(first(keys.start), first(keys.paste), keys.pen)
                .await;
            main.and(hotkeys.set_actions("annotate", actions).await)
        }
        Hold::Recording(on) => shortcuts.set_annotate_recording(on).await,
        Hold::Pen(on) => shortcuts.set_annotate_pen(on).await,
        Hold::Escape(on) => shortcuts.set_annotate_escape(on).await,
    }
}

struct EngineHost {
    messages: UnboundedSender<Message>,
    holds: UnboundedSender<Hold>,
    #[cfg(target_os = "linux")]
    windows: Arc<super::windows::AppWindows>,
}

impl Host for EngineHost {
    fn emit(&self, event: AnnotateEvent) {
        let event = match event {
            AnnotateEvent::Stopped { stopped: it } => Event::Ended(stopped(it)),
            AnnotateEvent::Discarded => Event::Discarded,
            AnnotateEvent::Failed { message } => Event::Failed(Failure::of(&message)),
            AnnotateEvent::Narration { heard } => Event::Narration { heard },
            AnnotateEvent::Ink { .. } => return,
        };
        let _ = self.messages.unbounded_send(Message::Core(event));
    }

    fn hold_escape(&self, on: bool) {
        let _ = self.holds.unbounded_send(Hold::Escape(on));
    }

    fn hold_pen(&self, recording: bool) {
        let _ = self.holds.unbounded_send(Hold::Pen(recording));
    }

    #[cfg(target_os = "linux")]
    fn windows(&self) -> Arc<dyn anlg_annotate_engine::overlay::Windows> {
        self.windows.clone()
    }

    #[cfg(target_os = "linux")]
    fn recorder(
        &self,
        token_file: &std::path::Path,
    ) -> std::io::Result<anlg_annotate_engine::Recorder> {
        anlg_annotate_engine::capture::recorder(token_file, area_picker)
    }
}

#[cfg(target_os = "linux")]
use anlg_annotate_engine::capture::AreaPicker;

#[cfg(target_os = "linux")]
static AREA_PICKER: std::sync::Mutex<Option<Arc<dyn AreaPicker>>> = std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
fn area_picker() -> Option<Arc<dyn AreaPicker>> {
    let picker = AREA_PICKER.lock();
    picker
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Where an area to record is picked: the selector of the screenshots. Without
/// one the whole screen is recorded.
#[cfg(target_os = "linux")]
pub fn set_area_picker(picker: Arc<dyn AreaPicker>) {
    *AREA_PICKER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(picker);
}

/// The one a meeting is being recorded with.
async fn microphone_of_the_meeting() -> Option<String> {
    let root: ActorRef<RootMsg> = registry::where_is(RootActor::name())?.into();
    let snapshot = root.call(RootMsg::GetSnapshot, Some(MEETING_ANSWERS)).await;
    let Ok(CallResult::Success(snapshot)) = snapshot else {
        return None;
    };
    let source = registry::where_is(SourceActor::name(&snapshot.active_session_id?))?;
    let source: ActorRef<SourceMsg> = source.into();
    match source
        .call(SourceMsg::GetMicDevice, Some(MEETING_ANSWERS))
        .await
    {
        Ok(CallResult::Success(device)) => device,
        _ => None,
    }
}

async fn chosen_microphone(
    audio: Arc<dyn AudioProvider>,
    rules: AnnotateMicrophone,
) -> Option<String> {
    if rules.order.is_empty() {
        return rules.chosen;
    }
    let connected = tokio::task::spawn_blocking(move || audio.list_mic_devices());
    let connected = connected.await.unwrap_or_default();
    let mut order = rules.order.into_iter();
    order.find(|name| connected.contains(name)).or(rules.chosen)
}

fn place(front: FrontPlace) -> Place {
    Place {
        key: front.key,
        app: front.app,
        title: front.title,
        target: PlaceTarget {
            pid: front.target.pid,
            window: front.target.window,
        },
    }
}

impl Outside for Computer {
    fn screen_access(&self) -> Answer<ScreenAccess> {
        self.ask(|engine| async move { Ok(ScreenAccess::of(&engine.screen_recording().await?)) })
    }

    fn ask_for_screen(&self) -> Answer<()> {
        self.ask(|engine| async move { engine.request_screen_recording().await.map(drop) })
    }

    fn open_screen_settings(&self) -> Answer<()> {
        self.ask(|engine| async move { engine.open_screen_recording_settings().await })
    }

    /// Only macOS asks the person; elsewhere a microphone that doesn't open is
    /// tried again while the screen records.
    fn may_hear(&self) -> BoxFuture<'static, bool> {
        if !cfg!(target_os = "macos") {
            return async { true }.boxed();
        }
        let audio = self.audio.clone();
        async move {
            let opens = tokio::task::spawn_blocking(move || audio.probe_mic(None).is_ok());
            opens.await.unwrap_or(false)
        }
        .boxed()
    }

    fn start(&self, recording: Recording) -> Answer<Started> {
        let audio = self.audio.clone();
        self.ask(move |engine| async move {
            let choices = recording.choices;
            let microphone = if recording.narrate {
                let rules = choices.microphone.clone();
                let avoid_bluetooth = rules.avoid_bluetooth;
                let device = narration_microphone(
                    microphone_of_the_meeting().await,
                    chosen_microphone(audio.clone(), rules).await,
                );
                Some(Microphone::new(audio, device, avoid_bluetooth))
            } else {
                None
            };
            let options = choices.options.clone();
            engine
                .start(microphone, Some(recording.labels), options)
                .await
        })
    }

    fn import(&self, video: VideoImport) -> Answer<Stopped> {
        self.ask(|engine| async move { engine.import(video).await })
    }

    fn stop(&self) -> Answer<Stopped> {
        self.ask(|engine| async move { engine.stop().await })
    }

    fn finalize(&self, id: String, transcript: Option<TranscriptInput>) -> Answer<Finalized> {
        self.ask(|engine| async move { engine.finalize(&id, transcript).await })
    }

    fn cancel(&self) -> Answer<()> {
        self.ask(|engine| async move { engine.cancel().await })
    }

    fn set_ink(&self, on: bool) -> Result<(), String> {
        let mode = if on { InkMode::Hover } else { InkMode::Off };
        self.engine
            .set_ink_mode(mode)
            .map_err(|error| error.to_string())
    }

    fn toggle_pen(&self) -> Result<(), String> {
        self.engine.toggle_pen().map_err(|error| error.to_string())
    }

    fn status(&self) -> Status {
        self.engine.status()
    }

    fn latest(&self) -> Answer<Option<Finalized>> {
        self.ask(|engine| async move { engine.latest().await })
    }

    fn list(&self) -> Answer<Vec<Listed>> {
        self.ask(|engine| async move { engine.list().await })
    }

    fn keep(&self, kept: Kept) -> BoxFuture<'static, ()> {
        let engine = self.engine.clone();
        async move { engine.set_retention(kept.into()).await }.boxed()
    }

    fn shutdown(&self) -> BoxFuture<'static, ()> {
        let engine = self.engine.clone();
        async move { engine.shutdown().await }.boxed()
    }

    fn copy(&self, text: String) -> Answer<()> {
        let copied = ThisComputer.copy(text);
        async move { copied.await.map_err(|error| error.to_string()) }.boxed()
    }

    fn insert(&self, text: String) -> Answer<()> {
        async move {
            insertion::insertable(&text)?;
            insertion::insert(text).await
        }
        .boxed()
    }

    fn place_in_front(
        &self,
        exclusions: Option<ContextExclusions>,
    ) -> BoxFuture<'static, Option<Place>> {
        async move { front_place::read(exclusions).await.map(place) }.boxed()
    }

    fn paste_into(&self, texts: Vec<String>, place: Place) -> Answer<()> {
        async move {
            for text in &texts {
                insertion::insertable(text)?;
            }
            let place = FrontPlace {
                key: place.key,
                app: place.app,
                title: place.title,
                target: ReturnTarget {
                    pid: place.target.pid,
                    window: place.target.window,
                },
            };
            front_place::paste(texts, place).await
        }
        .boxed()
    }

    fn hold(&self, change: Hold) {
        let _ = self.holds.unbounded_send(change);
    }
}
