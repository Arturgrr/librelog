use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anlg_capture_engine::{
    AnnotationCard, CaptureEntry, CaptureEvent, CaptureOutcome, CapturePhase, Error, Folders, Host,
    RecordingRequest, RecordingStart, ScreenshotRequest, Session, SystemShortcuts, VideoClick,
    VideoEdit, VideoExport, VideoProject,
};
use anlg_capture_runtime::{Phase, ScreenAccess};
use anlg_global_shortcuts::{ActionShortcut, CaptureShortcuts};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
    future::BoxFuture,
};
use gpui::App;
use image::RgbaImage;
use tokio::runtime::Handle;

use super::{Answer, Message, Outside, SystemKeysWork};
use crate::{
    dictation::{Desktop as _, ThisComputer, copy_picture},
    hotkeys::Hotkeys,
    store::CaptureKeys,
};

/// How long what records may take to finish when the app ends.
const FINISH_WITHIN: Duration = Duration::from_secs(9);
const STOP_WITHIN: Duration = Duration::from_secs(1);

/// The computer that this runs on.
pub struct Computer {
    session: Arc<Session>,
    holds: UnboundedSender<CaptureKeys>,
    #[cfg(target_os = "macos")]
    annotations: Arc<dyn crate::annotate::Outside>,
}

impl Computer {
    /// Has to be called on the main thread.
    pub fn new(
        root: PathBuf,
        hotkeys: &Arc<Hotkeys>,
        runtime: &Handle,
        messages: UnboundedSender<Message>,
        #[cfg(target_os = "linux")] windows: Arc<super::windows::AppWindows>,
        #[cfg(target_os = "macos")] annotations: Arc<dyn crate::annotate::Outside>,
    ) -> Arc<Self> {
        let heard = messages.clone();
        hotkeys.listen(move |event| {
            let _ = heard.unbounded_send(Message::Shortcut(event.clone()));
        });
        let (holds, mut asked) = unbounded();
        let (keys, answers) = (hotkeys.clone(), messages.clone());
        runtime.spawn(async move {
            while let Some(change) = asked.next().await {
                if let Err(problem) = hold(&keys, change).await {
                    let _ = answers.unbounded_send(Message::NotHeld(problem));
                }
            }
        });
        let host = AppHost {
            messages,
            #[cfg(target_os = "linux")]
            windows: windows.clone(),
        };
        let folders = Folders {
            root,
            downloads: dirs::download_dir(),
            pictures: dirs::picture_dir(),
        };
        let session = Session::open(host, folders, runtime.clone());
        #[cfg(target_os = "linux")]
        if let Some(overlays) = session.overlays() {
            windows.draw(session.clone());
            crate::annotate::set_area_picker(overlays.area_picker());
        }
        let left = session.clone();
        runtime.spawn_blocking(move || left.recover_leftovers());
        Arc::new(Self {
            session,
            holds,
            #[cfg(target_os = "macos")]
            annotations,
        })
    }

    fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Arc<Session>) -> Result<T, Error> + Send + 'static,
    ) -> Answer<T> {
        let session = self.session.clone();
        async move {
            let done = tokio::task::spawn_blocking(move || work(&session));
            done.await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        }
        .boxed()
    }
}

/// The first key of each is its own, and gives way to the others of the app. The
/// rest are among the alternatives of all the shortcuts.
async fn hold(hotkeys: &Hotkeys, keys: CaptureKeys) -> Result<(), String> {
    let all = [
        ("area", keys.area),
        ("fullscreen", keys.fullscreen),
        ("window", keys.window),
        ("record", keys.record),
        ("gif", keys.gif),
    ];
    let more = all.iter().flat_map(|(name, keys)| {
        keys.iter().skip(1).map(move |shortcut| ActionShortcut {
            id: format!("alternative:capture-{name}"),
            shortcut: shortcut.clone(),
        })
    });
    let more = more.collect();
    let [area, fullscreen, window, record, gif] = all.map(|(_, keys)| keys.into_iter().next());
    let main = hotkeys
        .shortcuts
        .configure_capture(CaptureShortcuts {
            area,
            fullscreen,
            window,
            record,
            gif,
        })
        .await;
    main.and(hotkeys.set_actions("captures", more).await)
}

struct AppHost {
    messages: UnboundedSender<Message>,
    #[cfg(target_os = "linux")]
    windows: Arc<super::windows::AppWindows>,
}

impl Host for AppHost {
    fn emit(&self, event: CaptureEvent) {
        let _ = self.messages.unbounded_send(Message::Engine(event));
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        let _ = self
            .messages
            .unbounded_send(Message::Reveal(path.to_owned()));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn show_cards(&self, cards: &anlg_capture_engine::CaptureCards) {
        self.windows.show_cards(cards.clone());
    }

    #[cfg(target_os = "linux")]
    fn settle_cards(&self) {
        self.windows.settle_cards();
    }

    #[cfg(target_os = "linux")]
    fn open_selector(&self) -> Result<(), String> {
        self.windows.open_selector()
    }

    #[cfg(target_os = "linux")]
    fn selector_open(&self) -> bool {
        self.windows.selector_open()
    }

    #[cfg(target_os = "linux")]
    fn close_selector(&self) {
        self.windows.close_selector();
    }

    #[cfg(target_os = "linux")]
    fn selector_screens(&self) -> anlg_capture_engine::Screens {
        self.windows.selector_screens()
    }
}

impl Outside for Computer {
    /// The desktops of Linux ask the person themselves, each time.
    #[cfg(target_os = "linux")]
    fn screen_access(&self) -> Answer<ScreenAccess> {
        async { Ok(ScreenAccess::Granted) }.boxed()
    }

    #[cfg(target_os = "linux")]
    fn ask_for_screen(&self) -> Answer<()> {
        async { Ok(()) }.boxed()
    }

    #[cfg(target_os = "linux")]
    fn open_screen_settings(&self) -> Answer<()> {
        async { Ok(()) }.boxed()
    }

    #[cfg(target_os = "linux")]
    fn may_hear(&self) -> BoxFuture<'static, bool> {
        async { true }.boxed()
    }

    #[cfg(target_os = "macos")]
    fn screen_access(&self) -> Answer<ScreenAccess> {
        use anlg_annotate_runtime::ScreenAccess as Access;

        let access = self.annotations.screen_access();
        async move {
            Ok(match access.await? {
                Access::Granted => ScreenAccess::Granted,
                Access::Denied => ScreenAccess::Denied,
                Access::NotDetermined => ScreenAccess::NotDetermined,
                Access::NeedsRestart => ScreenAccess::NeedsRestart,
            })
        }
        .boxed()
    }

    #[cfg(target_os = "macos")]
    fn ask_for_screen(&self) -> Answer<()> {
        self.annotations.ask_for_screen()
    }

    #[cfg(target_os = "macos")]
    fn open_screen_settings(&self) -> Answer<()> {
        self.annotations.open_screen_settings()
    }

    #[cfg(target_os = "macos")]
    fn may_hear(&self) -> BoxFuture<'static, bool> {
        self.annotations.may_hear()
    }

    fn screenshot(&self, request: ScreenshotRequest) -> Answer<CaptureOutcome> {
        let session = self.session.clone();
        async move {
            let taken = session.screenshot(request).await;
            taken.map_err(|error| error.to_string())
        }
        .boxed()
    }

    fn record(&self, request: RecordingRequest) -> Answer<RecordingStart> {
        let session = self.session.clone();
        async move {
            let started = session.start_recording(request).await;
            started.map_err(|error| error.to_string())
        }
        .boxed()
    }

    fn stop(&self) -> Answer<()> {
        let session = self.session.clone();
        async move {
            let stopped = session.stop_recording().await;
            stopped.map(drop).map_err(|error| error.to_string())
        }
        .boxed()
    }

    fn cancel(&self) -> Answer<()> {
        let session = self.session.clone();
        async move {
            let cancelled = session.cancel_recording().await;
            cancelled.map_err(|error| error.to_string())
        }
        .boxed()
    }

    fn phase(&self) -> Phase {
        match self.session.status().phase {
            CapturePhase::Idle => Phase::Idle,
            CapturePhase::Selecting => Phase::Selecting,
            CapturePhase::Recording => Phase::Recording,
            CapturePhase::Finishing => Phase::Finishing,
        }
    }

    fn shutdown(&self) -> BoxFuture<'static, ()> {
        let session = self.session.clone();
        async move {
            session.shutdown(FINISH_WITHIN).await;
            let stopped = tokio::task::spawn_blocking(|| {
                anlg_capture_engine::stop_pipelines(STOP_WITHIN);
            });
            let _ = stopped.await;
        }
        .boxed()
    }

    fn list(&self) -> Answer<Vec<CaptureEntry>> {
        self.work(|session| session.list_captures())
    }

    fn copy(&self, id: String) -> Answer<()> {
        self.work(move |session| session.copy_capture(&id))
    }

    fn delete(&self, id: String) -> Answer<()> {
        self.work(move |session| session.delete_capture(&id))
    }

    fn save(&self, id: String, png: Vec<u8>, replace: bool) -> Answer<CaptureEntry> {
        self.work(move |session| session.save_edited_png(&id, png, replace, false))
    }

    fn export(&self, to: PathBuf, png: Vec<u8>) -> Answer<()> {
        self.work(move |session| session.export_png_bytes(&to, png))
    }

    fn clicks(&self, id: String) -> Answer<Vec<VideoClick>> {
        self.work(move |session| Ok(session.video_project(&id)?.clicks))
    }

    fn edits_videos(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn video_project(&self, id: String) -> Answer<VideoProject> {
        self.work(move |session| session.video_project(&id))
    }

    fn save_video_edit(&self, id: String, edit: VideoEdit) -> Answer<()> {
        self.work(move |session| session.save_video_edit(&id, Some(edit)))
    }

    fn export_video(&self, id: String, request: VideoExport) -> Answer<Option<CaptureEntry>> {
        self.work(move |session| session.export_video(&id, request))
    }

    fn export_progress(&self) -> Answer<Option<f64>> {
        self.work(|session| Ok(session.export_progress()))
    }

    fn cancel_export(&self) -> Answer<()> {
        self.work(|session| session.cancel_export())
    }

    fn show_annotation(&self, card: AnnotationCard) -> Answer<()> {
        self.work(move |session| session.show_annotation_card(card))
    }

    fn set_meeting(&self, meeting: Option<String>) {
        self.session.set_meeting(meeting);
    }

    fn set_attached(&self, id: String, attached: bool) -> Answer<()> {
        self.work(move |session| session.card_attached(&id, attached))
    }

    fn close_card(&self, id: String) -> Answer<()> {
        self.work(move |session| {
            session.close_card(&id);
            Ok(())
        })
    }

    fn copy_picture(&self, picture: RgbaImage) -> Answer<()> {
        async move {
            let copied = tokio::task::spawn_blocking(move || copy_picture(picture));
            copied
                .await
                .map_err(anyhow::Error::from)
                .flatten()
                .map_err(|error| error.to_string())
        }
        .boxed()
    }

    fn copy_text(&self, text: String) -> Answer<()> {
        let copied = ThisComputer.copy(text);
        async move { copied.await.map_err(|error| error.to_string()) }.boxed()
    }

    fn reveal(&self, path: &Path, cx: &App) {
        cx.reveal_path(path);
    }

    fn open(&self, path: &Path, cx: &App) {
        cx.open_with_system(path);
    }

    fn has_system_keys(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn system_keys(&self, work: SystemKeysWork) -> Answer<SystemShortcuts> {
        self.work(move |session| match work {
            SystemKeysWork::Read => session.system_shortcuts(),
            SystemKeysWork::Replace => session.replace_system_shortcuts(),
            SystemKeysWork::Restore => session.restore_system_shortcuts(),
        })
    }

    fn hold(&self, keys: CaptureKeys) {
        let _ = self.holds.unbounded_send(keys);
    }
}
