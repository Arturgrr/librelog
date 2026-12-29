use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use anlg_video_player::{Movie, Picture, Shot, State, Update};

use super::{MoviesOf, Options, Problem};

/// How far a made up movie gets each time it is asked, while it plays.
const STEP: Duration = Duration::from_millis(40);

/// What was asked of a made up movie.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reel {
    pub path: PathBuf,
    pub plays: bool,
    pub volume: f64,
    pub position: Duration,
    pub closed: bool,
}

pub type Draw = Rc<dyn Fn(&std::path::Path, Duration) -> Picture>;

/// Movies without a decoder: of one shade that gets lighter as they go.
#[derive(Clone)]
pub struct FakeMovies {
    pub reels: Rc<RefCell<Vec<Reel>>>,
    pub problem: Rc<RefCell<Option<Problem>>>,
    pub length: Duration,
    draw: Draw,
}

/// Movies that show one picture all along, which is read when first shown.
pub fn filmed(path: PathBuf) -> Draw {
    let kept = std::cell::OnceCell::new();
    Rc::new(move |_, _| {
        let (width, height, pixels) = kept.get_or_init(|| {
            let mut picture = image::open(&path).unwrap().thumbnail(1200, 1200).to_rgba8();
            for pixel in picture.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            (picture.width(), picture.height(), picture.into_raw())
        });
        Picture {
            width: *width,
            height: *height,
            pixels: pixels.clone(),
        }
    })
}

impl Default for FakeMovies {
    fn default() -> Self {
        Self {
            reels: Rc::default(),
            problem: Rc::default(),
            length: Duration::from_secs(10),
            draw: Rc::new(|_, at| {
                let shade = (at.as_millis() / 40).min(255) as u8;
                Picture {
                    width: 64,
                    height: 40,
                    pixels: [shade, shade, shade, 255].repeat(64 * 40),
                }
            }),
        }
    }
}

impl gpui::Global for FakeMovies {}

impl FakeMovies {
    pub fn drawn(draw: Draw, length: Duration) -> Self {
        Self {
            draw,
            length,
            ..Self::default()
        }
    }

    pub fn install(&self, cx: &mut gpui::App) {
        let this = self.clone();
        cx.set_global(self.clone());
        cx.set_global(MoviesOf(Rc::new(move |path, options: Options| {
            let mut reels = this.reels.borrow_mut();
            reels.push(Reel {
                path: path.to_owned(),
                volume: if options.sound { 1. } else { 0. },
                ..Reel::default()
            });
            Box::new(FakeMovie {
                at: reels.len() - 1,
                movies: this.clone(),
                shows: options.largest.is_some(),
                fresh: true,
                ended: false,
            })
        })));
    }

    /// The last one that was opened.
    pub fn reel(&self) -> Reel {
        self.reels.borrow().last().cloned().unwrap_or_default()
    }
}

struct FakeMovie {
    at: usize,
    movies: FakeMovies,
    shows: bool,
    fresh: bool,
    ended: bool,
}

impl FakeMovie {
    fn with<T>(&self, change: impl FnOnce(&mut Reel) -> T) -> T {
        change(&mut self.movies.reels.borrow_mut()[self.at])
    }
}

impl Movie for FakeMovie {
    fn play(&mut self) {
        self.with(|reel| reel.plays = true);
    }

    fn pause(&mut self) {
        self.with(|reel| reel.plays = false);
    }

    fn seek(&mut self, to: Duration) {
        self.with(|reel| reel.position = to);
        self.fresh = true;
        self.ended = false;
    }

    fn set_volume(&mut self, volume: f64) {
        self.with(|reel| reel.volume = volume);
    }

    fn poll(&mut self) -> Update {
        if let Some(problem) = self.movies.problem.borrow().clone() {
            return Update {
                problem: Some(problem),
                ..Update::default()
            };
        }
        let length = self.movies.length;
        let (plays, position, path) = self.with(|reel| {
            if reel.plays {
                reel.position = (reel.position + STEP).min(length);
            }
            (reel.plays, reel.position, reel.path.clone())
        });
        let shown = self.shows && (plays || std::mem::take(&mut self.fresh));
        self.ended |= plays && position == length;
        Update {
            state: State {
                ready: true,
                duration: length,
                size: (640, 400),
                position,
                ended: self.ended,
                busy: false,
            },
            shot: shown.then(|| {
                let picture = (self.movies.draw)(&path, position);
                Shot::new(move || Some(picture))
            }),
            problem: None,
        }
    }
}

impl Drop for FakeMovie {
    fn drop(&mut self) {
        self.with(|reel| {
            reel.closed = true;
            reel.plays = false;
        });
    }
}
