//! Plays videos inside the app: what a view shows and what the person asks of
//! it. The decoding is `anlg_video_player`'s.

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

use std::{path::Path, rc::Rc, sync::Arc, time::Duration};

use anlg_video_player::{Movie, Shot, State};
pub use anlg_video_player::{Options, Problem};
use gpui::{
    App, AppContext as _, Bounds, Context, EventEmitter, Global, Pixels, RenderImage, Task, Window,
};
use image::{Frame, RgbaImage, imageops::flip_horizontal_in_place};

/// How often a movie is asked for its picture.
const TURN: Duration = Duration::from_millis(16);
/// Turns to go on asking once nothing is expected.
const CALM: u32 = 12;

type Open = dyn Fn(&Path, Options) -> Box<dyn Movie>;

/// Opens movies. It is a setting of the app so that tests need no decoder.
#[derive(Clone)]
pub struct MoviesOf(pub Rc<Open>);

impl Global for MoviesOf {}

impl MoviesOf {
    pub fn the_computer() -> Self {
        Self(Rc::new(anlg_video_player::open))
    }
}

pub enum VideoEvent {
    /// It can't be played, and shows nothing more.
    Failed(Problem),
}

pub struct Video {
    movie: Box<dyn Movie>,
    state: State,
    plays: bool,
    volume: f64,
    muted: bool,
    failed: bool,
    mirrored: bool,
    picture: Option<Arc<RenderImage>>,
    /// Pictures that are not shown anymore, to take off the graphics card.
    gone: Vec<Arc<RenderImage>>,
    reading: Option<Task<()>>,
    /// Came while another one was being read.
    next: Option<Shot>,
    watching: Option<Task<()>>,
    calm: u32,
}

impl EventEmitter<VideoEvent> for Video {}

impl Video {
    /// Opens a movie, stopped at its start.
    pub fn new(path: &Path, options: Options, cx: &mut Context<Self>) -> Self {
        let open = cx.global::<MoviesOf>().0.clone();
        cx.on_release(|this, cx| {
            let gone = std::mem::take(&mut this.gone);
            for picture in gone.into_iter().chain(this.picture.take()) {
                cx.defer(move |cx| cx.drop_image(picture, None));
            }
        })
        .detach();
        let mut this = Self {
            movie: open(path, options),
            state: State::default(),
            plays: false,
            volume: 1.,
            muted: false,
            failed: false,
            mirrored: false,
            picture: None,
            gone: Vec::new(),
            reading: None,
            next: None,
            watching: None,
            calm: 0,
        };
        this.watch(cx);
        this
    }

    /// Shows it as in a mirror, from its next picture on.
    pub fn mirror(&mut self) {
        self.mirrored = true;
    }

    pub fn is_ready(&self) -> bool {
        self.state.ready
    }

    pub fn plays(&self) -> bool {
        self.plays
    }

    pub fn position(&self) -> Duration {
        self.state.position
    }

    pub fn duration(&self) -> Duration {
        self.state.duration
    }

    /// The pixels of the movie, once they are known.
    pub fn size(&self) -> Option<(u32, u32)> {
        let (width, height) = self.state.size;
        (width > 0 && height > 0).then_some((width, height))
    }

    pub fn is_seeking(&self) -> bool {
        self.state.busy
    }

    pub fn ended(&self) -> bool {
        self.state.ended
    }

    /// What is heard, from 0 to 1.
    pub fn volume(&self) -> f64 {
        if self.muted { 0. } else { self.volume }
    }

    pub fn play(&mut self, cx: &mut Context<Self>) {
        if self.failed || self.plays {
            return;
        }
        if self.state.ended {
            self.movie.seek(Duration::ZERO);
        }
        self.plays = true;
        self.state.ended = false;
        self.movie.play();
        self.watch(cx);
        cx.notify();
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if self.plays {
            self.plays = false;
            self.movie.pause();
            self.watch(cx);
            cx.notify();
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.plays {
            self.pause(cx);
        } else {
            self.play(cx);
        }
    }

    pub fn seek(&mut self, to: Duration, cx: &mut Context<Self>) {
        if self.failed {
            return;
        }
        let to = if self.state.duration.is_zero() {
            to
        } else {
            to.min(self.state.duration)
        };
        self.state.position = to;
        self.state.busy = true;
        self.state.ended = false;
        self.movie.seek(to);
        self.watch(cx);
        cx.notify();
    }

    pub fn set_volume(&mut self, volume: f64, cx: &mut Context<Self>) {
        let volume = volume.clamp(0., 1.);
        if !self.muted && self.volume == volume {
            return;
        }
        self.volume = volume;
        self.muted = false;
        self.movie.set_volume(volume);
        cx.notify();
    }

    /// Turns the sound off, or back to what it was.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = self.volume() > 0.;
        if !self.muted && self.volume == 0. {
            self.volume = 1.;
        }
        self.movie.set_volume(self.volume());
        cx.notify();
    }

    /// The picture to paint, and the ones to drop after it.
    pub fn pictures(&mut self) -> Pictures {
        Pictures {
            shown: self.picture.clone(),
            gone: std::mem::take(&mut self.gone),
        }
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        self.calm = 0;
        if self.watching.is_some() || self.failed {
            return;
        }
        self.watching = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TURN).await;
                if !this.update(cx, Self::turn).unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// False once there is nothing more to wait for.
    fn turn(&mut self, cx: &mut Context<Self>) -> bool {
        let update = self.movie.poll();
        if let Some(problem) = update.problem {
            tracing::warn!(?problem, "a video can't be played here");
            self.failed = true;
            self.plays = false;
            self.state.busy = false;
            self.watching = None;
            cx.emit(VideoEvent::Failed(problem));
            cx.notify();
            return false;
        }
        if update.state != self.state {
            self.state = update.state;
            cx.notify();
        }
        if self.plays && self.state.ended {
            self.plays = false;
            self.movie.pause();
        }
        if let Some(shot) = update.shot {
            self.calm = 0;
            self.read(shot, cx);
        }
        self.calm += 1;
        if self.plays || self.state.busy || self.calm < CALM {
            return true;
        }
        self.watching = None;
        false
    }

    fn read(&mut self, shot: Shot, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            self.next = Some(shot);
            return;
        }
        let mirrored = self.mirrored;
        let read = cx.background_spawn(async move { to_image(shot, mirrored) });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let picture = read.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                if let Some(picture) = picture {
                    this.gone.extend(this.picture.replace(picture));
                    cx.notify();
                }
                if let Some(next) = this.next.take() {
                    this.read(next, cx);
                }
            });
        }));
    }
}

fn to_image(shot: Shot, mirrored: bool) -> Option<Arc<RenderImage>> {
    let picture = shot.read()?;
    let mut pixels = RgbaImage::from_raw(picture.width, picture.height, picture.pixels)?;
    if mirrored {
        flip_horizontal_in_place(&mut pixels);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

/// What one drawing of a video needs.
#[derive(Default)]
pub struct Pictures {
    shown: Option<Arc<RenderImage>>,
    gone: Vec<Arc<RenderImage>>,
}

impl Pictures {
    /// Its width by its height.
    pub fn shape(&self) -> Option<f32> {
        let size = self.shown.as_ref()?.size(0);
        Some(size.width.0 as f32 / size.height.0.max(1) as f32)
    }

    /// Draws the newest picture `at` a place, of which only what is in `bounds`
    /// shows, and lets the ones before go. Only while painting.
    pub fn paint(
        self,
        bounds: Bounds<Pixels>,
        at: Bounds<Pixels>,
        corners: Pixels,
        window: &mut Window,
    ) {
        if let Some(picture) = self.shown {
            let _ = window.paint_image(bounds, at, corners.into(), picture, 0, false);
        }
        // After what takes their place, so that this never shows without either.
        for picture in self.gone {
            let _ = window.drop_image(picture);
        }
    }
}

/// For [`crate::launch`].
pub fn install(cx: &mut App) {
    cx.set_global(MoviesOf::the_computer());
}
