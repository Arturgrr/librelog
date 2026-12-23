mod decode;
mod desktop;
mod encode;
mod grab;
mod record;
mod select;

pub use decode::Movie;
pub use desktop::{
    Monitor, Pointer, TopWindow, monitor_at, monitor_of, monitors, pointer, windows_in_front,
};
pub use encode::Encoder;
pub use grab::{Grabber, supported};
pub use record::{Ended, Recorded, Recording, Request};
pub use select::{Choice, Choices, select};

use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::Error;

impl From<windows::core::Error> for Error {
    fn from(error: windows::core::Error) -> Self {
        let message = error.message();
        if message.trim().is_empty() {
            Self(format!("Windows error {:#010x}", error.code().0))
        } else {
            Self(message)
        }
    }
}

/// COM and Media Foundation on this thread, for as long as it lives. Everything that uses them
/// must be dropped before it, on the same thread.
pub struct Media {
    com: bool,
}

impl Media {
    pub fn enter() -> Result<Self, Error> {
        // A thread already in another apartment works too, and is not ours to leave.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        if let Err(error) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } {
            if com {
                unsafe { CoUninitialize() };
            }
            return Err(error.into());
        }
        Ok(Self { com })
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// Two numbers in one attribute, as Media Foundation packs sizes and ratios.
fn pair(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_movie_reads_back_upright_in_its_own_colours_and_time() {
        let Ok(_media) = Media::enter() else {
            eprintln!("skipped: this Windows has no Media Foundation");
            return;
        };
        let path = std::env::temp_dir().join(format!("screen-movie-{}.mp4", std::process::id()));
        let (width, height) = (320_usize, 180_usize);
        // Red above blue, in BGRA.
        let picture: Vec<u8> = (0..height)
            .flat_map(|y| {
                let pixel = if y < height / 2 {
                    [0, 0, 255, 255]
                } else {
                    [255, 0, 0, 255]
                };
                pixel.repeat(width)
            })
            .collect();
        let mut encoder = Encoder::create(&path, (320, 180), 30).unwrap();
        encoder.show(picture.clone(), 0).unwrap();
        encoder.show(picture, 900).unwrap();
        encoder.finish(1_000).unwrap();

        let movie = Movie::open(&path).unwrap();
        assert_eq!(movie.size(), (320, 180));
        let mut corners = Vec::new();
        let count = movie
            .pictures(250, Duration::from_secs(30), |rgba| {
                let bottom = (height - 10) * width * 4;
                corners.push((rgba[0] > 150, rgba[2] > 150, rgba[bottom + 2] > 150));
                true
            })
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(count, 4);
        assert!(
            corners.iter().all(|seen| *seen == (true, false, true)),
            "{corners:?}"
        );
    }
}
