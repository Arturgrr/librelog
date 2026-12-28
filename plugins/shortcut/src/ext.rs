use anlg_global_shortcuts::{Error, HotKey, Options, Shortcuts};
use tauri::Manager;

pub struct Shortcut<'a, R: tauri::Runtime, M: tauri::Manager<R>> {
    manager: &'a M,
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<'a, R: tauri::Runtime, M: tauri::Manager<R>> Shortcut<'a, R, M> {
    pub fn register(&self, hotkey: HotKey, options: Options) -> Result<(), Error> {
        self.manager
            .state::<Shortcuts>()
            .register_hotkey(hotkey, options)
    }

    pub fn unregister(&self) -> Result<(), Error> {
        self.manager.state::<Shortcuts>().unregister_native()
    }

    /// Whether every Librelog shortcut is paused from the tray.
    pub fn paused(&self) -> bool {
        self.manager.state::<Shortcuts>().paused()
    }

    pub fn set_paused(&self, paused: bool) {
        self.manager.state::<Shortcuts>().set_paused(paused);
    }
}

pub trait ShortcutPluginExt<R: tauri::Runtime> {
    fn shortcut(&self) -> Shortcut<'_, R, Self>
    where
        Self: tauri::Manager<R> + Sized;
}

impl<R: tauri::Runtime, T: tauri::Manager<R>> ShortcutPluginExt<R> for T {
    fn shortcut(&self) -> Shortcut<'_, R, Self>
    where
        Self: Sized,
    {
        Shortcut {
            manager: self,
            _runtime: std::marker::PhantomData,
        }
    }
}

/// Holds the pen shortcut while an Annotate recording runs and lets it go
/// when it ends, so it types as usual the rest of the time. The Annotate
/// plugin calls this as its session starts and stops recording.
pub async fn set_annotate_pen(app: &tauri::AppHandle, recording: bool) -> Result<(), String> {
    match app.try_state::<Shortcuts>() {
        Some(shortcuts) => shortcuts.set_annotate_pen(recording).await,
        None => Ok(()),
    }
}

/// Takes Escape from other apps while Annotate's ink is on, to turn it off.
/// The Annotate plugin calls this as its session's ink changes.
pub async fn set_annotate_escape(app: &tauri::AppHandle, enabled: bool) -> Result<(), String> {
    match app.try_state::<Shortcuts>() {
        Some(shortcuts) => shortcuts.set_annotate_escape(enabled).await,
        None => Ok(()),
    }
}
