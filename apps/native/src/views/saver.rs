use std::{
    future::Future,
    sync::Arc,
    time::{Duration, Instant},
};

use anlg_db_core::Db;
use gpui::{App, Context, Task};
use tokio::{
    sync::oneshot::{self, error::TryRecvError},
    task::JoinHandle,
};

use crate::store::Store;

const PAUSE: Duration = Duration::from_millis(400);

/// Stores what is typed a moment after the typing stops, each write after the
/// one before.
#[derive(Default)]
pub struct Saver {
    pause: Option<Task<()>>,
    last: Option<oneshot::Receiver<Instant>>,
    ended_at: Option<Instant>,
}

impl Saver {
    pub fn after_typing<V: 'static>(
        &mut self,
        cx: &mut Context<V>,
        save: impl FnOnce(&mut V, &mut Context<V>) + 'static,
    ) {
        self.pause = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = view.update(cx, save);
        }));
    }

    pub fn write<F>(
        &mut self,
        work: impl FnOnce(Arc<Db>) -> F + Send + 'static,
        cx: &App,
    ) -> JoinHandle<anyhow::Result<()>>
    where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let (done, last) = oneshot::channel();
        let before = self.last.replace(last);
        cx.global::<Store>().spawn(|db| async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let written = work(db).await;
            let _ = done.send(Instant::now());
            written
        })
    }

    /// Whether what was read at `read_at` can miss something written here.
    pub fn is_ahead_of(&mut self, read_at: Instant) -> bool {
        if let Some(last) = &mut self.last {
            match last.try_recv() {
                Err(TryRecvError::Empty) => return true,
                ended => {
                    self.ended_at = ended.ok().or(self.ended_at);
                    // One that ended can't be waited for again.
                    self.last = None;
                }
            }
        }
        self.ended_at.is_some_and(|ended| ended > read_at)
    }
}
