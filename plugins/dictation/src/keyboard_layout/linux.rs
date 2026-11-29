//! XKB groups on X11, KDE Plasma's keyboard daemon on Wayland. Other Wayland
//! compositors keep the layout to themselves: there is no protocol for it.

use x11rb::connection::RequestConnection as _;
use x11rb::protocol::xkb::{self, ConnectionExt as _, NameDetail};
use x11rb::protocol::xproto::{Atom, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use super::{Changes, KeyboardLayout, KeyboardLayoutSupport, KeyboardLayouts, Watch};

/// The core keyboard (`XkbUseCoreKbd`).
const CORE_KEYBOARD: xkb::DeviceSpec = 0x0100;

enum Session {
    X11,
    Kde,
    Wayland,
}

fn session() -> Session {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value == "wayland");
    match (wayland, crate::kwin::on_kde()) {
        (false, _) => Session::X11,
        (true, true) => Session::Kde,
        (true, false) => Session::Wayland,
    }
}

pub(super) async fn layouts<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
) -> Result<KeyboardLayouts, String> {
    Ok(match session() {
        Session::X11 => tauri::async_runtime::spawn_blocking(|| {
            Xkb::connect().map_or_else(
                || KeyboardLayouts::unsupported(KeyboardLayoutSupport::Unavailable),
                |mut xkb| KeyboardLayouts {
                    support: KeyboardLayoutSupport::Supported,
                    current: xkb.current(),
                    layouts: xkb.layouts().unwrap_or_default(),
                },
            )
        })
        .await
        .map_err(|error| error.to_string())?,
        Session::Kde => match kde::layouts().await {
            Ok((layouts, current)) => KeyboardLayouts {
                support: KeyboardLayoutSupport::Supported,
                current: layouts
                    .get(current as usize)
                    .map(|layout| layout.id.clone()),
                layouts,
            },
            Err(error) => {
                tracing::debug!(%error, "KDE did not list its keyboard layouts");
                KeyboardLayouts::unsupported(KeyboardLayoutSupport::Wayland)
            }
        },
        Session::Wayland => KeyboardLayouts::unsupported(KeyboardLayoutSupport::Wayland),
    })
}

pub(super) fn watch<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    emit: impl Fn(String) + Send + 'static,
) -> Result<Watch, String> {
    match session() {
        Session::X11 => {
            let mut xkb = None;
            Ok(super::poll(
                move || {
                    if xkb.is_none() {
                        xkb = Some(Xkb::connect()?);
                    }
                    xkb.as_mut().map(|xkb| xkb.current())
                },
                emit,
            ))
        }
        Session::Kde => {
            let task = tauri::async_runtime::spawn(async move {
                if let Err(error) = kde::watch(emit).await {
                    tracing::debug!(%error, "stopped watching KDE's keyboard layout");
                }
            });
            Ok(Watch::new(move || task.abort()))
        }
        Session::Wayland => Ok(Watch::none()),
    }
}

/// The active group and the keymap's symbols name.
type Keymap = (u8, Option<Atom>);

/// One XKB connection. A layout is read again only when the active group or
/// the keymap changes; GNOME on X11 switches the keymap, not the group.
struct Xkb {
    connection: RustConnection,
    seen: Option<(Keymap, Option<String>)>,
}

impl Xkb {
    fn connect() -> Option<Self> {
        let (connection, _) = x11rb::connect(None)
            .inspect_err(|error| tracing::debug!(%error, "no X11 display for keyboard layouts"))
            .ok()?;
        connection
            .extension_information(xkb::X11_EXTENSION_NAME)
            .ok()??;
        connection.xkb_use_extension(1, 0).ok()?.reply().ok()?;
        Some(Self {
            connection,
            seen: None,
        })
    }

    fn current(&mut self) -> Option<String> {
        let state = self
            .connection
            .xkb_get_state(CORE_KEYBOARD)
            .ok()?
            .reply()
            .ok()?;
        let group = u8::from(state.group);
        let symbols = self
            .connection
            .xkb_get_names(CORE_KEYBOARD, NameDetail::SYMBOLS)
            .ok()?
            .reply()
            .ok()?
            .value_list
            .symbols_name;
        let key = (group, symbols);
        if let Some((seen, id)) = &self.seen
            && *seen == key
        {
            return id.clone();
        }
        let id = self
            .layouts()?
            .into_iter()
            .nth(usize::from(group))
            .map(|layout| layout.id);
        self.seen = Some((key, id.clone()));
        id
    }

    /// Groups in XKB order, so a group index finds its layout.
    fn layouts(&self) -> Option<Vec<KeyboardLayout>> {
        let names = self
            .connection
            .xkb_get_names(CORE_KEYBOARD, NameDetail::GROUP_NAMES | NameDetail::SYMBOLS)
            .ok()?
            .reply()
            .ok()?
            .value_list;
        let layouts = names
            .symbols_name
            .and_then(|atom| self.atom(atom))
            .map(|symbols| group_layouts(&symbols))
            .unwrap_or_default();
        Some(
            names
                .groups
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(index, atom)| {
                    let layout = layouts.get(index).cloned().flatten();
                    let name = self
                        .atom(atom)
                        .filter(|name| !name.is_empty())
                        .or_else(|| layout.clone())
                        .unwrap_or_else(|| format!("Group {}", index + 1));
                    KeyboardLayout {
                        id: layout.unwrap_or_else(|| name.clone()),
                        name,
                    }
                })
                .collect(),
        )
    }

    fn atom(&self, atom: Atom) -> Option<String> {
        let reply = self.connection.get_atom_name(atom).ok()?.reply().ok()?;
        String::from_utf8(reply.name).ok()
    }
}

/// The layout of each group from the keymap's symbols name, as setxkbmap
/// writes it: `pc+us+ru:2+de(neo):3+inet(evdev)+group(alt_shift_toggle)`.
/// The first layout is group 1; later ones carry their group number.
fn group_layouts(symbols: &str) -> Vec<Option<String>> {
    let mut groups: Vec<Option<String>> = Vec::new();
    let mut first = true;
    for part in symbols.split('+').skip_while(|part| *part == "pc") {
        let (layout, group) = match part.rsplit_once(':') {
            Some((layout, group)) => match group.parse::<usize>() {
                Ok(group) if (1..=4).contains(&group) => (layout, group),
                _ => continue,
            },
            None if first => (part, 1),
            None => continue,
        };
        first = false;
        if groups.len() < group {
            groups.resize(group, None);
        }
        groups[group - 1] = Some(layout.to_owned());
    }
    groups
}

/// The `layout(variant)` ID X11 would give, so a mapping made on Plasma's
/// X11 session carries over to its Wayland one.
fn layout_id(layout: &str, variant: &str) -> String {
    if variant.is_empty() {
        layout.to_owned()
    } else {
        format!("{layout}({variant})")
    }
}

mod kde {
    use futures_util::StreamExt as _;

    use super::{Changes, KeyboardLayout, layout_id};

    const SERVICE: &str = "org.kde.keyboard";
    const PATH: &str = "/Layouts";
    const INTERFACE: &str = "org.kde.KeyboardLayouts";

    async fn proxy() -> zbus::Result<zbus::Proxy<'static>> {
        let connection = zbus::Connection::session().await?;
        zbus::Proxy::new(&connection, SERVICE, PATH, INTERFACE).await
    }

    async fn read(proxy: &zbus::Proxy<'_>) -> zbus::Result<(Vec<KeyboardLayout>, u32)> {
        let list: Vec<(String, String, String)> = proxy.call("getLayoutsList", &()).await?;
        let current: u32 = proxy.call("getLayout", &()).await?;
        let layouts = list
            .into_iter()
            .map(|(layout, variant, name)| KeyboardLayout {
                id: layout_id(&layout, &variant),
                name,
            })
            .collect();
        Ok((layouts, current))
    }

    pub(super) async fn layouts() -> zbus::Result<(Vec<KeyboardLayout>, u32)> {
        read(&proxy().await?).await
    }

    pub(super) async fn watch(emit: impl Fn(String) + Send + 'static) -> zbus::Result<()> {
        let proxy = proxy().await?;
        let mut changed = proxy.receive_signal("layoutChanged").await?;
        let mut changes = Changes::default();
        loop {
            let (layouts, current) = read(&proxy).await?;
            if let Some(id) = changes.take(
                layouts
                    .into_iter()
                    .nth(current as usize)
                    .map(|layout| layout.id),
            ) {
                emit(id);
            }
            if changed.next().await.is_none() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_symbols_name_gives_each_groups_layout() {
        assert_eq!(
            group_layouts("pc+us+ru:2+de(neo):3+inet(evdev)+group(alt_shift_toggle)"),
            [Some("us".into()), Some("ru".into()), Some("de(neo)".into())]
        );
        assert_eq!(
            group_layouts("pc+us+de:3"),
            [Some("us".into()), None, Some("de".into())]
        );
    }
}
