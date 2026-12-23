//! Annotations recorded by the desktop app: screen recordings with red ink
//! and narration, each a folder `anlg_annotate_core` reads, kept beside the
//! database in `annotations/`.

use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use serde::Serialize;

/// Where the desktop app keeps the annotations for the database at `db_path`.
pub fn root_for(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("annotations")
}

pub const DEFAULT_LIMIT: u32 = 20;
pub const MAX_LIMIT: u32 = 100;
/// The largest contact sheet returned as image content; a larger one is
/// left to its path.
pub const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct ListAnnotationsInput {
    /// How many to return, newest first (default 20, at most 100).
    pub limit: Option<u32>,
    /// open, resolved or all (the default).
    pub status: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct GetAnnotationInput {
    /// An id from list_annotations; the newest annotation when omitted.
    pub id: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AnnotationListItem {
    pub id: String,
    /// When the recording started, in ms since the Unix epoch.
    pub created_at_ms: u64,
    pub duration_ms: u64,
    /// The app in front when it started.
    pub app: Option<String>,
    pub window_title: Option<String>,
    /// The annotation's folder on this computer.
    pub folder: String,
    /// Resolved by the person or an agent (resolve_annotation).
    pub resolved: bool,
    /// The replies on it, oldest first.
    pub replies: Vec<anlg_agent_access::AnnotationReviewReply>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AnnotationList {
    pub annotations: Vec<AnnotationListItem>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AnnotationDetail {
    #[serde(flatten)]
    pub item: AnnotationListItem,
    /// The summary.md text: what was said and marked, frame by frame.
    pub summary: String,
    /// The narration's transcript.
    pub transcript: String,
    /// Every key frame on one image; also returned as image content.
    pub contact_sheet: String,
    /// The numbered key frames at full size, with the ink drawn on them.
    pub key_frames: Vec<String>,
    /// The marked part of each key frame on its own, where it is a small part.
    pub details: Vec<String>,
    /// What the pointer did besides drawing: clicks, pointing and rests.
    pub gestures: Vec<AnnotationGesture>,
    /// What was not recorded or was lost.
    pub not_captured: Vec<String>,
    /// The screen recording, until retention removes it.
    pub video: Option<String>,
    /// The narration audio, until retention removes it.
    pub audio: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AnnotationGesture {
    /// `click`, `point` or `rest`.
    pub kind: String,
    /// In ms from the start of the annotation.
    pub start_ms: u64,
    pub end_ms: u64,
    /// Where, as fractions of the recorded area from its top-left corner.
    pub x: f32,
    pub y: f32,
    /// The name of what was clicked or pointed at, when it is known.
    pub label: Option<String>,
    /// What it is, such as button or link.
    pub role: Option<String>,
    /// The words said with it.
    pub said: Option<String>,
    pub description: String,
    /// The key frame that shows it.
    pub key_frame: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct RequestAnnotationInput {
    /// What the person should show and say, in one or two sentences and in their language, such
    /// as "Show me how the menu jumps when you open it". Required unless request_id is given.
    pub message: Option<String>,
    /// Your name as the person knows you, such as Claude Code.
    pub from: Option<String>,
    /// Keeps waiting for an earlier request instead of asking again.
    pub request_id: Option<String>,
    /// How long to wait for the annotation before returning (default 50, at most 600 seconds).
    pub wait_seconds: Option<u64>,
}

pub const DEFAULT_REQUEST_WAIT_SECS: u64 = 50;
pub const MAX_REQUEST_WAIT_SECS: u64 = 600;

/// Where a request for an annotation stands.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AnnotationRequestStatus {
    /// Pass it as request_id to keep waiting.
    pub request_id: String,
    /// `asked`, `recording` or `preparing` while it is under way; `done`, `declined`, `expired`,
    /// `replaced` (another request took its place) or `failed` once it is over.
    pub state: String,
    /// Why it failed.
    pub message: Option<String>,
    /// What to do next.
    pub next: String,
    /// The annotation, once it is done.
    pub annotation: Option<AnnotationDetail>,
}

/// Asks the running app for an annotation, or follows `request_id`, for up to `wait`. The person
/// records it, or not: nothing records by itself. Returns the id, the state, why it failed and
/// the annotation's id once it is done.
pub async fn request(
    api: &crate::local_api::LocalApi,
    message: Option<&str>,
    from: Option<&str>,
    request_id: Option<&str>,
    wait: std::time::Duration,
) -> crate::Result<(AnnotationRequestStatus, Option<String>)> {
    const PATH: &str = "/v1/annotations/requests";
    /// The longest one look waits in the app.
    const LOOK_SECS: u64 = 20;
    let until = std::time::Instant::now() + wait;
    let id = match request_id {
        Some(id) => {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
                return Err(crate::Error::InvalidRequest(
                    "request_id is not one this tool returned".into(),
                ));
            }
            id.to_owned()
        }
        None => {
            let message = message
                .map(str::trim)
                .filter(|message| !message.is_empty())
                .ok_or_else(|| {
                    crate::Error::InvalidRequest("say in message what to show".into())
                })?;
            let asked = api
                .post_json(
                    PATH,
                    Some(serde_json::json!({ "message": message, "from": from })),
                    Some(crate::local_api::QUICK_TIMEOUT),
                )
                .await?;
            asked["request"]["id"]
                .as_str()
                .ok_or_else(|| crate::Error::operation("ask for an annotation", "no id"))?
                .to_owned()
        }
    };
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        let look = left.as_secs().min(LOOK_SECS);
        let reply = api.get_json(&format!("{PATH}/{id}?wait={look}")).await?;
        let state = reply["request"]["state"]
            .as_str()
            .unwrap_or("failed")
            .to_owned();
        let waiting = matches!(state.as_str(), "asked" | "recording" | "preparing");
        if waiting && look > 0 {
            continue;
        }
        let next = match state.as_str() {
            "asked" => {
                "The person has not started yet. Call request_annotation again with this request_id to keep waiting, or go on without it."
            }
            "recording" | "preparing" => {
                "The annotation is on its way. Call request_annotation again with this request_id."
            }
            "done" => {
                "Read the summary beside the contact sheet, and get_annotation_frame for a closer look."
            }
            "declined" => "The person chose not to record. Do not ask again; go on without it.",
            "expired" => "The person did not answer. Ask in the conversation instead.",
            "replaced" => "A newer request took this one's place.",
            _ => "Tell the person what went wrong.",
        };
        return Ok((
            AnnotationRequestStatus {
                request_id: id,
                message: reply["request"]["message"].as_str().map(str::to_owned),
                next: next.into(),
                state,
                annotation: None,
            },
            reply["request"]["annotation_id"]
                .as_str()
                .map(str::to_owned),
        ));
    }
}

fn item(entry: &anlg_annotate_core::library::Entry) -> AnnotationListItem {
    let annotation = &entry.annotation;
    AnnotationListItem {
        id: annotation.id.clone(),
        created_at_ms: annotation.created_at_ms,
        duration_ms: annotation.duration_ms,
        app: annotation.target.app.clone(),
        window_title: annotation.target.window_title.clone(),
        folder: entry.dir.to_string_lossy().into_owned(),
        resolved: false,
        replies: Vec::new(),
    }
    .with_review(anlg_agent_access::read_review(&entry.dir))
}

impl AnnotationListItem {
    fn with_review(self, review: Option<anlg_agent_access::AnnotationReview>) -> Self {
        let review = review.unwrap_or_default();
        Self {
            resolved: review.resolved,
            replies: review.replies,
            ..self
        }
    }
}

pub fn list(root: &Path, limit: Option<u32>, status: Option<&str>) -> AnnotationList {
    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
    AnnotationList {
        annotations: anlg_annotate_core::library::list(root)
            .iter()
            .map(item)
            .filter(|a| match status {
                Some("open") => !a.resolved,
                Some("resolved") => a.resolved,
                _ => true,
            })
            .take(limit)
            .collect(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no annotation found")]
    None,
    #[error("annotation {0} not found")]
    NotFound(String),
    #[error("could not read the annotation: {0}")]
    Read(String),
    #[error("{0}")]
    Invalid(String),
}

/// `name`, as the manifest gives it, when it is a file inside `dir`: a
/// relative path of plain parts (`contact-sheet.png`, `frames/frame-01.png`)
/// that still resolves inside the folder, links followed.
fn inside(dir: &Path, name: &str) -> Option<PathBuf> {
    let relative = Path::new(name);
    let plain = relative.components().next().is_some()
        && relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if !plain {
        return None;
    }
    let path = dir.join(relative);
    let real = path.canonicalize().ok()?;
    (real.starts_with(dir.canonicalize().ok()?) && real.is_file()).then_some(path)
}

/// The annotation `id`, or the newest. Ids are folder names, never paths.
fn entry(root: &Path, id: Option<&str>) -> Result<anlg_annotate_core::library::Entry, Error> {
    Ok(match id {
        None => anlg_annotate_core::library::latest(root).ok_or(Error::None)?,
        Some(id) => {
            let valid = id.starts_with(anlg_annotate_core::BUNDLE_PREFIX)
                && !id.contains(['/', '\\'])
                && !id.contains("..");
            if !valid {
                return Err(Error::NotFound(id.to_owned()));
            }
            let dir = root.join(id);
            let annotation = anlg_annotate_core::library::read(&dir)
                .map_err(|_| Error::NotFound(id.to_owned()))?;
            anlg_annotate_core::library::Entry { dir, annotation }
        }
    })
}

/// The annotation `id`, or the newest, with its contact sheet's bytes when
/// they are small enough to return as an image. Ids are folder names, never
/// paths.
pub fn get(root: &Path, id: Option<&str>) -> Result<(AnnotationDetail, Option<Vec<u8>>), Error> {
    let entry = entry(root, id)?;
    let dir = &entry.dir;
    let path = |name: &str| inside(dir, name).map(|path| path.to_string_lossy().into_owned());
    let summary = std::fs::read_to_string(dir.join(anlg_annotate_core::SUMMARY_FILE))
        .map_err(|error| Error::Read(error.to_string()))?;
    let annotation = &entry.annotation;
    let sheet_path = inside(dir, &annotation.contact_sheet)
        .ok_or_else(|| Error::Read("the contact sheet is not in the annotation's folder".into()))?;
    let size = std::fs::metadata(&sheet_path)
        .map_err(|error| Error::Read(error.to_string()))?
        .len();
    let sheet = if size <= MAX_IMAGE_BYTES {
        Some(std::fs::read(&sheet_path).map_err(|error| Error::Read(error.to_string()))?)
    } else {
        None
    };
    let detail = AnnotationDetail {
        item: item(&entry),
        summary,
        transcript: annotation.transcript.text.clone(),
        contact_sheet: sheet_path.to_string_lossy().into_owned(),
        key_frames: annotation
            .keyframes
            .iter()
            .filter_map(|k| path(&k.file))
            .collect(),
        details: annotation
            .keyframes
            .iter()
            .filter_map(|k| path(k.detail.as_deref()?))
            .collect(),
        gestures: annotation
            .gestures
            .iter()
            .map(|gesture| AnnotationGesture {
                kind: match gesture.kind {
                    anlg_annotate_core::GestureKind::Click => "click",
                    anlg_annotate_core::GestureKind::Point => "point",
                    anlg_annotate_core::GestureKind::Rest => "rest",
                }
                .into(),
                start_ms: gesture.t0,
                end_ms: gesture.t1,
                x: gesture.at[0],
                y: gesture.at[1],
                label: gesture.label.clone(),
                role: gesture.role.clone(),
                said: gesture.said.clone(),
                description: gesture.description.clone(),
                key_frame: gesture.frame.as_deref().and_then(path),
            })
            .collect(),
        not_captured: annotation.gaps.clone(),
        video: annotation.video.as_deref().and_then(path),
        audio: annotation.audio.as_deref().and_then(path),
    };
    Ok((detail, sheet))
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct GetAnnotationFrameInput {
    /// An id from list_annotations; the newest annotation when omitted.
    pub id: Option<String>,
    /// The key frame's number, as drawn on it and listed in the summary (1 is the first).
    pub frame: u32,
    /// A part of the frame to zoom into, as fractions of its width and height; the whole frame
    /// when omitted.
    pub region: Option<Region>,
}

/// A rectangle as fractions (0 to 1) of the frame, from its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, Serialize, schemars::JsonSchema)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl std::str::FromStr for Region {
    type Err = String;

    /// `X,Y,WIDTH,HEIGHT`, each a fraction such as `0.5,0,0.5,0.5` for the top-right quarter.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parts = text
            .split(',')
            .map(|part| part.trim().parse::<f64>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "use X,Y,WIDTH,HEIGHT as fractions, such as 0.5,0,0.5,0.5".to_string())?;
        let [x, y, width, height] = parts[..] else {
            return Err("use four numbers: X,Y,WIDTH,HEIGHT".into());
        };
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AnnotationFrame {
    pub id: String,
    pub frame: u32,
    /// When the frame was on screen, in ms from the start of the annotation.
    pub t_ms: u64,
    /// Why it was chosen: the marks drawn on it, or a scene change.
    pub event: String,
    /// What was said around it.
    pub said: Option<String>,
    /// The key frame file, at full size.
    pub file: String,
    /// The part of the frame returned, in pixels of the full frame.
    pub crop: PixelRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The pixels `region` covers in a `width` × `height` frame: at least one pixel, inside it.
fn pixels(region: Option<Region>, width: u32, height: u32) -> Result<PixelRect, Error> {
    let Some(region) = region else {
        return Ok(PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        });
    };
    let fractions = [region.x, region.y, region.width, region.height];
    if fractions.iter().any(|value| !(0.0..=1.0).contains(value))
        || region.width == 0.0
        || region.height == 0.0
        || region.x + region.width > 1.0 + f64::EPSILON
        || region.y + region.height > 1.0 + f64::EPSILON
    {
        return Err(Error::Invalid(
            "the region must lie inside the frame, as fractions from 0 to 1".into(),
        ));
    }
    let x = ((region.x * f64::from(width)).floor() as u32).min(width - 1);
    let y = ((region.y * f64::from(height)).floor() as u32).min(height - 1);
    let right = ((region.x + region.width) * f64::from(width)).ceil() as u32;
    let bottom = ((region.y + region.height) * f64::from(height)).ceil() as u32;
    Ok(PixelRect {
        x,
        y,
        width: right.clamp(x + 1, width) - x,
        height: bottom.clamp(y + 1, height) - y,
    })
}

/// One key frame of an annotation as a PNG, or the part of it `region` names, so an agent can
/// look closer at what was marked than the contact sheet shows.
pub fn frame(
    root: &Path,
    id: Option<&str>,
    number: u32,
    region: Option<Region>,
) -> Result<(AnnotationFrame, Vec<u8>), Error> {
    let entry = entry(root, id)?;
    let keyframe = entry
        .annotation
        .keyframes
        .iter()
        .find(|keyframe| keyframe.index == number as usize)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "frame {number} not found; this annotation has {} key frames",
                entry.annotation.keyframes.len()
            ))
        })?;
    let path = inside(&entry.dir, &keyframe.file)
        .ok_or_else(|| Error::Read("the key frame is not in the annotation's folder".into()))?;
    let bytes = std::fs::read(&path).map_err(|error| Error::Read(error.to_string()))?;
    let image =
        anlg_annotate_core::decode_png(&bytes).map_err(|error| Error::Read(error.to_string()))?;
    let crop = pixels(region, image.width, image.height)?;
    let png = if region.is_none() {
        bytes
    } else {
        let row = image.width as usize * 4;
        let mut rgba = Vec::with_capacity(crop.width as usize * crop.height as usize * 4);
        for y in crop.y..crop.y + crop.height {
            let start = y as usize * row + crop.x as usize * 4;
            rgba.extend_from_slice(&image.rgba[start..start + crop.width as usize * 4]);
        }
        anlg_annotate_core::encode_png(&anlg_annotate_core::RgbaFrame::new(
            keyframe.t,
            crop.width,
            crop.height,
            rgba,
        ))
        .map_err(|error| Error::Read(error.to_string()))?
    };
    Ok((
        AnnotationFrame {
            id: entry.annotation.id.clone(),
            frame: number,
            t_ms: keyframe.t,
            event: keyframe.event.clone(),
            said: keyframe.said.clone(),
            file: path.to_string_lossy().into_owned(),
            crop,
        },
        png,
    ))
}

/// Writes the whole annotation folder (manifest, summary, key frames, contact sheet and the
/// media retention kept) into one zip, to hand to an agent or another person as a single file.
/// Returns the annotation's id, how many files went in and the zip's bytes.
pub fn bundle(root: &Path, id: Option<&str>) -> Result<(String, usize, Vec<u8>), Error> {
    use std::io::Write as _;

    let entry = entry(root, id)?;
    let read = |error: std::io::Error| Error::Read(error.to_string());
    let mut files = Vec::new();
    collect_files(&entry.dir, &entry.dir, &mut files).map_err(read)?;
    files.sort();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let prefix = entry.annotation.id.clone();
    for relative in &files {
        let name = format!(
            "{prefix}/{}",
            relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        );
        zip.start_file(name, options)
            .map_err(|error| Error::Read(error.to_string()))?;
        zip.write_all(&std::fs::read(entry.dir.join(relative)).map_err(read)?)
            .map_err(read)?;
    }
    let zip = zip
        .finish()
        .map_err(|error| Error::Read(error.to_string()))?;
    Ok((prefix, files.len(), zip.into_inner()))
}

/// Regular files under `dir`, relative to `base`; links are left out so the zip holds only what
/// the folder itself contains.
fn collect_files(base: &Path, dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        let kind = item.file_type()?;
        if kind.is_dir() {
            collect_files(base, &item.path(), files)?;
        } else if kind.is_file() {
            files.push(
                item.path()
                    .strip_prefix(base)
                    .map(Path::to_path_buf)
                    .unwrap_or_default(),
            );
        }
    }
    Ok(())
}

pub fn base64_png(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_inside_the_annotation_folder_are_named_or_read() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("secret.png");
        std::fs::write(&outside, b"secret").unwrap();
        let dir = root.path().join("annotation-1");
        std::fs::create_dir_all(dir.join("frames")).unwrap();
        std::fs::write(dir.join("contact-sheet.png"), b"png").unwrap();
        std::fs::write(dir.join("frames/frame-01.png"), b"png").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, dir.join("link.png")).unwrap();

        assert!(inside(&dir, "contact-sheet.png").is_some());
        assert!(inside(&dir, "frames/frame-01.png").is_some());
        for tampered in [
            "../secret.png",
            "frames/../../secret.png",
            outside.to_str().unwrap(),
            "link.png",
            "",
            "frames",
        ] {
            assert_eq!(inside(&dir, tampered), None, "{tampered}");
        }
    }

    #[test]
    fn region_is_the_pixels_it_covers_inside_the_frame() {
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: 100,
            height: 50,
        };
        assert_eq!(pixels(None, 100, 50).unwrap(), whole);
        assert_eq!(
            pixels(Some("0.5,0,0.5,0.5".parse().unwrap()), 100, 50).unwrap(),
            PixelRect {
                x: 50,
                y: 0,
                width: 50,
                height: 25
            }
        );
        for bad in ["0.8,0,0.5,0.5", "0,0,0,1", "-0.1,0,0.5,0.5"] {
            assert!(
                pixels(Some(bad.parse().unwrap()), 100, 50).is_err(),
                "{bad}"
            );
        }
        assert!("1,2,3".parse::<Region>().is_err());
    }

    fn annotation(root: &Path) -> PathBuf {
        let id = "annotation-1";
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("frames")).unwrap();
        let frame = anlg_annotate_core::RgbaFrame::new(0, 4, 2, (0..32).collect());
        let png = anlg_annotate_core::encode_png(&frame).unwrap();
        std::fs::write(dir.join("frames/frame-01.png"), &png).unwrap();
        std::fs::write(dir.join("contact-sheet.png"), &png).unwrap();
        std::fs::write(dir.join(anlg_annotate_core::SUMMARY_FILE), "# Summary").unwrap();
        let manifest = serde_json::json!({
            "version": 1, "id": id, "createdAtMs": 1, "durationMs": 1000,
            "target": { "width": 4.0, "height": 2.0, "scale": 1.0 },
            "transcript": { "source": "none", "text": "" },
            "strokes": [], "marks": [],
            "keyframes": [{ "index": 1, "t": 500, "reason": "scene_change", "file": "frames/frame-01.png", "event": "scene changed" }],
            "contactSheet": "contact-sheet.png"
        });
        std::fs::write(dir.join(anlg_annotate_core::MANIFEST), manifest.to_string()).unwrap();
        dir
    }

    #[test]
    fn crops_a_key_frame_and_bundles_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let dir = annotation(root.path());
        anlg_annotate_core::library::read(&dir)
            .expect("the fixture matches annotate-core's manifest");
        let region = Some("0.5,0.5,0.5,0.5".parse().unwrap());
        let (frame, png) = frame(root.path(), None, 1, region).unwrap();
        assert_eq!(frame.t_ms, 500);
        let cropped = anlg_annotate_core::decode_png(&png).unwrap();
        assert_eq!((cropped.width, cropped.height), (2, 1));
        // Bottom-right 2×1 of a 4×2 frame: pixels 6 and 7, bytes 24..32.
        assert_eq!(cropped.rgba, (24..32).collect::<Vec<u8>>());
        assert!(super::frame(root.path(), None, 2, None).is_err());

        let (id, count, zip) = bundle(root.path(), Some("annotation-1")).unwrap();
        assert_eq!((id.as_str(), count), ("annotation-1", 4));
        let archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        assert!(
            archive
                .file_names()
                .any(|name| name == "annotation-1/frames/frame-01.png")
        );
    }
}
