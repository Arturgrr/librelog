use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anlg_annotate_engine::{
    Finalized, Listed, Phase, Started, Status, Stopped, TranscriptInput, VideoImport,
};
use anlg_annotate_runtime::{Event, Place, ScreenAccess};
use anlg_dictation_core::context::ContextExclusions;
use futures::{FutureExt as _, channel::mpsc::UnboundedSender, future::BoxFuture};

use super::{Answer, Hold, Message, Outside, Recording};
use crate::{audio::testing::write_call, store::Kept};

/// What a made up computer has and what was done to it.
pub struct Desk {
    pub access: ScreenAccess,
    /// What the person answers when they are asked for the screen.
    pub then_access: ScreenAccess,
    pub deaf: bool,
    /// Why nothing records.
    pub refuses: Option<String>,
    /// How often an annotation can't be written.
    pub fails_to_write: usize,
    pub front: Option<Place>,
    /// The windows that were there are closed.
    pub gone: bool,

    pub phase: Phase,
    pub recordings: Vec<Recording>,
    pub videos: Vec<VideoImport>,
    pub written: Vec<(String, Option<TranscriptInput>)>,
    pub made: Vec<Finalized>,
    /// Those of before.
    pub listed: Vec<Listed>,
    pub ink: Vec<bool>,
    pub cancelled: usize,
    pub kept: Vec<Kept>,
    pub copied: Option<String>,
    pub typed: Vec<String>,
    pub pasted: Vec<(Vec<String>, Place)>,
    pub settings_opened: usize,
    pub held: Vec<Hold>,
    folder: Option<PathBuf>,
    messages: Option<UnboundedSender<Message>>,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            access: ScreenAccess::Granted,
            then_access: ScreenAccess::Granted,
            deaf: false,
            refuses: None,
            fails_to_write: 0,
            front: None,
            gone: false,
            phase: Phase::Idle,
            recordings: Vec::new(),
            videos: Vec::new(),
            written: Vec::new(),
            made: Vec::new(),
            listed: Vec::new(),
            ink: Vec::new(),
            cancelled: 0,
            kept: Vec::new(),
            copied: None,
            typed: Vec::new(),
            pasted: Vec::new(),
            settings_opened: 0,
            held: Vec::new(),
            folder: None,
            messages: None,
        }
    }
}

/// A computer that touches nothing of the one it runs on.
#[derive(Clone, Default)]
pub struct FakeOutside(Arc<Mutex<Desk>>);

impl FakeOutside {
    pub fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Itself, for `annotate::install`.
    pub fn listen(&self, messages: UnboundedSender<Message>) -> Arc<dyn Outside> {
        self.desk().messages = Some(messages);
        Arc::new(self.clone())
    }

    /// Where the narrations are. Without it there are none.
    pub fn records_in(&self, folder: PathBuf) {
        self.desk().folder = Some(folder);
    }

    fn tell(&self, message: Message) {
        if let Some(messages) = &self.desk().messages {
            let _ = messages.unbounded_send(message);
        }
    }

    pub fn press(&self, event: anlg_global_shortcuts::Event) {
        self.tell(Message::Shortcut(event));
    }

    /// The recording did something by itself.
    pub fn happens(&self, event: Event) {
        self.tell(Message::Core(event));
    }

    fn now<T: Send + 'static>(&self, look: impl FnOnce(&mut Desk) -> T) -> BoxFuture<'static, T> {
        let found = look(&mut self.desk());
        async { found }.boxed()
    }
}

impl Desk {
    fn stopped(&mut self) -> Result<Stopped, String> {
        self.phase = Phase::Finishing;
        let id = format!("a{}", self.recordings.len() + self.videos.len());
        let audio = self.folder.as_ref().map(|it| it.join(format!("{id}.wav")));
        if let Some(audio) = &audio {
            write_call(audio, 2).map_err(|error| error.to_string())?;
        }
        Ok(Stopped {
            id,
            dir: String::new(),
            audio_path: audio.map(|it| it.to_string_lossy().into_owned()),
            duration_ms: 2_000,
            ended_by: "stop".into(),
            warnings: Vec::new(),
        })
    }
}

impl Outside for FakeOutside {
    fn screen_access(&self) -> Answer<ScreenAccess> {
        self.now(|it| Ok(it.access))
    }

    fn ask_for_screen(&self) -> Answer<()> {
        self.now(|it| {
            it.access = it.then_access;
            Ok(())
        })
    }

    fn open_screen_settings(&self) -> Answer<()> {
        self.now(|it| {
            it.settings_opened += 1;
            Ok(())
        })
    }

    fn may_hear(&self) -> BoxFuture<'static, bool> {
        self.now(|it| !it.deaf)
    }

    fn start(&self, recording: Recording) -> Answer<Started> {
        self.now(|it| {
            if let Some(why) = it.refuses.clone() {
                return Err(why);
            }
            it.phase = Phase::Recording;
            let narration = recording.narrate;
            it.recordings.push(recording);
            Ok(Started {
                id: format!("a{}", it.recordings.len() + it.videos.len()),
                dir: String::new(),
                narration,
            })
        })
    }

    fn import(&self, video: VideoImport) -> Answer<Stopped> {
        self.now(|it| {
            it.videos.push(video);
            it.stopped()
        })
    }

    fn stop(&self) -> Answer<Stopped> {
        self.now(Desk::stopped)
    }

    fn finalize(&self, id: String, transcript: Option<TranscriptInput>) -> Answer<Finalized> {
        self.now(|it| {
            it.written.push((id.clone(), transcript.clone()));
            if it.fails_to_write > 0 {
                it.fails_to_write -= 1;
                return Err("Could not write the annotation: the disk is full".into());
            }
            it.phase = Phase::Idle;
            let said = transcript.map_or("nothing".into(), |it| it.text);
            let made = Finalized {
                summary: format!("Said: {said}"),
                contact_sheet: format!("/annotations/{id}/contact sheet.png"),
                dir: format!("/annotations/{id}"),
                id,
            };
            it.made.push(made.clone());
            Ok(made)
        })
    }

    fn cancel(&self) -> Answer<()> {
        self.now(|it| {
            it.cancelled += 1;
            it.phase = Phase::Idle;
            Ok(())
        })
    }

    fn set_ink(&self, on: bool) -> Result<(), String> {
        self.desk().ink.push(on);
        Ok(())
    }

    fn toggle_pen(&self) -> Result<(), String> {
        let on = self.desk().ink.last() != Some(&true);
        self.set_ink(on)
    }

    /// One that was not written can be tried once more, as the engine does.
    fn status(&self) -> Status {
        let desk = self.desk();
        let waits = desk.phase == Phase::Finishing;
        let last = desk.written.last().filter(|_| waits);
        Status {
            available: true,
            phase: desk.phase,
            stopped: last.map(|(id, _)| Stopped {
                id: id.clone(),
                dir: String::new(),
                audio_path: None,
                duration_ms: 2_000,
                ended_by: "stop".into(),
                warnings: Vec::new(),
            }),
        }
    }

    fn latest(&self) -> Answer<Option<Finalized>> {
        self.now(|it| Ok(it.made.last().cloned()))
    }

    fn list(&self) -> Answer<Vec<Listed>> {
        self.now(|it| {
            let made = it.made.iter().rev().map(|made| Listed {
                id: made.id.clone(),
                dir: made.dir.clone(),
                created_at_ms: 0.,
                duration_ms: 2_000.,
                narration: String::new(),
                summary: made.summary.clone(),
                contact_sheet: made.contact_sheet.clone(),
                video: None,
                frames: Vec::new(),
            });
            Ok(made.chain(it.listed.clone()).collect())
        })
    }

    fn keep(&self, kept: Kept) -> BoxFuture<'static, ()> {
        self.now(|it| it.kept.push(kept))
    }

    fn shutdown(&self) -> BoxFuture<'static, ()> {
        self.now(|it| {
            if it.phase != Phase::Idle {
                it.cancelled += 1;
                it.phase = Phase::Idle;
            }
        })
    }

    fn copy(&self, text: String) -> Answer<()> {
        self.now(|it| {
            it.copied = Some(text);
            Ok(())
        })
    }

    fn insert(&self, text: String) -> Answer<()> {
        self.now(|it| {
            it.typed.push(text);
            Ok(())
        })
    }

    fn place_in_front(&self, _: Option<ContextExclusions>) -> BoxFuture<'static, Option<Place>> {
        self.now(|it| it.front.clone())
    }

    fn paste_into(&self, texts: Vec<String>, place: Place) -> Answer<()> {
        self.now(|it| {
            if it.gone {
                return Err(format!("{} is no longer open.", place.app));
            }
            it.pasted.push((texts, place));
            Ok(())
        })
    }

    fn hold(&self, change: Hold) {
        self.desk().held.push(change);
    }
}
