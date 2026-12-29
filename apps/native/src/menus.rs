//! The menu bar of a Mac. Other systems show none.

use gpui::{App, Keystroke, Menu, MenuItem, Subscription, SystemMenuType, actions};

use crate::{
    i18n::{fill, language, tr},
    identity::{NAME, VERSION},
    main_window,
    preferences::preferences,
    tray,
    views::{NewNote, OpenSettings, Quit},
};

const ISSUES: &str = "https://github.com/Arturgrr/librelog/issues/new";

actions!(
    menu,
    [
        About,
        CheckForUpdates,
        Hide,
        HideOthers,
        ShowAll,
        CloseWindow,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
        FullScreen,
        Minimize,
        Zoom,
        ReportBug,
        SuggestFeature
    ]
);

/// The fields read their keys as they are typed, so the menu types them.
fn type_keys(keys: &'static str, cx: &mut App) {
    let Some(window) = cx.active_window() else {
        return;
    };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            if let Ok(keys) = Keystroke::parse(keys) {
                window.dispatch_keystroke(keys, cx);
            }
        });
    });
}

fn in_window(cx: &mut App, act: impl FnOnce(&mut gpui::Window) + 'static) {
    if let Some(window) = cx.active_window() {
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| act(window));
        });
    }
}

pub fn install(cx: &mut App) {
    cx.on_action(|_: &About, cx| {
        main_window::show(|shell, window, cx| shell.about(window, cx), cx);
    });
    cx.on_action(|_: &CheckForUpdates, cx| tray::update(cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &CloseWindow, cx| {
        let Some(active) = cx.active_window() else {
            return;
        };
        match main_window::window(cx) {
            Some(main) if main.window_id() == active.window_id() => cx.defer(move |cx| {
                let _ = main.update(cx, |shell, window, cx| shell.close(window, cx));
            }),
            _ => in_window(cx, |window| window.remove_window()),
        }
    });
    cx.on_action(|_: &Undo, cx| type_keys("cmd-z", cx));
    cx.on_action(|_: &Redo, cx| type_keys("cmd-shift-z", cx));
    cx.on_action(|_: &Cut, cx| type_keys("cmd-x", cx));
    cx.on_action(|_: &Copy, cx| type_keys("cmd-c", cx));
    cx.on_action(|_: &Paste, cx| type_keys("cmd-v", cx));
    cx.on_action(|_: &SelectAll, cx| type_keys("cmd-a", cx));
    cx.on_action(|_: &FullScreen, cx| in_window(cx, |window| window.toggle_fullscreen()));
    cx.on_action(|_: &Minimize, cx| in_window(cx, |window| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| in_window(cx, |window| window.zoom_window()));
    cx.on_action(|_: &ReportBug, cx| cx.open_url(&issue("bug_report.yml")));
    cx.on_action(|_: &SuggestFeature, cx| cx.open_url(&issue("feedback.yml")));
    cx.set_menus(menus());
    follow_the_language(cx).detach();
}

fn follow_the_language(cx: &mut App) -> Subscription {
    let mut shown = language();
    cx.observe(&preferences(cx), move |_, cx| {
        if shown != language() {
            shown = language();
            cx.set_menus(menus());
        }
    })
}

fn menus() -> Vec<Menu> {
    let app = |text| fill(text, "app", NAME);
    vec![
        Menu::new(NAME).items([
            MenuItem::action(app(tr("About {app}")), About),
            MenuItem::action(tr("Check for Updates"), CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action(tr("Settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu(tr("Services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(app(tr("Hide {app}")), Hide),
            MenuItem::action(tr("Hide Others"), HideOthers),
            MenuItem::action(tr("Show All"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(tr("Quit"), Quit),
        ]),
        Menu::new(tr("File")).items([
            MenuItem::action(tr("New Note"), NewNote),
            MenuItem::action(tr("Close Window"), CloseWindow),
        ]),
        Menu::new(tr("Edit")).items([
            MenuItem::action(tr("Undo"), Undo),
            MenuItem::action(tr("Redo"), Redo),
            MenuItem::separator(),
            MenuItem::action(tr("Cut"), Cut),
            MenuItem::action(tr("Copy"), Copy),
            MenuItem::action(tr("Paste"), Paste),
            MenuItem::action(tr("Select All"), SelectAll),
        ]),
        Menu::new(tr("View")).items([MenuItem::action(tr("Toggle Full Screen"), FullScreen)]),
        Menu::new(tr("Window")).items([
            MenuItem::action(tr("Minimize"), Minimize),
            MenuItem::action(tr("Zoom"), Zoom),
        ]),
        Menu::new(tr("Help")).items([
            MenuItem::action(tr("Report Bug"), ReportBug),
            MenuItem::action(tr("Suggest Feature"), SuggestFeature),
        ]),
    ]
}

/// A new issue that already says the version. Nothing is sent by opening it.
fn issue(template: &str) -> String {
    format!("{ISSUES}?template={template}&version={VERSION}%20%28native%29")
}
