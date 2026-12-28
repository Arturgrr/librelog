use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    time::Duration,
};

use anlg_global_shortcuts::{Event, Host, Shortcut, ShortcutState, Shortcuts, uses_portal};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use tokio::runtime::Handle;

use super::Message;
use crate::store::DictationKeys;

type Handlers = HashMap<u32, Arc<dyn Fn(ShortcutState) + Send + Sync>>;

/// What each of the keys that were taken does, by its id.
static HANDLERS: OnceLock<Mutex<Handlers>> = OnceLock::new();

/// The longest wait for the main thread, which is where macOS takes keys.
const MAIN_THREAD: Duration = Duration::from_secs(5);

/// Tells dictation what the shortcuts say, and takes the ones with modifiers
/// from the other apps.
struct AppHost {
    messages: UnboundedSender<Message>,
    /// None where the desktop itself holds the shortcuts.
    keys: Option<Arc<GlobalHotKeyManager>>,
}

impl AppHost {
    fn with_keys(
        &self,
        change: impl FnOnce(&GlobalHotKeyManager) -> Result<(), global_hotkey::Error> + Send + 'static,
    ) -> Result<(), String> {
        let Some(keys) = self.keys.clone() else {
            return Err("Global shortcuts are unavailable in this desktop session.".into());
        };
        let change = move || change(&keys).map_err(|error| error.to_string());
        if !cfg!(target_os = "macos") {
            return change();
        }
        let (reply, answer) = mpsc::sync_channel(1);
        let _ = self
            .messages
            .unbounded_send(Message::OnMainThread(Box::new(move || {
                let _ = reply.send(change());
            })));
        answer
            .recv_timeout(MAIN_THREAD)
            .unwrap_or_else(|error| Err(error.to_string()))
    }
}

impl Host for AppHost {
    fn emit(&self, event: Event) {
        let _ = self.messages.unbounded_send(Message::Shortcut(event));
    }

    fn accelerators_available(&self) -> bool {
        self.keys.is_some()
    }

    fn register_accelerator(
        &self,
        key: Shortcut,
        handler: Box<dyn Fn(ShortcutState) + Send + Sync>,
    ) -> Result<(), String> {
        handlers().insert(key.id(), handler.into());
        self.with_keys(move |keys| keys.register(key))
            .inspect_err(|_| {
                handlers().remove(&key.id());
            })
    }

    fn unregister_accelerator(&self, key: Shortcut) -> Result<(), String> {
        handlers().remove(&key.id());
        self.with_keys(move |keys| keys.unregister(key))
    }

    #[cfg(target_os = "linux")]
    fn portal_parent(&self) -> Option<anlg_global_shortcuts::WindowIdentifier> {
        None
    }
}

fn handlers() -> MutexGuard<'static, Handlers> {
    HANDLERS
        .get_or_init(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                let handler = handlers().get(&event.id()).cloned();
                if let Some(handler) = handler {
                    handler(event.state());
                }
            }));
            Mutex::default()
        })
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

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
    /// Has to be called on the main thread.
    pub fn new(runtime: &Handle, messages: UnboundedSender<Message>) -> Arc<Self> {
        let keys = (!uses_portal())
            .then(GlobalHotKeyManager::new)
            .transpose()
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "there are no global shortcuts");
                None
            });
        let host = AppHost {
            messages: messages.clone(),
            keys: keys.map(Arc::new),
        };
        let shortcuts = Shortcuts::new(host, runtime.clone());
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
