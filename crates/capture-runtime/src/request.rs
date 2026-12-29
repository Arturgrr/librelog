use anlg_capture_core::ImageFormat;

use crate::types::{Mode, Output};

/// The countdowns the settings offer, in seconds.
pub const COUNTDOWNS: [u32; 4] = [0, 3, 5, 10];

/// The settings a capture is built from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub copy: bool,
    pub save_to_folder: bool,
    /// Empty is the person's Downloads.
    pub folder: String,
    pub show_card: bool,
    pub open_editor: bool,
    /// `png` or `jpeg`.
    pub image_format: String,
    pub show_cursor: bool,
    pub record_fps: u32,
    /// Share of the screen's pixels a movie keeps, from 0.25 to 1.
    pub record_scale: f64,
    /// A movie's height at most; 0 for the screen's own.
    pub record_max_height: u32,
    /// `h264` or `hevc`.
    pub record_codec: String,
    pub record_cursor: bool,
    pub microphone: bool,
    pub system_audio: bool,
    pub countdown: u32,
    pub gif_fps: u32,
    pub gif_max_width: u32,
    pub camera: bool,
    /// Keep the camera and the sounds apart too, for the editor.
    pub separate_tracks: bool,
    /// Keep the shortcuts used, for the editor to show.
    pub record_keys: bool,
    /// The modifiers that draw while held during a recording.
    pub draw_keys: Vec<String>,
    /// The selector has the bar that switches between kinds of capture.
    pub bar: bool,
    /// A screenshot's area stays up to be adjusted before it is taken.
    pub adjust_area: bool,
}

impl Settings {
    /// Linux has no pointer switch for screenshots, no countdown, no audio, no bar and no HEVC;
    /// options left on from a Mac must not ask for the microphone.
    pub fn for_linux(self) -> Self {
        Self {
            show_cursor: false,
            record_codec: "h264".into(),
            microphone: false,
            system_audio: false,
            countdown: 0,
            camera: false,
            separate_tracks: false,
            record_keys: false,
            draw_keys: Vec::new(),
            bar: false,
            ..self
        }
    }

    /// Where it is saved: None keeps it in the library only, empty is Downloads.
    fn save_dir(&self) -> Option<String> {
        self.save_to_folder.then(|| self.folder.clone())
    }

    /// Where the card's Save puts it; None is Downloads.
    fn card_folder(&self) -> Option<String> {
        Some(self.folder.clone()).filter(|folder| !folder.is_empty())
    }

    pub(crate) fn screenshot(&self, mode: Mode) -> Screenshot {
        Screenshot {
            mode,
            format: match self.image_format.as_str() {
                "jpeg" => ImageFormat::Jpeg,
                _ => ImageFormat::Png,
            },
            show_cursor: self.show_cursor,
            copy: self.copy,
            save_dir: self.save_dir(),
            folder: self.card_folder(),
            show_card: self.show_card,
            bar: self.bar,
            adjust: self.adjust_area,
        }
    }

    pub(crate) fn recording(&self, output: Output, microphone: bool) -> Recording {
        Recording {
            mode: Mode::Area,
            output,
            fps: if self.record_fps == 60 { 60 } else { 30 },
            quality: quality(
                self.record_scale,
                self.record_max_height,
                &self.record_codec,
            ),
            show_cursor: self.record_cursor,
            microphone,
            system_audio: self.system_audio,
            countdown_s: if COUNTDOWNS.contains(&self.countdown) {
                self.countdown
            } else {
                0
            },
            gif_fps: self.gif_fps,
            gif_max_width: self.gif_max_width,
            copy: self.copy,
            save_dir: self.save_dir(),
            folder: self.card_folder(),
            show_card: self.show_card,
            camera: self.camera,
            bar: self.bar,
            separate_tracks: self.separate_tracks,
            record_keys: self.record_keys,
            draw_keys: self.draw_keys.clone(),
        }
    }
}

/// The engine's request for a screenshot, but for the words it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Screenshot {
    pub mode: Mode,
    pub format: ImageFormat,
    pub show_cursor: bool,
    pub copy: bool,
    pub save_dir: Option<String>,
    pub folder: Option<String>,
    pub show_card: bool,
    pub bar: bool,
    pub adjust: bool,
}

/// The engine's request for a recording, but for the words it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub mode: Mode,
    pub output: Output,
    pub fps: u32,
    pub quality: Quality,
    pub show_cursor: bool,
    pub microphone: bool,
    pub system_audio: bool,
    pub countdown_s: u32,
    pub gif_fps: u32,
    pub gif_max_width: u32,
    pub copy: bool,
    pub save_dir: Option<String>,
    pub folder: Option<String>,
    pub show_card: bool,
    pub camera: bool,
    pub bar: bool,
    pub separate_tracks: bool,
    pub record_keys: bool,
    pub draw_keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    /// None for all of the screen's pixels.
    pub scale: Option<f64>,
    /// None for the screen's own.
    pub max_height: Option<u32>,
    /// Else H.264.
    pub hevc: bool,
}

/// A movie's size and codec from the settings, also for a meeting's screen recording.
pub fn quality(scale: f64, max_height: u32, codec: &str) -> Quality {
    Quality {
        scale: (scale > 0.0 && scale < 1.0).then(|| scale.max(0.25)),
        max_height: (max_height > 0).then_some(max_height),
        hevc: codec == "hevc",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_stays_in_the_library_when_saving_is_off_and_no_folder_is_downloads() {
        for (save_to_folder, folder, save_dir, card_folder) in [
            (true, "/pictures", Some("/pictures"), Some("/pictures")),
            (false, "/pictures", None, Some("/pictures")),
            (true, "", Some(""), None),
            (false, "", None, None),
        ] {
            let settings = Settings {
                save_to_folder,
                folder: folder.into(),
                ..Settings::default()
            };
            let request = settings.screenshot(Mode::Fullscreen);
            assert_eq!(request.save_dir.as_deref(), save_dir);
            assert_eq!(request.folder.as_deref(), card_folder);
        }
    }

    #[test]
    fn a_recording_keeps_to_what_the_engine_takes() {
        let settings = Settings {
            record_fps: 50,
            countdown: 4,
            record_scale: 0.1,
            record_max_height: 1080,
            record_codec: "hevc".into(),
            microphone: true,
            ..Settings::default()
        };
        let request = settings.recording(Output::Gif, true);
        assert_eq!((request.fps, request.countdown_s), (30, 0));
        assert_eq!(
            request.quality,
            Quality {
                scale: Some(0.25),
                max_height: Some(1080),
                hevc: true,
            }
        );
        assert_eq!(quality(1.0, 0, "").scale, None);
        let linux = settings.for_linux();
        assert!(!linux.microphone && linux.record_codec == "h264");
        assert_eq!(linux.record_max_height, 1080);
    }
}
