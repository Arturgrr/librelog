//! What surrounds the app: the first setup and what comes after it.

use std::{
    io::{Read as _, Write as _},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use gpui::{AppContext as _, HeadlessAppContext, WindowHandle, px, size};
use librelog_native::{
    backup::backups,
    bridge::{Current, CurrentLibrary, Problem},
    flags,
    lock::Locks,
    notices::{self, Cards, Notice},
    preferences::preferences,
    store::Store,
    updates::{Place, Source},
    views::{
        Shell,
        cannot_open::CannotOpen,
        settings::{Page, open_part, open_settings},
    },
};

use super::{capture, settle};

pub fn draw(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    notifications(cx, &picture);
    permissions(cx, &picture);
    restore(cx, window, &picture);
    locked(cx, &picture);
    palette(cx, window, &picture);
    insights(cx, window, &picture);
    news(cx, window, &picture);
    setup(cx, window, &picture);
    bring(cx, window, &picture);
    updates(cx, picture);
}

/// A version that came from a feed of this computer, on the sidebar and in the
/// settings.
fn updates(cx: &mut HeadlessAppContext, picture: impl Fn(&mut HeadlessAppContext, &str)) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let feed = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            let file = r#"{"url":"http://127.0.0.1/file","signature":""}"#;
            let body = format!(
                r#"{{"version":"999.0.0","platforms":{{"linux-x86_64":{file},"darwin-aarch64":{file}}}}}"#
            );
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{body}"
            );
        }
    });
    let profile = cx.update(|cx| cx.global::<Store>().profile().to_owned());
    let ran = [("LastSeenVersion", "0.0.1".into())];
    flags::set_in(&profile, flags::UPDATES, ran).unwrap();
    cx.update(|cx| {
        let source = Source {
            feed,
            key: String::new(),
            place: Place::AppImage("/nowhere".into()),
            restart: |_, _| (),
        };
        librelog_native::updates::install(source, cx);
        let updates = librelog_native::updates::updates(cx).unwrap();
        updates.update(cx, |it, cx| it.check_and_say(cx));
        open_settings(Page::General, Some("updates"), cx);
    });
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }
    cx.advance_clock(Duration::from_secs(3));
    picture(cx, "settings-updates");
    cx.update(|cx| open_settings(Page::Diagnostics, None, cx));
    settle(cx);
    picture(cx, "settings-diagnostics");
}

fn notifications(cx: &mut HeadlessAppContext, picture: impl Fn(&mut HeadlessAppContext, &str)) {
    for (name, page, row) in [
        ("notifications", Page::Notifications, None),
        ("start-and-stop", Page::Notes, Some("always-record-apps")),
        ("files", Page::Notes, Some("audio-retention")),
        ("privacy", Page::Privacy, None),
        ("storage", Page::General, Some("csv-export")),
        ("tray", Page::General, Some("home-screen")),
    ] {
        cx.update(|cx| open_settings(page, row, cx));
        // The row stays lit for a moment.
        cx.advance_clock(Duration::from_secs(3));
        picture(cx, &format!("settings-{name}"));
    }
}

fn permissions(cx: &mut HeadlessAppContext, picture: impl Fn(&mut HeadlessAppContext, &str)) {
    cx.update(|cx| open_part(Page::Privacy, "permissions", cx));
    picture(cx, "settings-permissions");
}

/// A backup of the notes of the pictures, brought back where they are and where
/// they are not.
fn restore(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    let folder = tempfile::tempdir().unwrap();
    let (from, to) = (folder.path().join("from"), folder.path().join("one.backup"));
    let store = Store::open(&from).unwrap();
    let (database, file) = (store.database(), to.clone());
    store.block_on(|db| async move {
        for title in ["Weekly planning", "Interview with Ana", ""] {
            let note = librelog_native::store::create_note(&db, "").await.unwrap();
            librelog_native::store::rename_note(&db, &note, title)
                .await
                .unwrap();
        }
        let options = anlg_backup::CreateOptions {
            app_version: "1.0.0".into(),
            recordings: true,
            captures: true,
            dictations: true,
            sensitive: true,
        };
        let roots = anlg_backup::Roots::beside(&from);
        anlg_backup::create(&database, &roots, &file, options, Default::default())
            .await
            .unwrap();
    });
    cx.update(|cx| open_settings(Page::General, Some("backup"), cx));
    let opened = window.update(cx, |shell, window, cx| shell.open_backup(to, window, cx));
    opened.unwrap();
    for _ in 0..50 {
        settle(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    picture(cx, "restore");
    super::press(cx, window, "escape");
}

fn palette(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    super::press(cx, window, "ctrl-shift-k");
    picture(cx, "palette");
    super::press(cx, window, "m o");
    picture(cx, "palette-search");
    super::press(cx, window, "escape");
}

/// Half a year of meetings and dictations.
fn insights(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    let store = cx.update(|cx| cx.global::<Store>().clone());
    store.block_on(|db| async move {
        let now = chrono::Utc::now();
        for at in 0..60i64 {
            let day = now - chrono::Duration::hours(at * at / 3 * 5 + 2);
            let note = librelog_native::store::create_note(&db, "").await.unwrap();
            let words = format!(r#"[{{"text":"hi","end_ms":{}}}]"#, 60_000 * (12 + at));
            sqlx::query("INSERT OR REPLACE INTO transcripts (id, session_id, words_json, started_at_ms) VALUES ('insights-' || ?, ?, ?, ?)")
                .bind(at)
                .bind(note)
                .bind(words)
                .bind(day.timestamp_millis())
                .execute(db.pool())
                .await
                .unwrap();
            sqlx::query("INSERT OR REPLACE INTO dictation_history (id, created_at, duration_ms, raw_text, final_text, inserted, target_app_name) VALUES ('insights-' || ?, ?, 9000, 'one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen', '', 1, ?)")
                .bind(at)
                .bind((now - chrono::Duration::minutes(at * 97)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .bind(["Slack", "Zed", "Mail", "Zed"][at as usize % 4])
                .execute(db.pool())
                .await
                .unwrap();
        }
    });
    super::click(cx, window, 80., 527.);
    for _ in 0..5 {
        settle(cx);
    }
    picture(cx, "insights");
    super::hover(cx, window, 700., 400.);
    for at in 2..5 {
        super::wheel(cx, window, -600.);
        picture(cx, &format!("insights-{at}"));
    }
    super::wheel(cx, window, 6000.);
    super::click(cx, window, 1006., 54.);
    picture(cx, "share-card");
    super::press(cx, window, "escape");
    super::click(cx, window, 80., 181.);
    settle(cx);
    picture(cx, "dictation-figures");
    store.block_on(|db| async move {
        for forget in [
            "DELETE FROM sessions WHERE id IN (SELECT session_id FROM transcripts WHERE id LIKE 'insights-%')",
            "DELETE FROM transcripts WHERE id LIKE 'insights-%'",
            "DELETE FROM dictation_history WHERE id LIKE 'insights-%'",
        ] {
            sqlx::query(forget).execute(db.pool()).await.unwrap();
        }
    });
}

fn news(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    cx.update(|cx| open_settings(Page::General, Some("whats-new"), cx));
    cx.advance_clock(Duration::from_secs(3));
    picture(cx, "settings-whats-new");
    window
        .update(cx, |shell, _, cx| {
            shell.show_changelog("0.17.0-beta.1".into(), cx);
        })
        .unwrap();
    picture(cx, "changelog");
}

fn locked(cx: &mut HeadlessAppContext, picture: impl Fn(&mut HeadlessAppContext, &str)) {
    let set = |on: bool, cx: &mut HeadlessAppContext| {
        cx.update(|cx| {
            cx.set_global(Locks::new(Some(Rc::new(|_, _| {}))));
            preferences(cx).update(cx, |it, cx| it.set([("lock_app", on.into())], cx));
        });
        settle(cx);
    };
    set(true, cx);
    picture(cx, "locked");
    set(false, cx);
}

/// The notices, over whatever is behind them.
pub fn cards(cx: &mut HeadlessAppContext, path: impl Fn(&str) -> PathBuf) {
    let notice = |key: &str, title: &str, message: &str, action: &str| Notice {
        key: key.into(),
        title: title.to_owned().into(),
        message: message.to_owned().into(),
        lasts: Some(Duration::from_secs(30)),
        action: action.to_owned().into(),
        ends: false,
        footer: None,
        icon: None,
        answered: Rc::new(|_, _| {}),
    };
    let asks = Notice {
        icon: Some("notification-icons/zoom.svg".into()),
        footer: Some(("Ignore Zoom?".into(), "Yes".into())),
        ..notice(
            "asks",
            "Are you in a meeting?",
            "Zoom is using your microphone",
            "Start listening",
        )
    };
    let ends = Notice {
        ends: true,
        ..notice(
            "ends",
            "Did your meeting end?",
            "Librelog will stop listening in 30 seconds.",
            "Stop",
        )
    };
    let ready = notice(
        "ready",
        "Summary ready",
        "\"Weekly planning\" is ready to read.",
        "Open Librelog",
    );
    let window = cx.update(|cx| {
        for notice in [ready, ends, asks] {
            notices::show(notice, cx);
        }
        notices::notices(cx)
    });
    let shown = window.clone();
    let window = cx
        .open_window(size(px(384.), px(300.)), |_, cx| {
            cx.new(|cx| Cards::new(shown, cx))
        })
        .unwrap();
    settle(cx);
    capture(cx, window, &path("notices"));
    cx.update(|cx| notices::notices(cx).update(cx, |it, cx| it.clear(cx)));
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
}

/// The library of another app, offered in the first setup and in the settings.
fn bring(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    let data = tempfile::tempdir().unwrap();
    let library = data.path().join("librelog");
    std::fs::create_dir(&library).unwrap();
    let store = Store::open(&library).unwrap();
    let note = store
        .block_on(|db| async move { librelog_native::store::create_note(&db, "").await })
        .unwrap();
    let found = Current::find(data.path());
    cx.update(|cx| cx.set_global(CurrentLibrary(found.clone())));
    window
        .update(cx, |shell, window, cx| shell.set_up(false, window, cx))
        .unwrap();
    picture(cx, "setup-library");
    window
        .update(cx, |shell, _, cx| shell.leave_setup(cx))
        .unwrap();
    cx.update(|cx| {
        backups(cx).update(cx, |it, cx| it.bring(found.unwrap(), cx));
        open_settings(Page::General, Some("bring-library"), cx);
    });
    for _ in 0..50 {
        settle(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    picture(cx, "settings-library");
    cx.update(|cx| cx.set_global(CurrentLibrary(None)));
    let store = cx.update(|cx| cx.global::<Store>().clone());
    store.block_on(|db| async move {
        let forget = sqlx::query("DELETE FROM sessions WHERE id = ?").bind(note);
        forget.execute(db.pool()).await.unwrap();
    });
}

/// What is shown when the folder of the current app can't be opened.
pub fn cannot_open(cx: &mut HeadlessAppContext, path: impl Fn(&str) -> PathBuf) {
    let problems = vec![
        Problem::InUse("Librelog"),
        Problem::File("settings.json", "expected value at line 1 column 1".into()),
        Problem::Recordings(2),
    ];
    let window = cx
        .open_window(size(px(520.), px(400.)), |_, cx| {
            cx.new(|_| CannotOpen::new(PathBuf::new(), problems))
        })
        .unwrap();
    settle(cx);
    capture(cx, window, &path("cannot-open"));
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
}

fn setup(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    let set = |cx: &mut HeadlessAppContext, on: bool| {
        cx.update(|cx| {
            let keys = ["dictation_enabled", "capture_enabled", "annotate_enabled"];
            preferences(cx).update(cx, |it, cx| it.set(keys.map(|key| (key, on.into())), cx));
        });
    };
    set(cx, true);
    let model = |cx: &mut HeadlessAppContext, provider: &'static str| {
        cx.update(|cx| {
            let value = [("current_llm_provider", provider.into())];
            preferences(cx).update(cx, |it, cx| it.set(value, cx));
        });
    };
    for step in [
        "transcription",
        "intelligence",
        "meetings",
        "dictation",
        "capture",
        "annotate",
        "final",
    ] {
        if step == "meetings" {
            model(cx, "custom");
        }
        cx.update(|cx| {
            let saved = serde_json::json!({ "step": step, "without_speech": true });
            flags::set(cx.global::<Store>().profile(), "NativeSetup", saved).unwrap();
        });
        window
            .update(cx, |shell, window, cx| shell.set_up(false, window, cx))
            .unwrap();
        picture(cx, &format!("setup-{step}"));
    }
    window
        .update(cx, |shell, _, cx| shell.leave_setup(cx))
        .unwrap();
    set(cx, false);
    model(cx, "");
}
