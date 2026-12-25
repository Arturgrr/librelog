//! What other apps keep on this computer: dictations, text replacements and
//! Apple Notes. Their files are only read, and a database is copied first, so
//! nothing of theirs is changed or locked.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteRow};
use sqlx::{Connection, Row};

use crate::{Error, ImportedMeeting, Result, Stop, document, folder_path, language_of};

/// An app read from its own files, with nothing to sign in to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LocalApp {
    WisprFlow,
    Superwhisper,
}

impl LocalApp {
    fn name(self) -> &'static str {
        match self {
            Self::WisprFlow => "Wispr Flow",
            Self::Superwhisper => "Superwhisper",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportedDictation {
    /// The same each time it is read, so importing again adds nothing.
    pub id: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub raw_text: String,
    pub final_text: String,
    pub app_name: Option<String>,
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TextReplacement {
    pub shortcut: String,
    pub phrase: String,
}

pub async fn read_dictations(app: LocalApp, stop: &Stop) -> Result<Vec<ImportedDictation>> {
    match app {
        LocalApp::WisprFlow => {
            let database = dirs::data_dir()
                .map(|dir| dir.join("Wispr Flow/flow.sqlite"))
                .filter(|path| path.is_file())
                .ok_or(Error::NotFound(app.name()))?;
            wispr_flow(&database).await
        }
        LocalApp::Superwhisper => {
            let folders: Vec<PathBuf> = superwhisper_folders()
                .await
                .into_iter()
                .filter(|folder| folder.is_dir())
                .collect();
            if folders.is_empty() {
                return Err(Error::NotFound(app.name()));
            }
            let stop = stop.clone();
            tokio::task::spawn_blocking(move || superwhisper(&folders, &stop))
                .await
                .map_err(|error| Error::Io(std::io::Error::other(error)))?
        }
    }
}

/// https://superwhisper.com/docs/get-started/interface-history and, for a
/// folder chosen in its settings, /docs/get-started/optimizing-with-ai
async fn superwhisper_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        return dirs::data_local_dir()
            .map(|dir| dir.join("com.superwhisper.app/recordings"))
            .into_iter()
            .collect();
    }
    let mut parents: Vec<PathBuf> = [dirs::home_dir(), dirs::document_dir()]
        .into_iter()
        .flatten()
        .collect();
    if cfg!(target_os = "macos")
        && let Ok(output) = tokio::process::Command::new("/usr/bin/defaults")
            .args(["read", "com.superduper.superwhisper", "appFolderDirectory"])
            .output()
            .await
        && output.status.success()
    {
        let chosen = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        if chosen.is_absolute() && !parents.contains(&chosen) {
            parents.push(chosen);
        }
    }
    parents
        .into_iter()
        .map(|dir| dir.join("superwhisper/recordings"))
        .collect()
}

/// Each recording is a folder with a `meta.json`: `rawResult` is what was
/// heard, `llmResult` what its AI made of it, and `result` what was pasted.
fn superwhisper(folders: &[PathBuf], stop: &Stop) -> Result<Vec<ImportedDictation>> {
    let mut dictations = Vec::new();
    for folder in folders {
        for entry in std::fs::read_dir(folder)?.flatten() {
            stop.check()?;
            let file = entry.path().join("meta.json");
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            let Ok(meta) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                continue;
            };
            let text = |name: &str| {
                meta[name]
                    .as_str()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
            };
            let raw = text("rawResult");
            let Some(written) = text("result").or(text("llmResult")).or(raw) else {
                continue;
            };
            let Some(created_at) = recorded(&entry.path(), &file) else {
                continue;
            };
            dictations.push(ImportedDictation {
                id: format!("superwhisper-{}", entry.file_name().to_string_lossy()),
                created_at,
                raw_text: raw.unwrap_or(written).to_owned(),
                final_text: written.to_owned(),
                app_name: None,
                language: None,
            });
        }
    }
    Ok(dictations)
}

async fn wispr_flow(database: &Path) -> Result<Vec<ImportedDictation>> {
    // Every column, so one that an older or newer version lacks is only empty.
    // Its audio and screenshots stay behind: they can be gigabytes.
    let mut copy = Copy::of(database).await?;
    let columns: Vec<String> = sqlx::query("SELECT name FROM pragma_table_info('History')")
        .fetch_all(&mut copy.connection)
        .await
        .map_err(damaged)?
        .iter()
        .filter_map(|row| row.try_get("name").ok())
        .collect();
    let wanted = [
        "transcriptEntityId",
        "timestamp",
        "asrText",
        "formattedText",
        "editedText",
        "app",
        "detectedLanguage",
        "language",
    ];
    let known: Vec<&str> = wanted
        .into_iter()
        .filter(|name| columns.iter().any(|column| column == name))
        .collect();
    if !["transcriptEntityId", "timestamp"]
        .iter()
        .all(|name| known.contains(name))
    {
        return Err(Error::Changed("Wispr Flow"));
    }
    let select = known
        .iter()
        .map(|name| format!("CAST(\"{name}\" AS TEXT) AS \"{name}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {select} FROM History")))
        .fetch_all(&mut copy.connection)
        .await
        .map_err(damaged)?;
    copy.close().await;

    Ok(rows
        .iter()
        .filter_map(|row| {
            let field = |name: &str| field(row, name);
            let raw = field("asrText");
            let written = field("editedText")
                .or_else(|| field("formattedText"))
                .or_else(|| raw.clone())?;
            Some(ImportedDictation {
                id: format!("wispr-flow-{}", field("transcriptEntityId")?),
                created_at: timestamp(&field("timestamp")?)?,
                raw_text: raw.unwrap_or_else(|| written.clone()),
                final_text: written,
                app_name: field("app"),
                language: field("detectedLanguage").or_else(|| field("language")),
            })
        })
        .collect())
}

/// The replacements of System Settings > Keyboard.
pub async fn read_text_replacements() -> Result<Vec<TextReplacement>> {
    let database = dirs::home_dir()
        .map(|dir| dir.join("Library/KeyboardServices/TextReplacements.db"))
        .filter(|path| path.is_file())
        .ok_or(Error::NotFound("macOS"))?;
    text_replacements(&database).await
}

async fn text_replacements(database: &Path) -> Result<Vec<TextReplacement>> {
    let mut copy = Copy::of(database).await?;
    let rows = sqlx::query(
        "SELECT ZSHORTCUT, ZPHRASE FROM ZTEXTREPLACEMENTENTRY
         WHERE COALESCE(ZWASDELETED, 0) = 0 ORDER BY ZSHORTCUT",
    )
    .fetch_all(&mut copy.connection)
    .await
    .map_err(damaged)?;
    copy.close().await;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(TextReplacement {
                shortcut: field(row, "ZSHORTCUT")?,
                phrase: field(row, "ZPHRASE")?,
            })
        })
        .collect())
}

pub struct ReadNotes {
    pub notes: Vec<ImportedMeeting>,
    /// What could not be read, and why.
    pub failures: Vec<(String, String)>,
}

/// Every note of the Notes app but the locked and the deleted ones. macOS asks
/// the person first whether Librelog may read it.
pub async fn read_apple_notes(stop: &Stop) -> Result<ReadNotes> {
    let output = tokio::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", NOTES_SCRIPT])
        .kill_on_drop(true)
        .output();
    let stopped = async {
        while stop.check().is_ok() {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    };
    let output = tokio::select! {
        output = output => output?,
        () = stopped => return Err(Error::Cancelled),
    };
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        // errAEEventNotPermitted: the person said no, now or before.
        return Err(if reason.contains("-1743") {
            Error::NotesNotAllowed
        } else {
            Error::Damaged(reason.trim().to_owned())
        });
    }
    apple_notes(&output.stdout)
}

fn apple_notes(output: &[u8]) -> Result<ReadNotes> {
    let found: FoundNotes =
        serde_json::from_slice(output).map_err(|error| Error::Damaged(error.to_string()))?;
    // A folder inside another may be listed under both.
    let mut seen = std::collections::HashSet::new();
    Ok(ReadNotes {
        notes: found
            .notes
            .into_iter()
            .filter(|note| seen.insert(note.id.clone()))
            .filter_map(apple_note)
            .collect(),
        failures: found.failures,
    })
}

// Notes names its trash in the person's language, and the list to choose from
// shows each note's folder, so only the English name is left out here.
const NOTES_SCRIPT: &str = r#"
const app = Application("Notes");
const notes = [];
const failures = [];
for (const folder of app.folders()) {
  const name = folder.name();
  if (name === "Recently Deleted") continue;
  for (const note of folder.notes()) {
    let title = "";
    try {
      title = note.name();
      if (note.passwordProtected()) continue;
      notes.push({
        id: note.id(),
        folder: name,
        title,
        body: note.body(),
        created: note.creationDate().getTime(),
      });
    } catch (error) {
      failures.push([title || name, String(error.message || error)]);
    }
  }
}
JSON.stringify({ notes, failures });
"#;

#[derive(Deserialize)]
struct FoundNotes {
    notes: Vec<AppleNote>,
    failures: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct AppleNote {
    id: String,
    folder: String,
    title: String,
    /// HTML, with its pictures inside.
    body: String,
    created: f64,
}

fn apple_note(note: AppleNote) -> Option<ImportedMeeting> {
    let mut meeting = ImportedMeeting {
        source: "apple-notes".into(),
        source_id: note.id,
        started_at: Some(note.created as i64),
        folders: Some(folder_path([note.folder.as_str()]))
            .filter(|folder| !folder.is_empty())
            .into_iter()
            .collect(),
        ..Default::default()
    };
    document::html(&note.body, &mut meeting).ok()?;
    let title = note.title.trim();
    if !title.is_empty() {
        // Notes names a note after its first line, which its text repeats.
        if let Some(rest) = meeting.note.strip_prefix(title)
            && (rest.is_empty() || rest.starts_with('\n'))
        {
            meeting.note = rest.trim().to_owned();
        }
        meeting.title = title.to_owned();
    }
    meeting.language = language_of(&meeting.note);
    (!meeting.title.is_empty() || !meeting.note.is_empty()).then_some(meeting)
}

/// A database copied with what it hasn't folded in yet, for as long as it is
/// read.
struct Copy {
    connection: SqliteConnection,
    _dir: tempfile::TempDir,
}

impl Copy {
    async fn of(database: &Path) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let copy = dir.path().join("copy.sqlite");
        for end in ["", "-wal"] {
            let beside = |path: &Path| {
                let mut name = path.as_os_str().to_owned();
                name.push(end);
                PathBuf::from(name)
            };
            match tokio::fs::copy(beside(database), beside(&copy)).await {
                Err(error) if end.is_empty() || error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        let connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&copy))
                .await
                .map_err(damaged)?;
        Ok(Self {
            connection,
            _dir: dir,
        })
    }

    /// Before its folder goes: Windows keeps an open file.
    async fn close(self) {
        let _ = self.connection.close().await;
    }
}

fn damaged(error: sqlx::Error) -> Error {
    Error::Damaged(error.to_string())
}

fn field(row: &SqliteRow, name: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(name)
        .ok()
        .flatten()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Unix milliseconds of a date as text, or of a Unix time in seconds or
/// milliseconds.
fn timestamp(text: &str) -> Option<i64> {
    if let Ok(number) = text.parse::<f64>() {
        // Seconds reach this size in the year 5138.
        let ms = if number < 1e11 {
            number * 1000.0
        } else {
            number
        };
        return (ms > 0.0).then_some(ms as i64);
    }
    DateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f %:z")
        .ok()
        .map(|date| date.timestamp_millis())
        .or_else(|| document::parse_date(text))
}

/// When a recording was made: a folder named by a Unix time tells it even after
/// a copy to another computer. Any other name falls back to the file.
fn recorded(folder: &Path, file: &Path) -> Option<i64> {
    folder
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| name.len() == 10)
        .and_then(|name| name.parse::<i64>().ok())
        .map(|seconds| seconds * 1000)
        .or_else(|| modified(file))
}

fn modified(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database(path: &Path, statements: &[&'static str]) -> SqliteConnection {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        for statement in statements {
            sqlx::query(*statement)
                .execute(&mut connection)
                .await
                .unwrap();
        }
        connection
    }

    #[tokio::test]
    async fn wispr_flow_is_read_while_open_and_without_every_column() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flow.sqlite");
        // Kept open, so the rows are still in the write-ahead log.
        let _open = database(
            &path,
            &[
                "CREATE TABLE History (transcriptEntityId VARCHAR(36), timestamp DATETIME,
                 asrText TEXT, formattedText TEXT, app VARCHAR(255), audio BLOB)",
                "INSERT INTO History VALUES
                 ('a', '2026-05-01 10:00:00.000 +00:00', 'hello there', 'Hello there.', 'com.apple.mail', x'00'),
                 ('b', 1777629600000, 'only heard', NULL, NULL, NULL),
                 ('c', '2026-05-01 10:00:00.000 +00:00', '', NULL, NULL, NULL)",
            ],
        )
        .await;
        let before = std::fs::read(&path).unwrap();
        let found = wispr_flow(&path).await.unwrap();
        assert_eq!(
            found,
            [
                ImportedDictation {
                    id: "wispr-flow-a".into(),
                    created_at: 1_777_629_600_000,
                    raw_text: "hello there".into(),
                    final_text: "Hello there.".into(),
                    app_name: Some("com.apple.mail".into()),
                    language: None,
                },
                ImportedDictation {
                    id: "wispr-flow-b".into(),
                    created_at: 1_777_629_600_000,
                    raw_text: "only heard".into(),
                    final_text: "only heard".into(),
                    app_name: None,
                    language: None,
                },
            ]
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[tokio::test]
    async fn deleted_text_replacements_stay_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("TextReplacements.db");
        let _open = database(
            &path,
            &[
                "CREATE TABLE ZTEXTREPLACEMENTENTRY (ZWASDELETED INTEGER, ZSHORTCUT TEXT, ZPHRASE TEXT)",
                "INSERT INTO ZTEXTREPLACEMENTENTRY VALUES (0, 'omw', 'On my way!'), (1, 'old', 'Old')",
            ],
        )
        .await;
        assert_eq!(
            text_replacements(&path).await.unwrap(),
            [TextReplacement {
                shortcut: "omw".into(),
                phrase: "On my way!".into()
            }]
        );
    }

    #[test]
    fn superwhisper_recordings_without_text_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        for (name, meta) in [
            (
                "1777629600",
                r#"{"rawResult":" bom dia ","llmResult":"Bom dia.","result":"Bom dia."}"#,
            ),
            ("2", r#"{"rawResult":"","result":""}"#),
            ("3", "not json"),
        ] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name).join("meta.json"), meta).unwrap();
        }
        let found = superwhisper(&[dir.path().to_owned()], &Stop::default()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "superwhisper-1777629600");
        assert_eq!(found[0].created_at, 1_777_629_600_000);
        assert_eq!(
            (found[0].raw_text.as_str(), found[0].final_text.as_str()),
            ("bom dia", "Bom dia.")
        );
    }

    #[test]
    fn an_apple_note_keeps_its_text_without_pictures_or_its_title_twice() {
        let note = r#"{"id":"x-coredata://1","folder":"Work","title":"Plan","created":1777629600000,
            "body":"<div>Plan</div><div><b>Ship</b> it</div><img src=\"data:image/png;base64,AAAA\">"}"#;
        let output = format!(r#"{{"notes":[{note},{note}],"failures":[["Old","gone"]]}}"#);
        let found = apple_notes(output.as_bytes()).unwrap();
        assert_eq!((found.notes.len(), found.failures.len()), (1, 1));
        let note = &found.notes[0];
        assert_eq!(note.title, "Plan");
        assert_eq!(note.note, "**Ship** it");
        assert_eq!(note.folders, ["Work"]);
        assert_eq!(note.key(), "apple-notes:x-coredata://1");
    }
}
