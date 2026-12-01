mod commands;
mod errors;
mod events;
mod ext;
mod tab;
mod window;

pub use errors::*;
pub use events::*;
pub use ext::{Windows, WindowsPluginExt};
pub use tab::*;
pub use window::*;

use std::collections::HashMap;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

const PLUGIN_NAME: &str = "windows";

pub fn persisted_window_state_flags() -> tauri_plugin_window_state::StateFlags {
    use tauri_plugin_window_state::StateFlags;
    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED
}

#[derive(Clone, Copy)]
pub struct SavedFrame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy)]
pub struct SavedWindowFrame {
    pub frame: SavedFrame,
    pub maximized: bool,
}

#[derive(Default)]
pub struct SavedFrames(pub Mutex<HashMap<String, SavedWindowFrame>>);

impl SavedFrames {
    fn take(&self, label: &str) -> Option<SavedWindowFrame> {
        self.0.lock().unwrap().remove(label)
    }

    fn remove(&self, label: &str) {
        self.0.lock().unwrap().remove(label);
    }

    fn contains(&self, label: &str) -> bool {
        self.0.lock().unwrap().contains_key(label)
    }
}

#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct PendingPositions(pub Mutex<HashMap<String, SavedFrame>>);

#[cfg(not(target_os = "macos"))]
impl PendingPositions {
    fn insert(&self, label: String, frame: SavedFrame) {
        self.0.lock().unwrap().insert(label, frame);
    }

    fn take_if_sized(&self, label: &str, size: tauri::LogicalSize<f64>) -> Option<SavedFrame> {
        let mut pending = self.0.lock().unwrap();
        let matches = pending.get(label).is_some_and(|frame| {
            (frame.w - size.width).abs() < 1.0 && (frame.h - size.height).abs() < 1.0
        });
        if matches { pending.remove(label) } else { None }
    }

    fn remove(&self, label: &str) {
        self.0.lock().unwrap().remove(label);
    }
}

#[derive(Default)]
pub struct WindowExpansions(pub Mutex<HashMap<String, Vec<(f64, f64, f64)>>>);

impl WindowExpansions {
    fn pop(&self, label: &str) -> Option<(f64, f64, f64)> {
        let mut expansions = self.0.lock().unwrap();
        let entry = expansions.get_mut(label).and_then(Vec::pop);

        if expansions.get(label).is_some_and(Vec::is_empty) {
            expansions.remove(label);
        }

        entry
    }

    fn remove(&self, label: &str) {
        self.0.lock().unwrap().remove(label);
    }

    #[cfg(target_os = "macos")]
    fn take(&self, label: &str) -> Vec<(f64, f64, f64)> {
        self.0.lock().unwrap().remove(label).unwrap_or_default()
    }
}

/// Whether Librelog's windows are left out of screen sharing and
/// recording, as its overlays always are.
#[derive(Default)]
pub struct CaptureExclusionState(AtomicBool);

pub(crate) fn hidden_from_capture<R: tauri::Runtime>(app: &impl tauri::Manager<R>) -> bool {
    app.try_state::<CaptureExclusionState>()
        .is_some_and(|state| state.0.load(Ordering::SeqCst))
}

pub struct DockVisibilityState {
    show_app_in_dock: AtomicBool,
    menu_bar_icon_visible: AtomicBool,
}

impl Default for DockVisibilityState {
    fn default() -> Self {
        Self {
            show_app_in_dock: AtomicBool::new(true),
            // Until the tray reports its icon, the Dock icon stays the way back.
            menu_bar_icon_visible: AtomicBool::new(false),
        }
    }
}

impl DockVisibilityState {
    pub fn set_show_app_in_dock(&self, value: bool) {
        self.show_app_in_dock.store(value, Ordering::SeqCst);
    }

    pub fn show_app_in_dock(&self) -> bool {
        self.show_app_in_dock.load(Ordering::SeqCst)
    }

    pub fn set_menu_bar_icon_visible(&self, value: bool) {
        self.menu_bar_icon_visible.store(value, Ordering::SeqCst);
    }

    /// With every regular window closed the app lives in the menu bar, unless
    /// there is no menu-bar icon to reopen it from.
    pub fn shows_dock_icon(&self, regular_window_open: bool) -> bool {
        self.show_app_in_dock()
            && (regular_window_open || !self.menu_bar_icon_visible.load(Ordering::SeqCst))
    }

    /// What closing the main window does. On Linux it hides only while the
    /// tray icon can bring it back: GNOME shows no tray icons without the
    /// AppIndicator extension, and a hidden window would leave no way back
    /// but launching again. Elsewhere the Dock or taskbar reopens it.
    pub fn main_window_close(&self) -> MainWindowClose {
        main_window_close(
            cfg!(target_os = "linux"),
            self.menu_bar_icon_visible.load(Ordering::SeqCst),
            std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainWindowClose {
    Hide,
    Minimize,
    ConfirmQuit,
}

/// Asks whether to quit the app. Registered by the plugin that owns the dialog.
pub struct QuitPrompt(pub fn(&tauri::AppHandle<tauri::Wry>));

fn main_window_close(
    linux: bool,
    tray_icon_visible: bool,
    desktop: Option<&str>,
) -> MainWindowClose {
    if !linux || tray_icon_visible {
        return MainWindowClose::Hide;
    }
    // niri has no minimize: the request is ignored and the window stays open.
    if desktop.is_some_and(|names| {
        names
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("niri"))
    }) {
        MainWindowClose::ConfirmQuit
    } else {
        MainWindowClose::Minimize
    }
}

use tauri::Manager;
use tokio::sync::oneshot;

#[derive(Default)]
pub struct WindowReadyState {
    // Using tokio::sync::oneshot instead of std::sync::mpsc because:
    // std::mpsc::Receiver::recv_timeout blocks the thread, which can deadlock
    // when on_webview_ready callback needs the blocked thread to signal.
    // tokio::oneshot allows async await with timeout that yields instead of blocking.
    next_registration_id: AtomicU64,
    pending: Mutex<HashMap<String, (u64, oneshot::Sender<()>)>>,
}

#[derive(Default)]
struct WebviewHealthState {
    next_registration_id: AtomicU64,
    pending: Mutex<HashMap<String, (u64, String, oneshot::Sender<()>)>>,
    recovering: Mutex<HashMap<String, u8>>,
    rebuilt: Mutex<std::collections::HashSet<String>>,
}

static MAIN_WINDOW_REBUILDING: AtomicBool = AtomicBool::new(false);

/// True while the main window is destroyed and rebuilt in-process, so the
/// transient "no windows left" exit request must not quit the app.
pub fn main_window_rebuilding() -> bool {
    MAIN_WINDOW_REBUILDING.load(Ordering::SeqCst)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn set_main_window_rebuilding(value: bool) {
    MAIN_WINDOW_REBUILDING.store(value, Ordering::SeqCst);
}

static MAIN_WINDOW_SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Records that the main window was asked to show while it was being rebuilt,
/// so a rebuild that started hidden still ends visible.
fn note_main_window_show_requested() {
    if main_window_rebuilding() {
        MAIN_WINDOW_SHOW_REQUESTED.store(true, Ordering::SeqCst);
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn take_main_window_show_requested() -> bool {
    MAIN_WINDOW_SHOW_REQUESTED.swap(false, Ordering::SeqCst)
}

impl WebviewHealthState {
    fn register(&self, label: String) -> Option<(u64, String, oneshot::Receiver<()>)> {
        let mut pending = self.pending.lock().unwrap();
        if pending.contains_key(&label) {
            return None;
        }

        let (tx, rx) = oneshot::channel();
        let registration_id = self.next_registration_id.fetch_add(1, Ordering::Relaxed);
        let request_id = uuid::Uuid::new_v4().to_string();
        pending.insert(label, (registration_id, request_id.clone(), tx));

        Some((registration_id, request_id, rx))
    }

    fn acknowledge(&self, label: &str, request_id: &str) -> bool {
        let mut pending = self.pending.lock().unwrap();
        let is_match = pending
            .get(label)
            .is_some_and(|(_, current_request_id, _)| current_request_id == request_id);

        if !is_match {
            return false;
        }

        if let Some((_, _, tx)) = pending.remove(label) {
            let _ = tx.send(());
        }
        true
    }

    fn unregister(&self, label: &str, registration_id: u64) -> bool {
        let mut pending = self.pending.lock().unwrap();
        let is_match = pending
            .get(label)
            .is_some_and(|(current_id, _, _)| *current_id == registration_id);

        if is_match {
            pending.remove(label);
        }
        is_match
    }

    fn retry_recovery(&self, label: &str) -> u8 {
        let mut recovering = self.recovering.lock().unwrap();
        let attempt = recovering.entry(label.to_string()).or_insert(0);
        *attempt = attempt.saturating_add(1);
        let attempt = *attempt;
        self.pending.lock().unwrap().remove(label);
        attempt
    }

    fn resume_recovery(&self, label: &str) -> u8 {
        let attempt = *self
            .recovering
            .lock()
            .unwrap()
            .entry(label.to_string())
            .or_insert(0);
        self.pending.lock().unwrap().remove(label);
        attempt
    }

    // One rebuild per failure episode; a webview that reports ready resets it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn begin_rebuild(&self, label: &str) -> bool {
        self.rebuilt.lock().unwrap().insert(label.to_string())
    }

    fn ready(&self, label: &str) {
        self.recovering.lock().unwrap().remove(label);
        self.rebuilt.lock().unwrap().remove(label);
    }

    fn remove(&self, label: &str) {
        self.recovering.lock().unwrap().remove(label);
        self.pending.lock().unwrap().remove(label);
    }
}

impl WindowReadyState {
    pub fn register(&self, label: String) -> (u64, oneshot::Receiver<()>) {
        let (tx, rx) = oneshot::channel();
        let registration_id = self.next_registration_id.fetch_add(1, Ordering::Relaxed);
        self.pending
            .lock()
            .unwrap()
            .insert(label, (registration_id, tx));
        (registration_id, rx)
    }

    pub fn unregister(&self, label: &str, registration_id: u64) {
        let mut pending = self.pending.lock().unwrap();
        if pending
            .get(label)
            .is_some_and(|(current_id, _)| *current_id == registration_id)
        {
            pending.remove(label);
        }
    }

    fn remove(&self, label: &str) {
        self.pending.lock().unwrap().remove(label);
    }

    pub fn signal(&self, label: &str) {
        if let Some((_, tx)) = self.pending.lock().unwrap().remove(label) {
            let _ = tx.send(());
        }
    }
}

pub(crate) fn clear_window_state(app: &tauri::AppHandle<tauri::Wry>, label: &str) {
    if let Some(state) = app.try_state::<WindowReadyState>() {
        state.remove(label);
    }
    if let Some(state) = app.try_state::<WebviewHealthState>() {
        state.remove(label);
    }
    if let Some(state) = app.try_state::<SavedFrames>() {
        state.remove(label);
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(state) = app.try_state::<PendingPositions>() {
        state.remove(label);
    }
    if let Some(state) = app.try_state::<WindowExpansions>() {
        state.remove(label);
    }
}

fn make_specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .plugin_name(PLUGIN_NAME)
        .events(tauri_specta::collect_events![
            events::Navigate,
            events::WindowDestroyed,
            events::OpenTab,
            events::VisibilityEvent,
            events::WebviewHealthCheck,
            events::FloatingBarStop,
            events::FloatingBarOpenMain,
            events::FloatingBarOverlayState,
            events::FloatingBarOverlayAmplitude,
            events::LiveCaptionOverlayState,
            events::FloatingBarSettingsChange,
        ])
        .commands(tauri_specta::collect_commands![
            commands::window_show,
            commands::window_hide,
            commands::window_destroy,
            commands::window_navigate,
            commands::window_emit_navigate,
            commands::window_is_exists,
            commands::window_is_occluded,
            commands::webview_health_ack,
            commands::webview_health_ready,
            commands::window_set_frame_animated,
            commands::window_save_frame,
            commands::window_restore_frame_animated,
            commands::window_expand_width,
            commands::window_restore_width,
            commands::set_show_app_in_dock,
            commands::set_windows_hidden_from_capture,
            commands::floating_bar_show,
            commands::floating_bar_hide,
            commands::floating_bar_update,
            commands::floating_bar_update_amplitude,
            commands::floating_bar_current_state,
            commands::live_caption_show,
            commands::live_caption_hide,
            commands::live_caption_update,
            commands::live_caption_current_state,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);

            crate::window::floating_bar::set_app_handle(app.clone());
            crate::window::live_caption::set_app_handle(app.clone());

            {
                let ready_state = WindowReadyState::default();
                app.manage(ready_state);
            }

            {
                let health_state = WebviewHealthState::default();
                app.manage(health_state);
            }

            {
                let dock_visibility_state = DockVisibilityState::default();
                app.manage(dock_visibility_state);
            }

            app.manage(CaptureExclusionState::default());

            {
                let saved_frames = SavedFrames::default();
                app.manage(saved_frames);
            }

            #[cfg(not(target_os = "macos"))]
            app.manage(PendingPositions::default());

            {
                let window_expansions = WindowExpansions::default();
                app.manage(window_expansions);
            }

            Ok(())
        })
        .on_webview_ready(|webview| {
            if let Some(state) = webview.app_handle().try_state::<WindowReadyState>() {
                state.signal(webview.label());
            }
        })
        .on_event(move |app, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                use tauri_plugin_window_state::AppHandleExt;
                let _ = app.save_window_state(persisted_window_state_flags());
            }
        })
        .build()
}

pub fn extend_builder(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    #[cfg(all(target_os = "macos", feature = "macos-private-api"))]
    {
        builder.plugin(tauri_nspanel::init())
    }

    #[cfg(any(
        not(target_os = "macos"),
        all(target_os = "macos", not(feature = "macos-private-api"))
    ))]
    {
        builder
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[tokio::test]
    async fn unregister_only_removes_matching_window_ready_registration() {
        let state = WindowReadyState::default();
        let (first_id, first_rx) = state.register("note-1".into());
        let (second_id, second_rx) = state.register("note-1".into());

        assert!(first_rx.await.is_err());
        state.unregister("note-1", first_id);
        state.signal("note-1");

        assert!(second_rx.await.is_ok());
        state.unregister("note-1", second_id);
        assert!(state.pending.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn webview_health_acknowledges_only_the_current_request() {
        let state = WebviewHealthState::default();
        let (first_id, first_request_id, first_rx) = state.register("main".into()).unwrap();

        assert!(!state.acknowledge("main", "stale-request"));
        assert!(!state.unregister("main", first_id + 1));
        assert!(state.acknowledge("main", &first_request_id));
        assert!(first_rx.await.is_ok());
        assert!(!state.unregister("main", first_id));
        assert!(state.pending.lock().unwrap().is_empty());
    }

    #[test]
    fn webview_health_allows_only_one_probe_per_window() {
        let state = WebviewHealthState::default();
        let (first_id, _, _) = state.register("main".into()).unwrap();

        assert!(state.register("main".into()).is_none());
        assert!(state.unregister("main", first_id));
        assert!(state.register("main".into()).is_some());
    }

    #[test]
    fn webview_recovery_attempts_count_until_ready() {
        let state = WebviewHealthState::default();
        assert!(state.register("main".into()).is_some());
        assert_eq!(state.retry_recovery("main"), 1);
        assert!(state.pending.lock().unwrap().is_empty());

        assert!(state.register("main".into()).is_some());
        assert_eq!(state.retry_recovery("main"), 2);
        assert_eq!(state.resume_recovery("main"), 2);
        assert_eq!(state.resume_recovery("main"), 2);
        assert!(state.pending.lock().unwrap().is_empty());
        state.ready("main");
        assert_eq!(state.resume_recovery("main"), 0);
        assert_eq!(state.retry_recovery("main"), 1);
    }

    #[test]
    fn webview_rebuild_runs_once_until_ready_and_survives_window_removal() {
        let state = WebviewHealthState::default();
        assert!(state.begin_rebuild("main"));
        state.remove("main");
        assert!(!state.begin_rebuild("main"));
        state.ready("main");
        assert!(state.begin_rebuild("main"));
    }

    #[test]
    fn closing_the_last_window_leaves_the_dock_only_when_the_menu_bar_icon_can_reopen_the_app() {
        let state = DockVisibilityState::default();
        for (show_app_in_dock, menu_bar_icon_visible, regular_window_open, expected) in [
            (true, true, true, true),
            (true, true, false, false),
            (true, false, false, true),
            (false, false, true, false),
        ] {
            state.set_show_app_in_dock(show_app_in_dock);
            state.set_menu_bar_icon_visible(menu_bar_icon_visible);
            assert_eq!(
                state.shows_dock_icon(regular_window_open),
                expected,
                "dock={show_app_in_dock} menu_bar={menu_bar_icon_visible} window={regular_window_open}"
            );
        }
    }

    #[test]
    fn linux_without_a_tray_icon_asks_to_quit_where_windows_cannot_be_minimized() {
        use MainWindowClose::{ConfirmQuit, Hide, Minimize};

        for (linux, tray_icon_visible, desktop, expected) in [
            (true, false, Some("niri"), ConfirmQuit),
            (true, false, Some("Niri:GNOME"), ConfirmQuit),
            (true, false, Some("GNOME"), Minimize),
            (true, false, None, Minimize),
            (true, true, Some("niri"), Hide),
            (false, false, Some("niri"), Hide),
        ] {
            assert_eq!(
                main_window_close(linux, tray_icon_visible, desktop),
                expected,
                "linux={linux} tray={tray_icon_visible} desktop={desktop:?}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn terminated_webview_reloads_only_for_main_window() {
        assert!(crate::ext::should_reload_terminated_webview("main"));
        assert!(!crate::ext::should_reload_terminated_webview("composer"));
        assert!(!crate::ext::should_reload_terminated_webview("note-1"));
    }

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "./js/bindings.gen.ts";

        make_specta_builder()
            .export(
                specta_typescript::Typescript::default()
                    .formatter(specta_typescript::formatter::prettier)
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                OUTPUT_FILE,
            )
            .unwrap();

        let content = std::fs::read_to_string(OUTPUT_FILE).unwrap();
        std::fs::write(OUTPUT_FILE, format!("// @ts-nocheck\n{content}")).unwrap();
    }
}

pub fn hide_floating_bar() -> Result<(), Error> {
    window::floating_bar::hide()
}

pub fn floating_bar_session_id() -> Option<String> {
    window::floating_bar::session_id()
}
