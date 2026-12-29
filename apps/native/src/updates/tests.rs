use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
    sync::Mutex,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::{
    store::set_setting,
    views::tests::{open, until},
};

// The one of minisign-verify, which signs the four bytes "test".
const TEST_KEY: &str = "untrusted comment: minisign public key
RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==";
const NEWER: &str = "999.0.0";

/// Which programs were opened again. The tests run side by side.
static RESTARTED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn restarted(program: &Path) -> bool {
    RESTARTED.lock().unwrap().iter().any(|it| it == program)
}

/// Serves a feed with `version`, whose file has `bytes`. An empty version has
/// no feed.
fn serve(version: &str, bytes: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let feed = json!({
        "version": version,
        "platforms": { platform(): {
            "url": format!("{address}/file"),
            "signature": STANDARD.encode(SIGNATURE),
        }},
    });
    let known = !version.is_empty();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut asked = [0; 4096];
            let read = stream.read(&mut asked).unwrap();
            let is_file = asked[..read].starts_with(b"GET /file ");
            let body = if is_file {
                bytes.to_vec()
            } else {
                feed.to_string().into_bytes()
            };
            let status = if known { "200 OK" } else { "404 Not Found" };
            let head = format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    address
}

fn source(feed: String, place: Place) -> Source {
    Source {
        feed,
        key: STANDARD.encode(TEST_KEY),
        place,
        restart: |program, _| RESTARTED.lock().unwrap().push(program),
    }
}

fn image(folder: &Path) -> Place {
    let app = folder.join("Librelog.AppImage");
    std::fs::write(&app, "old").unwrap();
    Place::AppImage(app)
}

fn installed(source: Source, cx: &mut VisualTestContext) -> Entity<Updates> {
    cx.update(|_, cx| {
        install(source, cx);
        updates(cx).unwrap()
    })
}

fn wait(cx: &mut VisualTestContext, updates: &Entity<Updates>, wanted: impl Fn(&Status) -> bool) {
    until(cx, "the update", |cx| {
        updates
            .read_with(cx, |it, _| wanted(it.status()))
            .then_some(())
    });
}

fn check(cx: &mut VisualTestContext, updates: &Entity<Updates>) {
    updates.update(cx, |it, cx| it.check_and_say(cx));
    until(cx, "the answer", |cx| {
        updates.read_with(cx, |it, _| (!it.is_checking()).then_some(()))
    });
}

#[gpui::test]
fn a_new_version_is_downloaded_checked_and_put_in_place(cx: &mut TestAppContext) {
    let (folder, _, _, cx) = open(cx);
    let place = image(folder.path());
    let program = place.program();
    let updates = installed(source(serve(NEWER, b"test"), place), cx);
    check(cx, &updates);
    wait(cx, &updates, |status| *status == Status::Available);
    updates.update(cx, |it, cx| it.download(cx));
    wait(cx, &updates, |status| *status == Status::Ready);
    assert_eq!(std::fs::read(&program).unwrap(), b"old");
    // The updates came after the window, which doesn't follow them.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("update-card").is_some());

    // Looking again keeps what is here.
    check(cx, &updates);
    wait(cx, &updates, |status| *status == Status::Ready);

    updates.update(cx, |it, cx| it.restart(cx));
    assert_eq!(std::fs::read(&program).unwrap(), b"test");
    assert!(restarted(&program));
    // It is not installed again when the app ends.
    let left = std::fs::read_dir(folder.path().join(FOLDER)).unwrap();
    assert_eq!(left.count(), 0);
}

#[gpui::test]
fn what_was_not_signed_is_never_installed(cx: &mut TestAppContext) {
    let (folder, _, _, cx) = open(cx);
    let place = image(folder.path());
    let program = place.program();
    let source = source(serve(NEWER, b"evil"), place);
    let updates = installed(source.clone(), cx);
    check(cx, &updates);
    updates.update(cx, |it, cx| it.download(cx));
    wait(cx, &updates, |status| matches!(status, Status::Failed(_)));

    // Changed after it was checked.
    let update = folder.path().join(FOLDER).join(format!("{NEWER}.bin"));
    std::fs::write(&update, "evil").unwrap();
    std::fs::write(signature_of(&update), STANDARD.encode(SIGNATURE)).unwrap();
    assert!(!cx.update(|_, cx| install_waiting(&source, cx)));
    assert_eq!(std::fs::read(&program).unwrap(), b"old");
    assert!(!update.exists());
    assert!(!restarted(&program));
}

#[gpui::test]
fn what_the_last_run_downloaded_is_installed_at_the_start(cx: &mut TestAppContext) {
    let (folder, store, _, cx) = open(cx);
    let place = image(folder.path());
    let program = place.program();
    let source = source(String::new(), place);
    let update = folder.path().join(FOLDER).join(format!("{NEWER}.bin"));
    std::fs::create_dir(folder.path().join(FOLDER)).unwrap();
    std::fs::write(&update, "test").unwrap();
    std::fs::write(signature_of(&update), STANDARD.encode(SIGNATURE)).unwrap();

    let set = |on: bool, cx: &mut VisualTestContext| {
        store
            .block_on(|db| async move { set_setting(&db, "automatic_updates", on.into()).await })
            .unwrap();
        until(cx, "the setting", |cx| {
            cx.update(|_, cx| is_automatic(cx) == on).then_some(())
        });
    };
    set(false, cx);
    assert!(!cx.update(|_, cx| install_waiting(&source, cx)));
    set(true, cx);
    assert!(cx.update(|_, cx| install_waiting(&source, cx)));
    assert_eq!(std::fs::read(&program).unwrap(), b"test");
    assert!(restarted(&program));
    assert!(!cx.update(|_, cx| install_waiting(&source, cx)));
}

#[gpui::test]
fn a_package_is_only_told_and_no_feed_is_no_news(cx: &mut TestAppContext) {
    let (_folder, _, _, cx) = open(cx);
    let updates = installed(source(serve("", b""), Place::Package), cx);
    check(cx, &updates);
    assert_eq!(
        updates.read_with(cx, |it, _| it.status().clone()),
        Status::None
    );

    let updates = installed(source(serve(VERSION, b"test"), Place::Package), cx);
    check(cx, &updates);
    assert_eq!(
        updates.read_with(cx, |it, _| it.status().clone()),
        Status::None
    );

    let updates = installed(source(serve(NEWER, b"test"), Place::Package), cx);
    check(cx, &updates);
    updates.update(cx, |it, cx| it.download(cx));
    assert_eq!(
        updates.read_with(cx, |it, _| it.status().clone()),
        Status::Available
    );
    let opened = cx.opened_url();
    assert_eq!(opened.as_deref(), Some(&*format!("{RELEASES}{NEWER}")));
}

#[gpui::test]
fn it_restarts_by_itself_only_when_asked_to(cx: &mut TestAppContext) {
    let (folder, store, _, cx) = open(cx);
    let place = image(folder.path());
    let program = place.program();
    let updates = installed(source(serve(NEWER, b"test"), place), cx);
    check(cx, &updates);
    updates.update(cx, |it, cx| it.download(cx));
    wait(cx, &updates, |status| *status == Status::Ready);
    let count = |cx: &mut VisualTestContext| updates.update(cx, |it, cx| it.count_down(cx));
    assert!(count(cx));
    assert_eq!(updates.read_with(cx, |it, _| it.countdown()), None);

    store
        .block_on(|db| async move { set_setting(&db, "restart_to_update", true.into()).await })
        .unwrap();
    until(cx, "the countdown", |cx| {
        count(cx);
        updates.read_with(cx, |it, _| it.countdown())
    });
    updates.update(cx, |it, cx| it.not_now(cx));
    count(cx);
    assert_eq!(updates.read_with(cx, |it, _| it.countdown()), None);
    assert!(!restarted(&program));

    updates.update(cx, |it, _| it.not_now = None);
    for _ in 0..=COUNTDOWN {
        count(cx);
    }
    assert!(restarted(&program));
}

#[test]
fn the_version_before_this_one_is_known_only_after_an_update() {
    let folder = tempfile::tempdir().unwrap();
    let remember = |applied, floor| remember(folder.path(), applied, floor).unwrap();
    let ran = |version: &str| {
        let values = [(LAST_VERSION, json!(version)), (LAST_SCHEMA, json!(20))];
        flags::set_in(folder.path(), UPDATES, values).unwrap();
    };
    assert_eq!(remember(30, 0), None);
    assert_eq!(remember(30, 0), None);
    ran("0.0.1");
    let previous = |opens_the_notes| Previous {
        version: "0.0.1".into(),
        opens_the_notes,
    };
    assert_eq!(remember(30, 20), Some(previous(true)));
    assert_eq!(remember(30, 20), Some(previous(true)));
    assert_eq!(remember(30, 25), Some(previous(false)));
    // It went back from a newer one, which is an update now.
    ran(NEWER);
    assert_eq!(remember(30, 0), None);
}

#[test]
fn only_the_file_that_runs_is_replaced() {
    if cfg!(target_os = "macos") {
        let app = Path::new("/Applications/Librelog Native.app");
        let program = app.join("Contents/MacOS/librelog-native");
        assert_eq!(Place::of(&program, None, None), Place::App(app.into()));
        return;
    }
    let (image, mounted) = (Path::new("/home/me/L.AppImage"), Path::new("/tmp/.mount"));
    let inside = mounted.join("usr/bin/librelog-native");
    assert_eq!(
        Place::of(&inside, Some(image), Some(mounted)),
        Place::AppImage(image.into())
    );
    // Opened from the terminal of another app that is an AppImage.
    let package = Path::new("/usr/lib/librelog-native/librelog-native");
    assert_eq!(
        Place::of(package, Some(image), Some(mounted)),
        Place::Package
    );
}

#[test]
fn the_key_is_the_one_of_the_current_app() {
    let config = include_str!("../../../desktop/src-tauri/tauri.conf.json");
    let config: serde_json::Value = serde_json::from_str(config).unwrap();
    assert_eq!(config["plugins"]["updater"]["pubkey"], KEY);
}
