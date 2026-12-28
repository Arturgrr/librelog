//! How dictated text reaches the focused app on Linux, decided from what
//! AT-SPI saw and the session, so it can be tested without a desktop.

use std::path::{Path, PathBuf};

use super::accessible::Focus;
use crate::insertion::{InsertMethod, InsertionOptions};

pub const PASSWORD: &str = "Dictation is unavailable in password fields.";

/// An app AT-SPI, X11 or KWin names, with its process when known.
#[derive(Clone, Debug, Default)]
pub struct App {
    pub name: String,
    pub pid: Option<u32>,
    pub executable: Option<PathBuf>,
    /// The toolkit the app reports to AT-SPI.
    pub toolkit: Option<String>,
    /// The app id or desktop entry the window manager knows it by
    /// (`org.kde.konsole`), from KWin.
    pub class: Option<String>,
}

/// Where a dictation goes, read when it starts and again right before it is
/// inserted.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "route", rename_all = "camelCase")]
pub enum Target {
    /// Through AT-SPI's `EditableText` into this field, or by pasting if it
    /// does not take the text.
    Accessible { object: String },
    /// Clipboard and the paste keys, `terminal` choosing Control+Shift+V. `app` is the focused
    /// app's process, when known.
    Paste { terminal: bool, app: Option<u32> },
    /// Typed as keys, in blocks, as the insertion method or typing into terminals asks.
    Type { terminal: bool, app: Option<u32> },
}

impl Target {
    /// Whether `now`, read after inserting, is where this insertion went: the same field, or
    /// for a paste the same app. A paste into an app that can't be told never matches.
    pub fn still_focused(&self, now: &Target) -> bool {
        self == now
            && !matches!(
                self,
                Target::Paste { app: None, .. } | Target::Type { app: None, .. }
            )
    }

    /// The route the insertion method in `options` takes instead of this one, the one chosen for
    /// each app. `app` is the focused app's process, for a field AT-SPI would have taken.
    pub fn with_method(self, app: Option<u32>, options: &InsertionOptions) -> Self {
        let (terminal, app) = match self {
            Target::Accessible { .. } => (false, app),
            Target::Paste { terminal, app } | Target::Type { terminal, app } => (terminal, app),
        };
        match options.method {
            InsertMethod::Auto if terminal && options.type_in_terminals => {
                Target::Type { terminal, app }
            }
            InsertMethod::Auto => self,
            InsertMethod::ControlV | InsertMethod::ControlShiftV | InsertMethod::ShiftInsert => {
                Target::Paste { terminal, app }
            }
            InsertMethod::Type | InsertMethod::Keys => Target::Type { terminal, app },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    /// Control+V.
    Paste,
    /// Control+Shift+V: Control+V in a terminal is a literal next character.
    TerminalPaste,
    /// Shift+Insert, which pastes in X11 apps and most terminals.
    ShiftInsert,
    /// Return alone, which sends in chats and terminals alike.
    Return,
    /// Shift+Return, a line break where Return sends.
    ShiftReturn,
    /// Control+Return, which sends where Return only adds a line.
    ControlReturn,
    /// Backspace, which takes an undone dictation back out one character at a time.
    Backspace,
    /// Page Down and Page Up, for spoken scrolling.
    PageDown,
    PageUp,
    /// Alt+Left, back in browsers and file managers.
    AltLeft,
}

impl Chord {
    pub fn for_terminal(terminal: bool) -> Self {
        if terminal {
            Self::TerminalPaste
        } else {
            Self::Paste
        }
    }

    /// The paste keys the insertion method chose, or else the app's own.
    pub fn for_paste(method: InsertMethod, terminal: bool) -> Self {
        match method {
            InsertMethod::ControlV => Self::Paste,
            InsertMethod::ControlShiftV => Self::TerminalPaste,
            InsertMethod::ShiftInsert => Self::ShiftInsert,
            _ => Self::for_terminal(terminal),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Terminal,
    /// Passes on the keys it gets, but not a clipboard it has not synced yet.
    RemoteDesktop,
    /// Chromium, Electron and Gecko accept AT-SPI edits they never apply,
    /// and web content may apply them without telling the page's editor:
    /// they are never asked.
    Web,
    /// Qt's bridge reads `InsertText`'s length in UTF-16 units where the
    /// spec and GTK count bytes, and Qt versions may differ: pasting is
    /// right in every one of them.
    Qt,
    Native,
}

/// Terminal emulators by executable, or by the name they give AT-SPI
/// when a script interpreter runs them (Terminator, Guake).
const TERMINALS: &[&str] = &[
    "alacritty",
    "blackbox",
    "contour",
    "cool-retro-term",
    "deepin-terminal",
    "foot",
    "footclient",
    "ghostty",
    "gnome-terminal",
    "gnome-terminal-server",
    "guake",
    "kgx",
    "kitty",
    "konsole",
    "lxterminal",
    "mate-terminal",
    "ptyxis",
    "ptyxis-agent",
    "qterminal",
    "rio",
    "sakura",
    "st",
    "terminator",
    "terminology",
    "tilda",
    "tilix",
    "urxvt",
    "warp",
    "warp-terminal",
    "wezterm",
    "wezterm-gui",
    "xfce4-terminal",
    "xterm",
    "yakuake",
];

/// Omnissa Horizon Client's launcher and session window, and those of the VMware Horizon Client it
/// was before.
const REMOTE_DESKTOPS: &[&str] = &[
    "horizon-client",
    "horizon-protocol",
    "vmware-remotemks",
    "vmware-view",
];

/// What Chromium (Electron, CEF) and Gecko report as their AT-SPI toolkit.
const WEB_TOOLKITS: &[&str] = &["chromium", "chrome", "gecko", "mozilla", "firefox"];

/// Chromium and Electron ship these next to their executable, Gecko
/// `libxul.so`.
const WEB_ENGINE_FILES: &[&str] = &[
    "chrome_100_percent.pak",
    "v8_context_snapshot.bin",
    "libxul.so",
];

/// Whether one of the names `app` goes by, whichever the session knows, is in `list`.
fn named(app: &App, list: &[&str]) -> bool {
    let executable = app
        .executable
        .as_deref()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_lowercase());
    let name = app.name.to_lowercase();
    // `org.kde.konsole`, `org.wezfurlong.wezterm`: a Flatpak's executable
    // may be a launcher.
    let class = app
        .class
        .as_deref()
        .and_then(|class| class.rsplit('.').next())
        .map(str::to_lowercase);
    executable
        .iter()
        .chain([&name])
        .chain(class.iter())
        .any(|name| list.contains(&name.as_str()))
}

pub fn is_remote_desktop(app: &App) -> bool {
    named(app, REMOTE_DESKTOPS)
}

fn kind(app: &App, own_pid: u32, exists: &impl Fn(&Path) -> bool) -> Kind {
    if named(app, TERMINALS) {
        return Kind::Terminal;
    }
    if is_remote_desktop(app) {
        return Kind::RemoteDesktop;
    }
    // Librelog's own editor is web content too.
    if app.pid == Some(own_pid) {
        return Kind::Web;
    }
    let toolkit = app.toolkit.as_deref().unwrap_or_default().to_lowercase();
    if WEB_TOOLKITS.iter().any(|web| toolkit.contains(web)) {
        return Kind::Web;
    }
    if toolkit.starts_with("qt") {
        return Kind::Qt;
    }
    let folder = app.executable.as_deref().and_then(Path::parent);
    if folder.is_some_and(|folder| {
        WEB_ENGINE_FILES
            .iter()
            .any(|file| exists(&folder.join(file)))
    }) {
        return Kind::Web;
    }
    Kind::Native
}

/// The route for what AT-SPI saw; `active` is the active window's app by
/// other means (KWin, X11), for when AT-SPI knows of none. Only a password field
/// refuses: a remote desktop is typed into, and everything else that is not an editable native
/// field pastes.
pub fn target(
    focus: Focus,
    active: impl FnOnce() -> Option<App>,
    own_pid: u32,
    exists: impl Fn(&Path) -> bool,
) -> Result<Target, String> {
    let keys = |kind: Kind, app: Option<u32>| match kind {
        Kind::RemoteDesktop => Target::Type {
            terminal: false,
            app,
        },
        kind => Target::Paste {
            terminal: kind == Kind::Terminal,
            app,
        },
    };
    Ok(match focus {
        Focus::Password => return Err(PASSWORD.into()),
        Focus::Editable { object, app } => match kind(&app, own_pid, &exists) {
            Kind::Native => Target::Accessible {
                object: serde_json::to_string(&object).map_err(|e| e.to_string())?,
            },
            kind => keys(kind, app.pid),
        },
        Focus::Other { app, .. } => keys(kind(&app, own_pid, &exists), app.pid),
        Focus::Unknown { app } => match app.or_else(active) {
            Some(app) => keys(kind(&app, own_pid, &exists), app.pid),
            None => keys(Kind::Native, None),
        },
    })
}

/// How the paste keys are sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPath {
    /// The desktop's RemoteDesktop portal (GNOME, KDE): approved once.
    Portal,
    /// `wtype`, on compositors with the virtual keyboard protocol (wlroots).
    Wtype,
    /// XTest, in an X11 session.
    XTest,
}

/// The session as the environment describes it. Librelog may be an X11
/// client through XWayland in a Wayland session: it is the session that
/// decides, since XTest from XWayland reaches only other X11 apps.
pub struct Session<'a> {
    pub wayland_display: Option<&'a str>,
    pub x11_display: Option<&'a str>,
    pub current_desktop: Option<&'a str>,
}

/// The paths to try, in order. GNOME and KDE lack the virtual keyboard
/// protocol `wtype` needs.
pub fn key_paths(session: &Session<'_>, wtype_installed: bool) -> Vec<KeyPath> {
    let set = |value: Option<&str>| value.is_some_and(|value| !value.is_empty());
    if set(session.wayland_display) {
        let desktops = session.current_desktop.unwrap_or_default().to_lowercase();
        let portal_only = desktops
            .split(':')
            .any(|desktop| matches!(desktop, "gnome" | "kde" | "unity" | "budgie" | "cinnamon"));
        return if wtype_installed && !portal_only {
            vec![KeyPath::Wtype, KeyPath::Portal]
        } else {
            vec![KeyPath::Portal]
        };
    }
    if set(session.x11_display) {
        return vec![KeyPath::XTest];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, executable: &str) -> App {
        App {
            name: name.into(),
            pid: Some(10),
            executable: Some(executable.into()),
            toolkit: None,
            class: None,
        }
    }

    fn object() -> atspi::ObjectRef {
        serde_json::from_value(serde_json::json!([":1.5", "/org/a11y/atspi/accessible/7"])).unwrap()
    }

    fn route(focus: Focus) -> Result<Target, String> {
        target(
            focus,
            || None,
            1,
            |path| path == Path::new("/usr/share/code/chrome_100_percent.pak"),
        )
    }

    /// AT-SPI used to be the only path: a terminal, an Electron app or an app
    /// without an editable accessible field refused the dictation.
    #[test]
    fn only_editable_native_fields_take_at_spi_and_only_passwords_refuse() {
        assert!(matches!(
            route(Focus::Editable {
                object: object(),
                app: app("gedit", "/usr/bin/gnome-text-editor")
            }),
            Ok(Target::Accessible { .. })
        ));
        for (focus, terminal) in [
            (
                Focus::Editable {
                    object: object(),
                    app: app("Code", "/usr/share/code/code"),
                },
                false,
            ),
            (
                Focus::Editable {
                    object: object(),
                    app: App {
                        pid: Some(1),
                        ..app("Librelog", "/usr/bin/librelog")
                    },
                },
                false,
            ),
            (
                Focus::Other {
                    app: app("Terminal", "/usr/libexec/gnome-terminal-server"),
                    object: None,
                },
                true,
            ),
            // Terminator runs in Python and names itself to AT-SPI.
            (
                Focus::Other {
                    app: app("terminator", "/usr/bin/python3.13"),
                    object: None,
                },
                true,
            ),
            (
                Focus::Other {
                    app: app("Files", "/usr/bin/nautilus"),
                    object: None,
                },
                false,
            ),
            (
                Focus::Unknown {
                    app: Some(app("kitty", "/usr/bin/kitty")),
                },
                true,
            ),
            (Focus::Unknown { app: None }, false),
            // A Flatpak browser: its executable is a launcher, its toolkit
            // says Chromium.
            (
                Focus::Editable {
                    object: object(),
                    app: App {
                        toolkit: Some("Chromium".into()),
                        ..app("Chromium", "/app/chromium/chrome-wrapper")
                    },
                },
                false,
            ),
            // Qt reads InsertText's length in UTF-16 units: non-ASCII text
            // sent through AT-SPI gained stray characters.
            (
                Focus::Editable {
                    object: object(),
                    app: App {
                        toolkit: Some("Qt".into()),
                        ..app("Kate", "/usr/bin/kate")
                    },
                },
                false,
            ),
        ] {
            let routed = route(focus);
            assert!(
                matches!(routed, Ok(Target::Paste { terminal: pastes, .. }) if pastes == terminal),
                "{routed:?}"
            );
        }
        assert_eq!(route(Focus::Password), Err(PASSWORD.into()));

        // X11 names the active window's app when AT-SPI cannot.
        let target = target(
            Focus::Unknown { app: None },
            || Some(app("", "/usr/bin/alacritty")),
            1,
            |_| false,
        );
        assert_eq!(
            target,
            Ok(Target::Paste {
                terminal: true,
                app: Some(10)
            })
        );
    }

    /// On Plasma AT-SPI sees no Qt app and XWayland no Wayland window:
    /// Konsole got Control+V, which bash reads as a literal next character.
    #[test]
    fn kwins_active_window_picks_the_paste_keys_where_at_spi_sees_nothing() {
        let kwin = |class: &str, executable: Option<&str>| {
            let window = App {
                name: class.rsplit('.').next().unwrap_or_default().into(),
                pid: Some(20),
                executable: executable.map(Into::into),
                toolkit: None,
                class: Some(class.into()),
            };
            target(Focus::Unknown { app: None }, || Some(window), 1, |_| false)
        };
        let paste = |terminal| {
            Ok(Target::Paste {
                terminal,
                app: Some(20),
            })
        };
        assert_eq!(
            kwin("org.kde.konsole", Some("/usr/bin/konsole")),
            paste(true)
        );
        assert_eq!(
            kwin("org.kde.yakuake", Some("/usr/bin/yakuake")),
            paste(true)
        );
        // A Flatpak terminal whose process can't be read.
        assert_eq!(kwin("org.wezfurlong.wezterm", None), paste(true));
        assert_eq!(kwin("org.kde.kate", Some("/usr/bin/kate")), paste(false));
        // AT-SPI's own answer still comes first.
        let routed = target(
            Focus::Other {
                app: app("Files", "/usr/bin/nautilus"),
                object: None,
            },
            || unreachable!(),
            1,
            |_| false,
        );
        assert_eq!(
            routed,
            Ok(Target::Paste {
                terminal: false,
                app: Some(10)
            })
        );
    }

    /// Horizon's window took the paste keys before its clipboard reached the remote computer, which
    /// pasted what it had, until someone found the typing method.
    #[test]
    fn a_remote_desktop_is_typed_into_unless_another_method_is_chosen() {
        let typed = Target::Type {
            terminal: false,
            app: Some(10),
        };
        let horizon = || {
            route(Focus::Other {
                app: app("Horizon", "/usr/lib/omnissa/horizon/bin/horizon-protocol"),
                object: None,
            })
            .unwrap()
        };
        assert_eq!(horizon(), typed);
        let active = target(
            Focus::Unknown { app: None },
            || Some(app("", "/usr/bin/vmware-view")),
            1,
            |_| false,
        );
        assert_eq!(active, Ok(typed));
        let options = InsertionOptions {
            method: InsertMethod::ControlV,
            ..InsertionOptions::default()
        };
        assert!(matches!(
            horizon().with_method(None, &options),
            Target::Paste { .. }
        ));
    }

    /// Return after a paste must reach the app that took it: a target that names no app could
    /// be any window by the time Return goes.
    #[test]
    fn return_goes_only_where_the_insertion_went() {
        let field = || {
            route(Focus::Editable {
                object: object(),
                app: app("gedit", "/usr/bin/gnome-text-editor"),
            })
        };
        assert!(field().unwrap().still_focused(&field().unwrap()));
        let terminal = |pid| Target::Paste {
            terminal: true,
            app: pid,
        };
        assert!(terminal(Some(10)).still_focused(&terminal(Some(10))));
        assert!(!terminal(Some(10)).still_focused(&terminal(Some(11))));
        assert!(!terminal(Some(10)).still_focused(&field().unwrap()));
        assert!(!terminal(None).still_focused(&terminal(None)));
    }

    /// Terminals and remote desktops that take neither AT-SPI nor the app's own paste keys
    /// had no way in.
    #[test]
    fn the_insertion_method_overrides_the_route_but_never_a_password_field() {
        let options = |method, type_in_terminals| InsertionOptions {
            method,
            type_in_terminals,
            ..InsertionOptions::default()
        };
        let field = || {
            route(Focus::Editable {
                object: object(),
                app: app("gedit", "/usr/bin/gnome-text-editor"),
            })
            .unwrap()
        };
        let terminal = Target::Paste {
            terminal: true,
            app: Some(10),
        };
        assert_eq!(
            field().with_method(Some(10), &options(InsertMethod::Auto, true)),
            field()
        );
        assert_eq!(
            field().with_method(Some(10), &options(InsertMethod::ShiftInsert, false)),
            Target::Paste {
                terminal: false,
                app: Some(10)
            }
        );
        assert_eq!(
            field().with_method(Some(10), &options(InsertMethod::Keys, false)),
            Target::Type {
                terminal: false,
                app: Some(10)
            }
        );
        let typed_terminal = Target::Type {
            terminal: true,
            app: Some(10),
        };
        assert_eq!(
            Target::Paste {
                terminal: true,
                app: Some(10)
            }
            .with_method(None, &options(InsertMethod::Auto, true)),
            typed_terminal
        );
        assert_eq!(
            Target::Paste {
                terminal: true,
                app: Some(10)
            }
            .with_method(None, &options(InsertMethod::Auto, false)),
            terminal
        );
        assert_eq!(
            Chord::for_paste(InsertMethod::ShiftInsert, true),
            Chord::ShiftInsert
        );
        assert_eq!(
            Chord::for_paste(InsertMethod::Auto, true),
            Chord::TerminalPaste
        );
        assert_eq!(route(Focus::Password), Err(PASSWORD.into()));
    }

    #[test]
    fn the_session_not_librelogs_own_backend_picks_how_keys_are_sent() {
        let session = |wayland, x11, desktop| Session {
            wayland_display: wayland,
            x11_display: x11,
            current_desktop: desktop,
        };
        let gnome = session(Some("wayland-0"), Some(":0"), Some("GNOME"));
        assert_eq!(key_paths(&gnome, true), [KeyPath::Portal]);
        let kde = session(Some("wayland-0"), None, Some("KDE"));
        assert_eq!(key_paths(&kde, false), [KeyPath::Portal]);
        let sway = session(Some("wayland-1"), Some(":1"), Some("sway"));
        assert_eq!(key_paths(&sway, true), [KeyPath::Wtype, KeyPath::Portal]);
        assert_eq!(key_paths(&sway, false), [KeyPath::Portal]);
        let x11 = session(None, Some(":0"), Some("GNOME"));
        assert_eq!(key_paths(&x11, true), [KeyPath::XTest]);
        assert!(key_paths(&session(None, None, None), true).is_empty());
    }
}
