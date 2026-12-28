//! Whether an input method composes what is typed, as those for Chinese, Japanese and Korean do.
//! Keys pressed for someone would then become other words or a list to choose from, and Backspace
//! would edit those instead of the document.

use std::time::Duration;

use zbus::proxy::{CacheProperties, MethodFlags};

/// How long an input method gets to answer, longer than one that runs needs.
const ANSWER_WAIT: Duration = Duration::from_millis(300);

/// `false` when none runs, or none tells.
pub async fn composes() -> bool {
    let active = async {
        // Fcitx first: it may answer as IBus too, with an engine of no meaning.
        match tokio::time::timeout(ANSWER_WAIT, fcitx()).await {
            Ok(Some(method)) => Some(method),
            _ => tokio::time::timeout(ANSWER_WAIT, anlg_wayland_input::ibus::active_engine())
                .await
                .ok()
                .flatten(),
        }
    };
    active.await.is_some_and(|name| !is_keyboard(&name))
}

/// Whether the method only types what the keys say: `xkb:us::eng` in IBus, `keyboard-us` in Fcitx 5
/// and `fcitx-keyboard-us` in Fcitx 4.
fn is_keyboard(name: &str) -> bool {
    ["xkb:", "keyboard-", "fcitx-keyboard-"]
        .iter()
        .any(|start| name.starts_with(start))
}

async fn fcitx() -> Option<String> {
    let bus = zbus::Connection::session().await.ok()?;
    let five = method(
        &bus,
        "org.fcitx.Fcitx5",
        "/controller",
        "org.fcitx.Fcitx.Controller1",
        "CurrentInputMethod",
    );
    if let Some(name) = five.await {
        return Some(name);
    }
    let display = std::env::var("DISPLAY").ok()?;
    let service = format!("org.fcitx.Fcitx-{}", display_number(&display)?);
    method(
        &bus,
        &service,
        "/inputmethod",
        "org.fcitx.Fcitx.InputMethod",
        "GetCurrentIM",
    )
    .await
}

/// `0` in `:0.0`.
fn display_number(display: &str) -> Option<u32> {
    let number = display.rsplit_once(':')?.1;
    number.split('.').next()?.parse().ok()
}

/// The input method `call` names, without starting the program that would answer.
async fn method(
    bus: &zbus::Connection,
    service: &str,
    path: &str,
    interface: &str,
    call: &str,
) -> Option<String> {
    let proxy: zbus::Proxy = zbus::proxy::Builder::new(bus)
        .destination(service)
        .ok()?
        .path(path)
        .ok()?
        .interface(interface)
        .ok()?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    proxy
        .call_with_flags::<_, _, String>(call, MethodFlags::NoAutoStart.into(), &())
        .await
        .ok()?
        // Empty while it doesn't know the focused field.
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_keyboard_leaves_the_keys_as_they_are() {
        for name in ["xkb:us::eng", "keyboard-br", "fcitx-keyboard-us"] {
            assert!(is_keyboard(name), "{name}");
        }
        for name in ["libpinyin", "mozc-jp", "hangul", "pinyin", "table:cangjie5"] {
            assert!(!is_keyboard(name), "{name}");
        }
        assert_eq!(display_number(":1.0"), Some(1));
        assert_eq!(display_number("host:12"), Some(12));
        assert_eq!(display_number("wayland-0"), None);
    }

    struct Controller(&'static str);

    #[zbus::interface(name = "org.fcitx.Fcitx.Controller1")]
    impl Controller {
        fn current_input_method(&self) -> &str {
            self.0
        }
    }

    #[tokio::test]
    async fn fcitx_names_the_method_of_the_focused_field() {
        for (answer, expected) in [("pinyin", Some("pinyin")), ("", None)] {
            let (app, client) = tokio::net::UnixStream::pair().unwrap();
            let (_app, client) = tokio::try_join!(
                zbus::connection::Builder::unix_stream(app)
                    .server(zbus::Guid::generate())
                    .unwrap()
                    .p2p()
                    .serve_at("/controller", Controller(answer))
                    .unwrap()
                    .build(),
                zbus::connection::Builder::unix_stream(client).p2p().build(),
            )
            .unwrap();
            let ask = async |call| {
                method(
                    &client,
                    "org.fcitx.Fcitx5",
                    "/controller",
                    "org.fcitx.Fcitx.Controller1",
                    call,
                )
                .await
            };
            assert_eq!(ask("CurrentInputMethod").await.as_deref(), expected);
            assert_eq!(ask("NoSuchMethod").await, None);
        }
    }
}
