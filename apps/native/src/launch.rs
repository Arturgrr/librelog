use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anlg_audio_actual::ActualAudio;
use anlg_recording_environment::{AudioBehavior, Config};
use anyhow::{Context as _, bail};
use futures::StreamExt as _;
use gpui::{
    App, AppContext as _, Bounds, Global, QuitMode, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};

use crate::{
    agents, annotate, assistant,
    audio::OutputOf,
    automations,
    bridge::{self, Current, CurrentLibrary, Guard, Problem},
    calls, capture, chapters,
    chime::Speaker,
    coding_agent,
    dictation::{self, GlobalKeys, ThisComputer, hud},
    dock, finished, float, hooks,
    hotkeys::{Hotkeys, RecordableKeys},
    identity::{self, APP_ID, NAME},
    importer,
    instance::{self, Instance},
    links,
    lock::Locks,
    main_window, meaning, meeting_shortcut, menus, models, notices,
    permissions::{self, ThisSystem},
    preferences, providers,
    recorder::{self, HoldsComputer},
    retention, screen_history, sharing, startup,
    store::Store,
    subscriptions, summarizer, talk, transcriber,
    tray::{self, Closing},
    ui::{assets::Assets, theme::load_fonts},
    updates::{self, Source},
    view_state,
    views::{
        self, Shell, bind_keys, cannot_open,
        onboarding::{self, Music},
        settings,
    },
    voiceprints,
};

pub fn run(args: impl Iterator<Item = OsString>) -> anyhow::Result<()> {
    let data = dirs::data_dir().context("this system has no data folder")?;
    let Asked {
        profile,
        links,
        checks,
    } = asked(args, &data)?;
    std::fs::create_dir_all(&profile).with_context(|| format!("create {}", profile.display()))?;
    let instance::Start::First(instance) = instance::start(&profile, &links)? else {
        return Ok(());
    };
    let checked = checks.then(|| check(&profile));
    // An update opens the same folder again.
    let again = if checks && !identity::REPLACES {
        vec!["--profile".into(), profile.clone().into_os_string()]
    } else {
        Vec::new()
    };
    let app = gpui_platform::application()
        .with_assets(Assets)
        .with_restart_arguments(again)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| main_window::show(|_, _, _| {}, cx));
    let tell = instance.tell.clone();
    app.on_open_urls(move |links| {
        let _ = tell.unbounded_send(links);
    });
    app.run(move |cx| {
        if !identity::REPLACES {
            cx.set_global(CurrentLibrary(Current::find(&data)));
        }
        follow_other_starts(instance, cx);
        match checked {
            Some(Err(problems)) => cannot_open::show(profile, problems, cx),
            Some(Ok(guard)) => begin(&profile, guard, cx),
            None => begin(&profile, Guard::default(), cx),
        }
    });
    Ok(())
}

/// Before anything is written in a folder of the current app.
pub fn check(profile: &Path) -> Result<Guard, Vec<Problem>> {
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|error| vec![Problem::Database(error.to_string())])?;
    runtime.block_on(bridge::enter(profile, &transcriber::keys_of_the_computer()))
}

/// Holds what says that the folder is in use for as long as the app runs.
struct InUse {
    _guard: Guard,
}

impl Global for InUse {}

pub fn begin(profile: &Path, guard: Guard, cx: &mut App) {
    cx.set_global(InUse { _guard: guard });
    if let Err(error) = Store::open(profile).and_then(|store| start(store, cx)) {
        tracing::error!("could not open the app: {error:#}");
        cx.quit();
    }
}

/// Shows the window each time the app is opened again, for as long as it runs.
fn follow_other_starts(mut instance: Instance, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Some(asked) = instance.opened.next().await {
            cx.update(|cx| {
                main_window::show(
                    move |_, _, cx| {
                        for link in asked.iter().filter_map(|link| links::settings(link)) {
                            settings::settings_link(&link.page, link.setting.as_deref(), cx);
                        }
                    },
                    cx,
                );
            });
        }
    })
    .detach();
}

#[derive(Debug, PartialEq)]
struct Asked {
    /// This app's own folder, or the copy named by `--profile`.
    profile: PathBuf,
    links: Vec<String>,
    /// The folder may be one that the current app wrote.
    checks: bool,
}

fn asked(mut args: impl Iterator<Item = OsString>, data: &Path) -> anyhow::Result<Asked> {
    let mut asked = Asked {
        profile: identity::folder(data),
        links: Vec::new(),
        checks: identity::REPLACES,
    };
    while let Some(option) = args.next() {
        if option == "--profile" {
            asked.profile = copy_of_a_profile(
                PathBuf::from(args.next().context("--profile needs a folder")?),
                data,
            )?;
            asked.checks = true;
        } else if let Some(link) = option.to_str().filter(|text| text.contains("://")) {
            asked.links.push(link.to_owned());
        } else if !option.to_string_lossy().starts_with("-psn_") {
            // The Finder of older systems gives each app its number.
            bail!("unknown option {}", option.display());
        }
    }
    Ok(asked)
}

fn copy_of_a_profile(folder: PathBuf, data: &Path) -> anyhow::Result<PathBuf> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let chosen = real(&folder);
    if identity::current_folders(data).any(|used| chosen.starts_with(real(&used))) {
        bail!("that is the data of the Librelog in use: copy the folder and open the copy");
    }
    Ok(folder)
}

/// Applies the language, the fonts and the saved appearance.
pub fn prepare(store: Store, cx: &mut App) -> anyhow::Result<()> {
    load_fonts(cx)?;
    bind_keys(cx);
    view_state::install(store.profile(), cx);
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
    chapters::install(cx);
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
    subscriptions::keep_in(Arc::new(providers::Keychain));
    subscriptions::install(subscriptions::World::real(), cx);
    preferences::take_the_languages(cx);
    hud::install(cx);
    let hotkeys = Hotkeys::new(cx);
    dictation::install(
        Arc::new(ActualAudio),
        transcriber::keys_of_the_computer(),
        Arc::new(ThisComputer::new(cx)),
        |runtime, messages| GlobalKeys::new(&hotkeys, runtime, messages),
        cx,
    )?;
    cx.set_global(RecordableKeys(hotkeys.clone()));
    let files = cx.global::<Store>().profile().join("coding-agents");
    coding_agent::install(Arc::new(coding_agent::ThisComputer::new(files)), cx);
    coding_agent::install_spoken(&hotkeys, cx);
    #[cfg(not(windows))]
    talk::install(Arc::new(talk::ThisVoice), cx);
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
    {
        capture::install(capture::computer(&hotkeys, cx), cx)?;
        screen_history::install(screen_history::computer(&hotkeys, cx), cx)?;
    }
    cx.set_global(settings::ThisComputer(Arc::new(settings::Desktop(
        Arc::new(ActualAudio),
    ))));
    cx.set_global(Speaker::of_the_computer());
    crate::video::install(cx);
    crate::web_pictures::install(cx);
    meeting_shortcut::install(&hotkeys, cx);
    notices::install(Box::new(notices::Corner::default()), cx);
    float::install(Some(Box::new(float::OnTop::default())), cx);
    calls::install(Arc::new(calls::ThisComputer::default()), cx)?;
    finished::install(cx);
    retention::install(cx);
    sharing::install(cx);
    permissions::install(Arc::new(ThisSystem(Arc::new(ActualAudio))), cx);
    permissions::translate_help();
    cx.set_global(Music::on_the_computer());
    startup::refresh();
    if !updates::are_managed() {
        let source = Source::of_this_app();
        if updates::install_waiting(&source, cx) {
            return Ok(());
        }
        updates::install(source, cx);
    }
    menus::install(cx);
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
            title: Some(NAME.into()),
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
            } else if let Some(left) = left.or_else(|| views::last_place(cx)) {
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
        asked(args.iter().map(OsString::from), data).map(|asked| asked.profile)
    }

    #[test]
    fn opens_its_own_folder_or_a_copy_but_never_the_data_in_use() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path();
        let current = data.join("com.arturgrr.librelog");
        std::fs::create_dir_all(current.join("inner")).unwrap();
        // Where a release of the current app has the notes.
        let notes = data.join("librelog");
        std::fs::create_dir(&notes).unwrap();
        std::fs::create_dir(data.join("copy")).unwrap();

        assert_eq!(open(&[], data).unwrap(), data.join(APP_ID));
        let copy = data.join("copy");
        assert_eq!(
            open(&["--profile", copy.to_str().unwrap()], data).unwrap(),
            copy
        );
        for used in [
            notes,
            current.clone(),
            current.join("inner"),
            data.join("copy/../com.arturgrr.librelog"),
        ] {
            assert!(open(&["--profile", used.to_str().unwrap()], data).is_err());
        }
        assert!(open(&["--profile"], data).is_err());
        assert!(open(&["--other"], data).is_err());
    }

    #[test]
    fn links_are_told_from_options() {
        let data = tempfile::tempdir().unwrap();
        let link = "librelog-native://settings/notes";
        let asked = asked(
            [link, "--profile", "x"].map(OsString::from).into_iter(),
            data.path(),
        );
        assert_eq!(
            asked.unwrap(),
            Asked {
                profile: "x".into(),
                links: vec![link.into()],
                checks: true,
            }
        );
    }
}
