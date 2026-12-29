use std::path::{Path, PathBuf};

use anlg_capture_engine::{
    AnnotationCard, CaptureEntry, CaptureOutcome, RecordingRequest, RecordingStart,
    ScreenshotRequest, SystemShortcuts, VideoClick, VideoEdit, VideoExport, VideoProject,
};
use anlg_capture_runtime::{Phase, ScreenAccess};
use futures::future::BoxFuture;
use gpui::App;
use image::RgbaImage;

use super::system_keys::SystemKeysWork;
use crate::store::CaptureKeys;

pub type Answer<T> = BoxFuture<'static, Result<T, String>>;

/// What captures ask of the rest of the computer. What fails says why as the
/// engine does, in English.
pub trait Outside: Send + Sync {
    fn screen_access(&self) -> Answer<ScreenAccess>;
    fn ask_for_screen(&self) -> Answer<()>;
    fn open_screen_settings(&self) -> Answer<()>;
    fn may_hear(&self) -> BoxFuture<'static, bool>;

    fn screenshot(&self, request: ScreenshotRequest) -> Answer<CaptureOutcome>;
    fn record(&self, request: RecordingRequest) -> Answer<RecordingStart>;
    fn stop(&self) -> Answer<()>;
    /// Takes the selector or the countdown of a recording down.
    fn cancel(&self) -> Answer<()>;
    fn phase(&self) -> Phase;
    /// Finishes what records, before the app ends.
    fn shutdown(&self) -> BoxFuture<'static, ()>;

    /// The newest first.
    fn list(&self) -> Answer<Vec<CaptureEntry>>;
    fn copy(&self, id: String) -> Answer<()>;
    fn delete(&self, id: String) -> Answer<()>;
    /// Writes an edited PNG over the capture, or else as another one.
    fn save(&self, id: String, png: Vec<u8>, replace: bool) -> Answer<CaptureEntry>;
    fn export(&self, to: PathBuf, png: Vec<u8>) -> Answer<()>;
    /// Where the person clicked while a video recorded.
    fn clicks(&self, id: String) -> Answer<Vec<VideoClick>>;

    /// Whether recordings can be edited here, which needs the exporter of macOS.
    fn edits_videos(&self) -> bool;
    fn video_project(&self, id: String) -> Answer<VideoProject>;
    fn save_video_edit(&self, id: String, edit: VideoEdit) -> Answer<()>;
    /// Writes the edited recording as another capture; none if it was cancelled.
    fn export_video(&self, id: String, request: VideoExport) -> Answer<Option<CaptureEntry>>;
    /// From 0 to 1; none while there is nothing to tell.
    fn export_progress(&self) -> Answer<Option<f64>>;
    fn cancel_export(&self) -> Answer<()>;

    fn show_annotation(&self, card: AnnotationCard) -> Answer<()>;
    /// The note of the meeting that is being recorded, for the pin of the cards.
    fn set_meeting(&self, meeting: Option<String>);
    fn set_attached(&self, id: String, attached: bool) -> Answer<()>;
    fn close_card(&self, id: String) -> Answer<()>;

    fn copy_picture(&self, picture: RgbaImage) -> Answer<()>;
    fn copy_text(&self, text: String) -> Answer<()>;
    /// Shows a file in the system's file manager.
    fn reveal(&self, path: &Path, cx: &App);
    /// Opens a file in the app the system has for it.
    fn open(&self, path: &Path, cx: &App);

    /// Whether the system has shortcuts of its own that the app can take over.
    fn has_system_keys(&self) -> bool;
    /// What is on afterwards.
    fn system_keys(&self, work: SystemKeysWork) -> Answer<SystemShortcuts>;

    fn hold(&self, keys: CaptureKeys);
}
