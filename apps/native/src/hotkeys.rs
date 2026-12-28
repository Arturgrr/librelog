//! The keys that work in the whole computer. The parts of the app that use them
//! share one set, for no key to do two things.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    time::Duration,
};

use anlg_global_shortcuts::{
    ActionShortcut, Event, Host, Shortcut, ShortcutState, Shortcuts, uses_portal,
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use gpui::App;

use crate::store::Store;

type Handlers = HashMap<u32, Arc<dyn Fn(ShortcutState) + Send + Sync>>;
type Listeners = Arc<Mutex<Vec<Box<dyn Fn(&Event) + Send + Sync>>>>;
type Work = Box<dyn FnOnce() + Send>;

/// What each of the keys that were taken does, by its id.
static HANDLERS: OnceLock<Mutex<Handlers>> = OnceLock::new();

/// The longest wait for the main thread, which is where macOS takes keys.
const MAIN_THREAD: Duration = Duration::from_secs(5);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells the listeners what the shortcuts say, and takes the ones with modifiers
/// from the other apps.
struct AppHost {
    listeners: Listeners,
    main_thread: UnboundedSender<Work>,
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
        let _ = self.main_thread.unbounded_send(Box::new(move || {
            let _ = reply.send(change());
        }));
        answer
            .recv_timeout(MAIN_THREAD)
            .unwrap_or_else(|error| Err(error.to_string()))
    }
}

impl Host for AppHost {
    fn emit(&self, event: Event) {
        for listener in &*lock(&self.listeners) {
            listener(&event);
        }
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
    lock(HANDLERS.get_or_init(|| {
        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            let handler = handlers().get(&event.id()).cloned();
            if let Some(handler) = handler {
                handler(event.state());
            }
        }));
        Mutex::default()
    }))
}

/// The shortcuts of the app, each part of which sets its own.
pub struct Hotkeys {
    pub shortcuts: Shortcuts,
    listeners: Listeners,
    actions: tokio::sync::Mutex<BTreeMap<&'static str, Vec<ActionShortcut>>>,
}

impl Hotkeys {
    pub fn new(cx: &App) -> Arc<Self> {
        let keys = (!uses_portal())
            .then(GlobalHotKeyManager::new)
            .transpose()
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "there are no global shortcuts");
                None
            });
        let (main_thread, mut asked) = unbounded::<Work>();
        cx.spawn(async move |_| {
            while let Some(work) = asked.next().await {
                work();
            }
        })
        .detach();
        let listeners = Listeners::default();
        let host = AppHost {
            listeners: listeners.clone(),
            main_thread,
            keys: keys.map(Arc::new),
        };
        Arc::new(Self {
            shortcuts: Shortcuts::new(host, cx.global::<Store>().runtime()),
            listeners,
            actions: Default::default(),
        })
    }

    /// Calls `hear` on whichever thread heard a key, which waits for it.
    pub fn listen(&self, hear: impl Fn(&Event) + Send + Sync + 'static) {
        lock(&self.listeners).push(Box::new(hear));
    }

    /// Sets the action shortcuts of one part of the app, and keeps the others'.
    pub async fn set_actions(
        &self,
        part: &'static str,
        shortcuts: Vec<ActionShortcut>,
    ) -> Result<(), String> {
        let mut actions = self.actions.lock().await;
        if actions.get(part).is_none_or(Vec::is_empty) && shortcuts.is_empty() {
            return Ok(());
        }
        actions.insert(part, shortcuts);
        let all = actions.values().flatten().cloned().collect();
        self.shortcuts.configure_actions(all).await
    }
}
