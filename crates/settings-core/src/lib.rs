//! Every setting of the app: its key, where the old settings file kept it, its type and its
//! default, and which of them agents may change.
//!
//! [`DEFINITIONS`] is the only place a setting is declared. `tests/generated.rs` writes the
//! TypeScript the app reads and the list of settings its chat may change; the CLI and the plugins
//! that read settings without the app use this crate.

mod definition;
mod editable;
mod table;

pub use definition::{DefaultValue, Definition, Kind, Source, System};
pub use editable::{EDITABLE, Editable, Rule};
pub use table::DEFINITIONS;

pub fn find(key: &str) -> Option<&'static Definition> {
    DEFINITIONS.iter().find(|definition| definition.key == key)
}

/// The definition of a setting the code names itself.
///
/// # Panics
/// When there is none.
pub fn setting(key: &str) -> &'static Definition {
    find(key).unwrap_or_else(|| panic!("there is no setting `{key}`"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn each_key_is_declared_once_with_a_default_it_accepts() {
        let mut keys = HashSet::new();
        for definition in DEFINITIONS {
            assert!(keys.insert(definition.key), "{} is twice", definition.key);
            for system in [System::Macos, System::Windows, System::Other] {
                if let Some(default) = definition.default_on(system) {
                    assert_eq!(
                        definition.normalize(&default, Source::Row),
                        Some(default),
                        "{}",
                        definition.key
                    );
                }
            }
        }
    }

    #[test]
    fn an_editable_setting_accepts_its_default() {
        for editable in EDITABLE {
            let default = editable.definition().default_value().unwrap();
            let text = match &default {
                Value::String(text) => text.clone(),
                value => value.to_string(),
            };
            assert_eq!(editable.parse(&text), Ok(default), "{}", editable.key);
        }
    }

    #[test]
    fn an_editable_setting_refuses_what_its_rule_leaves_out() {
        let parse = |key: &str, raw: &str| {
            let editable = EDITABLE.iter().find(|entry| entry.key == key).unwrap();
            editable.parse(raw)
        };
        assert_eq!(parse("dictation_sound_volume", " 40 "), Ok(json!(40)));
        assert_eq!(
            parse("dictation_sound_volume", "4.5"),
            Err("a whole number from 0 to 100".into())
        );
        assert!(parse("dictation_sound_volume", "101").is_err());
        assert_eq!(parse("floating_bar_opacity", "0.5"), Ok(json!(0.5)));
        assert!(parse("floating_bar_opacity", "NaN").is_err());
        assert_eq!(parse("auto_summary", "false"), Ok(json!(false)));
        assert!(parse("auto_summary", "no").is_err());
        assert_eq!(
            parse("theme", "blue"),
            Err("one of: system, light, dark".into())
        );
    }
}
