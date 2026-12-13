use std::sync::Arc;

use anlg_server_protocol::Event;
use tokio::sync::broadcast;

/// Who an event is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    User(String),
    Space(String),
    Admins,
}

#[derive(Clone)]
pub struct Events {
    tx: broadcast::Sender<Arc<(Audience, Event)>>,
}

impl Default for Events {
    fn default() -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self { tx }
    }
}

impl Events {
    pub fn send(&self, audience: Audience, event: Event) {
        let _ = self.tx.send(Arc::new((audience, event)));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<(Audience, Event)>> {
        self.tx.subscribe()
    }
}
