use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use tauri::async_runtime::JoinHandle;
#[cfg(target_os = "macos")]
use tauri::menu::{HELP_SUBMENU_ID, Submenu, WINDOW_SUBMENU_ID};
#[cfg(target_os = "macos")]
use tauri::tray::{MouseButtonState, TrayIconEvent};
use tauri::{
    AppHandle, Result,
    menu::{Menu, PredefinedMenuItem},
    tray::TrayIconBuilder,
};

use tauri_plugin_windows::WindowsPluginExt;

use anlg_tray::{
    icons::RECORDING as RECORDING_FRAMES,
    title::{RecordingClock, format_elapsed, menu_bar_title},
};

use crate::tray_icon::TrayIconState;

#[cfg(target_os = "macos")]
use crate::menu_items::{
    AppInfo, AppNew, HelpReportBug, HelpSuggestFeature, TrayPasteLast, TrayPastePicker, TrayQuit,
    ViewActualSize, ViewZoomIn, ViewZoomOut,
};
use crate::menu_items::{
    MenuItemHandler, TrayAddToDictionary, TrayCaptureArea, TrayCheckUpdate, TrayHide, TrayOpen,
    TrayPauseMeeting, TrayPauseShortcuts, TrayPrivacyMode, TrayQuitCompletely, TrayRecordScreen,
    TraySettings, TrayStart, TrayVersion, TrayWakeWord,
};

const TRAY_ID: &str = "anlg-tray";

static IS_RECORDING: AtomicBool = AtomicBool::new(false);
static IS_PAUSED: AtomicBool = AtomicBool::new(false);
static IS_DEGRADED: AtomicBool = AtomicBool::new(false);
static IS_UPDATE_AVAILABLE: AtomicBool = AtomicBool::new(false);
static START_DISABLED: AtomicBool = AtomicBool::new(false);
static PASTE_LAST_VISIBLE: AtomicBool = AtomicBool::new(false);
static CAPTURE_VISIBLE: AtomicBool = AtomicBool::new(false);
static ANIMATION_TASK: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static MENU_BAR_TITLE: Mutex<Option<String>> = Mutex::new(None);
static MENU_BAR_TOOLTIP: Mutex<Option<String>> = Mutex::new(None);
static RECORDING_TITLE: Mutex<Option<String>> = Mutex::new(None);
static RECORDING_CLOCK: Mutex<RecordingClock> = Mutex::new(RecordingClock::new());
static TITLE_TIMER_TASK: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
// muda 0.17 stores a raw MenuChild pointer on each NSMenuItem. Replacing the
// tray menu while it is still visible frees those items and crashes on click
// Defer set_menu until the next tray mouse-down instead.
#[cfg(target_os = "macos")]
static MENU_DIRTY: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
pub fn build_app_menu(app: &AppHandle<tauri::Wry>) -> Result<Menu<tauri::Wry>> {
    let labels = crate::labels::labels();
    let app_name = app.package_info().name.clone();
    let hide_app = crate::labels::fill(&labels.hide_app, &[("app", app_name.as_str())]);

    let services = PredefinedMenuItem::services(app, Some(&labels.services))?;
    let hide = PredefinedMenuItem::hide(app, Some(&hide_app))?;
    let hide_others = PredefinedMenuItem::hide_others(app, Some(&labels.hide_others))?;
    let show_all = PredefinedMenuItem::show_all(app, Some(&labels.show_all))?;
    let app_submenu = if crate::updates_enabled() {
        Submenu::with_items(
            app,
            app_name,
            true,
            &[
                &AppInfo::build(app)?,
                &TrayCheckUpdate::build(app)?,
                &TraySettings::build(app)?,
                &PredefinedMenuItem::separator(app)?,
                &services,
                &PredefinedMenuItem::separator(app)?,
                &hide,
                &hide_others,
                &show_all,
                &PredefinedMenuItem::separator(app)?,
                &TrayQuit::build(app)?,
            ],
        )?
    } else {
        Submenu::with_items(
            app,
            app_name,
            true,
            &[
                &AppInfo::build(app)?,
                &TraySettings::build(app)?,
                &PredefinedMenuItem::separator(app)?,
                &services,
                &PredefinedMenuItem::separator(app)?,
                &hide,
                &hide_others,
                &show_all,
                &PredefinedMenuItem::separator(app)?,
                &TrayQuit::build(app)?,
            ],
        )?
    };
    let file_submenu = Submenu::with_items(
        app,
        &labels.file_menu,
        true,
        &[
            &AppNew::build(app)?,
            &PredefinedMenuItem::close_window(app, Some(&labels.close_window))?,
        ],
    )?;
    let edit_submenu = Submenu::with_items(
        app,
        &labels.edit_menu,
        true,
        &[
            &PredefinedMenuItem::undo(app, Some(&labels.undo))?,
            &PredefinedMenuItem::redo(app, Some(&labels.redo))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, Some(&labels.cut))?,
            &PredefinedMenuItem::copy(app, Some(&labels.copy))?,
            &PredefinedMenuItem::paste(app, Some(&labels.paste))?,
            &PredefinedMenuItem::select_all(app, Some(&labels.select_all))?,
        ],
    )?;
    let view_submenu = Submenu::with_items(
        app,
        &labels.view_menu,
        true,
        &[
            &ViewZoomIn::build(app)?,
            &ViewZoomOut::build(app)?,
            &ViewActualSize::build(app)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, Some(&labels.fullscreen))?,
        ],
    )?;
    let window_submenu = Submenu::with_id_and_items(
        app,
        WINDOW_SUBMENU_ID,
        &labels.window_menu,
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some(&labels.minimize))?,
            &PredefinedMenuItem::maximize(app, Some(&labels.zoom))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, Some(&labels.close_window))?,
        ],
    )?;
    let help_submenu = Submenu::with_id_and_items(
        app,
        HELP_SUBMENU_ID,
        &labels.help_menu,
        true,
        &[
            &HelpReportBug::build(app)?,
            &HelpSuggestFeature::build(app)?,
        ],
    )?;

    Menu::with_items(
        app,
        &[
            &app_submenu,
            &file_submenu,
            &edit_submenu,
            &view_submenu,
            &window_submenu,
            &help_submenu,
        ],
    )
}

pub struct Tray<'a, R: tauri::Runtime, M: tauri::Manager<R>> {
    manager: &'a M,
    _runtime: std::marker::PhantomData<fn() -> R>,
}

// libappindicator-sys panics at first use when it cannot dlopen any
// appindicator library, so probe the same candidates before tray-icon
// reaches it.
#[cfg(target_os = "linux")]
fn linux_tray_backend_available() -> bool {
    [
        "libayatana-appindicator3.so.1",
        "libappindicator3.so.1",
        "libayatana-appindicator3.so",
        "libappindicator3.so",
    ]
    .iter()
    .any(|name| unsafe { libloading::Library::new(name) }.is_ok())
}

/// Whether the desktop shows tray icons: on Linux only while a
/// StatusNotifier host runs (KDE, GNOME with the AppIndicator extension).
/// `None` until the session bus answered. Never blocks: see
/// [`watch_tray_host`].
pub fn desktop_shows_tray_icons() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        match TRAY_HOST.load(Ordering::SeqCst) {
            HOST_SHOWN => Some(true),
            HOST_MISSING => Some(false),
            _ => None,
        }
    }
    #[cfg(not(target_os = "linux"))]
    Some(true)
}

/// Asks the bus now when the answer is not known yet.
pub async fn desktop_shows_tray_icons_async() -> Option<bool> {
    #[cfg(target_os = "linux")]
    if desktop_shows_tray_icons().is_none() {
        store_tray_host(read_tray_host().await);
    }
    desktop_shows_tray_icons()
}

#[cfg(target_os = "linux")]
const HOST_UNKNOWN: u8 = 0;
#[cfg(target_os = "linux")]
const HOST_SHOWN: u8 = 1;
#[cfg(target_os = "linux")]
const HOST_MISSING: u8 = 2;
#[cfg(target_os = "linux")]
static TRAY_HOST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(HOST_UNKNOWN);

/// An unknown answer is never kept, so the next question asks again.
#[cfg(target_os = "linux")]
fn store_tray_host(host: Option<bool>) {
    let value = match host {
        Some(true) => HOST_SHOWN,
        Some(false) => HOST_MISSING,
        None => return,
    };
    TRAY_HOST.store(value, Ordering::SeqCst);
}

#[cfg(target_os = "linux")]
async fn read_tray_host() -> Option<bool> {
    let host = tokio::time::timeout(
        std::time::Duration::from_millis(1_500),
        anlg_desktop_portal::status_notifier_host(),
    )
    .await
    .ok()
    .flatten();
    if host == Some(false) {
        tracing::warn!("no StatusNotifier host: the desktop shows no tray icons");
    }
    host
}

/// Reads whether the desktop shows tray icons off the main thread, then
/// follows the AppIndicator extension being turned on or off, telling the
/// windows whether closing may hide the main window.
#[cfg(target_os = "linux")]
pub fn watch_tray_host(app: &AppHandle<tauri::Wry>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        store_tray_host(read_tray_host().await);
        refresh_reachable(&app);
        let watched = app.clone();
        anlg_desktop_portal::watch_status_notifier_host(move |host| {
            store_tray_host(host);
            refresh_reachable(&watched);
        })
        .await;
    });
}

#[cfg(target_os = "linux")]
fn refresh_reachable(app: &AppHandle<tauri::Wry>) {
    app.windows().set_menu_bar_icon_visible(icon_reachable(
        crate::macos_position::wanted_visible(),
        app.tray_by_id(TRAY_ID).is_some(),
        desktop_shows_tray_icons(),
    ));
}

/// Whether the tray icon can bring the app back: wanted, created and shown
/// by the desktop. Without it, closing the main window must not hide it, so
/// a desktop that has not answered yet counts as showing none.
fn icon_reachable(wanted: bool, created: bool, desktop_shows: Option<bool>) -> bool {
    wanted && created && desktop_shows == Some(true)
}

/// The pause item's label follows the pause, wherever it was changed. Not
/// from the plugin's setup: the shortcut plugin registers its events after
/// this one.
fn listen_for_paused_shortcuts(app: &AppHandle<tauri::Wry>) {
    use tauri_specta::Event;

    static LISTENING: std::sync::Once = std::sync::Once::new();
    LISTENING.call_once(|| {
        let handle = app.clone();
        tauri_plugin_shortcut::ShortcutsPausedEvent::listen(app, move |_event| {
            let _ = handle.tray().refresh_menu();
        });
    });
}

impl<'a, M: tauri::Manager<tauri::Wry>> Tray<'a, tauri::Wry, M> {
    pub fn create_tray_menu(&self) -> Result<()> {
        listen_for_paused_shortcuts(self.manager.app_handle());
        on_main_thread(self.manager.app_handle(), |app| {
            app.tray().create_tray_menu_on_main_thread()
        })
    }

    fn create_tray_menu_on_main_thread(&self) -> Result<()> {
        let app = self.manager.app_handle();

        if app.tray_by_id(TRAY_ID).is_some() {
            return Ok(());
        }

        #[cfg(target_os = "linux")]
        if !linux_tray_backend_available() {
            tracing::warn!("appindicator_library_missing_skipping_tray_icon");
            return Ok(());
        }

        let menu = Self::build_tray_menu(app)?;

        let builder = TrayIconBuilder::with_id(TRAY_ID)
            .icon(TrayIconState::Default.to_image()?)
            .icon_as_template(true)
            .menu(&menu)
            .show_menu_on_left_click(true);
        #[cfg(target_os = "macos")]
        let builder = {
            let app = app.clone();
            builder.on_tray_icon_event(move |_tray, event| {
                if let TrayIconEvent::Click {
                    button_state: MouseButtonState::Down,
                    ..
                } = event
                {
                    let _ = Self::apply_pending_menu(&app);
                }
            })
        };
        #[cfg(target_os = "macos")]
        crate::macos_position::seed_default_position(TRAY_ID);

        builder.build(app)?;
        app.windows().set_menu_bar_icon_visible(icon_reachable(
            true,
            true,
            desktop_shows_tray_icons(),
        ));
        #[cfg(target_os = "macos")]
        crate::macos_position::apply_autosave_name(app, TRAY_ID);
        #[cfg(target_os = "macos")]
        MENU_DIRTY.store(false, Ordering::SeqCst);

        Self::refresh_menu_bar_title(app)?;

        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<()> {
        on_main_thread(self.manager.app_handle(), move |app| {
            app.tray().set_visible_on_main_thread(visible)
        })
    }

    fn set_visible_on_main_thread(&self, visible: bool) -> Result<()> {
        let app = self.manager.app_handle();
        crate::macos_position::set_wanted_visible(visible);

        if visible {
            if let Some(tray) = app.tray_by_id(TRAY_ID) {
                tray.set_visible(true)?;
            } else {
                self.create_tray_menu()?;
            }
            Self::refresh_icon(app)?;
        } else {
            if let Ok(mut task) = ANIMATION_TASK.lock()
                && let Some(handle) = task.take()
            {
                handle.abort();
            }

            if let Some(tray) = app.tray_by_id(TRAY_ID) {
                tray.set_visible(false)?;
            }
        }
        app.windows().set_menu_bar_icon_visible(icon_reachable(
            visible,
            app.tray_by_id(TRAY_ID).is_some(),
            desktop_shows_tray_icons(),
        ));

        Ok(())
    }

    pub fn set_title(&self, title: Option<&str>) -> Result<()> {
        let title = title.map(str::to_owned);
        on_main_thread(self.manager.app_handle(), move |app| {
            if let Some(tray) = app.tray_by_id(TRAY_ID) {
                tray.set_title(title.as_deref())?;
            }
            Ok(())
        })
    }

    fn refresh_menu_bar_title(app: &AppHandle<tauri::Wry>) -> Result<()> {
        on_main_thread(app, |app| Self::refresh_menu_bar_title_on_main_thread(app))
    }

    fn refresh_menu_bar_title_on_main_thread(app: &AppHandle<tauri::Wry>) -> Result<()> {
        let Some(tray) = app.tray_by_id(TRAY_ID) else {
            return Ok(());
        };

        let recording_title = RECORDING_TITLE.lock().unwrap().clone();
        let is_recording = IS_RECORDING.load(Ordering::SeqCst);
        let elapsed = RECORDING_CLOCK
            .lock()
            .unwrap()
            .elapsed(std::time::Instant::now());
        let title = menu_bar_title(is_recording, recording_title.as_deref(), elapsed);
        let mut current_title = MENU_BAR_TITLE.lock().unwrap();

        if *current_title != title {
            // tray-icon currently treats None as a no-op on macOS.
            tray.set_title(Some(title.as_deref().unwrap_or("")))?;
            *current_title = title;
        }

        // Windows shows no tray title, so the time is on hover there.
        let tooltip = match elapsed.filter(|_| is_recording) {
            Some(elapsed) => {
                let time = format_elapsed(elapsed);
                let recording = crate::labels::fill(
                    &crate::labels::labels().recording_tooltip,
                    &[("time", time.as_str())],
                );
                match recording_title {
                    Some(title) => format!("{recording} · {title}"),
                    None => recording,
                }
            }
            None => {
                let labels = crate::labels::labels();
                let mut parts = vec![app.package_info().name.clone()];
                if crate::menu_items::tray_privacy_mode::on() {
                    parts.push(labels.privacy_mode.clone());
                }
                if crate::menu_items::tray_wake_word::on() {
                    parts.push(labels.listening_for_wake_word.clone());
                }
                parts.extend(crate::menu_items::tray_screen_history::tooltip());
                parts.join(" · ")
            }
        };
        let mut current_tooltip = MENU_BAR_TOOLTIP.lock().unwrap();
        if current_tooltip.as_deref() != Some(tooltip.as_str()) {
            tray.set_tooltip(Some(tooltip.as_str()))?;
            *current_tooltip = Some(tooltip);
        }

        Ok(())
    }

    fn build_tray_menu(app: &AppHandle<tauri::Wry>) -> Result<Menu<tauri::Wry>> {
        let menu = Menu::new(app)?;

        menu.append(&TrayOpen::build(app)?)?;
        menu.append(&TrayStart::build_with_disabled(
            app,
            START_DISABLED.load(Ordering::SeqCst),
        )?)?;
        if IS_RECORDING.load(Ordering::SeqCst) {
            menu.append(&TrayPauseMeeting::build_with_paused(
                app,
                IS_PAUSED.load(Ordering::SeqCst),
            )?)?;
        }
        // Clicking the notification area on Windows and Linux takes focus from
        // the app being pasted into; a menu bar extra on macOS does not.
        #[cfg(target_os = "macos")]
        if PASTE_LAST_VISIBLE.load(Ordering::SeqCst) {
            menu.append(&TrayPasteLast::build(app)?)?;
            menu.append(&TrayPastePicker::build(app)?)?;
        }
        if let Some(recent) = crate::menu_items::tray_recent_dictations::build(app)? {
            menu.append(&recent)?;
        }
        if CAPTURE_VISIBLE.load(Ordering::SeqCst) {
            menu.append(&TrayCaptureArea::build(app)?)?;
            menu.append(&TrayRecordScreen::build(app)?)?;
        }
        if let Some(recent) = crate::menu_items::tray_recent_captures::build(app)? {
            menu.append(&recent)?;
        }
        for item in crate::menu_items::tray_screen_history::build(app)? {
            menu.append(&item)?;
        }
        if let Some(presets) = crate::menu_items::tray_dictation_presets::build(app)? {
            menu.append(&presets)?;
        }
        menu.append(&TrayAddToDictionary::build(app)?)?;
        menu.append(&TrayPauseShortcuts::build(app)?)?;
        menu.append(&TrayPrivacyMode::build(app)?)?;
        if crate::menu_items::tray_wake_word::on() {
            menu.append(&TrayWakeWord::build(app)?)?;
        }
        menu.append(&TraySettings::build(app)?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&TrayVersion::build(app)?)?;
        if crate::updates_enabled() {
            menu.append(&TrayCheckUpdate::build(app)?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&TrayHide::build(app)?)?;
        menu.append(&TrayQuitCompletely::build(app)?)?;

        Ok(menu)
    }

    pub fn refresh_menu(&self) -> Result<()> {
        Self::rebuild_menu(self.manager.app_handle())
    }

    fn rebuild_menu(app: &AppHandle<tauri::Wry>) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            let _ = app;
            MENU_DIRTY.store(true, Ordering::SeqCst);
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        Self::install_menu(app)
    }

    fn install_menu(app: &AppHandle<tauri::Wry>) -> Result<()> {
        on_main_thread(app, |app| Self::install_menu_on_main_thread(app))
    }

    fn install_menu_on_main_thread(app: &AppHandle<tauri::Wry>) -> Result<()> {
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            tray.set_menu(Some(Self::build_tray_menu(app)?))?;
        }
        #[cfg(target_os = "macos")]
        MENU_DIRTY.store(false, Ordering::SeqCst);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn apply_pending_menu(app: &AppHandle<tauri::Wry>) -> Result<()> {
        while MENU_DIRTY.swap(false, Ordering::SeqCst) {
            Self::install_menu(app)?;
        }
        Ok(())
    }

    pub fn set_recording(&self, recording: bool) -> Result<()> {
        self.update_recording(recording, None)
    }

    /// Recording `session_id`: the menu bar's time starts again when it is
    /// another session than the one it was timing.
    pub fn set_recording_session(&self, session_id: &str) -> Result<()> {
        self.update_recording(true, Some(session_id))
    }

    /// The recording is paused: the menu offers to resume it, and its time stands still.
    pub fn set_recording_paused(&self, paused: bool) -> Result<()> {
        if IS_PAUSED.swap(paused, Ordering::SeqCst) == paused {
            return Ok(());
        }
        RECORDING_CLOCK
            .lock()
            .unwrap()
            .set_paused(paused, std::time::Instant::now());
        let app = self.manager.app_handle();
        Self::refresh_menu_bar_title(app)?;
        Self::rebuild_menu(app)
    }

    fn update_recording(&self, recording: bool, session_id: Option<&str>) -> Result<()> {
        let was_recording = IS_RECORDING.swap(recording, Ordering::SeqCst);
        if !recording {
            IS_PAUSED.store(false, Ordering::SeqCst);
        }
        if recording {
            RECORDING_CLOCK
                .lock()
                .unwrap()
                .start(session_id, std::time::Instant::now());
        } else {
            *RECORDING_TITLE.lock().unwrap() = None;
            RECORDING_CLOCK.lock().unwrap().stop();
        }

        let app = self.manager.app_handle();
        Self::refresh_menu_bar_title(app)?;
        Self::refresh_title_timer(app);
        if was_recording != recording {
            Self::rebuild_menu(app)?;
        }
        Self::refresh_icon(app)
    }

    fn refresh_title_timer(app: &AppHandle<tauri::Wry>) {
        let mut task = TITLE_TIMER_TASK.lock().unwrap();
        if let Some(handle) = task.take() {
            handle.abort();
        }
        if !IS_RECORDING.load(Ordering::SeqCst) {
            return;
        }

        let app = app.clone();
        *task = Some(tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            interval.tick().await;
            loop {
                interval.tick().await;
                if !IS_RECORDING.load(Ordering::SeqCst) {
                    break;
                }
                let _ = Tray::<tauri::Wry, AppHandle<tauri::Wry>>::refresh_menu_bar_title(&app);
            }
        }));
    }

    pub fn set_recording_title(&self, title: Option<String>) -> Result<()> {
        *RECORDING_TITLE.lock().unwrap() = title.and_then(|title| {
            let title = title.trim();
            (!title.is_empty()).then(|| title.to_string())
        });
        Self::refresh_menu_bar_title(self.manager.app_handle())
    }

    pub fn set_labels(&self, labels: crate::labels::TrayLabels) -> Result<()> {
        if !crate::labels::set_labels(labels) {
            return Ok(());
        }

        #[cfg(target_os = "macos")]
        on_main_thread(self.manager.app_handle(), |app| {
            app.set_menu(build_app_menu(app)?).map(|_| ())
        })?;
        self.refresh_menu()
    }

    pub fn set_degraded(&self, degraded: bool) -> Result<()> {
        IS_DEGRADED.store(degraded, Ordering::SeqCst);
        Self::refresh_icon(self.manager.app_handle())
    }

    pub fn set_update_available(&self, available: bool) -> Result<()> {
        IS_UPDATE_AVAILABLE.store(available, Ordering::SeqCst);
        Self::refresh_icon(self.manager.app_handle())
    }

    fn refresh_icon(app: &AppHandle<tauri::Wry>) -> Result<()> {
        on_main_thread(app, |app| Self::refresh_icon_on_main_thread(app))
    }

    fn refresh_icon_on_main_thread(app: &AppHandle<tauri::Wry>) -> Result<()> {
        {
            let mut task = ANIMATION_TASK.lock().unwrap();
            if let Some(handle) = task.take() {
                handle.abort();
            }

            if IS_RECORDING.load(Ordering::SeqCst) && !IS_DEGRADED.load(Ordering::SeqCst) {
                let app = app.clone();
                *task = Some(tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(std::time::Duration::from_millis(250));
                    let mut frame = 0usize;
                    loop {
                        interval.tick().await;
                        let _ = on_main_thread(&app, move |app| {
                            if IS_RECORDING.load(Ordering::SeqCst)
                                && !IS_DEGRADED.load(Ordering::SeqCst)
                                && crate::macos_position::wanted_visible()
                                && let Some(tray) = app.tray_by_id(TRAY_ID)
                            {
                                tray.set_icon(Some(crate::tray_icon::image(
                                    RECORDING_FRAMES[frame],
                                )?))?;
                            }
                            Ok(())
                        });
                        frame = (frame + 1) % RECORDING_FRAMES.len();
                    }
                }));
                return Ok(());
            }
        }

        let Some(tray) = app.tray_by_id(TRAY_ID) else {
            return Ok(());
        };

        let state = if IS_UPDATE_AVAILABLE.load(Ordering::SeqCst) {
            TrayIconState::UpdateAvailable
        } else if IS_DEGRADED.load(Ordering::SeqCst) {
            TrayIconState::Degraded
        } else {
            TrayIconState::Default
        };

        tray.set_icon(Some(state.to_image()?))?;

        Ok(())
    }

    pub fn set_start_disabled(&self, disabled: bool) -> Result<()> {
        START_DISABLED.store(disabled, Ordering::SeqCst);
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_paste_last_visible(&self, visible: bool) -> Result<()> {
        if PASTE_LAST_VISIBLE.swap(visible, Ordering::SeqCst) == visible {
            return Ok(());
        }
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_dictation_presets(
        &self,
        presets: Option<crate::TrayDictationPresets>,
    ) -> Result<()> {
        if !crate::menu_items::tray_dictation_presets::set(presets) {
            return Ok(());
        }
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_recent_dictations(&self, recent: Option<crate::TrayRecentDictations>) -> Result<()> {
        if !crate::menu_items::tray_recent_dictations::set(recent) {
            return Ok(());
        }
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_recent_captures(&self, recent: Option<crate::TrayRecentCaptures>) -> Result<()> {
        if !crate::menu_items::tray_recent_captures::set(recent) {
            return Ok(());
        }
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_privacy_mode(&self, on: bool) -> Result<()> {
        if !crate::menu_items::tray_privacy_mode::set(on) {
            return Ok(());
        }
        Self::refresh_menu_bar_title(self.manager.app_handle())?;
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_wake_word(&self, on: bool) -> Result<()> {
        if !crate::menu_items::tray_wake_word::set(on) {
            return Ok(());
        }
        Self::refresh_menu_bar_title(self.manager.app_handle())?;
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_screen_history(&self, shown: crate::TrayScreenHistory) -> Result<()> {
        if !crate::menu_items::tray_screen_history::set(shown) {
            return Ok(());
        }
        Self::refresh_menu_bar_title(self.manager.app_handle())?;
        Self::rebuild_menu(self.manager.app_handle())
    }

    pub fn set_capture_visible(&self, visible: bool) -> Result<()> {
        if CAPTURE_VISIBLE.swap(visible, Ordering::SeqCst) == visible {
            return Ok(());
        }
        Self::rebuild_menu(self.manager.app_handle())
    }
}

/// Redraws the icon in its current state, after the panel's colours changed.
#[cfg(target_os = "linux")]
pub(crate) fn refresh_tray_icon(app: &AppHandle<tauri::Wry>) -> Result<()> {
    Tray::<tauri::Wry, AppHandle<tauri::Wry>>::refresh_icon(app)
}

// Tauri's TrayIcon is Send, but cloning/dropping it touches tray-icon's Rc.
// Dispatch before looking up the handle, not just before calling its setters.
fn on_main_thread(
    app: &AppHandle<tauri::Wry>,
    action: impl FnOnce(&AppHandle<tauri::Wry>) -> Result<()> + Send + 'static,
) -> Result<()> {
    let handle = app.clone();
    dispatch_and_wait(move || action(&handle), |task| app.run_on_main_thread(task))
}

fn dispatch_and_wait(
    action: impl FnOnce() -> Result<()> + Send + 'static,
    dispatch: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<()>,
) -> Result<()> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    dispatch(Box::new(move || {
        let _ = tx.send(action());
    }))?;
    rx.recv()
        .map_err(|_| tauri::Error::FailedToReceiveMessage)?
}

pub trait TrayPluginExt<R: tauri::Runtime> {
    fn tray(&self) -> Tray<'_, R, Self>
    where
        Self: tauri::Manager<R> + Sized;
}

impl<R: tauri::Runtime, T: tauri::Manager<R>> TrayPluginExt<R> for T {
    fn tray(&self) -> Tray<'_, R, Self>
    where
        Self: Sized,
    {
        Tray {
            manager: self,
            _runtime: std::marker::PhantomData,
        }
    }
}

#[cfg(test)]
mod reachable_tests {
    use super::icon_reachable;

    /// An unknown answer counted as a tray icon, so a slow bus on GNOME
    /// still hid the window into nothing.
    #[test]
    fn only_an_icon_the_desktop_shows_lets_closing_hide_the_window() {
        assert!(icon_reachable(true, true, Some(true)));
        for (wanted, created, shows) in [
            (true, true, None),
            (true, true, Some(false)),
            (false, true, Some(true)),
            (true, false, Some(true)),
        ] {
            assert!(!icon_reachable(wanted, created, shows));
        }
    }
}

#[cfg(test)]
mod thread_tests {
    use super::dispatch_and_wait;
    use std::{cell::RefCell, rc::Rc, sync::mpsc, thread};

    #[test]
    fn background_updates_create_use_and_drop_handles_on_the_dispatch_thread() {
        struct Handle(mpsc::Sender<thread::ThreadId>);
        impl Drop for Handle {
            fn drop(&mut self) {
                self.0.send(thread::current().id()).unwrap();
            }
        }
        let main_thread = thread::current().id();
        let (tasks, queued) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let (dropped, drops) = mpsc::channel();
        let worker = thread::spawn(move || {
            dispatch_and_wait(
                move || {
                    assert_eq!(thread::current().id(), main_thread);
                    let handle = Rc::new(RefCell::new(Handle(dropped)));
                    let clone = handle.clone();
                    let _borrow = clone.borrow_mut();
                    Ok(())
                },
                |task| {
                    tasks.send(task).unwrap();
                    Ok(())
                },
            )
        });
        queued.recv().unwrap()();
        worker.join().unwrap().unwrap();
        assert_eq!(drops.recv().unwrap(), main_thread);
    }

    #[test]
    fn inline_dispatch_and_failures_do_not_block_or_hide_errors() {
        let error = dispatch_and_wait(
            || Err(tauri::Error::FailedToReceiveMessage),
            |task| {
                task();
                Ok(())
            },
        )
        .unwrap_err();
        assert!(matches!(error, tauri::Error::FailedToReceiveMessage));
        let error = dispatch_and_wait(
            || panic!("must not run after dispatch failure"),
            |_| Err(tauri::Error::FailedToReceiveMessage),
        )
        .unwrap_err();
        assert!(matches!(error, tauri::Error::FailedToReceiveMessage));
    }
}
