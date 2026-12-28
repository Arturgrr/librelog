//! What the TypeScript side reads of the table. A test fails when a file no longer matches it;
//! `UPDATE_SETTINGS=1 cargo test -p settings-core` writes them.

use std::fmt::Write;
use std::path::Path;

use serde_json::{Value, json};
use settings_core::{DEFINITIONS, DefaultValue, Definition, EDITABLE, Kind, Rule, Source};

fn check(name: &str, contents: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/settings");
    let path = path.join(name);
    if std::env::var_os("UPDATE_SETTINGS").is_some() {
        std::fs::write(&path, contents).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed.replace("\r\n", "\n") == contents,
        "{name} is out of date: run `UPDATE_SETTINGS=1 cargo test -p settings-core`"
    );
}

fn kind(definition: &Definition) -> &'static str {
    match definition.kind {
        Kind::Boolean => "boolean",
        Kind::Number => "number",
        Kind::String => "string",
    }
}

fn default(value: DefaultValue) -> String {
    let text = |text: &str| Value::from(text).to_string();
    match value {
        DefaultValue::Boolean(value) => value.to_string(),
        DefaultValue::Number(value) => value.to_string(),
        DefaultValue::Text(value) => text(value),
        DefaultValue::PerSystem {
            macos,
            windows,
            other,
        } => format!(
            "perSystem({}, {}, {})",
            text(macos),
            text(windows),
            text(other)
        ),
    }
}

#[test]
fn the_typescript_definitions_match_the_table() {
    let mut out = String::from(
        "// Written by `UPDATE_SETTINGS=1 cargo test -p settings-core` from
// crates/settings-core/src/table.rs. Do not edit.

const userAgent =
  typeof navigator === \"undefined\" ? \"\" : navigator.userAgent;

const perSystem = (macos: string, windows: string, other: string): string =>
  userAgent.includes(\"Macintosh\")
    ? macos
    : userAgent.includes(\"Windows\")
      ? windows
      : other;

export const SETTING_DEFINITIONS = {
",
    );
    for definition in DEFINITIONS {
        let [section, name] = definition.path;
        writeln!(out, "  {}: {{", definition.key).unwrap();
        writeln!(out, "    type: \"{}\",", kind(definition)).unwrap();
        writeln!(out, "    path: [\"{section}\", \"{name}\"],").unwrap();
        if let Some(value) = definition.default {
            let (value, kind) = (default(value), kind(definition));
            writeln!(out, "    default: {value} as {kind},").unwrap();
        }
        if definition.is_synced {
            out.push_str("    synced: true,\n");
        }
        out.push_str("  },\n");
    }
    out.push_str("} as const;\n\n// Text settings that hold a JSON array.\n");
    out.push_str("export const LIST_SETTING_KEYS = [\n");
    for definition in DEFINITIONS.iter().filter(|entry| entry.is_list) {
        writeln!(out, "  \"{}\",", definition.key).unwrap();
    }
    out.push_str("] as const;\n");
    check("schema.gen.ts", &out);
}

#[test]
fn the_list_of_settings_the_chat_may_change_matches_the_table() {
    let entries: Vec<_> = EDITABLE
        .iter()
        .map(|editable| {
            let definition = editable.definition();
            let mut fields = vec![
                ("key", editable.key.into()),
                ("type", kind(definition).into()),
            ];
            match editable.rule {
                Rule::Toggle => {}
                Rule::Range { min, max } => {
                    fields.extend([("min", whole(min)), ("max", whole(max))]);
                }
                Rule::Whole { min, max } => fields.extend([
                    ("min", whole(min)),
                    ("max", whole(max)),
                    ("integer", true.into()),
                ]),
                Rule::OneOf(options) => fields.push(("options", options.into())),
            }
            if definition.is_synced {
                fields.push(("synced", true.into()));
            }
            fields.push(("default", definition.default_value().unwrap()));
            fields.push(("description", editable.description.into()));
            let fields: Vec<_> = fields
                .iter()
                .map(|(name, value)| format!("    \"{name}\": {}", inline(value)))
                .collect();
            format!("  {{\n{}\n  }}", fields.join(",\n"))
        })
        .collect();
    check(
        "agent-editable.json",
        &format!("[\n{}\n]\n", entries.join(",\n")),
    );
}

fn whole(value: f64) -> Value {
    serde_json::from_str(&value.to_string()).unwrap()
}

fn inline(value: &Value) -> String {
    match value {
        Value::Array(values) => {
            let values: Vec<_> = values.iter().map(inline).collect();
            format!("[{}]", values.join(", "))
        }
        value => value.to_string(),
    }
}

/// How stored values read, for `normalize.test.ts` to hold the app's own reading to.
#[test]
fn stored_values_read_as_the_app_reads_them() {
    let keys = [
        "auto_summary",
        "floating_bar_opacity",
        "theme",
        "spoken_languages",
        "personalization_dictionary_replacements",
        "audio_retention",
    ];
    let values = [
        json!(null),
        json!(true),
        json!(false),
        json!(0),
        json!(0.5),
        json!(""),
        json!("dark"),
        json!("true"),
        json!("oneWeek"),
        json!("forever"),
        json!("[]"),
        json!("[\"en\", \"pt\"]"),
        json!("{\"en\":1}"),
        json!("en, pt,, "),
        json!("[\"en\","),
        json!([]),
        json!(["en", 1]),
        json!({ "en": 1 }),
    ];
    let mut lines = Vec::new();
    for key in keys {
        for value in &values {
            let read = |source| settings_core::setting(key).normalize(value, source);
            let case = json!([key, value, read(Source::Row), read(Source::OldFile)]);
            lines.push(format!("  {case}"));
        }
    }
    check(
        "normalize.cases.gen.json",
        &format!("[\n{}\n]\n", lines.join(",\n")),
    );
}
