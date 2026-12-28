use std::sync::Arc;

use anlg_global_shortcuts::Shortcuts;
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use tokio::runtime::Handle;

use super::Message;
use crate::{hotkeys::Hotkeys, store::DictationKeys};

/// A change of the keys that are held, in the order they were asked for.
pub enum Hold {
    Keys(DictationKeys),
    /// A dictation records, and whether a shortcut started it.
    Active(bool, bool),
    /// A dictation that no longer records can still be cancelled.
    Processing(bool),
}

/// What the shortcuts are asked. Tests have none.
pub trait Keyboard: Send + Sync {
    fn hold(&self, change: Hold);
    /// Gives every key back before the app ends.
    fn let_go(&self);
}

pub struct GlobalKeys {
    shortcuts: Shortcuts,
    changes: UnboundedSender<Hold>,
}

impl GlobalKeys {
    pub fn new(
        hotkeys: &Hotkeys,
        runtime: &Handle,
        messages: UnboundedSender<Message>,
    ) -> Arc<Self> {
        let heard = messages.clone();
        hotkeys.listen(move |event| {
            let _ = heard.unbounded_send(Message::Shortcut(event.clone()));
        });
        let shortcuts = hotkeys.shortcuts.clone();
        let (changes, mut asked) = unbounded();
        let all = shortcuts.clone();
        runtime.spawn(async move {
            while let Some(change) = asked.next().await {
                let is_new = matches!(change, Hold::Keys(_));
                let done = apply(&all, change).await;
                if is_new || done.is_err() {
                    let _ = messages.unbounded_send(Message::Held(done.err()));
                }
            }
        });
        Arc::new(Self { shortcuts, changes })
    }
}

async fn apply(shortcuts: &Shortcuts, change: Hold) -> Result<(), String> {
    match change {
        Hold::Keys(keys) => {
            if let Err(error) = shortcuts.configure_mute(keys.mute).await {
                tracing::warn!(error, "the key that mutes a dictation is unavailable");
            }
            shortcuts.configure(keys.shortcuts, keys.cancel).await
        }
        Hold::Active(active, by_shortcut) => shortcuts.set_active(active, by_shortcut).await,
        Hold::Processing(processing) => shortcuts.set_processing(processing).await,
    }
}

impl Keyboard for GlobalKeys {
    fn hold(&self, change: Hold) {
        let _ = self.changes.unbounded_send(change);
    }

    fn let_go(&self) {
        if let Err(error) = self.shortcuts.unregister_native() {
            tracing::warn!(%error, "the shortcuts were not given back");
        }
    }
}
