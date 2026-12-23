//! Reads the text drawn in a call app's windows with the system's OCR. The pictures and their
//! text stay in memory and are dropped after each look.

use std::time::Duration;

use anlg_screen_ocr::{Options, window};

/// Zoom writes who is talking in its meeting window or in the small one beside a shared screen.
const MOST_WINDOWS: usize = 2;
const TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) struct ScreenReader;

impl anlg_detect::WindowTextReader for ScreenReader {
    fn read_windows(&self, pids: &[u32]) -> Result<Vec<anlg_detect::RecognizedLine>, String> {
        if !window::allowed() {
            return Err("screen recording isn't allowed".to_string());
        }
        anlg_screen_ocr::available().map_err(|error| error.to_string())?;
        let options = Options {
            languages: vec!["en".to_string()],
            timeout: Some(TIMEOUT),
        };
        let mut lines = Vec::new();
        for window in window::of_processes(pids).iter().take(MOST_WINDOWS) {
            let picture = window::picture(window)?;
            let read = anlg_screen_ocr::recognize(&picture, &options)
                .map_err(|error| error.to_string())?;
            let (width, height) = (read.width.max(1) as f32, read.height.max(1) as f32);
            lines.extend(
                read.lines
                    .into_iter()
                    .map(|line| anlg_detect::RecognizedLine {
                        text: line.text,
                        x: line.rect.x / width,
                        y: line.rect.y / height,
                        width: line.rect.width / width,
                        height: line.rect.height / height,
                    }),
            );
        }
        Ok(lines)
    }
}
