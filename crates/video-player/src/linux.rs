//! `playbin`, on a thread of its own that takes the orders, listens to the bus
//! and keeps the newest picture.

use std::ffi::CString;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::gst::{Gst, LACKING, Object, PAUSED, PLAYING, Told, gst};
use crate::{Movie, Options, Picture, Problem, Shot, State, Update};

/// How long an order may wait for a picture.
const TURN: Duration = Duration::from_millis(8);

/// The picture of a place comes with the news that it is there, or never.
const SHOWN_WITHIN: Duration = Duration::from_millis(100);

enum Order {
    Play,
    Pause,
    Seek(Duration),
    Volume(f64),
}

#[derive(Default)]
struct Shared {
    state: State,
    picture: Option<Picture>,
    problem: Option<Problem>,
    /// Places it was asked to go to, and how many of them it knows of.
    asked: usize,
    heard: usize,
}

type Kept = Arc<Mutex<Shared>>;

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Dropping it ends the thread.
pub struct Player {
    orders: Sender<Order>,
    shared: Kept,
}

impl Player {
    pub fn open(path: &Path, options: Options) -> Self {
        let (orders, taken) = channel();
        let shared = Kept::default();
        lock(&shared).state.busy = true;
        let (path, kept) = (path.to_owned(), shared.clone());
        let ran = std::thread::Builder::new()
            .name("librelog-movie".into())
            .spawn(move || run(&path, options, &taken, &kept));
        if let Err(error) = ran {
            fail(&shared, Problem::Broken(error.to_string()));
        }
        Self { orders, shared }
    }

    fn tell(&self, order: Order) {
        let _ = self.orders.send(order);
    }
}

impl Movie for Player {
    fn play(&mut self) {
        lock(&self.shared).state.ended = false;
        self.tell(Order::Play);
    }

    fn pause(&mut self) {
        self.tell(Order::Pause);
    }

    fn seek(&mut self, to: Duration) {
        let mut shared = lock(&self.shared);
        shared.asked += 1;
        shared.state.position = to;
        shared.state.ended = false;
        drop(shared);
        self.tell(Order::Seek(to));
    }

    fn set_volume(&mut self, volume: f64) {
        self.tell(Order::Volume(volume));
    }

    fn poll(&mut self) -> Update {
        let mut shared = lock(&self.shared);
        let mut state = shared.state;
        state.busy |= shared.heard < shared.asked && shared.problem.is_none();
        Update {
            state,
            shot: shared
                .picture
                .take()
                .map(|picture| Shot::new(|| Some(picture))),
            problem: shared.problem.clone(),
        }
    }
}

fn fail(shared: &Mutex<Shared>, problem: Problem) {
    let mut shared = lock(shared);
    shared.state.busy = false;
    shared.problem = Some(problem);
}

fn run(path: &Path, options: Options, orders: &Receiver<Order>, shared: &Mutex<Shared>) {
    let gst = match gst() {
        Ok(gst) => gst,
        Err(why) => return fail(shared, Problem::Lacking(why.into())),
    };
    match Playing::open(gst, path, options) {
        Ok(mut playing) => {
            if let Err(problem) = playing.run(orders, shared) {
                fail(shared, problem);
            }
        }
        Err(problem) => fail(shared, problem),
    }
}

struct Playing {
    gst: &'static Gst,
    pipeline: Object,
    bus: Object,
    /// Where the pictures come out, and what makes them smaller.
    pictures: Option<(Object, Object)>,
    plays: bool,
    /// It has not got where it was told to go.
    going: bool,
    wanted: Option<Duration>,
    lacks: bool,
    drawn: bool,
    /// It has the picture of the place it was last told to go to.
    there: bool,
}

impl Playing {
    fn open(gst: &'static Gst, path: &Path, options: Options) -> Result<Self, Problem> {
        let lacking = |what: &str| Problem::Lacking(format!("{what}. {LACKING}"));
        if !path.is_file() {
            return Err(Problem::Broken("The file is not there".into()));
        }
        let address = gst.address(path).map_err(Problem::Broken)?;
        let pipeline = gst
            .make("playbin")
            .ok_or_else(|| lacking("GStreamer has no playbin"))?;
        let bus = gst.bus(pipeline);
        let mut playing = Self {
            gst,
            pipeline,
            bus: bus.unwrap_or(std::ptr::null_mut()),
            pictures: None,
            plays: false,
            going: true,
            wanted: None,
            lacks: false,
            drawn: false,
            there: false,
        };
        if bus.is_none() {
            return Err(lacking("GStreamer has no bus"));
        }
        gst.set(pipeline, "uri", &address);
        let mut flags = Vec::new();
        if options.sound {
            flags.extend(["audio", "soft-volume"]);
        } else if let Some(nowhere) = gst.make("fakesink") {
            // Without one it looks for the speakers all the same.
            gst.set_object(pipeline, "audio-sink", nowhere);
            gst.forget(nowhere);
        }
        if let Some(largest) = options.largest {
            // It has its own way of making them smaller.
            flags.extend(["video", "native-video"]);
            let sink = gst.part(&pictures(largest)).map_err(|why| lacking(&why))?;
            playing.pictures = gst.child(sink, "shots").zip(gst.child(sink, "size"));
            gst.set_object(pipeline, "video-sink", sink);
        }
        gst.set(
            pipeline,
            "flags",
            &CString::new(flags.join("+")).unwrap_or_default(),
        );
        if !gst.turn(pipeline, PAUSED) {
            return Err(playing.trouble());
        }
        Ok(playing)
    }

    /// Why it could not even begin.
    fn trouble(&mut self) -> Problem {
        while let Some(told) = self.gst.told(self.bus, Duration::ZERO) {
            match told {
                Told::Missing => self.lacks = true,
                Told::Failed(why) => return self.problem(why),
                Told::Ended | Told::Arrived | Told::Other => {}
            }
        }
        self.problem("GStreamer could not open the movie".into())
    }

    fn problem(&self, why: String) -> Problem {
        if self.lacks {
            Problem::Lacking(format!("{why} {LACKING}"))
        } else {
            Problem::Broken(why)
        }
    }

    /// Until nobody has the player, or it can't go on.
    fn run(&mut self, orders: &Receiver<Order>, shared: &Mutex<Shared>) -> Result<(), Problem> {
        let mut heard = 0;
        loop {
            loop {
                match orders.try_recv() {
                    Ok(Order::Seek(to)) => {
                        self.wanted = Some(to);
                        heard += 1;
                    }
                    Ok(order) => self.obey(&order),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ok(()),
                }
            }
            // One at a time, so that a hand that moves along the movie sees
            // pictures on the way.
            if !self.going
                && let Some(to) = self.wanted.take()
            {
                self.going = self.gst.seek(self.pipeline, to);
                self.there = false;
            }
            let mut picture = self.picture(TURN);
            let mut ended = false;
            let mut within = if self.pictures.is_some() {
                Duration::ZERO
            } else {
                TURN
            };
            while let Some(told) = self.gst.told(self.bus, within) {
                within = Duration::ZERO;
                match told {
                    Told::Ended => ended = true,
                    Told::Failed(why) => return Err(self.problem(why)),
                    Told::Missing => self.lacks = true,
                    Told::Arrived => {
                        if !self.there && picture.is_none() {
                            picture = self.picture(SHOWN_WITHIN);
                        }
                        self.going = false;
                        // It would play the sound alone.
                        if self.lacks && self.pictures.is_some() && !self.drawn {
                            return Err(self.problem("It has no picture.".into()));
                        }
                    }
                    Told::Other => {}
                }
            }
            self.keep(shared, picture, ended, heard);
        }
    }

    fn picture(&mut self, within: Duration) -> Option<Picture> {
        let (sink, _) = self.pictures?;
        let picture = self.gst.pull(sink, self.plays && !self.going, within);
        self.drawn |= picture.is_some();
        self.there |= picture.is_some();
        picture
    }

    fn obey(&mut self, order: &Order) {
        match order {
            Order::Play => {
                self.plays = true;
                self.gst.turn(self.pipeline, PLAYING);
            }
            Order::Pause => {
                self.plays = false;
                self.gst.turn(self.pipeline, PAUSED);
            }
            Order::Volume(volume) => {
                let volume = CString::new(format!("{:.4}", volume.clamp(0., 1.)));
                self.gst
                    .set(self.pipeline, "volume", &volume.unwrap_or_default());
            }
            Order::Seek(_) => {}
        }
    }

    fn keep(&self, shared: &Mutex<Shared>, picture: Option<Picture>, ended: bool, heard: usize) {
        let arrived = !self.going && self.wanted.is_none();
        let position = arrived.then(|| self.gst.position(self.pipeline)).flatten();
        let size = self
            .pictures
            .filter(|_| picture.is_some())
            .and_then(|(_, size)| self.gst.size_into(size));
        let mut shared = lock(shared);
        if picture.is_some() {
            shared.picture = picture;
        }
        shared.state.size = size.unwrap_or(shared.state.size);
        if shared.state.duration.is_zero() && arrived {
            shared.state.duration = self.gst.duration(self.pipeline).unwrap_or_default();
            shared.state.ready = true;
        }
        shared.heard = heard;
        shared.state.busy = !arrived;
        if shared.asked == heard {
            shared.state.position = position.unwrap_or(shared.state.position);
            shared.state.ended |= ended && self.plays;
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        if let Some((sink, size)) = self.pictures {
            self.gst.forget(sink);
            self.gst.forget(size);
        }
        if !self.bus.is_null() {
            self.gst.forget(self.bus);
        }
        self.gst.end(self.pipeline);
    }
}

/// Made smaller before they are converted, which is less work. The late ones are
/// thrown away.
fn pictures(largest: u32) -> String {
    format!(
        "videoscale name=size n-threads=0 ! videoconvert n-threads=0 \
         ! video/x-raw,format=BGRA,width=[1,{largest}],height=[1,{largest}],pixel-aspect-ratio=1/1 \
         ! appsink name=shots max-buffers=1 drop=true"
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Instant;

    use super::*;

    /// Two seconds: one black and one white, of 320 by 180 with a sound. None
    /// where GStreamer can't make or play it.
    fn movie(folder: &Path) -> Option<PathBuf> {
        let path = folder.join("made up.mp4");
        let part = |pattern| {
            format!(
                "videotestsrc num-buffers=30 pattern={pattern} \
                 ! video/x-raw,width=320,height=180,framerate=30/1 ! c."
            )
        };
        let line = format!(
            "-q concat name=c ! videoconvert ! openh264enc ! h264parse ! mp4mux name=m \
             ! filesink location=out.mp4 {} {} \
             audiotestsrc num-buffers=86 samplesperbuffer=1024 \
             ! audio/x-raw,rate=44100,channels=1 ! audioconvert ! voaacenc ! m.",
            part("black"),
            part("white"),
        );
        let made = Command::new("gst-launch-1.0")
            .args(line.split_whitespace())
            .current_dir(folder)
            .output();
        let made = made.is_ok_and(|made| made.status.success());
        if !made || std::fs::rename(folder.join("out.mp4"), &path).is_err() {
            eprintln!("skipped: GStreamer can't make the movie");
            return None;
        }
        Some(path)
    }

    const SEEN: Options = Options {
        largest: Some(160),
        sound: false,
    };

    /// Waits for it to be what it should.
    fn until(player: &mut Player, mut done: impl FnMut(&Update) -> bool) -> Update {
        let since = Instant::now();
        loop {
            let update = player.poll();
            if done(&update) {
                return update;
            }
            assert!(since.elapsed() < Duration::from_secs(20), "it never came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shade(update: Update) -> Option<u8> {
        let picture = update.shot?.read()?;
        assert_eq!((picture.width, picture.height), (160, 90));
        assert_eq!(picture.pixels.len(), 160 * 90 * 4);
        Some(picture.pixels[4 * (160 * 45 + 80)])
    }

    /// Where it is once it got there, and the last picture on the way.
    fn settled(player: &mut Player) -> (State, u8) {
        let mut last = None;
        let there = until(player, |update| !update.state.busy || update.shot.is_some());
        let mut state = there.state;
        last = shade(there).or(last);
        while state.busy {
            let update = until(player, |update| !update.state.busy || update.shot.is_some());
            state = update.state;
            last = shade(update).or(last);
        }
        (state, last.unwrap())
    }

    #[test]
    fn a_movie_shows_its_places_and_plays_to_its_end() {
        let folder = tempfile::tempdir().unwrap();
        let Some(path) = movie(folder.path()) else {
            return;
        };
        let mut player = Player::open(&path, SEEN);
        let first = until(&mut player, |update| {
            assert_eq!(update.problem, None);
            update.shot.is_some()
        });
        assert!(shade(first).unwrap() < 40);
        let ready = until(&mut player, |update| update.state.ready).state;
        assert_eq!(ready.size, (320, 180));
        let length = ready.duration.as_secs_f64();
        assert!((1.9..2.1).contains(&length), "{length}");

        // Of several places, it ends up at the last one.
        for at in [100, 700, 1500] {
            player.seek(Duration::from_millis(at));
        }
        let (there, last) = settled(&mut player);
        assert_eq!(there.position, Duration::from_millis(1500));
        assert!(last > 200);

        player.play();
        let ended = until(&mut player, |update| update.state.ended).state;
        assert!(ended.position > Duration::from_millis(1900));

        player.pause();
        player.seek(Duration::ZERO);
        let (start, last) = settled(&mut player);
        assert_eq!(start.position, Duration::ZERO);
        assert!(last < 40);
    }

    #[test]
    fn a_file_that_is_no_movie_says_so() {
        if gst().is_err() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("words.mp4");
        std::fs::write(&path, "nothing to see").unwrap();
        for path in [path, folder.path().join("none.mp4")] {
            let mut player = Player::open(&path, SEEN);
            let failed = until(&mut player, |update| update.problem.is_some());
            assert!(!failed.state.busy && !failed.state.ready);
        }
    }
}
