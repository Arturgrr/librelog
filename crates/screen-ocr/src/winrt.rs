//! Windows' own OCR (`Windows.Media.Ocr`), which reads the languages whose packs are installed.

use std::time::{Duration, Instant};

use image::RgbaImage;
use image::imageops::{self, FilterType};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::HSTRING;

use crate::{Error, Rect, TextLine};

/// `AsyncStatus::Started`, whose type `windows` doesn't export.
const STARTED: i32 = 0;
const POLL: Duration = Duration::from_millis(5);
const NO_LANGUAGE: &str = "Windows has no language that can read text from pictures. Add one in Settings > Time & language > Language & region.";

fn failed(error: windows::core::Error) -> Error {
    Error::Failed(error.message())
}

/// Keeps COM up on this thread for the calls made while it lives.
struct Com(bool);

impl Com {
    fn enter() -> Self {
        // A thread already in another apartment works too, and is not ours to leave.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn available() -> Result<(), Error> {
    let _com = Com::enter();
    let any = OcrEngine::AvailableRecognizerLanguages()
        .and_then(|languages| languages.Size())
        .map_err(failed)?;
    if any == 0 {
        return Err(Error::Unavailable(NO_LANGUAGE.into()));
    }
    Ok(())
}

/// The first of `languages` Windows can read, else the person's own.
fn engine(languages: &[String]) -> Result<OcrEngine, Error> {
    for tag in languages {
        let Ok(language) = Language::CreateLanguage(&HSTRING::from(tag.as_str())) else {
            continue;
        };
        if OcrEngine::IsLanguageSupported(&language).unwrap_or(false)
            && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&language)
        {
            return Ok(engine);
        }
    }
    // An absent engine comes back as an error, with nothing to tell it from others.
    OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| Error::Unavailable(NO_LANGUAGE.into()))
}

pub fn recognize(
    image: &RgbaImage,
    languages: &[String],
    deadline: Instant,
) -> Result<Vec<TextLine>, Error> {
    let _com = Com::enter();
    let engine = engine(languages)?;
    let largest = OcrEngine::MaxImageDimension().unwrap_or(2600).max(1);
    let long = image.width().max(image.height());
    let scale = (largest as f32 / long as f32).min(1.0);
    let mut picture = if scale < 1.0 {
        let side = |value: u32| ((value as f32 * scale) as u32).clamp(1, largest);
        imageops::resize(
            image,
            side(image.width()),
            side(image.height()),
            FilterType::Triangle,
        )
    } else {
        image.clone()
    };
    for pixel in picture.pixels_mut() {
        pixel.0 = [pixel.0[2], pixel.0[1], pixel.0[0], 255];
    }
    let buffer = CryptographicBuffer::CreateFromByteArray(picture.as_raw()).map_err(failed)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        picture.width() as i32,
        picture.height() as i32,
    )
    .map_err(failed)?;
    let reading = engine.RecognizeAsync(&bitmap).map_err(failed)?;
    while reading.Status().map_err(failed)?.0 == STARTED {
        if Instant::now() >= deadline {
            let _ = reading.Cancel();
            return Err(Error::TimedOut);
        }
        std::thread::sleep(POLL);
    }
    let result = reading.GetResults().map_err(failed)?;
    let mut lines = Vec::new();
    for line in result.Lines().map_err(failed)? {
        let mut place: Option<Rect> = None;
        for word in line.Words().map_err(failed)? {
            let rect = word.BoundingRect().map_err(failed)?;
            let rect = Rect {
                x: rect.X / scale,
                y: rect.Y / scale,
                width: rect.Width / scale,
                height: rect.Height / scale,
            };
            place = Some(place.map_or(rect, |place| place.union(rect)));
        }
        let Some(rect) = place else { continue };
        lines.push(TextLine {
            text: line.Text().map_err(failed)?.to_string_lossy(),
            rect,
            confidence: None,
        });
    }
    Ok(lines)
}
