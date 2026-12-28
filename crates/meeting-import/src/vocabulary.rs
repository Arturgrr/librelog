//! The words and replacements other dictation apps were taught.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::local::{Copy, field, superwhisper_folders};
use crate::{Error, LocalApp, Result, TextReplacement};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportedVocabulary {
    pub terms: Vec<String>,
    pub replacements: Vec<TextReplacement>,
}

impl ImportedVocabulary {
    fn term(&mut self, term: Option<String>) {
        self.terms.extend(term);
    }

    fn replacement(&mut self, shortcut: Option<String>, phrase: Option<String>) {
        if let (Some(shortcut), Some(phrase)) = (shortcut, phrase) {
            self.replacements.push(TextReplacement { shortcut, phrase });
        }
    }
}

pub async fn read_vocabulary(app: LocalApp) -> Result<ImportedVocabulary> {
    match app {
        LocalApp::WisprFlow => wispr_flow(&app.file("flow.sqlite")?).await,
        LocalApp::Superwhisper => {
            let files: Vec<PathBuf> = superwhisper_folders()
                .await
                .iter()
                .filter_map(|recordings| recordings.parent())
                .map(|folder| folder.join("settings/settings.json"))
                .filter(|path| path.is_file())
                .collect();
            if files.is_empty() {
                return Err(Error::NotFound(app.name()));
            }
            let mut found = ImportedVocabulary::default();
            for file in files {
                superwhisper(&json(&file).await?, &mut found);
            }
            Ok(found)
        }
        LocalApp::VoiceInk => voice_ink(&app.file("dictionary.store")?).await,
        LocalApp::Handy => Ok(handy(&json(&app.file("settings_store.json")?).await?)),
        LocalApp::OpenWhispr => open_whispr(&app.file("transcriptions.db")?).await,
    }
}

async fn json(file: &Path) -> Result<Value> {
    serde_json::from_slice(&tokio::fs::read(file).await?)
        .map_err(|error| Error::Damaged(error.to_string()))
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// A word has no replacement, a word it corrects has one, and a snippet is a
/// phrase that writes a longer text.
async fn wispr_flow(database: &Path) -> Result<ImportedVocabulary> {
    let mut copy = Copy::of(database).await?;
    let rows = copy
        .rows("Dictionary", &["phrase"], &["replacement", "isDeleted"])
        .await?;
    copy.close().await;
    let mut found = ImportedVocabulary::default();
    for row in rows.unwrap_or_default() {
        if field(&row, "isDeleted").is_some_and(|deleted| deleted != "0") {
            continue;
        }
        let phrase = field(&row, "phrase");
        match field(&row, "replacement") {
            Some(written) if phrase.as_ref() != Some(&written) => {
                found.replacement(phrase, Some(written));
            }
            _ => found.term(phrase),
        }
    }
    Ok(found)
}

/// `settings/settings.json`, which its documentation names without saying what
/// is in it: words in `vocabulary`, and `original` and `with` in
/// `replacements`, as people's own copies of it show.
fn superwhisper(settings: &Value, found: &mut ImportedVocabulary) {
    for term in settings["vocabulary"].as_array().into_iter().flatten() {
        found.term(text(term));
    }
    for entry in settings["replacements"].as_array().into_iter().flatten() {
        found.replacement(text(&entry["original"]), text(&entry["with"]));
    }
}

/// SwiftData's store of `VocabularyWord` and `WordReplacement` in
/// https://github.com/Beingpax/VoiceInk/tree/main/VoiceInk/Infrastructure/Persistence/Models
async fn voice_ink(database: &Path) -> Result<ImportedVocabulary> {
    let mut copy = Copy::of(database).await?;
    let words = copy.rows("ZVOCABULARYWORD", &["ZWORD"], &[]).await?;
    let replacements = copy
        .rows(
            "ZWORDREPLACEMENT",
            &["ZORIGINALTEXT", "ZREPLACEMENTTEXT"],
            &[],
        )
        .await?;
    copy.close().await;
    let mut found = ImportedVocabulary::default();
    for row in words.unwrap_or_default() {
        found.term(field(&row, "ZWORD"));
    }
    for row in replacements.unwrap_or_default() {
        // One entry holds every phrase that writes the same text.
        for original in field(&row, "ZORIGINALTEXT").unwrap_or_default().split(',') {
            let original = original.trim();
            found.replacement(
                (!original.is_empty()).then(|| original.to_owned()),
                field(&row, "ZREPLACEMENTTEXT"),
            );
        }
    }
    Ok(found)
}

/// https://github.com/cjpais/Handy/blob/main/src-tauri/src/settings.rs
fn handy(store: &Value) -> ImportedVocabulary {
    ImportedVocabulary {
        terms: store["settings"]["custom_words"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(text)
            .collect(),
        replacements: Vec::new(),
    }
}

/// https://github.com/OpenWhispr/openwhispr/blob/main/src/helpers/database.js
async fn open_whispr(database: &Path) -> Result<ImportedVocabulary> {
    let mut copy = Copy::of(database).await?;
    let words = copy
        .rows("custom_dictionary", &["word"], &["deleted_at"])
        .await?;
    let snippets = copy
        .rows("snippets", &["trigger", "replacement"], &["deleted_at"])
        .await?;
    copy.close().await;
    let mut found = ImportedVocabulary::default();
    for row in words.unwrap_or_default() {
        if field(&row, "deleted_at").is_none() {
            found.term(field(&row, "word"));
        }
    }
    for row in snippets.unwrap_or_default() {
        if field(&row, "deleted_at").is_none() {
            found.replacement(field(&row, "trigger"), field(&row, "replacement"));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::tests::database;

    fn vocabulary(terms: &[&str], replacements: &[(&str, &str)]) -> ImportedVocabulary {
        ImportedVocabulary {
            terms: terms.iter().map(|term| (*term).to_owned()).collect(),
            replacements: replacements
                .iter()
                .map(|(shortcut, phrase)| TextReplacement {
                    shortcut: (*shortcut).to_owned(),
                    phrase: (*phrase).to_owned(),
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn each_database_gives_its_words_and_replacements_without_deleted_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let _wispr = database(
            &path("flow.sqlite"),
            &[
                "CREATE TABLE Dictionary (id TEXT, phrase TEXT, replacement TEXT,
                 isDeleted TINYINT(1), isSnippet TINYINT(1))",
                "INSERT INTO Dictionary VALUES ('a', 'Librelog', NULL, 0, 0),
                 ('b', 'libre log', 'Librelog', 0, 0), ('c', 'my address', '1 Main St', 0, 1),
                 ('d', 'old', NULL, 1, 0)",
            ],
        )
        .await;
        assert_eq!(
            wispr_flow(&path("flow.sqlite")).await.unwrap(),
            vocabulary(
                &["Librelog"],
                &[("libre log", "Librelog"), ("my address", "1 Main St")]
            )
        );

        let _voice_ink = database(
            &path("dictionary.store"),
            &[
                "CREATE TABLE ZVOCABULARYWORD (ZDATEADDED TIMESTAMP, ZWORD VARCHAR)",
                "INSERT INTO ZVOCABULARYWORD VALUES (0, 'Librelog')",
                "CREATE TABLE ZWORDREPLACEMENT (ZORIGINALTEXT VARCHAR, ZREPLACEMENTTEXT VARCHAR)",
                "INSERT INTO ZWORDREPLACEMENT VALUES ('libre log, liberlog', 'Librelog')",
            ],
        )
        .await;
        assert_eq!(
            voice_ink(&path("dictionary.store")).await.unwrap(),
            vocabulary(
                &["Librelog"],
                &[("libre log", "Librelog"), ("liberlog", "Librelog")]
            )
        );

        // One from before it had snippets.
        let _open_whispr = database(
            &path("transcriptions.db"),
            &[
                "CREATE TABLE custom_dictionary (id INTEGER, word TEXT, deleted_at TEXT)",
                "INSERT INTO custom_dictionary VALUES (1, 'Librelog', NULL), (2, 'old', 'x')",
            ],
        )
        .await;
        assert_eq!(
            open_whispr(&path("transcriptions.db")).await.unwrap(),
            vocabulary(&["Librelog"], &[])
        );
    }

    #[test]
    fn settings_files_give_their_words_and_skip_what_is_not_one() {
        let mut found = ImportedVocabulary::default();
        superwhisper(
            &serde_json::json!({
                "vocabulary": ["Librelog", " ", 3],
                "replacements": [{ "id": "1", "original": "libre log", "with": "Librelog" }, {}],
            }),
            &mut found,
        );
        assert_eq!(
            found,
            vocabulary(&["Librelog"], &[("libre log", "Librelog")])
        );
        assert_eq!(
            handy(&serde_json::json!({ "settings": { "custom_words": ["Librelog"] } })),
            vocabulary(&["Librelog"], &[])
        );
        assert_eq!(handy(&Value::Null), vocabulary(&[], &[]));
    }
}
