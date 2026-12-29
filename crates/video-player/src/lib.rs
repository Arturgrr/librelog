//! Plays a movie of the computer with what its system brings: GStreamer on
//! Linux, AVFoundation on macOS. It draws nothing: whoever plays one asks for
//! its newest picture with [`Movie::poll`] while it is busy or plays.
//! [`open`] returns at once, and what goes wrong is told by `poll`.

#[cfg(target_os = "linux")]
mod gst;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The longest a side of its pictures may be; none for a movie that is only
    /// heard.
    pub largest: Option<u32>,
    pub sound: bool,
}

/// Its pixels are blue, green, red and alpha, with nothing between the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A picture that may still have to be copied, which takes a while: not for the
/// main thread.
pub struct Shot(Box<dyn FnOnce() -> Option<Picture> + Send>);

impl Shot {
    pub fn new(read: impl FnOnce() -> Option<Picture> + Send + 'static) -> Self {
        Self(Box::new(read))
    }

    pub fn read(self) -> Option<Picture> {
        (self.0)()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// This computer lacks the player, or a decoder for this movie.
    Lacking(String),
    /// The file can't be played.
    Broken(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// Its length is known, and it can be played.
    pub ready: bool,
    pub duration: Duration,
    /// The pixels of the movie, whatever those of its pictures are.
    pub size: (u32, u32),
    pub position: Duration,
    /// It got to its end while it played.
    pub ended: bool,
    /// It is opening, or on its way to another place.
    pub busy: bool,
}

#[derive(Default)]
pub struct Update {
    pub state: State,
    /// The one to show, when it is not the one of the last time.
    pub shot: Option<Shot>,
    pub problem: Option<Problem>,
}

pub trait Movie {
    fn play(&mut self);
    fn pause(&mut self);
    /// Goes to a place exactly, playing or not. Of several, the last one counts.
    fn seek(&mut self, to: Duration);
    /// From 0 to 1.
    fn set_volume(&mut self, volume: f64);
    fn poll(&mut self) -> Update;
}

/// Opens a movie, stopped at its start. On macOS it has to be on the main
/// thread.
pub fn open(path: &Path, options: Options) -> Box<dyn Movie> {
    #[cfg(target_os = "linux")]
    return Box::new(linux::Player::open(path, options));
    #[cfg(target_os = "macos")]
    return match macos::Player::open(path, options) {
        Some(player) => Box::new(player),
        None => Box::new(Unplayable("It was not opened on the main thread")),
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (path, options);
        Box::new(Unplayable("Movies are not played on this system"))
    }
}

#[cfg(not(target_os = "linux"))]
struct Unplayable(&'static str);

#[cfg(not(target_os = "linux"))]
impl Movie for Unplayable {
    fn play(&mut self) {}
    fn pause(&mut self) {}
    fn seek(&mut self, _: Duration) {}
    fn set_volume(&mut self, _: f64) {}
    fn poll(&mut self) -> Update {
        Update {
            problem: Some(Problem::Lacking(self.0.into())),
            ..Update::default()
        }
    }
}
