//! Text in pictures of the screen, read on this device: Vision on macOS, Windows.Media.Ocr on
//! Windows, and the system's Tesseract on Linux. Nothing here keeps, logs or sends a picture or
//! its text.
//!
//! With the `window` feature, [`window`] takes the picture of the window in front, or of a
//! process's window. A caller asks for one only after its own privacy decision (excluded apps,
//! private windows, secure fields): this crate knows nothing of them.

use std::time::{Duration, Instant};

use image::RgbaImage;

#[cfg(target_os = "linux")]
mod tesseract;
#[cfg(target_os = "macos")]
mod vision;
#[cfg(feature = "window")]
pub mod window;
#[cfg(target_os = "windows")]
mod winrt;

#[cfg(target_os = "linux")]
use tesseract as engine;
#[cfg(target_os = "macos")]
use vision as engine;
#[cfg(target_os = "windows")]
use winrt as engine;

/// How long a screen may take when the caller names no limit.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// This computer has no engine: Linux without Tesseract, or Windows without a language that
    /// has OCR. The message says what to install.
    #[error("{0}")]
    Unavailable(String),
    #[error("reading the picture took too long")]
    TimedOut,
    #[error("reading the picture failed: {0}")]
    Failed(String),
}

/// Where a line is, in the picture's pixels from its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn union(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct TextLine {
    pub text: String,
    pub rect: Rect,
    /// From 0 to 1; none on Windows, whose engine doesn't tell.
    pub confidence: Option<f32>,
}

/// The lines read, from the top down.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct Recognized {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<TextLine>,
}

impl Recognized {
    /// The lines one under the other.
    pub fn text(&self) -> String {
        let lines: Vec<&str> = self.lines.iter().map(|line| line.text.as_str()).collect();
        lines.join("\n")
    }

    /// The lines whose centre is inside `rect`.
    pub fn within(&self, rect: Rect) -> impl Iterator<Item = &TextLine> {
        self.lines.iter().filter(move |line| {
            let x = line.rect.x + line.rect.width / 2.0;
            let y = line.rect.y + line.rect.height / 2.0;
            x >= rect.x && x <= rect.x + rect.width && y >= rect.y && y <= rect.y + rect.height
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The languages to expect, as ISO 639-1 or BCP 47 codes, most likely first. Empty leaves
    /// it to the system. One the engine doesn't have is skipped.
    pub languages: Vec<String>,
    /// [`DEFAULT_TIMEOUT`] when absent.
    pub timeout: Option<Duration>,
}

/// Fails with [`Error::Unavailable`], and what to install, where no text can be read. Cheap
/// enough to ask before each use.
pub fn available() -> Result<(), Error> {
    engine::available()
}

/// The text in `image`. Blocks (from tens of milliseconds to seconds): call it off the main
/// thread. A picture without text answers no lines, not an error.
pub fn recognize(image: &RgbaImage, options: &Options) -> Result<Recognized, Error> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Ok(Recognized::default());
    }
    let deadline = Instant::now() + options.timeout.unwrap_or(DEFAULT_TIMEOUT);
    let mut lines = engine::recognize(image, &options.languages, deadline)?;
    lines.retain(|line| !line.text.trim().is_empty());
    lines.sort_by(|a, b| {
        a.rect
            .y
            .total_cmp(&b.rect.y)
            .then(a.rect.x.total_cmp(&b.rect.x))
    });
    Ok(Recognized {
        width,
        height,
        lines,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod engine {
    use super::*;

    pub fn available() -> Result<(), Error> {
        Err(Error::Unavailable(
            "Text on the screen can't be read on this system.".into(),
        ))
    }

    pub fn recognize(
        _image: &RgbaImage,
        _languages: &[String],
        _deadline: Instant,
    ) -> Result<Vec<TextLine>, Error> {
        available().map(|()| Vec::new())
    }
}
