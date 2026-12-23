use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{Encoder, Grabber, Media, Monitor};
use crate::{Error, Rect, crop};

const FIRST_WITHIN: Duration = Duration::from_secs(5);
/// A still screen is written again this often, so the movie can be sought.
const STILL_EVERY: Duration = Duration::from_secs(1);

pub struct Request {
    pub monitor: Monitor,
    /// The part of the monitor to record, in its own pixels; all of it without.
    pub part: Option<Rect>,
    pub out: PathBuf,
    pub fps: u32,
    pub longest: Duration,
}

/// Why a recording ended by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Longest,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub duration_ms: u64,
    pub ended: Option<Ended>,
}

enum Order {
    Stop,
    Discard,
}

/// A monitor being recorded to an MP4 on a thread of its own.
pub struct Recording {
    pub started: Instant,
    /// The movie's size.
    pub size: (u32, u32),
    orders: Sender<Order>,
    ended: Arc<Mutex<Option<Ended>>>,
    thread: Option<JoinHandle<Result<Recorded, Error>>>,
}

fn even(rect: Rect) -> Rect {
    Rect {
        width: (rect.width & !1).max(2),
        height: (rect.height & !1).max(2),
        ..rect
    }
}

impl Recording {
    /// Returns once the first picture is in the movie.
    pub fn start(request: Request) -> Result<Self, Error> {
        let (ready, started) = sync_channel(1);
        let (orders, taken) = channel();
        let ended = Arc::new(Mutex::new(None));
        let shared = ended.clone();
        let thread = std::thread::Builder::new()
            .name("screen-recording".into())
            .spawn(move || {
                let _media = match Media::enter() {
                    Ok(media) => media,
                    Err(error) => {
                        let _ = ready.send(Err(error.clone()));
                        return Err(error);
                    }
                };
                let writing = match Writing::begin(&request) {
                    Ok(writing) => writing,
                    Err(error) => {
                        let _ = ready.send(Err(error.clone()));
                        let _ = std::fs::remove_file(&request.out);
                        return Err(error);
                    }
                };
                let _ = ready.send(Ok((
                    writing.started,
                    (writing.part.width, writing.part.height),
                )));
                writing.run(&request, taken, &shared)
            })
            .map_err(|error| Error(error.to_string()))?;
        match started.recv() {
            Ok(Ok((started, size))) => Ok(Self {
                started,
                size,
                orders,
                ended,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err(Error("the recording could not start".into())),
        }
    }

    /// Set once it ended by itself; [`Self::stop`] still collects it.
    pub fn ended(&self) -> Option<Ended> {
        self.ended.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn stop(mut self) -> Result<Recorded, Error> {
        let _ = self.orders.send(Order::Stop);
        self.join()
    }

    /// Stops it and deletes the file.
    pub fn discard(mut self) {
        let _ = self.orders.send(Order::Discard);
        let _ = self.join();
    }

    fn join(&mut self) -> Result<Recorded, Error> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(recorded)) => recorded,
            _ => Err(Error("the recording stopped unexpectedly".into())),
        }
    }
}

struct Writing {
    grabber: Grabber,
    encoder: Encoder,
    part: Rect,
    started: Instant,
    shown: Instant,
}

impl Writing {
    fn begin(request: &Request) -> Result<Self, Error> {
        let mut grabber = Grabber::monitor(&request.monitor)?;
        let asked = Instant::now();
        while !grabber.refresh()? {
            if asked.elapsed() >= FIRST_WITHIN {
                return Err(Error("Windows gave no picture of the screen".into()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (picture, (width, height)) = grabber.picture();
        let whole = Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let part = even(
            request
                .part
                .and_then(|part| part.within(whole))
                .unwrap_or(whole),
        );
        // A one-pixel part can't be made even inside the picture.
        let part = part
            .within(whole)
            .filter(|inside| *inside == part)
            .ok_or_else(|| Error("the area is too small to record".into()))?;
        let mut encoder = Encoder::create(&request.out, (part.width, part.height), request.fps)?;
        encoder.show(crop(picture, width, part), 0)?;
        let now = Instant::now();
        Ok(Self {
            grabber,
            encoder,
            part,
            started: now,
            shown: now,
        })
    }

    /// The part of the last picture, or `None` while the monitor has another size.
    fn piece(&self) -> Option<Vec<u8>> {
        let (picture, (width, height)) = self.grabber.picture();
        let whole = Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        (self.part.within(whole) == Some(self.part)).then(|| crop(picture, width, self.part))
    }

    fn run(
        mut self,
        request: &Request,
        orders: Receiver<Order>,
        shared: &Mutex<Option<Ended>>,
    ) -> Result<Recorded, Error> {
        let every = Duration::from_secs(1) / request.fps.max(1);
        let mut next = self.started + every;
        let order = loop {
            match orders.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(order) => break Ok(order),
                Err(RecvTimeoutError::Disconnected) => break Ok(Order::Discard),
                Err(RecvTimeoutError::Timeout) => {}
            }
            next = (next + every).max(Instant::now());
            if self.started.elapsed() >= request.longest {
                break Err(Ended::Longest);
            }
            let wrote = self.grabber.refresh().and_then(|changed| {
                if !changed && self.shown.elapsed() < STILL_EVERY {
                    return Ok(());
                }
                let Some(piece) = self.piece() else {
                    return Ok(());
                };
                self.shown = Instant::now();
                self.encoder
                    .show(piece, self.started.elapsed().as_millis() as i64)
            });
            if let Err(error) = wrote {
                break Err(Ended::Failed(error.0));
            }
        };
        let duration = self.started.elapsed();
        let ended = match order {
            Ok(Order::Discard) => {
                drop(self);
                let _ = std::fs::remove_file(&request.out);
                return Ok(Recorded {
                    duration_ms: 0,
                    ended: None,
                });
            }
            Ok(Order::Stop) => None,
            Err(ended) => Some(ended),
        };
        let Self {
            grabber, encoder, ..
        } = self;
        drop(grabber);
        let finished = encoder.finish(duration.as_millis() as i64);
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = ended.clone();
        finished?;
        Ok(Recorded {
            duration_ms: duration.as_millis() as u64,
            ended,
        })
    }
}
