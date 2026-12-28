//! Words shown underlined in the focused text field through IBus, for
//! desktops such as GNOME that keep the seat's input method to it. Librelog
//! registers an engine of its own, makes it the current one while someone
//! dictates, and then gives back the one that was: an engine is the only
//! client IBus lets write into a field. Keys pass through it untouched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use zbus::Connection;
use zbus::zvariant::{ObjectPath, OwnedValue, Str, Structure, Value};

const NAME: &str = "librelog-dictation";
const BUS: &str = "org.freedesktop.IBus";
const BUS_PATH: &str = "/org/freedesktop/IBus";
const ENGINE_PATH: &str = "/com/librelog/Engine";
const ENGINE: &str = "org.freedesktop.IBus.Engine";
const CALL_TIMEOUT: Duration = Duration::from_secs(1);
const FIELD_TIMEOUT: Duration = Duration::from_millis(600);
/// `IBUS_CAP_PREEDIT_TEXT`: the app shows the words in the field itself.
const CAP_PREEDIT: u32 = 1;
/// `IBUS_INPUT_PURPOSE_PASSWORD` and `_PIN`.
const SECRET_PURPOSES: [u32; 2] = [8, 9];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Field {
    focused: bool,
    /// The field this began in lost the focus.
    left: bool,
    preedit: bool,
    secret: bool,
}

impl Field {
    fn usable(self) -> Result<(), String> {
        Err(if self.left {
            "the focus moved to another field"
        } else if !self.focused {
            "no text field has the focus"
        } else if self.secret {
            "the field is a password"
        } else if !self.preedit {
            "the app can't show words being typed"
        } else {
            return Ok(());
        }
        .into())
    }
}

type Shared = Arc<watch::Sender<Field>>;

struct Factory;

#[zbus::interface(name = "org.freedesktop.IBus.Factory")]
impl Factory {
    fn create_engine(&self, _name: &str) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(ENGINE_PATH)
    }
}

struct Engine(Shared);

#[zbus::interface(name = "org.freedesktop.IBus.Engine")]
impl Engine {
    fn process_key_event(&self, _keyval: u32, _keycode: u32, _state: u32) -> bool {
        false
    }

    fn set_capabilities(&self, caps: u32) {
        self.0
            .send_modify(|field| field.preedit = caps & CAP_PREEDIT != 0);
    }

    fn focus_in(&self) {
        self.0.send_modify(|field| field.focused = true);
    }

    fn focus_in_id(&self, _object: &str, _client: &str) {
        self.focus_in();
    }

    fn focus_out(&self) {
        self.0.send_modify(|field| {
            field.left |= field.focused;
            field.focused = false;
        });
    }

    fn focus_out_id(&self, _object: &str) {
        self.focus_out();
    }

    fn set_cursor_location(&self, _x: i32, _y: i32, _w: i32, _h: i32) {}
    fn property_activate(&self, _name: &str, _state: u32) {}
    fn property_show(&self, _name: &str) {}
    fn property_hide(&self, _name: &str) {}
    fn candidate_clicked(&self, _index: u32, _button: u32, _state: u32) {}
    fn reset(&self) {}
    fn enable(&self) {}
    fn disable(&self) {}
    fn page_up(&self) {}
    fn page_down(&self) {}
    fn cursor_up(&self) {}
    fn cursor_down(&self) {}
    fn set_surrounding_text(&self, _text: Value<'_>, _cursor: u32, _anchor: u32) {}
    fn panel_extension_received(&self, _event: Value<'_>) {}
    fn panel_extension_register_keys(&self, _data: Value<'_>) {}

    #[zbus(property)]
    fn content_type(&self) -> (u32, u32) {
        (0, 0)
    }

    #[zbus(property)]
    fn set_content_type(&self, content: (u32, u32)) {
        self.0
            .send_modify(|field| field.secret = SECRET_PURPOSES.contains(&content.0));
    }

    #[zbus(property)]
    fn focus_id(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn active_surrounding_text(&self) -> bool {
        false
    }
}

/// The focused text field, held until [`Typing::commit`] or
/// [`Typing::cancel`], which give the previous engine back.
pub struct Typing {
    /// Asks IBus to change engines.
    control: Connection,
    /// Is the engine.
    bus: Connection,
    field: watch::Receiver<Field>,
    previous: String,
}

impl Typing {
    pub async fn begin() -> Result<Self, String> {
        let mut last = "IBus isn't running".to_owned();
        for address in addresses() {
            match connect(&address).await {
                Ok(control) => return Self::begin_on(control, connect(&address).await?).await,
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    async fn begin_on(control: Connection, bus: Connection) -> Result<Self, String> {
        // Without one to give back, the person's keyboard would be left on
        // this engine.
        let previous = global_engine(&control).await?;
        if previous == NAME {
            return Err("another dictation is typing".into());
        }
        let (sender, field) = watch::channel(Field::default());
        let server = bus.object_server();
        let served = async {
            server.at("/org/freedesktop/IBus/Factory", Factory).await?;
            server.at(ENGINE_PATH, Engine(Arc::new(sender))).await
        };
        served.await.map_err(|error| error.to_string())?;
        call(&bus, "RegisterComponent", &component()).await?;
        let mut typing = Self {
            control,
            bus,
            field,
            previous,
        };
        if let Err(error) = call(&typing.control, "SetGlobalEngine", &NAME).await {
            typing.give_back().await;
            return Err(error);
        }
        // What the field is comes in a few calls around the focus.
        let ready = tokio::time::timeout(
            FIELD_TIMEOUT,
            typing
                .field
                .wait_for(|field| field.focused && field.preedit),
        )
        .await
        .is_ok();
        if ready {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        if let Err(error) = typing.usable() {
            typing.give_back().await;
            return Err(error);
        }
        Ok(typing)
    }

    fn usable(&self) -> Result<(), String> {
        self.field.borrow().usable()
    }

    /// Shows `text` in place of what was shown.
    pub async fn show(&mut self, text: &str) -> Result<(), String> {
        self.usable()?;
        self.preedit(&crate::typing::one_line(text)).await
    }

    async fn preedit(&self, text: &str) -> Result<(), String> {
        let chars = text.chars().count() as u32;
        // Mode 0 drops the words, rather than commit them, if the focus goes.
        self.emit(
            "UpdatePreeditText",
            &(ibus_text(text, true), chars, chars > 0, 0u32),
        )
        .await
    }

    /// Puts `text` in the field in place of what is shown. `false` when it
    /// didn't, and then nothing is shown any more. One line only: see
    /// [`crate::typing::Typing::commit`].
    pub async fn commit(self, text: &str) -> bool {
        let one_line = !text.trim().is_empty() && !text.contains(['\n', '\r']);
        let usable = one_line && self.usable().is_ok();
        let cleared = self.preedit("").await.is_ok();
        let committed = usable
            && cleared
            && self
                .emit("CommitText", &(ibus_text(text, false),))
                .await
                .is_ok();
        self.give_back().await;
        committed
    }

    /// Removes what is shown.
    pub async fn cancel(self) {
        let _ = self.preedit("").await;
        self.give_back().await;
    }

    async fn emit<B>(&self, signal: &str, body: &B) -> Result<(), String>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.bus
            .emit_signal(None::<&str>, ENGINE_PATH, ENGINE, signal, body)
            .await
            .map_err(|error| error.to_string())
    }

    /// Makes the previous engine the current one again. IBus drops whichever
    /// is current when an engine's program goes away, so it is asked once
    /// more after this one's connection is closed.
    async fn give_back(self) {
        let previous = self.previous.as_str();
        let first = call(&self.control, "SetGlobalEngine", &previous).await;
        let name = self.bus.unique_name().map(|name| name.to_string());
        let _ = self.bus.close().await;
        for _ in 0..20 {
            if !name_has_owner(&self.control, name.as_deref()).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let again = call(&self.control, "SetGlobalEngine", &previous).await;
        if let Err(error) = first.and(again) {
            tracing::warn!(%error, "could not give IBus its engine back");
        }
    }
}

async fn name_has_owner(bus: &Connection, name: Option<&str>) -> bool {
    let Some(Ok(name)) = name.map(zbus::names::BusName::try_from) else {
        return false;
    };
    let has = async {
        zbus::fdo::DBusProxy::new(bus)
            .await?
            .name_has_owner(name)
            .await
    };
    has.await.unwrap_or(false)
}

async fn connect(address: &str) -> Result<Connection, String> {
    let connecting = async {
        zbus::connection::Builder::address(address)?
            .method_timeout(CALL_TIMEOUT)
            .build()
            .await
    };
    match tokio::time::timeout(CALL_TIMEOUT, connecting).await {
        Ok(connected) => connected.map_err(|error| error.to_string()),
        Err(_) => Err("IBus did not answer".into()),
    }
}

async fn call<B>(bus: &Connection, method: &str, body: &B) -> Result<(), String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    bus.call_method(Some(BUS), BUS_PATH, Some(BUS), method, body)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The name of the engine that types now, wherever IBus runs; `None` when it doesn't tell.
pub async fn active_engine() -> Option<String> {
    for address in addresses() {
        if let Ok(bus) = connect(&address).await {
            return global_engine(&bus).await.ok();
        }
    }
    None
}

/// The name of the engine that types now.
async fn global_engine(bus: &Connection) -> Result<String, String> {
    let reply = bus
        .call_method(
            Some(BUS),
            BUS_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(BUS, "GlobalEngine"),
        )
        .await
        .map_err(|error| error.to_string())?;
    let value: OwnedValue = reply
        .body()
        .deserialize()
        .map_err(|error| error.to_string())?;
    engine_name(&value).ok_or_else(|| "IBus has no engine".into())
}

/// An `IBusEngineDesc` is its type name, its attachments, then its name.
fn engine_name(value: &Value<'_>) -> Option<String> {
    let description = match value {
        Value::Value(inner) => return engine_name(inner),
        Value::Structure(description) => description,
        _ => return None,
    };
    match description.fields().get(2)? {
        Value::Str(name) if !name.is_empty() => Some(name.to_string()),
        _ => None,
    }
}

fn attachments() -> HashMap<String, Value<'static>> {
    HashMap::new()
}

/// An `IBusText`, underlined while it is only shown.
fn ibus_text(text: &str, underlined: bool) -> Value<'static> {
    let chars = text.chars().count() as u32;
    let mut attributes: Vec<Value<'static>> = Vec::new();
    if underlined && chars > 0 {
        // `IBUS_ATTR_TYPE_UNDERLINE`, `IBUS_ATTR_UNDERLINE_SINGLE`.
        attributes.push(Value::from(Structure::from((
            "IBusAttribute",
            attachments(),
            1u32,
            1u32,
            0u32,
            chars,
        ))));
    }
    let attributes = Value::from(Structure::from(("IBusAttrList", attachments(), attributes)));
    Value::from(Structure::from((
        "IBusText",
        attachments(),
        Str::from(text.to_owned()),
        attributes,
    )))
}

/// The `IBusComponent` that offers this engine.
fn component() -> Value<'static> {
    let engine = zbus::zvariant::StructureBuilder::new()
        .add_field("IBusEngineDesc")
        .add_field(attachments());
    // The name, long name, description, language, license, author, icon and
    // layout.
    let engine = [
        NAME,
        "Librelog dictation",
        "Types what you dictate, while you dictate it",
        "other",
        "AGPL-3.0-or-later",
        "Librelog",
        "",
        "default",
    ]
    .into_iter()
    .fold(engine, |engine, text| engine.add_field(text))
    // Its rank, then its hotkeys, symbol, setup, layout variant and option,
    // version, text domain and icon property.
    .add_field(0u32);
    let engine = std::iter::repeat_n("", 8)
        .fold(engine, |engine, text| engine.add_field(text))
        .build()
        .expect("the engine has fields");
    let component = zbus::zvariant::StructureBuilder::new()
        .add_field("IBusComponent")
        .add_field(attachments());
    // The name, description, version, license, author, homepage, command and
    // text domain.
    [
        "com.librelog.Dictation",
        "Librelog dictation",
        "",
        "AGPL-3.0-or-later",
        "Librelog",
        "",
        "",
        "",
    ]
    .into_iter()
    .fold(component, |component, text| component.add_field(text))
    .add_field(Vec::<Value<'static>>::new())
    .add_field(vec![Value::from(engine)])
    .build()
    .expect("the component has fields")
    .into()
}

/// Where this session's IBus may listen, most recent first: it writes its
/// address to a file named after the machine and display.
fn addresses() -> Vec<String> {
    if let Some(address) = std::env::var("IBUS_ADDRESS")
        .ok()
        .filter(|address| !address.is_empty())
    {
        return vec![address];
    }
    let Some(config) = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".config")))
    else {
        return Vec::new();
    };
    let Ok(files) = std::fs::read_dir(config.join("ibus/bus")) else {
        return Vec::new();
    };
    let displays: Vec<String> = ["WAYLAND_DISPLAY", "DISPLAY"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .map(|display| display_suffix(&display))
        .collect();
    let mut found: Vec<_> = files
        .flatten()
        .filter(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            displays.iter().any(|display| name.ends_with(display))
        })
        .filter_map(|file| {
            let modified = file.metadata().ok()?.modified().ok()?;
            let address = address_in(&std::fs::read_to_string(file.path()).ok()?)?;
            Some((modified, address))
        })
        .collect();
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    found.into_iter().map(|(_, address)| address).collect()
}

/// How IBus ends the file's name: `-unix-wayland-0`, or `-unix-0` for `:0.0`.
fn display_suffix(display: &str) -> String {
    let number = display.strip_prefix(':').map_or(display, |number| {
        number.split_once('.').map_or(number, |(number, _)| number)
    });
    format!("-unix-{number}")
}

fn address_in(file: &str) -> Option<String> {
    file.lines()
        .find_map(|line| line.strip_prefix("IBUS_ADDRESS="))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_file_is_found_by_its_display() {
        assert_eq!(display_suffix("wayland-0"), "-unix-wayland-0");
        assert_eq!(display_suffix(":1.0"), "-unix-1");
        assert_eq!(
            address_in(
                "# made by ibus-daemon\nIBUS_ADDRESS=unix:path=/run/a,guid=1\nIBUS_DAEMON_PID=3\n"
            )
            .as_deref(),
            Some("unix:path=/run/a,guid=1")
        );
    }
}
