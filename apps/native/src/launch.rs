use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anlg_audio_actual::ActualAudio;
use anlg_recording_environment::{AudioBehavior, Config};
use anyhow::{Context as _, bail};
use gpui::{
    App, AppContext as _, Bounds, Menu, MenuItem, QuitMode, TitlebarOptions, WindowBounds,
    WindowHandle, WindowOptions, point, px, size,
};

use crate::{
    agents, annotate, assistant,
    audio::OutputOf,
    automations, calls, capture,
    chime::Speaker,
    dictation::{self, GlobalKeys, ThisComputer, hud},
    dock, finished, hooks,
    hotkeys::{Hotkeys, RecordableKeys},
    i18n::tr,
    importer,
    lock::Locks,
    main_window, meaning, meeting_shortcut, models, notices,
    permissions::{self, ThisSystem},
    preferences, providers,
    recorder::{self, HoldsComputer},
    retention, sharing, startup,
    store::Store,
    summarizer, transcriber,
    tray::{self, Closing},
    ui::{assets::Assets, theme::load_fonts},
    views::{
        OpenSettings, Quit, Shell, bind_keys,
        onboarding::{self, Music},
        settings,
    },
    voiceprints,
};

/// Its own folder: until this app has everything the current one has, they must
/// not write to the same data.
pub const APP_ID: &str = "com.arturgrr.librelog.native";

/// The data folders of the current app, one for each channel.
pub const CURRENT_APPS: &[&str] = &[
    "com.arturgrr.librelog",
    "com.arturgrr.librelog.staging",
    "com.arturgrr.librelog.dev",
    "com.arturgrr.librelog.desktop",
];

pub fn run(args: impl Iterator<Item = OsString>) -> anyhow::Result<()> {
    let data = dirs::data_dir().context("this system has no data folder")?;
    let profile = profile(args, &data)?;
    std::fs::create_dir_all(&profile).with_context(|| format!("create {}", profile.display()))?;
    let store = Store::open(&profile)?;
    let app = gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| main_window::show(|_, _, _| {}, cx));
    app.run(move |cx| {
        if let Err(error) = start(store, cx) {
            tracing::error!(%error, "could not open the window");
            cx.quit();
        }
    });
    Ok(())
}

/// The folder to open: this app's own, or the copy named by `--profile`.
fn profile(mut args: impl Iterator<Item = OsString>, data: &Path) -> anyhow::Result<PathBuf> {
    let Some(option) = args.next() else {
        return Ok(data.join(APP_ID));
    };
    if option != "--profile" {
        bail!("unknown option {}", option.display());
    }
    let folder = PathBuf::from(args.next().context("--profile needs a folder")?);
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let chosen = real(&folder);
    if CURRENT_APPS
        .iter()
        .any(|id| chosen.starts_with(real(&data.join(id))))
    {
        bail!("that is the data of the Librelog in use: copy the folder and open the copy");
    }
    Ok(folder)
}

/// Applies the language, the fonts and the saved appearance.
pub fn prepare(store: Store, cx: &mut App) -> anyhow::Result<()> {
    load_fonts(cx)?;
    bind_keys(cx);
    cx.set_global(store);
    preferences::install(cx)?;
    preferences::follow_the_look(cx);
    cx.set_global(Locks::of_the_computer());
    cx.set_global(OutputOf::the_computer());
    cx.set_global(HoldsComputer(Arc::new(|pause_media| {
        // A browser can be the call itself.
        let behavior = if pause_media {
            AudioBehavior::PauseMedia { browsers: false }
        } else {
            AudioBehavior::Nothing
        };
        let config = Config {
            behavior,
            prevent_sleep: true,
            speakers_only: false,
        };
        let session = anlg_recording_environment::begin(config, Duration::ZERO);
        Box::new(|| session.end())
    })));
    let keys = transcriber::keys_of_the_computer();
    models::install(models::this_computer, cx)?;
    recorder::install(Arc::new(ActualAudio), keys.clone(), cx)?;
    transcriber::install(keys.clone(), cx)?;
    summarizer::install(keys.clone(), cx)?;
    assistant::install(keys.clone(), cx)?;
    automations::install(cx);
    hooks::install(cx);
    voiceprints::install(Arc::new(voiceprints::Keychain), cx);
    importer::install(cx);
    models::follow_meetings(keys, cx);
    meaning::install(meaning::Engine::of_the_computer(), cx);
    providers::install(Arc::new(providers::Keychain), cx);
    Ok(())
}

fn start(store: Store, cx: &mut App) -> anyhow::Result<()> {
    prepare(store, cx)?;
    preferences::take_the_languages(cx);
    hud::install(cx);
    let hotkeys = Hotkeys::new(cx);
    dictation::install(
        Arc::new(ActualAudio),
        transcriber::keys_of_the_computer(),
        Arc::new(ThisComputer),
        |runtime, messages| GlobalKeys::new(&hotkeys, runtime, messages),
        cx,
    )?;
    cx.set_global(RecordableKeys(hotkeys.clone()));
    annotate::install(
        transcriber::keys_of_the_computer(),
        annotate::computer(&hotkeys, cx),
        cx,
    )?;
    agents::install(
        transcriber::keys_of_the_computer(),
        Arc::new(agents::ThisComputer),
        cx,
    )?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    capture::install(capture::computer(&hotkeys, cx), cx)?;
    cx.set_global(settings::ThisComputer(Arc::new(settings::Desktop(
        Arc::new(ActualAudio),
    ))));
    cx.set_global(Speaker::of_the_computer());
    meeting_shortcut::install(&hotkeys, cx);
    notices::install(Box::new(notices::Corner::default()), cx);
    calls::install(Arc::new(calls::ThisComputer::default()), cx)?;
    finished::install(cx);
    retention::install(cx);
    sharing::install(cx);
    permissions::install(Arc::new(ThisSystem(Arc::new(ActualAudio))), cx);
    permissions::translate_help();
    cx.set_global(Music::on_the_computer());
    startup::refresh();
    let mut menu = Menu::new("Librelog");
    menu.items
        .push(MenuItem::action(tr("Settings"), OpenSettings));
    menu.items.push(MenuItem::action(tr("Quit Librelog"), Quit));
    cx.set_menus(vec![menu]);
    main_window::install(open_window, cx);
    // Before the tray, for the menu bar brings the window back.
    let settings = preferences::preferences(cx).read(cx).settings();
    let start_hidden = settings.is_on("start_in_tray")
        && settings.is_on("show_tray_icon")
        && !onboarding::is_needed(cx);
    tray::install(tray::of_the_computer, cx);
    #[cfg(target_os = "linux")]
    tray::follow_the_desktop(cx);
    if !start_hidden {
        main_window::open(cx)?;
        cx.activate(true);
    }
    dock::follow(cx);
    // The indicator of dictation is a window too, and does not keep the app open.
    cx.on_window_closed(|cx, _| {
        if main_window::was_closed(cx) {
            if tray::closing(cx) == Closing::Ends {
                cx.quit();
            }
            dock::follow(cx);
        }
    })
    .detach();
    Ok(())
}

fn open_window(cx: &mut App) -> anyhow::Result<WindowHandle<Shell>> {
    let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(720.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Librelog".into()),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(12.), px(16.))),
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let left = main_window::take_place(cx);
    let set_up = onboarding::is_needed(cx);
    cx.open_window(options, |window, cx| {
        sharing::follow(window, cx);
        cx.new(|cx| {
            let mut shell = Shell::new(window, cx);
            if set_up {
                shell.set_up(false, window, cx);
            } else if let Some(left) = left {
                shell.come_back(left, window, cx);
            }
            shell.tell_what_is_new(cx);
            shell
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(args: &[&str], data: &Path) -> anyhow::Result<PathBuf> {
        profile(args.iter().map(OsString::from), data)
    }

    #[test]
    fn opens_its_own_folder_or_a_copy_but_never_the_data_in_use() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path();
        let current = data.join("com.arturgrr.librelog");
        std::fs::create_dir_all(current.join("inner")).unwrap();
        std::fs::create_dir(data.join("copy")).unwrap();

        assert_eq!(open(&[], data).unwrap(), data.join(APP_ID));
        let copy = data.join("copy");
        assert_eq!(
            open(&["--profile", copy.to_str().unwrap()], data).unwrap(),
            copy
        );
        for used in [
            current.clone(),
            current.join("inner"),
            data.join("copy/../com.arturgrr.librelog"),
        ] {
            assert!(open(&["--profile", used.to_str().unwrap()], data).is_err());
        }
        assert!(open(&["--profile"], data).is_err());
        assert!(open(&["--other"], data).is_err());
    }
}
