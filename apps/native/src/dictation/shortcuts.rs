use std::sync::Arc;

use anlg_global_shortcuts::Shortcuts;
use futures::{
    StreamExt as _,
    channel::{
        mpsc::{UnboundedSender, unbounded},
        oneshot,
    },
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
    /// Gives the keys back while the person records a shortcut, or takes them
    /// again, and says when it is done.
    LetGo(bool, oneshot::Sender<()>),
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
        hotkeys: &Arc<Hotkeys>,
        runtime: &Handle,
        messages: UnboundedSender<Message>,
    ) -> Arc<Self> {
        let heard = messages.clone();
        hotkeys.listen(move |event| {
            let _ = heard.unbounded_send(Message::Shortcut(event.clone()));
        });
        let shortcuts = hotkeys.shortcuts.clone();
        let (changes, mut asked) = unbounded();
        let all = hotkeys.clone();
        let let_go = changes.clone();
        hotkeys.on_let_go(move |on, done| {
            let _ = let_go.unbounded_send(Hold::LetGo(on, done));
        });
        runtime.spawn(async move {
            let (mut keys, mut is_let_go) = (DictationKeys::default(), false);
            while let Some(change) = asked.next().await {
                match change {
                    Hold::LetGo(on, done) => {
                        is_let_go = on;
                        let _ = messages.unbounded_send(Message::LetGo(on));
                        let held = if on { Default::default() } else { keys.clone() };
                        if let Err(problem) = apply(&all, Hold::Keys(held)).await {
                            let _ = messages.unbounded_send(Message::Held(Some(problem)));
                        }
                        let _ = done.send(());
                        continue;
                    }
                    Hold::Keys(new) if is_let_go => {
                        keys = new;
                        continue;
                    }
                    Hold::Keys(ref new) => keys = new.clone(),
                    _ => {}
                }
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

async fn apply(hotkeys: &Hotkeys, change: Hold) -> Result<(), String> {
    let shortcuts = &hotkeys.shortcuts;
    match change {
        Hold::Keys(keys) => {
            if let Err(error) = shortcuts.configure_mute(keys.mute).await {
                tracing::warn!(error, "the key that mutes a dictation is unavailable");
            }
            shortcuts.configure(keys.shortcuts, keys.cancel).await?;
            // After the others, which each take a key that one of these holds.
            shortcuts.configure_paste_last(keys.paste_last).await?;
            shortcuts.configure_dictation_preset(keys.preset).await?;
            hotkeys.set_actions("dictation", keys.actions).await
        }
        Hold::Active(active, by_shortcut) => shortcuts.set_active(active, by_shortcut).await,
        Hold::Processing(processing) => shortcuts.set_processing(processing).await,
        Hold::LetGo(..) => Ok(()),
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
