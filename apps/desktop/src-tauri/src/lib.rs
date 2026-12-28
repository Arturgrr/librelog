mod agent_skills;
mod agents;
mod appearance;
#[cfg(target_os = "linux")]
mod autostart;
mod commands;
mod db;
mod embedded_cli;
mod ext;
mod portable_copy;
mod search_index;
mod shortcuts_app;
mod startup;
mod store;
mod supervisor;
mod webview_state;

use db::open_desktop_db;
use ext::*;
use store::*;

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{Emitter, Manager};
use tauri_plugin_dictation::DictationPluginExt;
use tauri_plugin_permissions::{Permission, PermissionsPluginExt};
use tauri_plugin_windows::AppWindow;

#[cfg(any(feature = "dev", feature = "devtools"))]
const STAGING_BUNDLE_ID: &str = "com.arturgrr.librelog.staging";

const APP_EXIT_REQUESTED_EVENT: &str = "app-exit-requested";
static EXIT_FLUSH_COMPLETE: AtomicBool = AtomicBool::new(false);
static EXIT_FLUSH_REQUESTED: AtomicBool = AtomicBool::new(false);
const EXIT_FLUSH_FALLBACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// A confirmed quit only waits for local edits; the frontend gives them 2 s.
const QUICK_EXIT_FLUSH_FALLBACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
const EXIT_HARD_FALLBACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

fn mark_exit_flush_complete() {
    EXIT_FLUSH_COMPLETE.store(true, Ordering::SeqCst);
}

fn start_exit_hard_fallback() {
    std::thread::spawn(|| {
        std::thread::sleep(EXIT_HARD_FALLBACK_TIMEOUT);
        // A recording's encoder must not outlive the app.
        #[cfg(not(feature = "app-store"))]
        tauri_plugin_capture::stop_pipelines(std::time::Duration::from_secs(1));
        std::process::exit(0);
    });
}

/// A confirmed quit still saves first; confirming again while that save runs exits at once.
fn should_allow_immediate_exit() -> bool {
    EXIT_FLUSH_COMPLETE.load(Ordering::SeqCst)
        || (anlg_intercept::should_force_quit() && EXIT_FLUSH_REQUESTED.load(Ordering::SeqCst))
}

#[derive(Clone, serde::Serialize)]
struct AppExitRequest {
    quick: bool,
}

fn create_audio_provider(_bundle_id: &str) -> std::sync::Arc<dyn anlg_audio_actual::AudioProvider> {
    #[cfg(any(feature = "dev", feature = "devtools"))]
    {
        let bundle_id = _bundle_id;
        let selection: u32 = std::env::var("MOCK_AUDIO")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        let mock_audio_allowed = cfg!(feature = "dev") || bundle_id == STAGING_BUNDLE_ID;

        if mock_audio_allowed && selection > 0 {
            return std::sync::Arc::new(anlg_audio_mock::MockAudio::new(selection));
        }
    }
    std::sync::Arc::new(anlg_audio_actual::ActualAudio)
}

pub fn main() {
    portable_copy::prepare();
    startup::apply_linux_webkit_workarounds();
    startup::apply_linux_display_backend();

    // Keep a process-wide Tokio runtime for Tauri plugins, but leave it before
    // Builder::build(). tauri-plugin-single-instance's Linux setup uses zbus's
    // blocking Connection::build, which starts a nested runtime and panics if
    // this thread is already inside #[tokio::main].
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    tauri::async_runtime::set(runtime.handle().clone());

    let context = tauri::generate_context!();
    let identifier = context.config().identifier.clone();

    #[cfg(target_os = "linux")]
    {
        let product_name = context.config().product_name.clone().unwrap_or_default();
        // GTK names every window after the program: the Wayland app id, and
        // X11's WM_CLASS. Named after the identifier, they match the desktop
        // entry the desktop knows Librelog by (`<identifier>.desktop`, whose
        // StartupWMClass is the identifier too), so KDE's task manager and
        // window rules never pick the hidden product-named entry instead.
        gdk::glib::set_prgname(Some(identifier.as_str()));
        gdk::glib::set_application_name(&product_name);
        if let Some(message) = anlg_desktop_portal::prepare_app_id(&identifier, &product_name) {
            eprintln!("{message}");
        }
        // Registers before the first portal request, which waits for it.
        runtime.spawn(async {
            if let Err(error) = anlg_desktop_portal::connection().await {
                tracing::warn!(%error, "the desktop portals are unreachable");
            }
        });
    }

    // The single-instance plugin only starts with the builder, which is too
    // late to keep a second launch from racing an in-flight startup migration.
    let launch_lock = match startup::acquire_launch_lock(&identifier) {
        startup::LaunchLockState::Acquired(lock) => Some(lock),
        startup::LaunchLockState::HeldByAnotherProcess => {
            startup::exit_for_already_running_instance()
        }
        startup::LaunchLockState::Unavailable(reason) => {
            eprintln!("starting without the launch lock: {reason}");
            None
        }
    };
    // Held until run() returns so Nightly and stable never share the open
    // database at the same time.
    let _channel_lock = match startup::acquire_channel_lock(&identifier) {
        startup::ChannelLockState::Acquired(lock) => lock,
        startup::ChannelLockState::PeerRunning { peer } => {
            startup::exit_for_running_peer_channel(&identifier, peer)
        }
        startup::ChannelLockState::Unavailable(reason) => {
            eprintln!("starting without the channel lock: {reason}");
            None
        }
    };

    let (root_supervisor_ctx, root_supervisor_handle, db) = runtime.block_on(async {
        let (root_supervisor_ctx, root_supervisor_handle) =
            match supervisor::spawn_root_supervisor().await {
                Some((ctx, handle)) => (Some(ctx), Some(handle)),
                None => (None, None),
            };

        let startup_indicator = startup::SlowStartupIndicator::show_after_delay();
        startup::consolidate_custom_storage(&identifier);
        let db = match open_desktop_db(&identifier).await {
            Ok(db) => db,
            Err(error) => {
                startup_indicator.dismiss();
                exit_after_startup_failure(&identifier, &error)
            }
        };
        portable_copy::follow_the_drive(db.pool()).await;
        startup_indicator.dismiss();
        (root_supervisor_ctx, root_supervisor_handle, db)
    });

    let audio: std::sync::Arc<dyn anlg_audio_actual::AudioProvider> =
        create_audio_provider(&context.config().identifier);

    let mut builder = tauri_plugin_windows::extend_builder(tauri::Builder::default())
        .manage(audio)
        .manage(db.clone());

    #[cfg(target_os = "macos")]
    {
        builder = builder.on_web_content_process_terminate(|webview| {
            tauri_plugin_db::close_webview_subscriptions(webview.app_handle(), webview.label());
            AppWindow::recover_terminated_webview(webview);
        });
    }

    // https://v2.tauri.app/plugin/deep-linking/#desktop
    // should always be the first plugin
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Err(error) = AppWindow::Main.show(app) {
                tracing::warn!(%error, "failed to show main window for a second launch");
            }
        }));
    }

    builder = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_opener2::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_tracing::init());

    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_agent::init());
    }

    builder = builder.plugin(tauri_plugin_db::init(db.clone()));
    // Beside the database, where the CLI finds the model too.
    if let Some(dir) = db::desktop_db_dir(&identifier) {
        builder = builder.plugin(tauri_plugin_semantic_search::init(
            db.clone(),
            dir.join("models"),
        ));
    }

    builder = builder
        .plugin(tauri_plugin_contacts::init())
        .plugin(tauri_plugin_todo::init());

    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_hooks::init());
    }

    builder = builder
        .plugin(tauri_plugin_icon::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_sidecar2::init())
        .plugin(tauri_plugin_permissions::init());

    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }

    builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_deeplink2::init())
        .plugin(tauri_plugin_fs_sync::init())
        .plugin(tauri_plugin_fs2::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_export::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_local_api::init())
        .plugin(tauri_plugin_local_auth::init())
        .plugin(tauri_plugin_misc::init(env!("VERGEN_GIT_SHA")))
        .plugin(tauri_plugin_template::init())
        .plugin(tauri_plugin_session::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_detect::init())
        .plugin(tauri_plugin_dock::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_notify::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_store2::init());

    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_updater2::init());
    }

    builder = builder
        .plugin(tauri_plugin_tray::init(!cfg!(feature = "app-store")))
        .plugin(tauri_plugin_settings::init())
        // Asks the settings where the recordings are.
        .plugin(tauri_plugin_library::init(db.clone(), {
            let identifier = identifier.clone();
            move |app| db::library_options(app, &identifier)
        }))
        .plugin(tauri_plugin_sfx::init())
        .plugin(tauri_plugin_shortcut::init())
        .plugin(tauri_plugin_dictation::init())
        .plugin(tauri_plugin_windows::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_windows::persisted_window_state_flags())
                .with_denylist(&[
                    "composer",
                    "dictation-overlay",
                    "capture-cards",
                    "capture-area",
                ])
                .build(),
        )
        .plugin(tauri_plugin_transcription::init())
        .plugin(tauri_plugin_tantivy::init())
        .plugin(tauri_plugin_apple_foundation::init())
        .plugin(tauri_plugin_local_stt::init(
            tauri_plugin_local_stt::InitOptions {
                parent_supervisor: root_supervisor_ctx
                    .as_ref()
                    .map(|ctx| ctx.supervisor.get_cell()),
            },
        ));

    // Annotate posts keystrokes to paste and is experimental: left out of the
    // sandboxed App Store build.
    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_annotate::init(
            db::desktop_db_dir(&identifier).map(|dir| dir.join("annotations")),
        ));
    }

    // Capture shares Annotate's native layer and is gated the same way.
    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_capture::init(
            db::desktop_db_dir(&identifier).map(|dir| dir.join("captures")),
        ));
    }

    // The replay and the screen memory read other apps' windows.
    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_screen_history::init(db::desktop_db_dir(
            &identifier,
        )));
    }

    // The App Store sandbox cannot run a listening child process.
    #[cfg(not(feature = "app-store"))]
    {
        builder = builder.plugin(tauri_plugin_local_llm::init(
            tauri_plugin_local_llm::InitOptions {
                capture_active: Some(|app| {
                    Box::pin(async move {
                        use tauri_plugin_transcription::ListenerPluginExt;
                        // Finalizing still runs the after-meeting speech pass.
                        !matches!(
                            app.listener().get_capture_state().await,
                            tauri_plugin_transcription::CaptureState::Inactive
                        )
                    })
                }),
            },
        ));
    }

    #[cfg(target_os = "linux")]
    {
        builder = builder.plugin(autostart::init(
            identifier.clone(),
            context.config().product_name.clone().unwrap_or_default(),
        ));
    }

    #[cfg(all(not(feature = "app-store"), not(target_os = "linux")))]
    if !anlg_portable::is_portable() {
        builder = builder.plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--background"]),
        ));
    }

    #[cfg(any(debug_assertions, feature = "devtools"))]
    {
        builder = builder.plugin(tauri_plugin_relay::init());
    }

    #[cfg(all(not(debug_assertions), not(feature = "devtools")))]
    {
        let plugin = tauri_plugin_prevent_default::init();
        builder = builder.plugin(plugin);
    }

    #[cfg(target_os = "macos")]
    {
        builder = builder.menu(tauri_plugin_tray::build_app_menu);
    }

    let specta_builder = make_specta_builder::<tauri::Wry>();

    let root_supervisor_ctx_for_run = root_supervisor_ctx.clone();

    let app_result = builder
        .invoke_handler(specta_builder.invoke_handler())
        .on_window_event(tauri_plugin_windows::on_window_event)
        .setup(move |app| {
            let app_handle = app.handle().clone();
            tauri_plugin_shortcut::initialize_global_shortcuts(&app_handle);
            app.manage(wake_recognizer(app_handle.clone()));
            shortcuts_app::install();

            specta_builder.mount_events(&app_handle);

            {
                use tauri_specta::Event;
                let stop_handle = app_handle.clone();
                tauri_plugin_windows::FloatingBarStop::listen(&app_handle, move |_| {
                    let Some(session_id) = tauri_plugin_windows::floating_bar_session_id() else {
                        return;
                    };
                    let app = stop_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        // Give the main webview the first chance to stop so its
                        // post-stop work runs; this only stops if it didn't.
                        tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
                        if tauri_plugin_transcription::stop_capture_for_session(&app, &session_id)
                            .await
                            && tauri_plugin_windows::floating_bar_session_id().as_deref()
                                == Some(session_id.as_str())
                            && let Err(error) = tauri_plugin_windows::hide_floating_bar()
                        {
                            tracing::warn!(%error, "failed to hide floating bar after native stop");
                        }
                    });
                });
            }

            // A portable copy leaves nothing in the registry of the computers it visits.
            #[cfg(any(windows, target_os = "linux"))]
            if !anlg_portable::is_portable() {
                // https://v2.tauri.app/ko/plugin/deep-linking/#desktop-1
                // Registration shells out to update-desktop-database/xdg-mime on Linux,
                // which are missing on NixOS; failing setup here panics the app.
                use tauri_plugin_deep_link::DeepLinkExt;
                if let Err(error) = app.deep_link().register_all() {
                    tracing::warn!(%error, "failed to register deep link handlers");
                }
            }

            {
                use tauri_plugin_tray::TrayPluginExt;
                use tauri_plugin_windows::WindowsPluginExt;

                let appearance_settings =
                    appearance::load_app_appearance_settings::<tauri::Wry, _>(&app_handle);

                if let Err(error) = app_handle
                    .windows()
                    .set_show_app_in_dock(appearance_settings.show_app_in_dock)
                {
                    tracing::warn!(%error, "failed to apply dock visibility during startup");
                }

                app_handle
                    .windows()
                    .set_hidden_from_capture(appearance_settings.hide_windows_from_screen_share);

                if appearance_settings.show_tray_icon {
                    if let Err(error) = app_handle.tray().create_tray_menu() {
                        tracing::warn!(%error, "failed to create tray menu during startup");
                    }
                }
            }

            {
                use tauri_plugin_tray::AnlgMenuItem;
                app_handle.on_menu_event(|app, event| {
                    if let Ok(item) = AnlgMenuItem::try_from(event.id().clone()) {
                        item.handle(app);
                    } else {
                        tauri_plugin_tray::handle_dictation_preset_menu_event(app, event.id());
                    }
                });
            }

            #[cfg(not(feature = "app-store"))]
            {
                use tauri_plugin_settings::SettingsPluginExt;
                if let Ok(base) = app_handle.settings().vault_base()
                    && let Err(e) = agents::write_agents_file(base.as_std_path())
                {
                    tracing::error!("failed to write AGENTS.md: {}", e);
                }
            }

            if let (Some(ctx), Some(handle)) = (&root_supervisor_ctx, root_supervisor_handle) {
                supervisor::monitor_supervisor(handle, ctx.is_exiting.clone(), app_handle.clone());
            }

            search_index::spawn(app_handle.clone(), db.clone());

            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(feature = "app-store")
            ))]
            if let Some(cli) = embedded_cli::binary(&app_handle) {
                app_handle.manage(tauri_plugin_local_api::LibrelogCli(cli));
            }

            #[cfg(not(feature = "app-store"))]
            embedded_cli::spawn_auto_install(app_handle);

            Ok(())
        })
        .build(context);

    let app = match app_result {
        Ok(app) => app,
        Err(error) => exit_after_startup_failure(&identifier, &error),
    };

    // The single-instance plugin took over when the builder finished.
    drop(launch_lock);

    match get_onboarding_flag() {
        None => {}
        Some(false) => {
            if let Err(error) = app.set_onboarding_needed(false) {
                tracing::warn!(%error, "failed to persist onboarding state during startup");
            }
        }
        Some(true) => {
            use tauri_plugin_settings::SettingsPluginExt;
            use tauri_plugin_store2::Store2PluginExt;

            let _ = app.settings().reset();
            let _ = app.store2().reset();
            let _ = app.set_onboarding_needed(true);

            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let permissions = app_handle.permissions();
                let _ = permissions.reset(Permission::Microphone).await;
                let _ = permissions.reset(Permission::SystemAudio).await;
                let _ = permissions.reset(Permission::ScreenRecording).await;
                let _ = permissions.reset(Permission::Accessibility).await;
                let _ = permissions.reset(Permission::Reminders).await;
            });
        }
    }

    let appearance = appearance::load_app_appearance_settings::<tauri::Wry, _>(app.handle());
    // Without a tray icon there would be no way back to a hidden window, and onboarding
    // needs the window.
    let start_hidden = appearance.start_in_tray
        && appearance.show_tray_icon
        && !app.get_onboarding_needed().unwrap_or(true);
    let main_window = if start_hidden {
        AppWindow::Main.create_hidden(app.handle())
    } else {
        AppWindow::Main.show(app.handle())
    };
    if let Err(error) = main_window {
        exit_after_startup_failure(&identifier, &error);
    }

    #[cfg(target_os = "macos")]
    anlg_intercept::setup_force_quit_handler();

    #[allow(unused_variables)]
    app.run(move |app, event| match event {
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => {
            if let Err(error) = AppWindow::Main.show(app) {
                tracing::error!(%error, "failed to reopen main window");
            }
        }
        tauri::RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() && tauri_plugin_windows::main_window_rebuilding() {
                api.prevent_exit();
                return;
            }
            if let Some(ref ctx) = root_supervisor_ctx_for_run {
                ctx.mark_exiting();
            }

            if should_allow_immediate_exit() {
                return;
            }

            api.prevent_exit();
            // Quit Completely, a second ⌘Q and ⌘⇧Q only save local edits, so they stay prompt.
            let quick = anlg_intercept::should_force_quit();
            let first_request = !EXIT_FLUSH_REQUESTED.swap(true, Ordering::SeqCst);
            if first_request {
                start_exit_hard_fallback();
                // Discards an annotation or capture in progress while the frontend flushes.
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::join!(
                        tauri_plugin_annotate::shutdown(&app_handle),
                        tauri_plugin_capture::shutdown(&app_handle),
                        tauri_plugin_screen_history::shutdown(&app_handle),
                    );
                });
            }
            if app
                .emit_to("main", APP_EXIT_REQUESTED_EVENT, AppExitRequest { quick })
                .is_err()
            {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::join!(
                        tauri_plugin_annotate::shutdown(&app_handle),
                        tauri_plugin_capture::shutdown(&app_handle),
                        tauri_plugin_screen_history::shutdown(&app_handle),
                    );
                    mark_exit_flush_complete();
                    app_handle.exit(0);
                });
            } else if first_request {
                let app_handle = app.clone();
                let timeout = if quick {
                    QUICK_EXIT_FLUSH_FALLBACK_TIMEOUT
                } else {
                    EXIT_FLUSH_FALLBACK_TIMEOUT
                };
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(timeout).await;
                    if !EXIT_FLUSH_COMPLETE.swap(true, Ordering::SeqCst) {
                        tracing::warn!(
                            "forcing app exit after frontend flush acknowledgement timed out"
                        );
                        app_handle.exit(0);
                    }
                });
            }
        }
        tauri::RunEvent::Exit => {
            if let Some(ref ctx) = root_supervisor_ctx_for_run {
                ctx.mark_exiting();
                ctx.stop();
            }

            app.dictation()
                .shutdown_environment(std::time::Duration::from_secs(2));
            // Normally finished by the capture shutdown already; any pipeline
            // left is asked to finalize its file, then killed.
            #[cfg(not(feature = "app-store"))]
            tauri_plugin_capture::stop_pipelines(std::time::Duration::from_secs(3));

            anlg_host::kill_processes_by_matcher(anlg_host::ProcessMatcher::Sidecar);
        }
        _ => {}
    });
    drop(runtime);
}

fn startup_failure_message(error: &impl std::fmt::Display) -> String {
    format!("Librelog failed to start: {error}")
}

fn exit_after_startup_failure(identifier: &str, error: &impl std::fmt::Display) -> ! {
    let message = tauri_plugin_tracing::redaction::redact_text(&startup_failure_message(error));
    eprintln!("{message}");
    tracing::error!(error.type = "desktop_startup_failed", "desktop startup failed");
    append_startup_failure_to_log(identifier, &message);

    #[cfg(target_os = "macos")]
    {
        // Startup can fail before the database is reachable, so the alert text
        // is fixed per failure class instead of embedding the error.
        let alert = if db::is_transient_lock_error(error) {
            "display alert \"Librelog is not ready yet\" message \"Another Librelog process is still using your data, possibly finishing an update. Your existing data was left unchanged. Please wait a moment and open Librelog again.\" as critical buttons {\"OK\"} default button \"OK\""
        } else if db::is_newer_schema_error(error) {
            "display alert \"Librelog needs an update\" message \"Your data was updated by a newer version of Librelog, such as Librelog Nightly, and this version cannot open it yet. Your existing data was left unchanged. Install the latest version of Librelog, or keep using the newer app until this version catches up.\" as critical buttons {\"OK\"} default button \"OK\""
        } else {
            "display alert \"Librelog could not start\" message \"Your existing data was left unchanged. Please restart the app. If the problem continues, contact support.\" as critical buttons {\"OK\"} default button \"OK\""
        };
        let _ = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", alert])
            .spawn();
    }

    std::process::exit(1);
}

// Startup failures happen before the tracing plugin exists, so append directly
// to the same log file support already asks users for.
fn append_startup_failure_to_log(identifier: &str, message: &str) {
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;

        let Some(home) = dirs::home_dir() else {
            return;
        };
        let dir = home.join("Library/Logs").join(identifier);
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("app.log"))
        else {
            return;
        };
        let timestamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ");
        let _ = writeln!(file, "{timestamp} ERROR anarlog::startup: {message}");
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (identifier, message);
    }
}

fn get_onboarding_flag() -> Option<bool> {
    let parse_value = |v: &str| -> Option<bool> {
        match v {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => {
                if let Ok(timestamp) = v.parse::<u64>() {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?
                        .as_millis() as u64;
                    let elapsed = now.saturating_sub(timestamp * 1000);
                    if elapsed < 2500 { Some(true) } else { None }
                } else {
                    None
                }
            }
        }
    };

    pico_args::Arguments::from_env()
        .opt_value_from_str::<_, String>("--onboarding")
        .ok()
        .flatten()
        .and_then(|v| parse_value(&v))
        .or_else(|| {
            std::env::var("ONBOARDING")
                .ok()
                .and_then(|v| parse_value(&v))
        })
}

/// The wake word listens with a small model of the local speech engine.
fn wake_recognizer(app: tauri::AppHandle) -> tauri_plugin_dictation::WakeRecognizer {
    tauri_plugin_dictation::WakeRecognizer(Box::new(move |model, languages| {
        let app = app.clone();
        Box::pin(async move {
            use tauri_plugin_local_stt::LocalSttPluginExt;
            app.local_stt()
                .load_listener(&model, languages)
                .await
                .map(|recognize| Box::new(recognize) as tauri_plugin_dictation::Recognize)
                .map_err(|error| error.to_string())
        })
    }))
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .commands(tauri_specta::collect_commands![
            commands::get_onboarding_needed::<tauri::Wry>,
            commands::set_onboarding_needed::<tauri::Wry>,
            commands::get_dismissed_toasts::<tauri::Wry>,
            commands::set_dismissed_toasts::<tauri::Wry>,
            commands::get_env::<tauri::Wry>,
            commands::show_devtool::<tauri::Wry>,
            commands::is_app_store_build,
            portable_copy::portable_copy,
            commands::managed_features,
            commands::complete_app_exit::<tauri::Wry>,
            commands::get_tinybase_values::<tauri::Wry>,
            commands::get_pinned_tabs::<tauri::Wry>,
            commands::set_pinned_tabs::<tauri::Wry>,
            commands::get_recently_opened_sessions::<tauri::Wry>,
            commands::set_recently_opened_sessions::<tauri::Wry>,
            webview_state::load_webview_state::<tauri::Wry>,
            webview_state::save_webview_state::<tauri::Wry>,
            commands::check_embedded_cli::<tauri::Wry>,
            commands::install_embedded_cli::<tauri::Wry>,
            commands::list_skill_agents,
            commands::install_agent_skill,
            shortcuts_app::listen_for_shortcuts_actions,
            shortcuts_app::answer_shortcuts_action,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn complete_quit_saves_edits_first_unless_confirmed_again() {
        assert!(!should_allow_immediate_exit());
        anlg_intercept::set_force_quit();
        assert!(!should_allow_immediate_exit());
        EXIT_FLUSH_REQUESTED.store(true, Ordering::SeqCst);
        assert!(should_allow_immediate_exit());
    }

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "../src/types/tauri.gen.ts";

        make_specta_builder::<tauri::Wry>()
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
