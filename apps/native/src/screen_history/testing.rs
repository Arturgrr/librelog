use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anlg_global_shortcuts::{CaptureAction, Event};
use anlg_screen_history::{
    HistoryStatus, MemoryPhase, MemorySettings, Moment, ReadsPictures, Recap, ReplayPhase,
    ReplaySettings, Usage,
};
use futures::{FutureExt as _, channel::mpsc::UnboundedSender, future::BoxFuture};
use gpui::App;

use super::{Answer, HistoryKeys, Message, Outside, recap::Day};

/// What a made up computer has and what was done to it.
pub struct Desk {
    pub status: HistoryStatus,
    /// Why nothing can be done.
    pub refuses: Option<String>,
    pub reads: ReadsPictures,
    pub moments: Vec<Moment>,
    pub recaps: Vec<Recap>,
    pub picture: Option<Vec<u8>>,

    /// What each was told to do, in order.
    pub replays: Vec<ReplaySettings>,
    pub memories: Vec<MemorySettings>,
    pub held: Vec<HistoryKeys>,
    pub saved: usize,
    pub asked_for_screen: usize,
    pub revealed: Vec<PathBuf>,
    pub opened: Vec<PathBuf>,
    pub stopped: bool,
    messages: Option<UnboundedSender<Message>>,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            status: HistoryStatus::default(),
            refuses: None,
            reads: ReadsPictures::Ready,
            moments: Vec::new(),
            recaps: Vec::new(),
            picture: None,
            replays: Vec::new(),
            memories: Vec::new(),
            held: Vec::new(),
            saved: 0,
            asked_for_screen: 0,
            revealed: Vec::new(),
            opened: Vec::new(),
            stopped: false,
            messages: None,
        }
    }
}

/// A computer that looks at no screen and writes no file.
#[derive(Clone, Default)]
pub struct FakeOutside(Arc<Mutex<Desk>>);

impl FakeOutside {
    pub fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Itself, for `screen_history::install`.
    pub fn listen(&self, messages: UnboundedSender<Message>) -> Arc<dyn Outside> {
        self.desk().messages = Some(messages);
        Arc::new(self.clone())
    }

    pub fn press(&self, action: CaptureAction) {
        self.tell(Message::Shortcut(Event::Capture(action)));
    }

    /// One of the two changes by itself.
    pub fn turns(&self, change: impl FnOnce(&mut HistoryStatus)) {
        change(&mut self.desk().status);
        self.tell(Message::Changed);
    }

    fn tell(&self, message: Message) {
        if let Some(messages) = &self.desk().messages {
            let _ = messages.unbounded_send(message);
        }
    }

    fn answer<T: Send + 'static>(&self, look: impl FnOnce(&mut Desk) -> T) -> Answer<T> {
        let mut desk = self.desk();
        let answer = desk
            .refuses
            .clone()
            .map_or_else(|| Ok(look(&mut desk)), Err);
        async { answer }.boxed()
    }
}

impl Outside for FakeOutside {
    fn status(&self) -> HistoryStatus {
        self.desk().status.clone()
    }

    fn configure_replay(&self, settings: ReplaySettings) {
        self.turns(|status| {
            status.replay.phase = if settings.enabled {
                ReplayPhase::On
            } else {
                ReplayPhase::Off
            };
        });
        self.desk().replays.push(settings);
    }

    fn configure_memory(&self, settings: MemorySettings) {
        self.turns(|status| {
            status.memory.phase = if settings.enabled {
                MemoryPhase::On
            } else {
                MemoryPhase::Off
            };
        });
        self.desk().memories.push(settings);
    }

    fn pause_memory(&self, paused: bool) {
        self.turns(|status| {
            status.memory.paused = paused;
            status.memory.phase = if paused {
                MemoryPhase::Held
            } else {
                MemoryPhase::On
            };
            status.memory.hold = paused.then_some(super::Hold::Paused);
        });
    }

    fn save_replay(&self) -> Answer<PathBuf> {
        self.answer(|desk| {
            desk.saved += 1;
            PathBuf::from("/replays/Replay.mp4")
        })
    }

    fn replays(&self) -> Answer<PathBuf> {
        self.answer(|_| PathBuf::from("/replays"))
    }

    fn search(&self, words: String) -> Answer<Vec<Moment>> {
        self.answer(|desk| {
            let words = words.to_lowercase();
            let has = |it: &&Moment| {
                let all = format!("{} {} {} {}", it.app, it.title, it.site, it.text);
                let all = all.to_lowercase();
                words.split_whitespace().all(|word| all.contains(word))
            };
            let mut found: Vec<_> = desk.moments.iter().filter(has).cloned().collect();
            found.sort_by_key(|it| std::cmp::Reverse(it.started_at));
            found
        })
    }

    fn picture(&self, _: i64) -> Answer<Option<Vec<u8>>> {
        self.answer(|desk| desk.picture.clone())
    }

    fn day(&self, day: Day) -> Answer<(Vec<Moment>, Option<Recap>)> {
        self.answer(|desk| {
            let within = |it: &&Moment| (day.from..day.until).contains(&it.started_at);
            let recap = desk.recaps.iter().find(|it| it.day == day.name());
            (
                desk.moments.iter().filter(within).cloned().collect(),
                recap.cloned(),
            )
        })
    }

    fn keep_recap(&self, recap: Recap) -> Answer<()> {
        self.answer(|desk| {
            desk.recaps.retain(|it| it.day != recap.day);
            desk.recaps.push(recap);
        })
    }

    fn usage(&self) -> Answer<Usage> {
        self.answer(|desk| Usage {
            moments: desk.moments.len() as _,
            bytes: desk.moments.len() as i64 * 120_000,
            oldest_at: desk.moments.iter().map(|it| it.started_at).min(),
        })
    }

    fn delete(&self, id: i64) -> Answer<()> {
        self.answer(|desk| desk.moments.retain(|it| it.id != id))
    }

    fn delete_all(&self) -> Answer<()> {
        self.answer(|desk| {
            desk.moments.clear();
            desk.recaps.clear();
        })
    }

    fn reads_pictures(&self) -> Answer<ReadsPictures> {
        self.answer(|desk| desk.reads.clone())
    }

    fn ask_for_screen(&self) -> Answer<()> {
        self.answer(|desk| desk.asked_for_screen += 1)
    }

    fn stop(&self) -> BoxFuture<'static, ()> {
        self.desk().stopped = true;
        async {}.boxed()
    }

    fn hold(&self, keys: HistoryKeys) {
        self.desk().held.push(keys);
    }

    fn reveal(&self, path: &Path, _: &App) {
        self.desk().revealed.push(path.to_owned());
    }

    fn open(&self, path: &Path, _: &App) {
        self.desk().opened.push(path.to_owned());
    }
}
