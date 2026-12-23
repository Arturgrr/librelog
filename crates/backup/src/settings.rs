//! Which settings a backup holds, and how a list setting takes the entries it
//! is missing.

use serde_json::Value;

/// Left out of every backup, and refused from a file that has them: what
/// holds secrets, runs programs, opens ports or sends data somewhere, and
/// what describes this computer or is state rather than a choice.
const LEFT_OUT: &[&str] = &[
    // Commands, servers and addresses, which can also carry passwords.
    "external_hooks_enabled",
    "hook_before_meeting",
    "hook_after_meeting",
    "hook_before_dictation",
    "hook_after_dictation",
    "chat_mcp_servers",
    "network_proxy",
    "network_proxy_url",
    "local_transcription_api_enabled",
    "local_transcription_api_port",
    "local_transcription_api_max_upload_mb",
    "local_transcription_api_allowed_origins",
    "mcp_http_enabled",
    "mcp_http_port",
    // Copies of old settings files, which can hold API keys in plain text.
    "legacy_settings_document",
    "legacy_main_values_document",
    // This computer's library, devices and system settings.
    "cloudsync_workspace_binding",
    "cloud_sync_enabled",
    "telemetry_consent",
    "microphone_device",
    "microphone_input_channels",
    "microphone_priority",
    "dictation_clamshell_microphone",
    "dictation_sound_output",
    "local_stt_device",
    "local_stt_speed_test",
    "capture_replace_system_shortcuts",
    "capture_shortcuts_before_replace",
    // What the app wrote down about its own runs.
    "automation_markdown_export_files",
    "dictation_mode_restore",
];

/// Settings holding the path of a file or folder: taken only where it exists.
const PATHS: &[&str] = &[
    "export_directory",
    "capture_folder",
    "automation_markdown_export_directory",
    "automation_markdown_mirror_directory",
    "watched_folder_path",
    "coding_agent_folder",
    "dictation_output_file",
    "local_stt_model_path",
];

/// Settings that are a list the person adds to, and what names an entry
/// ("" when the entry itself does). A restore adds the entries that are
/// missing instead of leaving the whole list out.
const LISTS: &[(&str, &str)] = &[
    ("personalization_dictionary_terms", ""),
    ("personalization_dictionary_sounds_like", "term"),
    ("personalization_dictionary_disabled", "term"),
    ("personalization_dictionary_replacements", "from"),
    ("dictation_custom_symbols", ""),
    ("dictation_presets", "id"),
    ("dictation_cleanup_prompts", "id"),
    ("dictation_scripts", "id"),
    ("dictation_modes", "id"),
    ("automation_workflows", "id"),
    ("automation_workflows_extended", "id"),
    ("chat_saved_prompts", "id"),
    ("chat_skills", "id"),
    ("knowledge_base_topics", "title"),
    ("scratchpad_tabs", "id"),
];

const TERMS: &str = "personalization_dictionary_terms";
const DISABLED_TERMS: &str = "personalization_dictionary_disabled";

/// Lists that share their entries: one that is in the other list is there
/// already, and stays where the person has it.
const SHARED: &[(&str, &str)] = &[
    (TERMS, DISABLED_TERMS),
    ("automation_workflows", "automation_workflows_extended"),
];

/// Whether the row `id` of `app_settings` is a setting a backup may hold.
/// The table also keeps state under ids with a colon, such as
/// `capture_lifecycle_pending:<note>`; of those only AI providers count.
pub(crate) fn is_kept(id: &str) -> bool {
    let provider = ["llm:", "stt:"]
        .iter()
        .find_map(|prefix| id.strip_prefix(prefix));
    let name = provider.unwrap_or(id);
    !name.is_empty()
        && name.len() <= 128
        && name.chars().all(|c| {
            c.is_ascii_alphanumeric() || c == '_' || (provider.is_some() && "-.".contains(c))
        })
        && !LEFT_OUT.contains(&id)
        && !id.ends_with("_last_run")
}

fn names_a_secret(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    [
        "apikey",
        "secret",
        "password",
        "passphrase",
        "accesstoken",
        "refreshtoken",
        "authtoken",
        "bearer",
        "authorization",
        "credential",
        "privatekey",
    ]
    .iter()
    .any(|word| key.contains(word))
        || key == "token"
        || key == "headers"
        || key == "env"
}

/// `value` without anything named like a secret, and without the user name,
/// password and query of web addresses kept under `…url`.
fn without_secrets(value: Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(key, _)| !names_a_secret(key))
                .map(|(key, value)| {
                    let value = match value {
                        Value::String(text) if key.to_ascii_lowercase().ends_with("url") => {
                            Value::String(plain_address(&text))
                        }
                        value => without_secrets(value),
                    };
                    (key, value)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(without_secrets).collect()),
        value => value,
    }
}

fn plain_address(address: &str) -> String {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    match address.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest
                .find('/')
                .map_or((rest, ""), |slash| rest.split_at(slash));
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
            format!("{scheme}://{host}{path}")
        }
        None => address.to_owned(),
    }
}

/// The setting as it may be written to a backup, or `None` when it must stay
/// out. Settings that hold JSON do so as text inside the JSON value.
pub(crate) fn sanitize(id: &str, value_json: &str) -> Option<String> {
    if !is_kept(id) {
        return None;
    }
    let value: Value = serde_json::from_str(value_json).ok()?;
    let clean = match value {
        Value::Null => return None,
        Value::String(text) => {
            if names_a_secret(id) && !text.is_empty() {
                return None;
            }
            match serde_json::from_str::<Value>(&text) {
                Ok(inner @ (Value::Object(_) | Value::Array(_))) => {
                    let clean = without_secrets(inner.clone());
                    Value::String(if clean == inner {
                        text
                    } else {
                        clean.to_string()
                    })
                }
                _ => Value::String(text),
            }
        }
        value => without_secrets(value),
    };
    Some(clean.to_string())
}

/// What restoring the setting `id` writes, given the value there is now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Nothing is missing.
    Keep,
    /// The setting isn't there: write this value.
    Insert(String),
    /// A list lacks this many of the backup's entries: write this value.
    Extend(String, u32),
}

/// `other` gives the value of another setting there is now.
pub(crate) fn change(
    id: &str,
    backup: &str,
    current: Option<&str>,
    other: &impl Fn(&str) -> Option<String>,
) -> Change {
    // A file can be written by anyone, so it goes through the same filter.
    let Some(backup) = sanitize(id, backup) else {
        return Change::Keep;
    };
    if PATHS.contains(&id) && !path_exists(&backup) {
        return Change::Keep;
    }
    let incoming = list_key(id).and_then(|key| Some((key, List::parse(&backup)?)));
    let Some((key, incoming)) = incoming else {
        return match current {
            Some(_) => Change::Keep,
            None => Change::Insert(backup),
        };
    };
    let mut list = match current.map(List::parse) {
        None => List {
            entries: Vec::new(),
            ..incoming.clone()
        },
        Some(Some(list)) => list,
        // Something this version can't read is there: leave it be.
        Some(None) => return Change::Keep,
    };
    let mut names: Vec<String> = list
        .entries
        .iter()
        .filter_map(|entry| name(entry, key))
        .collect();
    let shared = SHARED.iter().find_map(|(a, b)| match id {
        id if id == *a => Some(*b),
        id if id == *b => Some(*a),
        _ => None,
    });
    if let Some(shared) = shared
        && let Some(list) = other(shared).as_deref().and_then(List::parse)
    {
        let key = list_key(shared).unwrap_or_default();
        names.extend(list.entries.iter().filter_map(|entry| name(entry, key)));
    }
    let mut added = 0;
    for mut entry in incoming.entries {
        let Some(name) = name(&entry, key) else {
            continue;
        };
        if names.contains(&name) {
            continue;
        }
        // Whether a script may use the network is asked again here.
        if id == "dictation_scripts"
            && let Some(script) = entry.as_object_mut()
        {
            script.insert("approved".into(), Value::Null);
        }
        names.push(name);
        list.entries.push(entry);
        added += 1;
    }
    if added == 0 {
        return Change::Keep;
    }
    Change::Extend(list.write(), added)
}

fn list_key(id: &str) -> Option<&'static str> {
    LISTS
        .iter()
        .find(|(list, _)| *list == id)
        .map(|(_, key)| *key)
}

/// The value of a list setting: `[…]` or `{"workflows": […], …}`, as JSON or
/// as JSON inside a text.
#[derive(Clone)]
struct List {
    entries: Vec<Value>,
    around: Option<serde_json::Map<String, Value>>,
    in_text: bool,
}

const WRAPPED: &str = "workflows";

impl List {
    fn parse(value_json: &str) -> Option<Self> {
        let (value, in_text) = match serde_json::from_str(value_json).ok()? {
            Value::String(text) if text.trim().is_empty() => (Value::Array(Vec::new()), true),
            Value::String(text) => (serde_json::from_str(&text).ok()?, true),
            value => (value, false),
        };
        match value {
            Value::Array(entries) => Some(Self {
                entries,
                around: None,
                in_text,
            }),
            Value::Object(mut around) => match around.remove(WRAPPED)? {
                Value::Array(entries) => Some(Self {
                    entries,
                    around: Some(around),
                    in_text,
                }),
                _ => None,
            },
            _ => None,
        }
    }

    fn write(self) -> String {
        let entries = Value::Array(self.entries);
        let value = match self.around {
            Some(mut around) => {
                around.insert(WRAPPED.into(), entries);
                Value::Object(around)
            }
            None => entries,
        };
        if self.in_text {
            Value::String(value.to_string()).to_string()
        } else {
            value.to_string()
        }
    }
}

fn name(entry: &Value, key: &str) -> Option<String> {
    let name = if key.is_empty() {
        entry.as_str()
    } else {
        entry.get(key)?.as_str()
    };
    name.map(|name| name.trim().to_lowercase())
        .filter(|name| !name.is_empty())
}

fn path_exists(value_json: &str) -> bool {
    match serde_json::from_str(value_json) {
        Ok(Value::String(path)) if path.is_empty() => true,
        Ok(Value::String(path)) => std::path::Path::new(&path).exists(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_what_runs_or_sends_never_reach_a_backup() {
        for id in [
            "legacy_settings_document",
            "chat_mcp_servers",
            "hook_after_meeting",
            "network_proxy_url",
            "cloudsync_workspace_binding",
            "capture_lifecycle_pending:note",
            "automation_markdown_export_last_run",
        ] {
            assert_eq!(sanitize(id, "\"x\""), None, "{id}");
        }
        assert_eq!(
            sanitize(
                "llm:openai",
                r#"{"type":"llm","base_url":"https://me:pw@host/v1?key=k","api_key":"sk-1"}"#
            )
            .unwrap(),
            r#"{"base_url":"https://host/v1","type":"llm"}"#
        );
        // JSON kept as text is looked into too.
        let nested = Value::String(r#"[{"id":"1","apiKey":"sk-2"}]"#.into()).to_string();
        assert!(!sanitize("chat_skills", &nested).unwrap().contains("sk-2"));
        assert_eq!(
            sanitize("custom_summary_instructions_token_aware", "true").unwrap(),
            "true"
        );
    }

    #[test]
    fn a_list_takes_only_the_entries_it_lacks() {
        let list = |json: &str| Value::String(json.into()).to_string();
        let none = |_: &str| None;
        let current = list(r#"["Acme"]"#);
        let backup = list(r#"["acme","Zeta"]"#);
        let Change::Extend(value, 1) = change(TERMS, &backup, Some(&current), &none) else {
            panic!("one term is missing");
        };
        assert_eq!(value, list(r#"["Acme","Zeta"]"#));
        assert_eq!(change(TERMS, &backup, Some(&value), &none), Change::Keep);
        // A term turned off here is not turned on by a backup.
        let disabled = list(r#"[{"term":"Zeta","soundsLike":[]}]"#);
        assert_eq!(
            change(TERMS, &backup, Some(&current), &|id| (id == DISABLED_TERMS)
                .then(|| disabled.clone())),
            Change::Keep
        );
        // The knowledge base's topics have a title and no id.
        let topics = list(r#"[{"title":"Acme"}]"#);
        assert_eq!(
            change("knowledge_base_topics", &topics, None, &none),
            Change::Extend(topics, 1)
        );
        // A plain setting is never replaced.
        assert_eq!(
            change("theme", "\"dark\"", Some("\"light\""), &none),
            Change::Keep
        );
        // A script from a file has to ask for the network again.
        let script = list(r#"[{"id":"s","source":"x","approved":"hash"}]"#);
        let Change::Extend(value, 1) = change("dictation_scripts", &script, None, &none) else {
            panic!("the script is missing");
        };
        assert!(!value.contains("hash"));
    }
}
