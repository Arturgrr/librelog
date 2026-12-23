//! A compositor of the test's own at the other end of a socket, speaking the
//! real wire format.

use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::Duration;

use wayland_client::Connection;
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::hotkeys::{Answer, Event, Hotkey, Hotkeys, Modifiers, Trigger};

#[allow(
    dead_code,
    non_camel_case_types,
    non_upper_case_globals,
    non_snake_case,
    unused_imports,
    unused_variables,
    clippy::all
)]
mod protocol {
    use wayland_server;
    use wayland_server::protocol::*;

    pub mod __interfaces {
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/xx-hotkey-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocols/xx-hotkey-v1.xml");
}
use protocol::xx_hotkey_manager_v1::{self, XxHotkeyManagerV1};
use protocol::xx_hotkey_v1::{self, DenyReason, XxHotkeyV1};

const SUPER_L: u32 = 0xffeb;

/// Accepts every key but the letter `x`, and keeps what it was asked.
#[derive(Default)]
struct Compositor {
    app_id: String,
    hotkeys: Vec<(XxHotkeyV1, Option<(u32, u32)>)>,
}

impl GlobalDispatch<XxHotkeyManagerV1, ()> for Compositor {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<XxHotkeyManagerV1>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(resource, ());
    }
}

impl Dispatch<XxHotkeyManagerV1, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &XxHotkeyManagerV1,
        request: xx_hotkey_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xx_hotkey_manager_v1::Request::SetAppId { app_id } => state.app_id = app_id,
            xx_hotkey_manager_v1::Request::CreateHotkey { id } => {
                state.hotkeys.push((init.init(id, ()), None));
            }
            _ => {}
        }
    }
}

impl Dispatch<XxHotkeyV1, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        hotkey: &XxHotkeyV1,
        request: xx_hotkey_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let entry = state
            .hotkeys
            .iter_mut()
            .find(|(known, _)| known.id() == hotkey.id())
            .unwrap();
        match request {
            xx_hotkey_v1::Request::SetKeyTrigger { keysym, modifiers } => {
                entry.1 = Some((keysym, modifiers.into()));
            }
            xx_hotkey_v1::Request::Commit => match entry.1.unwrap().0 {
                keysym if keysym == u32::from('x') => {
                    hotkey.denied(DenyReason::AlreadyBound, String::new());
                }
                _ => hotkey.bound(),
            },
            _ => {}
        }
    }
}

type Step = Box<dyn FnOnce(&mut Compositor) + Send>;

/// Runs the compositor until its sender drops, doing each step it is sent.
fn compositor() -> (Connection, mpsc::Sender<Step>, std::thread::JoinHandle<()>) {
    let (server, client) = UnixStream::pair().unwrap();
    let (steps, todo) = mpsc::channel::<Step>();
    let thread = std::thread::spawn(move || {
        let mut display = wayland_server::Display::<Compositor>::new().unwrap();
        display
            .handle()
            .create_global::<Compositor, XxHotkeyManagerV1, _>(1, ());
        display
            .handle()
            .insert_client(server, std::sync::Arc::new(()))
            .unwrap();
        let mut state = Compositor::default();
        loop {
            display.dispatch_clients(&mut state).unwrap();
            display.flush_clients().unwrap();
            match todo.recv_timeout(Duration::from_millis(5)) {
                Ok(step) => step(&mut state),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    (Connection::from_socket(client).unwrap(), steps, thread)
}

fn hotkey(id: &str, keysyms: &[u32], modifiers: Modifiers) -> Hotkey {
    Hotkey {
        id: id.into(),
        description: id.into(),
        triggers: keysyms
            .iter()
            .map(|keysym| Trigger::Key {
                keysym: *keysym,
                modifiers,
            })
            .collect(),
    }
}

#[test]
fn the_compositor_answers_each_shortcut_and_reports_its_keys() {
    let (connection, steps, _thread) = compositor();
    let (told, events) = mpsc::channel();
    let control_alt = Modifiers {
        control: true,
        alt: true,
        ..Modifiers::default()
    };
    let (hotkeys, answers) = Hotkeys::bind_on(
        connection,
        "com.librelog.app",
        vec![
            hotkey("dictate", &[0x20], control_alt),
            hotkey("super", &[SUPER_L, SUPER_L + 1], Modifiers::default()),
            hotkey("taken", &[u32::from('x')], control_alt),
        ],
        move |event| told.send(event).unwrap(),
    )
    .unwrap();
    assert_eq!(answers["dictate"], Answer::Bound);
    assert_eq!(answers["super"], Answer::Bound);
    assert_eq!(answers["taken"], Answer::Refused);
    let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();

    steps
        .send(Box::new(|state| {
            assert_eq!(state.app_id, "com.librelog.app");
            assert_eq!(state.hotkeys[0].1, Some((0x20, 0b110)));
            assert_eq!(state.hotkeys[1].1, Some((SUPER_L, 0)));
            state.hotkeys[0].0.triggered(1, 0);
            state.hotkeys[0].0.released(2, 1);
            // The right Super key taps the same shortcut.
            state.hotkeys[2].0.triggered(3, 2);
        }))
        .unwrap();
    assert_eq!(next(), Event::Pressed("dictate".into()));
    assert_eq!(next(), Event::Released("dictate".into()));
    assert_eq!(next(), Event::Pressed("super".into()));

    // Withdrawn while held: let go, then told, with the other Super key left.
    steps
        .send(Box::new(|state| {
            state.hotkeys[0].0.triggered(4, 3);
            state.hotkeys[0].0.revoked(String::new());
        }))
        .unwrap();
    assert_eq!(next(), Event::Pressed("dictate".into()));
    assert_eq!(next(), Event::Released("dictate".into()));
    let Event::Answered(answers) = next() else {
        panic!("the new answers")
    };
    assert_eq!(answers["dictate"], Answer::Refused);
    assert_eq!(answers["super"], Answer::Bound);

    // What is still held is released when Librelog lets the keys go.
    drop(hotkeys);
    assert_eq!(next(), Event::Released("super".into()));
}

#[test]
fn a_compositor_that_goes_away_releases_the_keys() {
    let (connection, steps, thread) = compositor();
    let (told, events) = mpsc::channel();
    let _hotkeys = Hotkeys::bind_on(
        connection,
        "com.librelog.app",
        vec![hotkey("dictate", &[0x20], Modifiers::default())],
        move |event| told.send(event).unwrap(),
    )
    .unwrap();
    steps
        .send(Box::new(|state| state.hotkeys[0].0.triggered(1, 0)))
        .unwrap();
    let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next(), Event::Pressed("dictate".into()));
    drop(steps);
    thread.join().unwrap();
    assert_eq!(next(), Event::Released("dictate".into()));
    assert_eq!(next(), Event::Ended);
}
