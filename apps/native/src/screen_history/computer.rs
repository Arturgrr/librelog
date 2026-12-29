use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anlg_global_shortcuts::{ActionShortcut, HistoryShortcuts};
use anlg_screen_history::{
    HistoryStatus, Memory, MemorySettings, Moment, ReadsPictures, Recap, ReplaySettings,
    ScreenHistory, Usage, private_dir, reads_pictures,
};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::{
        mpsc::{UnboundedSender, unbounded},
        oneshot,
    },
    future::BoxFuture,
};
use gpui::App;
use tokio::runtime::Handle;

use super::{Answer, HistoryKeys, Message, Outside, recap::Day};
use crate::{annotate, hotkeys::Hotkeys};

enum Change {
    Keys(HistoryKeys),
    LetGo(bool, oneshot::Sender<()>),
}

/// The computer that this runs on.
pub struct Computer {
    history: Arc<ScreenHistory>,
    runtime: Handle,
    changes: UnboundedSender<Change>,
    annotations: Arc<dyn annotate::Outside>,
}

impl Computer {
    pub fn new(
        root: &Path,
        hotkeys: &Arc<Hotkeys>,
        annotations: Arc<dyn annotate::Outside>,
        runtime: &Handle,
        messages: UnboundedSender<Message>,
    ) -> Arc<Self> {
        let heard = messages.clone();
        hotkeys.listen(move |event| {
            let _ = heard.unbounded_send(Message::Shortcut(event.clone()));
        });
        let (changes, mut asked) = unbounded();
        let let_go = changes.clone();
        hotkeys.on_let_go(move |on, done| {
            let _ = let_go.unbounded_send(Change::LetGo(on, done));
        });
        let (keys, answers) = (hotkeys.clone(), messages.clone());
        runtime.spawn(async move {
            let (mut chosen, mut is_let_go) = (HistoryKeys::default(), false);
            while let Some(change) = asked.next().await {
                let done = match change {
                    Change::Keys(new) => {
                        chosen = new;
                        None
                    }
                    Change::LetGo(on, done) => {
                        is_let_go = on;
                        Some(done)
                    }
                };
                let held = if is_let_go {
                    HistoryKeys::default()
                } else {
                    chosen.clone()
                };
                if let Err(problem) = hold(&keys, held).await {
                    let _ = answers.unbounded_send(Message::NotHeld(problem));
                }
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
        });
        let history = ScreenHistory::new(root, move || {
            let _ = messages.unbounded_send(Message::Changed);
        });
        Arc::new(Self {
            history: Arc::new(history),
            runtime: runtime.clone(),
            changes,
            annotations,
        })
    }

    fn memory<T, F>(&self, work: impl FnOnce(Arc<Memory>) -> F + Send + 'static) -> Answer<T>
    where
        F: Future<Output = Result<T, anlg_screen_history::Error>> + Send,
    {
        let memory = self.history.memory.clone();
        async move { work(memory).await.map_err(|error| error.to_string()) }.boxed()
    }
}

/// As in captures, the first key of each is its own and the rest are among the
/// alternatives of all the shortcuts.
async fn hold(hotkeys: &Hotkeys, keys: HistoryKeys) -> Result<(), String> {
    let more = |id: &str, keys: &[String]| {
        let id = id.to_owned();
        let more = keys.iter().skip(1).map(move |shortcut| ActionShortcut {
            id: id.clone(),
            shortcut: shortcut.clone(),
        });
        more.collect::<Vec<_>>()
    };
    let mut actions = more("alternative:replay", &keys.replay);
    actions.extend(more("alternative:screen-memory", &keys.memory));
    let first = |keys: Vec<String>| keys.into_iter().next();
    let main = hotkeys
        .shortcuts
        .configure_history(HistoryShortcuts {
            replay: first(keys.replay),
            memory: first(keys.memory),
        })
        .await;
    main.and(hotkeys.set_actions("screen-history", actions).await)
}

impl Outside for Computer {
    fn status(&self) -> HistoryStatus {
        self.history.status()
    }

    fn configure_replay(&self, settings: ReplaySettings) {
        let _inside = self.runtime.enter();
        self.history.replay.configure(settings);
    }

    fn configure_memory(&self, settings: MemorySettings) {
        let _inside = self.runtime.enter();
        self.history.memory.configure(settings);
        let memory = self.history.memory.clone();
        self.runtime.spawn(async move {
            if let Err(error) = memory.prune().await {
                tracing::warn!(%error, "the limits of the screen memory");
            }
        });
    }

    fn pause_memory(&self, paused: bool) {
        self.history.memory.set_paused(paused);
    }

    fn save_replay(&self) -> Answer<PathBuf> {
        let replay = self.history.replay.clone();
        async move { replay.save().await.map_err(|error| error.to_string()) }.boxed()
    }

    fn replays(&self) -> Answer<PathBuf> {
        let folder = self.history.replay.dir().to_owned();
        async move {
            private_dir(&folder).map_err(|error| error.to_string())?;
            Ok(folder)
        }
        .boxed()
    }

    fn search(&self, words: String) -> Answer<Vec<Moment>> {
        self.memory(move |memory| async move { memory.search(&words, None).await })
    }

    fn picture(&self, id: i64) -> Answer<Option<Vec<u8>>> {
        self.memory(move |memory| async move { memory.picture(id).await })
    }

    fn day(&self, day: Day) -> Answer<(Vec<Moment>, Option<Recap>)> {
        self.memory(move |memory| async move {
            let moments = memory.between(day.from, day.until).await?;
            Ok((moments, memory.recap(&day.name()).await?))
        })
    }

    fn keep_recap(&self, recap: Recap) -> Answer<()> {
        self.memory(move |memory| async move { memory.save_recap(&recap).await })
    }

    fn usage(&self) -> Answer<Usage> {
        self.memory(|memory| async move { memory.usage().await })
    }

    fn delete(&self, id: i64) -> Answer<()> {
        self.memory(move |memory| async move { memory.delete(id).await })
    }

    fn delete_all(&self) -> Answer<()> {
        self.memory(|memory| async move { memory.delete_all().await })
    }

    fn reads_pictures(&self) -> Answer<ReadsPictures> {
        async {
            let read = tokio::task::spawn_blocking(reads_pictures);
            read.await.map_err(|error| error.to_string())
        }
        .boxed()
    }

    fn ask_for_screen(&self) -> Answer<()> {
        self.annotations.ask_for_screen()
    }

    fn stop(&self) -> BoxFuture<'static, ()> {
        let history = self.history.clone();
        async move {
            let _ = tokio::task::spawn_blocking(move || history.stop()).await;
        }
        .boxed()
    }

    fn hold(&self, keys: HistoryKeys) {
        let _ = self.changes.unbounded_send(Change::Keys(keys));
    }

    fn reveal(&self, path: &Path, cx: &App) {
        cx.reveal_path(path);
    }

    fn open(&self, path: &Path, cx: &App) {
        cx.open_with_system(path);
    }
}
