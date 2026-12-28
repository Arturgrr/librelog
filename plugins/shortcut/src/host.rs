use anlg_global_shortcuts::{Event, Host, Shortcut, ShortcutState};
use tauri::Manager;
use tauri_specta::Event as _;

use crate::events::*;

type GlobalShortcut = tauri_plugin_global_shortcut::GlobalShortcut<tauri::Wry>;

/// Emits what the shortcuts say as the app's events, and registers their
/// accelerators through tauri-plugin-global-shortcut.
pub(crate) struct AppHost(pub tauri::AppHandle);

impl Host for AppHost {
    fn emit(&self, event: Event) {
        let app = &self.0;
        let _ = match event {
            Event::Dictation(event) => ShortcutEvent::from(event).emit(app),
            Event::PasteLast { pick } => PasteLastEvent { pick }.emit(app),
            Event::Annotate(event) => AnnotateShortcutEvent::from(event).emit(app),
            Event::PasteLastAnnotation => PasteLastAnnotationEvent {}.emit(app),
            Event::Capture(action) => CaptureShortcutEvent { action }.emit(app),
            Event::SwitchPreset => DictationPresetEvent { preset: None }.emit(app),
            Event::TypedText => TypedTextEvent {}.emit(app),
            Event::Meeting => MeetingShortcutEvent {}.emit(app),
            Event::Action { id } => ActionShortcutEvent { id }.emit(app),
            Event::Mute { muted } => MuteShortcutEvent { muted }.emit(app),
            Event::Autocomplete => AutocompleteShortcutEvent {}.emit(app),
            Event::Desktop(desktop) => DesktopShortcutsEvent::from(desktop).emit(app),
            Event::Paused(paused) => ShortcutsPausedEvent { paused }.emit(app),
        };
    }

    fn accelerators_available(&self) -> bool {
        self.0.try_state::<GlobalShortcut>().is_some()
    }

    fn register_accelerator(
        &self,
        key: Shortcut,
        handler: Box<dyn Fn(ShortcutState) + Send + Sync>,
    ) -> Result<(), String> {
        self.0
            .state::<GlobalShortcut>()
            .on_shortcut(key, move |_, _, event| handler(event.state))
            .map_err(|e| e.to_string())
    }

    fn unregister_accelerator(&self, key: Shortcut) -> Result<(), String> {
        self.0
            .state::<GlobalShortcut>()
            .unregister(key)
            .map_err(|e| e.to_string())
    }

    #[cfg(target_os = "linux")]
    fn portal_parent(&self) -> Option<anlg_global_shortcuts::WindowIdentifier> {
        let window = self.0.get_webview_window("main")?;
        if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
            return None;
        }
        anlg_desktop_portal::parent(&window)
    }
}
