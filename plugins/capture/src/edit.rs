//! The video editor's side: a recording's clicks, shortcuts, camera moves and
//! edit, kept in its index entry (so they go when it goes), and the export, which writes a new
//! capture beside the recording and never touches it. These block; run them
//! on a worker.

use std::path::Path;
use std::sync::Arc;

use anlg_annotate_macos::codes;
use anlg_capture_core::fs::move_to_free_name;
use anlg_capture_core::layout::{THUMBNAIL_LONG_EDGE, new_id};
use anlg_capture_core::names::FileName;
use anlg_capture_core::{Entry, Kind, Stamp};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::native::{ExportProgress, ExportReply, GifReply};
use crate::session::{MAX_GIF_FRAMES, Session, now_ms, parse, path_text};
use crate::types::{CaptureEntry, RecordingOutput, VideoCodec};

const CLICKS: &str = "clicks";
const EDIT: &str = "edit";
const CAMERA: &str = "camera";
const KEYS: &str = "keys";
/// Enough for any recording worth zooming by hand; the index is one file.
const MAX_CLICKS: usize = 1000;
const MAX_KEYS: usize = 1000;
const MAX_CAMERA_MOVES: usize = 600;
/// Keys that type nothing, the only ones kept without Command or Control;
/// besides these, `F1` to `F20`.
const MOVING_KEYS: [&str; 9] = ["←", "→", "↓", "↑", "↖", "↘", "⇞", "⇟", "esc"];

/// A mouse click during a recording: when, in the movie's time, and where,
/// 0 to 1 from the picture's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoClick {
    #[serde(alias = "t_ms")]
    pub t_ms: u32,
    pub x: f64,
    pub y: f64,
}

/// A shortcut used during a recording, in the movie's time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoKeyPress {
    #[serde(alias = "t_ms")]
    pub t_ms: u32,
    /// As a Mac writes them: `⌃`, `⌥`, `⇧`, `⌘`, then the key.
    pub keys: Vec<String>,
}

impl VideoKeyPress {
    /// Whether this can only be a shortcut. The recorder already keeps
    /// nothing else; what is typed must not reach the disk even if it erred.
    fn is_shortcut(&self) -> bool {
        let Some((key, modifiers)) = self.keys.split_last() else {
            return false;
        };
        let function = key
            .strip_prefix('F')
            .and_then(|number| number.parse::<u8>().ok())
            .is_some_and(|number| (1..=20).contains(&number));
        modifiers
            .iter()
            .all(|key| ["⌃", "⌥", "⇧", "⌘"].contains(&key.as_str()))
            && if function || MOVING_KEYS.contains(&key.as_str()) {
                true
            } else {
                key.chars().count() == 1 && modifiers.iter().any(|key| key == "⌘" || key == "⌃")
            }
    }
}

/// Where the camera shows on the picture, 0 to 1 from its top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraPlace {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The corners, as a share of the shorter side.
    pub radius: f64,
}

/// The camera's place from `t_ms` of the movie on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CameraMove {
    #[serde(alias = "t_ms")]
    pub t_ms: u32,
    pub place: CameraPlace,
}

/// The files kept beside the movie, as absolute paths. The camera has both
/// its picture and the screen without it, and the sounds come together.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoParts {
    pub screen: Option<String>,
    pub camera: Option<String>,
    pub microphone: Option<String>,
    pub system: Option<String>,
}

/// A part of the movie that stays, in its own milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoClip {
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoZoom {
    pub start_ms: f64,
    pub end_ms: f64,
    pub scale: f64,
    /// The point it closes in on, 0 to 1 from the top-left corner.
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct Backdrop {
    /// "#rrggbb": none for no background, one for a plain one, more for a
    /// gradient.
    pub colors: Vec<String>,
    /// Degrees, as CSS counts them.
    pub angle: f64,
    /// A picture's path, instead of the colours.
    pub image: Option<String>,
    /// Shares of the output's shorter side, and of the picture's for the
    /// corners.
    pub padding: f64,
    pub radius: f64,
    /// 0 to 1.
    pub shadow: f64,
}

/// 0 to 1; what a recording with one track uses is `sound`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoVolumes {
    pub sound: f64,
    pub microphone: f64,
    pub system: f64,
}

impl Default for VideoVolumes {
    fn default() -> Self {
        Self {
            sound: 1.0,
            microphone: 1.0,
            system: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoEdit {
    pub clips: Vec<VideoClip>,
    pub zooms: Vec<VideoZoom>,
    pub backdrop: Backdrop,
    pub muted: bool,
    /// The output's shape: `auto` or `16:9`, `1:1`…
    pub aspect: String,
    pub volumes: VideoVolumes,
    /// Where the camera goes for the whole movie; null leaves it as it was
    /// recorded.
    pub camera: Option<CameraPlace>,
    pub camera_hidden: bool,
    pub show_clicks: bool,
    pub show_keys: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoProject {
    pub entry: CaptureEntry,
    pub clicks: Vec<VideoClick>,
    pub keys: Vec<VideoKeyPress>,
    pub parts: VideoParts,
    pub camera_moves: Vec<CameraMove>,
    /// Null until it is edited.
    pub edit: Option<VideoEdit>,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoExport {
    pub edit: VideoEdit,
    pub output: RecordingOutput,
    /// The movie's pixels.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: VideoCodec,
    pub gif_fps: u32,
    pub gif_max_width: u32,
    /// Put it on the clipboard.
    pub copy: bool,
}

/// What a recording's entry keeps of it.
pub(crate) fn extra(
    clicks: Vec<VideoClick>,
    camera: Vec<CameraMove>,
    keys: Vec<VideoKeyPress>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut extra = serde_json::Map::new();
    if !clicks.is_empty() {
        let clicks = &clicks[..clicks.len().min(MAX_CLICKS)];
        extra.insert(CLICKS.into(), serde_json::json!(clicks));
    }
    if !camera.is_empty() {
        let camera = &camera[..camera.len().min(MAX_CAMERA_MOVES)];
        extra.insert(CAMERA.into(), serde_json::json!(camera));
    }
    let keys: Vec<_> = keys
        .into_iter()
        .filter(VideoKeyPress::is_shortcut)
        .take(MAX_KEYS)
        .collect();
    if !keys.is_empty() {
        extra.insert(KEYS.into(), serde_json::json!(keys));
    }
    extra
}

fn kept<T: serde::de::DeserializeOwned>(entry: &Entry, key: &str) -> Option<T> {
    serde_json::from_value(entry.extra.get(key)?.clone()).ok()
}

impl Session {
    fn video(&self, id: &str) -> Result<Entry, Error> {
        let entry = self.entry(id)?;
        if entry.kind != Kind::Video {
            return Err(Error::NotAVideo);
        }
        Ok(entry)
    }

    /// The parts still there: a recording older than them, or one whose
    /// folder was cleaned, is edited from its movie alone.
    fn video_parts(&self, id: &str) -> VideoParts {
        let Some(dir) = self.layout.parts_dir(id) else {
            return VideoParts::default();
        };
        let pair = |one: &str, other: &str| {
            let (one, other) = (dir.join(one), dir.join(other));
            if one.is_file() && other.is_file() {
                (Some(path_text(&one)), Some(path_text(&other)))
            } else {
                (None, None)
            }
        };
        let (screen, camera) = pair("screen.mp4", "camera.mp4");
        let (microphone, system) = pair("microphone.m4a", "system.m4a");
        VideoParts {
            screen,
            camera,
            microphone,
            system,
        }
    }

    pub fn video_project(&self, id: &str) -> Result<VideoProject, Error> {
        let entry = self.video(id)?;
        Ok(VideoProject {
            clicks: kept(&entry, CLICKS).unwrap_or_default(),
            keys: kept(&entry, KEYS).unwrap_or_default(),
            camera_moves: kept(&entry, CAMERA).unwrap_or_default(),
            parts: self.video_parts(&entry.id),
            edit: kept(&entry, EDIT),
            entry: entry.into(),
        })
    }

    /// Keeps the recording's edit, or forgets it.
    pub fn save_video_edit(&self, id: &str, edit: Option<VideoEdit>) -> Result<(), Error> {
        self.with_index(|index| {
            let mut entry = index.get(id).cloned().ok_or(Error::UnknownCapture)?;
            match &edit {
                Some(edit) => entry.extra.insert(EDIT.into(), serde_json::json!(edit)),
                None => entry.extra.remove(EDIT),
            };
            index.update(entry);
            Ok(())
        })
    }

    /// Writes the edited recording as a new capture beside it; none when it
    /// was cancelled.
    pub fn export_video(
        self: &Arc<Self>,
        id: &str,
        request: VideoExport,
    ) -> Result<Option<CaptureEntry>, Error> {
        let source = self.video(id)?;
        self.layout.ensure()?;
        let movie = self.layout.temp_path("mp4");
        let gif = self.layout.temp_path("gif");
        let made = self.export_files(&source, &request, &movie, &gif);
        let finished = match made {
            Ok(Some(made)) => self.keep_export(&source, made, request.copy).map(Some),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        for temp in [&movie, &gif] {
            let _ = std::fs::remove_file(temp);
        }
        finished
    }

    fn export_files<'a>(
        &self,
        source: &Entry,
        request: &VideoExport,
        movie: &'a Path,
        gif: &'a Path,
    ) -> Result<Option<Made<'a>>, Error> {
        let edit = &request.edit;
        let clicks: Vec<VideoClick> = edit
            .show_clicks
            .then(|| kept(source, CLICKS))
            .flatten()
            .unwrap_or_default();
        let keys: Vec<VideoKeyPress> = edit
            .show_keys
            .then(|| kept(source, KEYS))
            .flatten()
            .unwrap_or_default();
        let moves: Vec<CameraMove> = kept(source, CAMERA).unwrap_or_default();
        let json = serde_json::json!({
            "video": source.path,
            "out_path": path_text(movie),
            "width": request.width,
            "height": request.height,
            "fps": request.fps.clamp(1, 60),
            // A GIF's movie is only a step on the way to it.
            "hevc": request.codec == VideoCodec::Hevc && request.output == RecordingOutput::Mp4,
            "clips": edit.clips.iter().map(|clip| serde_json::json!({
                "start_ms": clip.start_ms, "end_ms": clip.end_ms,
            })).collect::<Vec<_>>(),
            "zooms": edit.zooms.iter().map(|zoom| serde_json::json!({
                "start_ms": zoom.start_ms, "end_ms": zoom.end_ms,
                "scale": zoom.scale, "x": zoom.x, "y": zoom.y,
            })).collect::<Vec<_>>(),
            "backdrop": edit.backdrop,
            "muted": edit.muted || request.output == RecordingOutput::Gif,
            "parts": self.video_parts(&source.id),
            "volumes": edit.volumes,
            "camera": edit.camera,
            "camera_hidden": edit.camera_hidden,
            "camera_moves": moves.iter().map(|moved| serde_json::json!({
                "t_ms": moved.t_ms, "place": moved.place,
            })).collect::<Vec<_>>(),
            "clicks": clicks.iter().map(|click| serde_json::json!({
                "t_ms": click.t_ms, "x": click.x, "y": click.y,
            })).collect::<Vec<_>>(),
            "keys": keys.iter().map(|press| serde_json::json!({
                "t_ms": press.t_ms, "keys": press.keys,
            })).collect::<Vec<_>>(),
        })
        .to_string();
        let exported: ExportReply = match self.native.export(&json) {
            Ok(reply) => parse(&reply)?,
            Err(error) if error.code == codes::CANCELLED => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if request.output == RecordingOutput::Mp4 {
            return Ok(Some(Made {
                path: movie,
                kind: Kind::Video,
                width: exported.width_px,
                height: exported.height_px,
                duration_ms: exported.duration_ms,
            }));
        }
        let json = serde_json::json!({
            "video": path_text(movie),
            "out_path": path_text(gif),
            "fps": request.gif_fps.clamp(1, 30),
            "max_width": request.gif_max_width.max(16),
            "max_frames": MAX_GIF_FRAMES,
        })
        .to_string();
        let reply: GifReply = parse(&self.native.make_gif(&json)?)?;
        Ok(Some(Made {
            path: gif,
            kind: Kind::Gif,
            width: reply.width_px,
            height: reply.height_px,
            duration_ms: exported.duration_ms,
        }))
    }

    fn keep_export(
        self: &Arc<Self>,
        source: &Entry,
        made: Made<'_>,
        copy: bool,
    ) -> Result<CaptureEntry, Error> {
        let created_ms = now_ms();
        let id = new_id(created_ms);
        let name = FileName::recording(Stamp::local(created_ms), made.kind == Kind::Gif);
        let folder = Path::new(&source.path)
            .parent()
            .ok_or(Error::UnknownCapture)?;
        let path = move_to_free_name(made.path, folder, |copy| name.nth(copy))?.path;
        let thumbnail = self.layout.thumbnail_path(&id);
        let json = serde_json::json!({
            "source": path_text(&path),
            "out_path": path_text(&thumbnail),
            "long_edge": THUMBNAIL_LONG_EDGE,
        });
        let thumbnail_path = match self.native.thumbnail(&json.to_string()) {
            Ok(_) if thumbnail.is_file() => path_text(&thumbnail),
            _ => String::new(),
        };
        let entry = Entry {
            id,
            kind: made.kind,
            bytes: std::fs::metadata(&path).map_or(0, |metadata| metadata.len()),
            in_library: source.in_library && self.layout.in_library(&path),
            path: path_text(&path),
            thumbnail_path,
            created_ms,
            width: made.width,
            height: made.height,
            scale: source.scale,
            duration_ms: made.duration_ms,
            extra: Default::default(),
        };
        self.add_entry(entry.clone())
            .map_err(|error| Error::Kept(entry.path.clone(), error.to_string()))?;
        if copy && let Err(error) = self.copy_entry(&entry) {
            (self.emit)(crate::CaptureEvent::Failed {
                message: error.to_string(),
            });
        }
        Ok(entry.into())
    }

    /// 0 to 1; none when nothing is being exported.
    pub fn export_progress(&self) -> Option<f64> {
        let reply = self.native.export_progress().ok()?;
        parse::<ExportProgress>(&reply).ok()?.progress
    }

    pub fn cancel_export(&self) -> Result<(), Error> {
        self.native.export_cancel().map_err(Error::from)
    }
}

/// An exported file still under its hidden name.
struct Made<'a> {
    path: &'a Path,
    kind: Kind,
    width: u32,
    height: u32,
    duration_ms: u64,
}
