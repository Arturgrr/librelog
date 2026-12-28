use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Boolean,
    Number,
    String,
}

/// The systems whose defaults differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Macos,
    Windows,
    Other,
}

impl System {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DefaultValue {
    Boolean(bool),
    Number(f64),
    Text(&'static str),
    PerSystem {
        macos: &'static str,
        windows: &'static str,
        other: &'static str,
    },
}

/// Where a stored value was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The setting's own row in the database.
    Row,
    /// The settings file of older versions, which kept some lists as comma-separated text.
    OldFile,
}

#[derive(Debug, Clone, Copy)]
pub struct Definition {
    pub key: &'static str,
    /// Section and name in the settings file of older versions.
    pub path: [&'static str; 2],
    pub kind: Kind,
    pub default: Option<DefaultValue>,
    /// Text that holds a JSON array.
    pub is_list: bool,
    /// Stored in `synced_preferences` rather than `app_settings`.
    pub is_synced: bool,
}

impl Definition {
    pub fn default_value(&self) -> Option<Value> {
        self.default_on(System::current())
    }

    pub fn default_on(&self, system: System) -> Option<Value> {
        Some(match self.default? {
            DefaultValue::Boolean(value) => value.into(),
            DefaultValue::Number(value) => number_value(value),
            DefaultValue::Text(value) => value.into(),
            DefaultValue::PerSystem {
                macos,
                windows,
                other,
            } => match system {
                System::Macos => macos.into(),
                System::Windows => windows.into(),
                System::Other => other.into(),
            },
        })
    }

    /// The value the setting takes from what is stored, or `None` when that can't be one of its
    /// values and the setting reads as unset.
    ///
    /// `normalizeSettingValue` in `apps/desktop/src/settings/queries.ts` does the same for the
    /// app's live queries; `normalize.cases.gen.json` beside it holds both to the same answers.
    pub fn normalize(&self, value: &Value, source: Source) -> Option<Value> {
        if self.key == "audio_retention" {
            return audio_retention(value).map(Into::into);
        }
        if self.is_list {
            return list(value, source).map(Into::into);
        }
        let accepted = match self.kind {
            Kind::Boolean => value.is_boolean(),
            Kind::Number => value.is_number(),
            Kind::String => value.is_string(),
        };
        accepted.then(|| value.clone())
    }

    /// The setting's value in the settings file of older versions, not checked.
    pub fn in_old_file<'a>(&self, document: &'a Value) -> Option<&'a Value> {
        let [section, name] = self.path;
        document.get(section)?.get(name)
    }
}

pub(crate) fn number_value(value: f64) -> Value {
    if value.fract() == 0.0 {
        (value as i64).into()
    } else {
        value.into()
    }
}

/// Before the choice of how long, recordings were kept or not.
fn audio_retention(value: &Value) -> Option<&str> {
    match value {
        Value::Bool(false) => Some("none"),
        Value::Bool(true) => Some("forever"),
        Value::String(text) => matches!(
            text.as_str(),
            "none" | "oneDay" | "threeDays" | "oneWeek" | "oneMonth" | "forever"
        )
        .then_some(text),
        _ => None,
    }
}

fn list(value: &Value, source: Source) -> Option<String> {
    let text = match value {
        Value::Array(_) => return Some(value.to_string()),
        Value::String(text) => text,
        _ => return None,
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(_)) => Some(text.clone()),
        Err(_) if source == Source::OldFile && text.contains(',') => {
            let entries: Vec<_> = text
                .split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .collect();
            Some(Value::from(entries).to_string())
        }
        _ => None,
    }
}
