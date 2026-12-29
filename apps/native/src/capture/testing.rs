use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anlg_capture_engine::{
    AnnotationCard, CaptureEntry, CaptureEvent, CaptureKind, CaptureOutcome, RecordingOutput,
    RecordingRequest, RecordingStart, ScreenshotRequest, SystemShortcuts, VideoClick, VideoEdit,
    VideoExport, VideoProject,
};
use anlg_capture_runtime::{Phase, ScreenAccess};
use futures::{FutureExt as _, channel::mpsc::UnboundedSender, future::BoxFuture};
use gpui::App;
use image::RgbaImage;

use super::{Answer, Message, Outside, SystemKeysWork};
use crate::store::CaptureKeys;

/// What a made up computer has and what was done to it.
pub struct Desk {
    pub access: ScreenAccess,
    /// What the person answers when they are asked for the screen.
    pub then_access: ScreenAccess,
    pub deaf: bool,
    /// Why nothing is captured or copied.
    pub refuses: Option<String>,
    /// The selector stays up until it is cancelled.
    pub waits: bool,

    pub phase: Phase,
    pub taken: Vec<CaptureEntry>,
    pub screenshots: Vec<ScreenshotRequest>,
    pub recordings: Vec<RecordingRequest>,
    pub cancelled: usize,
    pub finished: usize,
    pub copied: Vec<String>,
    pub pictures: Vec<(u32, u32)>,
    pub exported: Vec<PathBuf>,
    pub clicks: Vec<VideoClick>,
    pub edits_videos: bool,
    /// What a recording keeps beside its movie, whichever it is.
    pub project: Option<VideoProject>,
    pub edits: Vec<VideoEdit>,
    pub exports: Vec<VideoExport>,
    /// How far an export is, which goes on until this is none or it is cancelled.
    pub exporting: Option<f64>,
    pub annotations: Vec<AnnotationCard>,
    pub meeting: Option<String>,
    pub attached: Vec<(String, bool)>,
    pub closed: Vec<String>,
    pub revealed: Vec<PathBuf>,
    pub opened: Vec<PathBuf>,
    pub settings_opened: usize,
    pub held: Vec<CaptureKeys>,
    /// The shortcuts of the system, where it has any.
    pub system_keys: Option<SystemShortcuts>,
    /// The system keeps one on, whatever the app does.
    pub stubborn: bool,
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
            waits: false,
            phase: Phase::Idle,
            taken: Vec::new(),
            screenshots: Vec::new(),
            recordings: Vec::new(),
            cancelled: 0,
            finished: 0,
            copied: Vec::new(),
            pictures: Vec::new(),
            exported: Vec::new(),
            clicks: Vec::new(),
            edits_videos: false,
            project: None,
            edits: Vec::new(),
            exports: Vec::new(),
            exporting: None,
            annotations: Vec::new(),
            meeting: None,
            attached: Vec::new(),
            closed: Vec::new(),
            revealed: Vec::new(),
            opened: Vec::new(),
            settings_opened: 0,
            held: Vec::new(),
            system_keys: None,
            stubborn: false,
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

    /// Itself, for `capture::install`.
    pub fn listen(&self, messages: UnboundedSender<Message>) -> Arc<dyn Outside> {
        self.desk().messages = Some(messages);
        Arc::new(self.clone())
    }

    /// Where the files of the captures go.
    pub fn keeps_in(&self, folder: PathBuf) {
        self.desk().folder = Some(folder);
    }

    fn tell(&self, message: Message) {
        if let Some(messages) = &self.desk().messages {
            let _ = messages.unbounded_send(message);
        }
    }

    pub fn press(&self, action: anlg_global_shortcuts::CaptureAction) {
        self.tell(Message::Shortcut(anlg_global_shortcuts::Event::Capture(
            action,
        )));
    }

    /// The engine did something by itself.
    pub fn happens(&self, event: CaptureEvent) {
        self.tell(Message::Engine(event));
    }

    /// Puts a capture in the library, with its file, as if taken then.
    pub fn takes(&self, kind: CaptureKind, name: &str, created_ms: i64) -> CaptureEntry {
        self.desk().take(kind, name, created_ms, RgbaImage::new)
    }

    /// The same with a picture of the caller's.
    pub fn takes_picture(
        &self,
        kind: CaptureKind,
        name: &str,
        created_ms: i64,
        draw: impl Fn(u32, u32) -> RgbaImage,
    ) -> CaptureEntry {
        self.desk().take(kind, name, created_ms, draw)
    }

    fn now<T: Send + 'static>(&self, look: impl FnOnce(&mut Desk) -> T) -> BoxFuture<'static, T> {
        let found = look(&mut self.desk());
        async { found }.boxed()
    }

    fn done(&self, act: impl FnOnce(&mut Desk)) -> Answer<()> {
        self.now(|it| {
            if let Some(why) = it.refuses.clone() {
                return Err(why);
            }
            act(it);
            Ok(())
        })
    }
}

impl Desk {
    fn take(
        &mut self,
        kind: CaptureKind,
        name: &str,
        created_ms: i64,
        draw: impl Fn(u32, u32) -> RgbaImage,
    ) -> CaptureEntry {
        let (width, height) = (640, 400);
        let id = format!("cap-{}", self.taken.len() + 1);
        let folder = self.folder.clone().unwrap_or_default();
        let ending = match kind {
            CaptureKind::Screenshot => "png",
            CaptureKind::Video => "mp4",
            CaptureKind::Gif => "gif",
        };
        let path = folder.join(format!("{name}.{ending}"));
        let thumbnail = folder.join(format!("{id}-thumbnail.png"));
        if self.folder.is_some() {
            let picture = draw(width, height);
            let _ = std::fs::create_dir_all(&folder);
            let _ = picture.save(&thumbnail);
            let _ = match kind {
                CaptureKind::Video => std::fs::write(&path, "a video").map_err(Into::into),
                CaptureKind::Screenshot => picture.save(&path),
                CaptureKind::Gif => image::DynamicImage::from(picture).to_rgb8().save(&path),
            };
        }
        let entry = CaptureEntry {
            id,
            kind,
            path: path.to_string_lossy().into_owned(),
            thumbnail_path: thumbnail.to_string_lossy().into_owned(),
            created_ms,
            width,
            height,
            scale: 1.,
            duration_ms: if kind == CaptureKind::Screenshot {
                0
            } else {
                4_000
            },
            bytes: 1,
            in_library: true,
        };
        self.taken.push(entry.clone());
        entry
    }

    fn tell(&self, message: Message) {
        if let Some(messages) = &self.messages {
            let _ = messages.unbounded_send(message);
        }
    }
}

const NOT_LISTED: &str = "This capture is no longer in the list.";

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
        self.done(|it| it.settings_opened += 1)
    }

    fn may_hear(&self) -> BoxFuture<'static, bool> {
        self.now(|it| !it.deaf)
    }

    fn screenshot(&self, request: ScreenshotRequest) -> Answer<CaptureOutcome> {
        self.now(|it| {
            if let Some(why) = it.refuses.clone() {
                return Err(why);
            }
            let name = format!("Screenshot {}", it.screenshots.len() + 1);
            it.screenshots.push(request);
            let mut entry = it.take(CaptureKind::Screenshot, &name, 1_000, RgbaImage::new);
            entry.in_library = it
                .screenshots
                .last()
                .is_some_and(|request| request.save_dir.is_none());
            it.tell(Message::Engine(CaptureEvent::Captured {
                entry: entry.clone(),
            }));
            Ok(CaptureOutcome::Captured { entry })
        })
    }

    fn record(&self, request: RecordingRequest) -> Answer<RecordingStart> {
        let output = request.output;
        let waits = self.desk().waits;
        self.desk().recordings.push(request);
        if waits {
            self.desk().phase = Phase::Selecting;
            let this = self.clone();
            return async move {
                while this.desk().phase == Phase::Selecting {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                Ok(RecordingStart::Cancelled)
            }
            .boxed();
        }
        self.now(|it| {
            if let Some(why) = it.refuses.clone() {
                return Err(why);
            }
            it.phase = Phase::Recording;
            it.tell(Message::Engine(CaptureEvent::RecordingStarted { output }));
            Ok(RecordingStart::Recording {
                output,
                options: None,
            })
        })
    }

    fn stop(&self) -> Answer<()> {
        self.now(|it| {
            it.phase = Phase::Idle;
            let gif = it
                .recordings
                .last()
                .is_some_and(|request| request.output == RecordingOutput::Gif);
            let kind = if gif {
                CaptureKind::Gif
            } else {
                CaptureKind::Video
            };
            let name = format!("Recording {}", it.recordings.len());
            let entry = it.take(kind, &name, 2_000, RgbaImage::new);
            it.tell(Message::Engine(CaptureEvent::Captured { entry }));
            Ok(())
        })
    }

    fn cancel(&self) -> Answer<()> {
        self.now(|it| {
            it.cancelled += 1;
            it.phase = Phase::Idle;
            Ok(())
        })
    }

    fn phase(&self) -> Phase {
        self.desk().phase
    }

    fn shutdown(&self) -> BoxFuture<'static, ()> {
        self.now(|it| {
            it.finished += usize::from(it.phase != Phase::Idle);
            it.phase = Phase::Idle;
        })
    }

    fn list(&self) -> Answer<Vec<CaptureEntry>> {
        self.now(|it| {
            let mut taken = it.taken.clone();
            taken.sort_by_key(|entry| std::cmp::Reverse(entry.created_ms));
            Ok(taken)
        })
    }

    fn copy(&self, id: String) -> Answer<()> {
        self.done(|it| it.copied.push(id))
    }

    fn delete(&self, id: String) -> Answer<()> {
        self.done(|it| it.taken.retain(|entry| entry.id != id))
    }

    fn save(&self, id: String, png: Vec<u8>, replace: bool) -> Answer<CaptureEntry> {
        self.now(|it| {
            let found = it.taken.iter().find(|entry| entry.id == id).cloned();
            let entry = found.ok_or(NOT_LISTED)?;
            let entry = if replace {
                entry
            } else {
                let name = format!("Edited {}", it.taken.len());
                it.take(CaptureKind::Screenshot, &name, 3_000, RgbaImage::new)
            };
            std::fs::write(&entry.path, png).map_err(|error| error.to_string())?;
            Ok(entry)
        })
    }

    fn export(&self, to: PathBuf, _: Vec<u8>) -> Answer<()> {
        self.done(|it| it.exported.push(to))
    }

    fn clicks(&self, _: String) -> Answer<Vec<VideoClick>> {
        self.now(|it| Ok(it.clicks.clone()))
    }

    fn edits_videos(&self) -> bool {
        self.desk().edits_videos
    }

    fn video_project(&self, id: String) -> Answer<VideoProject> {
        self.now(|it| {
            let found = it.taken.iter().find(|entry| entry.id == id).cloned();
            let entry = found.ok_or(NOT_LISTED)?;
            Ok(match it.project.clone() {
                Some(project) => VideoProject { entry, ..project },
                None => VideoProject {
                    entry,
                    clicks: it.clicks.clone(),
                    keys: Vec::new(),
                    parts: Default::default(),
                    camera_moves: Vec::new(),
                    edit: it.edits.last().cloned(),
                },
            })
        })
    }

    fn save_video_edit(&self, _: String, edit: VideoEdit) -> Answer<()> {
        self.done(|it| it.edits.push(edit))
    }

    fn export_video(&self, _: String, request: VideoExport) -> Answer<Option<CaptureEntry>> {
        let this = self.clone();
        async move {
            let cancelled = this.desk().cancelled;
            this.desk().exports.push(request);
            while this.desk().exporting.is_some() && this.desk().cancelled == cancelled {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let mut desk = this.desk();
            if let Some(why) = desk.refuses.clone() {
                return Err(why);
            }
            if desk.cancelled > cancelled {
                return Ok(None);
            }
            let name = format!("Export {}", desk.exports.len());
            Ok(Some(desk.take(
                CaptureKind::Video,
                &name,
                4_000,
                RgbaImage::new,
            )))
        }
        .boxed()
    }

    fn export_progress(&self) -> Answer<Option<f64>> {
        self.now(|it| Ok(it.exporting))
    }

    fn cancel_export(&self) -> Answer<()> {
        self.done(|it| it.cancelled += 1)
    }

    fn show_annotation(&self, card: AnnotationCard) -> Answer<()> {
        self.done(|it| it.annotations.push(card))
    }

    fn set_meeting(&self, meeting: Option<String>) {
        self.desk().meeting = meeting;
    }

    fn set_attached(&self, id: String, attached: bool) -> Answer<()> {
        self.now(|it| {
            it.attached.push((id, attached));
            Ok(())
        })
    }

    fn close_card(&self, id: String) -> Answer<()> {
        self.done(|it| it.closed.push(id))
    }

    fn copy_picture(&self, picture: RgbaImage) -> Answer<()> {
        self.done(|it| it.pictures.push(picture.dimensions()))
    }

    fn copy_text(&self, text: String) -> Answer<()> {
        self.done(|it| it.copied.push(text))
    }

    fn reveal(&self, path: &Path, _: &App) {
        self.desk().revealed.push(path.to_owned());
    }

    fn open(&self, path: &Path, _: &App) {
        self.desk().opened.push(path.to_owned());
    }

    fn has_system_keys(&self) -> bool {
        self.desk().system_keys.is_some()
    }

    fn system_keys(&self, work: SystemKeysWork) -> Answer<SystemShortcuts> {
        self.now(|it| {
            if let Some(why) = it.refuses.clone() {
                return Err(why);
            }
            let on = match work {
                SystemKeysWork::Read => None,
                SystemKeysWork::Replace => Some(false),
                SystemKeysWork::Restore => Some(true),
            };
            let keys = it.system_keys.as_mut().ok_or("There are none.")?;
            if let Some(on) = on {
                *keys = SystemShortcuts {
                    area: on,
                    fullscreen: on,
                    options: on || it.stubborn,
                    replaced: !on,
                };
            }
            Ok(*keys)
        })
    }

    fn hold(&self, keys: CaptureKeys) {
        self.desk().held.push(keys);
    }
}
