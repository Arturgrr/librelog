//! The global shortcuts of the apps: which keys each one holds, how presses,
//! holds and double taps are read, and the native listeners of each system.

mod annotate;
mod cancel_confirm;
mod chord;
mod error;
mod event;
mod global;
mod handler;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod native;
mod paste_hold;
mod pause;
mod press;
mod types;

use std::future::Future;
use std::sync::Arc;

#[cfg(target_os = "linux")]
pub use ashpd::WindowIdentifier;
pub use error::*;
pub use event::*;
pub use global::{uses_portal, validate_autocomplete, validate_cancel, validate_mute};
pub use global_hotkey::{
    HotKeyState as ShortcutState,
    hotkey::{Code, HotKey as Shortcut, Modifiers},
};
pub use types::*;

/// What the app that holds the shortcuts does for them.
///
/// Accelerators, the keys with modifiers, are registered by the host, as
/// `global-hotkey` ties them to the host's event loop: its manager lives on
/// the thread of that loop, the main one on macOS.
pub trait Host: Send + Sync + 'static {
    /// Called on whichever thread heard the key, which may hold up the whole
    /// keyboard meanwhile: hand the event over and return, without calling
    /// [`Shortcuts`] back.
    fn emit(&self, event: Event);

    /// Whether accelerators can be registered: never on Wayland
    /// ([`uses_portal`]), whose desktop binds every shortcut.
    fn accelerators_available(&self) -> bool;

    /// Takes `key` from other apps, and calls `handler` as it goes down and
    /// up.
    fn register_accelerator(
        &self,
        key: Shortcut,
        handler: Box<dyn Fn(ShortcutState) + Send + Sync>,
    ) -> Result<(), String>;

    fn unregister_accelerator(&self, key: Shortcut) -> Result<(), String>;

    /// The app's main window, when it shows: a dialog parented to a hidden or
    /// minimized window would be hidden with it.
    #[cfg(target_os = "linux")]
    fn portal_parent(&self) -> Option<WindowIdentifier>;
}

/// Every shortcut of the app. Its clones share the same shortcuts.
#[derive(Clone)]
pub struct Shortcuts {
    inner: Arc<Inner>,
}

struct Inner {
    host: Box<dyn Host>,
    runtime: tokio::runtime::Handle,
    handler: handler::Handler,
    global: global::GlobalState,
    presses: press::Presses,
    cancel_confirm: cancel_confirm::CancelConfirm,
    pause: pause::Pause,
    annotate: annotate::AnnotateGesture,
    desktop: global::status::DesktopStatus,
    #[cfg(target_os = "linux")]
    binder: Arc<global::desktop::Binder>,
}

impl Shortcuts {
    /// `runtime` runs the timers of holds and, on Wayland, the desktop's
    /// session; it needs its time and I/O drivers.
    pub fn new(host: impl Host, runtime: tokio::runtime::Handle) -> Self {
        Self {
            inner: Arc::new(Inner {
                host: Box::new(host),
                runtime,
                handler: handler::Handler::new(),
                global: Default::default(),
                presses: Default::default(),
                cancel_confirm: Default::default(),
                pause: Default::default(),
                annotate: Default::default(),
                desktop: Default::default(),
                #[cfg(target_os = "linux")]
                binder: Default::default(),
            }),
        }
    }

    /// Replaces the native shortcuts with `hotkey` alone (macOS).
    pub fn register_hotkey(&self, hotkey: HotKey, options: Options) -> Result<(), Error> {
        self.inner.handler.register(self.clone(), hotkey, options)
    }

    /// Unhooks the native shortcuts, and gives Caps Lock and its light back
    /// to the system. The host calls it as it exits.
    pub fn unregister_native(&self) -> Result<(), Error> {
        self.inner.handler.unregister()
    }

    fn emit(&self, event: Event) {
        self.inner.host.emit(event);
    }

    fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.inner.runtime.spawn(future)
    }
}
