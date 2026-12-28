use std::{future::Future, sync::Arc, time::Duration};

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
    last: Option<oneshot::Receiver<()>>,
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
            let _ = done.send(());
            written
        })
    }

    /// Whether the database can still be behind what is on screen.
    pub fn writing(&mut self) -> bool {
        self.last
            .as_mut()
            .is_some_and(|last| last.try_recv() == Err(TryRecvError::Empty))
    }
}
