//! The frozen-screen area selector: writes the picture the app's window
//! shows, waits for the user's answer, and maps the area onto its monitor.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anlg_annotate_macos::{AnnotateError, codes};
use image::DynamicImage;

use super::area::{self, Monitor, Region, Selection};
use super::fail;
use super::gst::Rect;
use super::record::{AreaPicker, Cancel, Picked};
use crate::types::{AreaChoice, AreaFrame, AreaRect};
use crate::{Host, Screens};

const PICK_WITHIN: Duration = Duration::from_secs(5 * 60);
/// A selector window that never appeared counts as cancelled.
const SHOW_WITHIN: Duration = Duration::from_secs(20);
const FRAME_PREFIX: &str = "area-frame-";

struct Pending {
    frame: PathBuf,
    size: (u32, u32),
    hint: String,
    /// Filled once the selector asked where it is.
    placed: Option<(Region, Monitor, usize)>,
    choice: Option<AreaChoice>,
}

pub struct Selector {
    host: Arc<dyn Host>,
    /// Where the frozen picture is written for the window to show.
    frames: PathBuf,
    pending: Mutex<Option<Pending>>,
}

impl Selector {
    pub fn new(host: Arc<dyn Host>, frames: PathBuf) -> Self {
        Self {
            host,
            frames,
            pending: Mutex::new(None),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the selector shows: the frozen picture, the part of it under
    /// the selector's own monitor, and the hint.
    pub fn frame(&self) -> Option<AreaFrame> {
        let (path, size, hint) = {
            let pending = self.lock();
            let pending = pending.as_ref()?;
            (pending.frame.clone(), pending.size, pending.hint.clone())
        };
        let Screens { all, current } = self.host.selector_screens();
        let this = current.or_else(|| all.first().copied()).unwrap_or(Monitor {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
            scale: 1.0,
        });
        let region = area::region(size, &all, this);
        if let Some(pending) = self.lock().as_mut() {
            pending.placed = Some((region, this, all.len().max(1)));
        }
        Some(AreaFrame {
            image_path: path.to_string_lossy().into_owned(),
            image_width: size.0,
            image_height: size.1,
            region: AreaRect {
                x: region.rect.x,
                y: region.rect.y,
                width: region.rect.width,
                height: region.rect.height,
            },
            hint,
        })
    }

    pub fn choose(&self, choice: AreaChoice) {
        if let Some(pending) = self.lock().as_mut() {
            pending.choice.get_or_insert(choice);
        }
    }

    fn sweep(&self) {
        let Ok(files) = std::fs::read_dir(&self.frames) else {
            return;
        };
        for file in files.filter_map(Result::ok) {
            if file.file_name().to_string_lossy().starts_with(FRAME_PREFIX) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

fn save_frame(frame: &DynamicImage, path: &Path) -> Result<(), AnnotateError> {
    // Fast over small: it is read once, at once, then deleted.
    let file = std::fs::File::create(path).map_err(|error| fail(codes::IO, error))?;
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::NoFilter,
    );
    frame
        .to_rgba8()
        .write_with_encoder(encoder)
        .map_err(|error| fail(codes::IO, error))
}

impl AreaPicker for Selector {
    fn pick(
        &self,
        frame: &DynamicImage,
        hint: &str,
        cancel: &Cancel,
    ) -> Result<Picked, AnnotateError> {
        anlg_capture_core::fs::ensure_private_dir(&self.frames)
            .map_err(|error| fail(codes::IO, error))?;
        self.sweep();
        let path = self
            .frames
            .join(format!("{FRAME_PREFIX}{}.png", uuid_like()));
        save_frame(frame, &path)?;
        *self.lock() = Some(Pending {
            frame: path.clone(),
            size: (frame.width(), frame.height()),
            hint: hint.to_owned(),
            placed: None,
            choice: None,
        });
        if let Err(error) = self.host.open_selector() {
            *self.lock() = None;
            self.host.close_selector();
            let _ = std::fs::remove_file(&path);
            return Err(fail(
                codes::INTERNAL,
                format!("could not open the area selector: {error}"),
            ));
        }
        let asked = Instant::now();
        let mut seen = false;
        let choice = loop {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(choice) = self
                .lock()
                .as_ref()
                .and_then(|pending| pending.choice.clone())
            {
                break choice;
            }
            let up = self.host.selector_open();
            seen |= up;
            // Closed some other way, never shown, cancelled or forgotten.
            if (seen && !up)
                || (!seen && asked.elapsed() >= SHOW_WITHIN)
                || cancel.cancelled()
                || asked.elapsed() >= PICK_WITHIN
            {
                break AreaChoice::Cancel;
            }
        };
        let pending = self.lock().take();
        self.host.close_selector();
        let _ = std::fs::remove_file(&path);
        Ok(match choice {
            AreaChoice::Cancel => Picked::Cancelled,
            AreaChoice::Whole => Picked::Whole,
            AreaChoice::Window => Picked::Window,
            AreaChoice::Area {
                x,
                y,
                width,
                height,
            } => {
                let size = (frame.width(), frame.height());
                let (region, monitor, monitors) =
                    pending.and_then(|pending| pending.placed).unwrap_or((
                        Region {
                            rect: Rect {
                                x: 0,
                                y: 0,
                                width: size.0,
                                height: size.1,
                            },
                            trusted: false,
                        },
                        Monitor {
                            x: 0,
                            y: 0,
                            width: size.0,
                            height: size.1,
                            scale: 1.0,
                        },
                        1,
                    ));
                Picked::Area(Selection {
                    region,
                    rect: Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                    monitor,
                    monitors,
                })
            }
        })
    }
}

fn uuid_like() -> String {
    format!(
        "{:x}{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos())
    )
}
