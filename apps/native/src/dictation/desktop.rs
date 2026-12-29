use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use anlg_dictation_core::{
    context::ContextExclusions, modes::ModeRule, voice_command::VoiceCommand,
};
use anlg_dictation_engine::{
    insertion::{
        self, DictationInsertion, InsertMode, LiveTypingEnd, SendAfterInsert,
        field::{DictationField, FieldRequest},
    },
    keyboard_layout::{self, KeyboardLayouts, OnMain, Watch},
    modes,
    return_to_app::{self, ReturnTarget},
    screen_lock,
    target_app::{self, TargetApp},
    voice_command,
};
use anlg_dictation_sounds::{DictationCue, SoundSet, play_cue};
use anyhow::Context as _;
use futures::{FutureExt as _, channel::mpsc::UnboundedSender, future::BoxFuture};
use gpui::App;

use crate::hotkeys::{Work, main_thread};

/// The longest wait for a sound to start.
const LONGEST_START: Duration = Duration::from_millis(500);

/// Text on its way into another app.
pub struct Insertion {
    pub text: String,
    pub mode: InsertMode,
    pub exclusions: Option<ContextExclusions>,
    pub send: Option<SendAfterInsert>,
    pub return_to: Option<ReturnTarget>,
}

/// What dictation asks of the rest of the computer.
pub trait Desktop: Send + Sync {
    fn app_in_front(&self) -> BoxFuture<'static, Option<TargetApp>>;
    /// Where the text goes when another app came to the front meanwhile.
    fn place_in_front(&self) -> BoxFuture<'static, Option<ReturnTarget>>;
    /// Which of the modes is for the app or the website in front.
    fn mode(&self, rules: Vec<ModeRule>) -> BoxFuture<'static, Option<String>>;
    fn read_field(&self, request: FieldRequest) -> BoxFuture<'static, DictationField>;
    /// Fails when nothing could be typed now.
    fn can_insert(&self) -> BoxFuture<'static, Result<(), String>>;
    fn insert(
        &self,
        insertion: Insertion,
    ) -> BoxFuture<'static, Result<DictationInsertion, String>>;
    /// Types a text as it is, in the app that `into` names or the one in front.
    fn type_text(
        &self,
        text: String,
        into: Option<ReturnTarget>,
    ) -> BoxFuture<'static, Result<(), String>>;
    /// Erases what was typed, while it is still right before the caret.
    fn undo(
        &self,
        typed: String,
        exclusions: Option<ContextExclusions>,
    ) -> BoxFuture<'static, Result<(), String>>;
    /// Shows the words of a dictation in the field while it is said. Says whether it
    /// can go on.
    fn type_live(&self, token: String, sure: String, unsure: String) -> BoxFuture<'static, bool>;
    /// Puts the text in the place of those words, or takes them away.
    fn finish_live(&self, token: String, text: Option<String>)
    -> BoxFuture<'static, LiveTypingEnd>;
    fn run(&self, command: VoiceCommand) -> BoxFuture<'static, Result<(), String>>;
    fn locked(&self) -> BoxFuture<'static, bool>;
    /// Keeps the key that sends from being pressed.
    fn cancel_send(&self);
    fn copied_text(&self) -> BoxFuture<'static, Option<String>>;
    fn copy(&self, text: String) -> BoxFuture<'static, anyhow::Result<()>>;
    /// Says whether it plays, once it does.
    fn play(&self, set: SoundSet, cue: DictationCue, volume: f32) -> BoxFuture<'static, bool>;
    fn keyboard_layouts(&self) -> BoxFuture<'static, Result<KeyboardLayouts, String>>;
    /// Reports the keyboard layout in use now and after every change, until what
    /// it gives is dropped.
    fn watch_layout(&self, report: Box<dyn Fn(String) + Send>) -> Result<Watch, String>;
}

/// The computer that this runs on.
pub struct ThisComputer {
    main_thread: UnboundedSender<Work>,
}

impl ThisComputer {
    pub fn new(cx: &App) -> Self {
        Self {
            main_thread: main_thread(cx),
        }
    }

    fn on_main(&self) -> OnMain {
        let send = self.main_thread.clone();
        Arc::new(move |work| send.unbounded_send(work).map_err(|error| error.to_string()))
    }
}

/// Kept from one copy to the next: on Linux what was copied goes away with it.
static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

async fn with_clipboard<T: Send + 'static>(
    work: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error> + Send + 'static,
) -> anyhow::Result<T> {
    tokio::task::spawn_blocking(move || use_clipboard(work))
        .await
        .context("use the clipboard")?
}

fn use_clipboard<T>(
    work: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> anyhow::Result<T> {
    let mut kept = CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let clipboard = match &mut *kept {
        Some(clipboard) => clipboard,
        none => none.insert(arboard::Clipboard::new()?),
    };
    Ok(work(clipboard)?)
}

/// GPUI's own clipboard takes no pictures on Wayland. Takes a while: not for
/// the main thread.
pub fn copy_picture(picture: image::RgbaImage) -> anyhow::Result<()> {
    let (width, height) = picture.dimensions();
    let picture = arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: picture.into_raw().into(),
    };
    use_clipboard(|clipboard| clipboard.set_image(picture))
}

pub async fn copy_text(text: String) -> anyhow::Result<()> {
    with_clipboard(move |clipboard| clipboard.set_text(text)).await
}

impl Desktop for ThisComputer {
    fn app_in_front(&self) -> BoxFuture<'static, Option<TargetApp>> {
        target_app::frontmost().boxed()
    }

    fn place_in_front(&self) -> BoxFuture<'static, Option<ReturnTarget>> {
        return_to_app::front().boxed()
    }

    fn mode(&self, rules: Vec<ModeRule>) -> BoxFuture<'static, Option<String>> {
        modes::read_mode(rules).boxed()
    }

    fn read_field(&self, request: FieldRequest) -> BoxFuture<'static, DictationField> {
        insertion::read_field(request).boxed()
    }

    fn can_insert(&self) -> BoxFuture<'static, Result<(), String>> {
        insertion::check().boxed()
    }

    fn insert(&self, asked: Insertion) -> BoxFuture<'static, Result<DictationInsertion, String>> {
        insertion::insert_dictation(
            asked.text,
            asked.mode,
            asked.exclusions,
            asked.send,
            asked.return_to,
        )
        .boxed()
    }

    fn type_text(
        &self,
        text: String,
        into: Option<ReturnTarget>,
    ) -> BoxFuture<'static, Result<(), String>> {
        async move {
            insertion::insertable(&text)?;
            match into {
                Some(into) => insertion::insert_into(text, into).await,
                None => insertion::insert(text).await,
            }
        }
        .boxed()
    }

    fn undo(
        &self,
        typed: String,
        exclusions: Option<ContextExclusions>,
    ) -> BoxFuture<'static, Result<(), String>> {
        insertion::undo(typed, exclusions).boxed()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn type_live(&self, token: String, sure: String, unsure: String) -> BoxFuture<'static, bool> {
        async move { insertion::type_live(&token, &sure, &unsure).await }.boxed()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn type_live(&self, _: String, _: String, _: String) -> BoxFuture<'static, bool> {
        std::future::ready(false).boxed()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn finish_live(
        &self,
        token: String,
        text: Option<String>,
    ) -> BoxFuture<'static, LiveTypingEnd> {
        async move { insertion::finish_live_typing(&token, text).await }.boxed()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn finish_live(&self, _: String, text: Option<String>) -> BoxFuture<'static, LiveTypingEnd> {
        std::future::ready(LiveTypingEnd::untouched(text)).boxed()
    }

    fn run(&self, command: VoiceCommand) -> BoxFuture<'static, Result<(), String>> {
        voice_command::run(command).boxed()
    }

    fn locked(&self) -> BoxFuture<'static, bool> {
        screen_lock::locked().boxed()
    }

    fn cancel_send(&self) {
        insertion::cancel_send();
    }

    fn copied_text(&self) -> BoxFuture<'static, Option<String>> {
        with_clipboard(|clipboard| clipboard.get_text())
            .map(Result::ok)
            .boxed()
    }

    fn copy(&self, text: String) -> BoxFuture<'static, anyhow::Result<()>> {
        copy_text(text).boxed()
    }

    fn play(&self, set: SoundSet, cue: DictationCue, volume: f32) -> BoxFuture<'static, bool> {
        async move {
            let plays = move || {
                let started = play_cue(set, cue, volume)?;
                started.recv_timeout(LONGEST_START).ok()
            };
            let plays = tokio::task::spawn_blocking(plays).await;
            plays.is_ok_and(|plays| plays.is_some())
        }
        .boxed()
    }

    fn keyboard_layouts(&self) -> BoxFuture<'static, Result<KeyboardLayouts, String>> {
        keyboard_layout::layouts(self.on_main()).boxed()
    }

    fn watch_layout(&self, report: Box<dyn Fn(String) + Send>) -> Result<Watch, String> {
        keyboard_layout::watch(self.on_main(), report)
    }
}

/// The folder where what the desktop allowed is kept.
pub fn remember_in(folder: PathBuf) {
    #[cfg(target_os = "linux")]
    insertion::set_data_dir(folder);
    #[cfg(not(target_os = "linux"))]
    drop(folder);
}
