//! What other apps keep on this computer: dictations, text replacements and
//! Apple Notes. Their files are only read, and a database is copied first, so
//! nothing of theirs is changed or locked.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteRow};
use sqlx::{Connection, Row};

use crate::{Error, ImportedMeeting, Result, Stop, document, folder_path, language_of};

/// An app read from its own files, with nothing to sign in to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LocalApp {
    WisprFlow,
    Superwhisper,
    VoiceInk,
    Handy,
    OpenWhispr,
}

impl LocalApp {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::WisprFlow => "Wispr Flow",
            Self::Superwhisper => "Superwhisper",
            Self::VoiceInk => "VoiceInk",
            Self::Handy => "Handy",
            Self::OpenWhispr => "OpenWhispr",
        }
    }

    /// The first of the files it may keep `name` in that is there.
    pub(crate) fn file(self, name: &str) -> Result<PathBuf> {
        let (parent, folders): (_, &[&str]) = match self {
            Self::WisprFlow => (dirs::data_dir(), &["Wispr Flow"]),
            Self::Superwhisper => (None, &[]),
            Self::VoiceInk => (dirs::data_dir(), &["com.prakashjoshipax.VoiceInk"]),
            Self::Handy => (dirs::data_dir(), &["com.pais.handy"]),
            // Electron's folder, under either name the app has given itself.
            Self::OpenWhispr => (dirs::config_dir(), &["open-whispr", "OpenWhispr"]),
        };
        parent
            .into_iter()
            .flat_map(|parent| folders.iter().map(move |folder| parent.join(folder)))
            .map(|folder| folder.join(name))
            .find(|path| path.is_file())
            .ok_or(Error::NotFound(self.name()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportedDictation {
    /// The same each time it is read, so importing again adds nothing.
    pub id: String,
    /// The id an earlier version of Librelog may have added it with.
    pub former_id: Option<String>,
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
        LocalApp::WisprFlow => wispr_flow(&app.file("flow.sqlite")?).await,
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
        LocalApp::VoiceInk => voice_ink(&app.file("default.store")?).await,
        LocalApp::Handy => handy(&app.file("history.db")?).await,
        LocalApp::OpenWhispr => open_whispr(&app.file("transcriptions.db")?).await,
    }
}

/// https://superwhisper.com/docs/get-started/interface-history and, for a
/// folder chosen in its settings, /docs/get-started/optimizing-with-ai
pub(crate) async fn superwhisper_folders() -> Vec<PathBuf> {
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
                former_id: None,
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
    // Its audio and screenshots stay behind: they can be gigabytes.
    let mut copy = Copy::of(database).await?;
    let rows = copy
        .rows(
            "History",
            &["transcriptEntityId", "timestamp"],
            &[
                "asrText",
                "formattedText",
                "editedText",
                "app",
                "detectedLanguage",
                "language",
            ],
        )
        .await?
        .ok_or(Error::Changed("Wispr Flow"))?;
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
                former_id: None,
                created_at: timestamp(&field("timestamp")?)?,
                raw_text: raw.unwrap_or_else(|| written.clone()),
                final_text: written,
                app_name: field("app"),
                language: field("detectedLanguage").or_else(|| field("language")),
            })
        })
        .collect())
}

/// SwiftData's store of the model in
/// https://github.com/Beingpax/VoiceInk/blob/main/VoiceInk/Infrastructure/Persistence/Models/Transcription.swift
async fn voice_ink(database: &Path) -> Result<Vec<ImportedDictation>> {
    let mut copy = Copy::of(database).await?;
    let rows = copy
        .rows(
            "ZTRANSCRIPTION",
            &["ZTEXT", "ZTIMESTAMP"],
            &["ZRAWTEXT", "ZENHANCEDTEXT", "ZTRANSCRIPTIONSTATUS"],
        )
        .await?
        .ok_or(Error::Changed("VoiceInk"))?;
    copy.close().await;
    Ok(rows
        .iter()
        .filter(|row| {
            // One that failed holds the reason as its text.
            field(row, "ZTRANSCRIPTIONSTATUS").is_none_or(|status| status == "completed")
        })
        .filter_map(|row| {
            let text = field(row, "ZTEXT");
            let written = field(row, "ZENHANCEDTEXT")
                .filter(|text| !enhancement_failed(text))
                .or_else(|| text.clone())?;
            let heard = text.unwrap_or_else(|| written.clone());
            let seconds: f64 = field(row, "ZTIMESTAMP")?.parse().ok()?;
            // Whole seconds, all that VoiceInk's own CSV file keeps.
            let created_at = (seconds.floor() as i64 + APPLE_EPOCH) * 1000;
            Some(ImportedDictation {
                id: csv_id(created_at, &heard),
                former_id: misread(&heard).map(|text| csv_id(created_at, &text)),
                created_at,
                raw_text: field(row, "ZRAWTEXT").unwrap_or(heard),
                final_text: written,
                app_name: None,
                language: None,
            })
        })
        .collect())
}

/// How a completed dictation's enhanced text begins when it is only why the enhancement failed, in
/// each language VoiceInk has: its `Transcription+History.swift` and `Localizable.xcstrings`.
/// `import-dictations-csv.ts` has the same list.
const ENHANCEMENT_FAILED: [&str; 5] = [
    "enhancement failed:",
    "verbesserung fehlgeschlagen:",
    "échec de l'amélioration\u{a0}:",
    "ai補正に失敗しました：",
    "润色失败：",
];

pub(crate) fn enhancement_failed(text: &str) -> bool {
    let text = text.to_lowercase();
    ENHANCEMENT_FAILED
        .iter()
        .any(|start| text.starts_with(start))
}

/// Seconds from 1970 to 2001, where Apple's dates start.
const APPLE_EPOCH: i64 = 978_307_200;

/// The id `import-dictations-csv.ts` gives the same dictation, so a history
/// that came from VoiceInk's CSV file isn't added again.
pub(crate) fn csv_id(created_at: i64, heard: &str) -> String {
    let digest: String = Sha256::digest(format!("{created_at}\n{heard}"))
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("csv-{digest}")
}

/// The text `import-dictations-csv.ts` read before 0.26 where VoiceInk's CSV file doubles the quotes
/// of a field without putting it in quotes; `None` where it read the text itself.
pub(crate) fn misread(heard: &str) -> Option<String> {
    if !heard.contains('"') || heard.contains([',', '\n']) {
        return None;
    }
    let doubled = heard.replace('"', "\"\"");
    let rest = doubled.trim_start_matches('"');
    // Quotes at the start passed for those around the field.
    let quotes = ((doubled.len() - rest.len()) / 2).saturating_sub(1);
    Some(format!("{}{rest}", "\"".repeat(quotes)).trim().to_owned())
}

/// https://github.com/cjpais/Handy/blob/main/src-tauri/src/managers/history.rs
async fn handy(database: &Path) -> Result<Vec<ImportedDictation>> {
    let mut copy = Copy::of(database).await?;
    let rows = copy
        .rows(
            "transcription_history",
            &["id", "timestamp", "transcription_text"],
            &["post_processed_text", "language", "source_name"],
        )
        .await?
        .ok_or(Error::Changed("Handy"))?;
    copy.close().await;
    Ok(rows
        .iter()
        // Named when it is a file that was transcribed, not a dictation.
        .filter(|row| field(row, "source_name").is_none())
        .filter_map(|row| {
            let raw = field(row, "transcription_text");
            let written = field(row, "post_processed_text").or_else(|| raw.clone())?;
            let time = field(row, "timestamp")?;
            Some(ImportedDictation {
                id: format!("handy-{time}-{}", field(row, "id")?),
                former_id: None,
                created_at: timestamp(&time)?,
                raw_text: raw.unwrap_or_else(|| written.clone()),
                final_text: written,
                app_name: None,
                language: field(row, "language"),
            })
        })
        .collect())
}

/// https://github.com/OpenWhispr/openwhispr/blob/main/src/helpers/database.js
async fn open_whispr(database: &Path) -> Result<Vec<ImportedDictation>> {
    let mut copy = Copy::of(database).await?;
    let rows = copy
        .rows(
            "transcriptions",
            &["id", "text", "timestamp"],
            &["raw_text", "status", "deleted_at"],
        )
        .await?
        .ok_or(Error::Changed("OpenWhispr"))?;
    copy.close().await;
    Ok(rows
        .iter()
        .filter(|row| {
            field(row, "deleted_at").is_none()
                && field(row, "status").is_none_or(|status| status == "completed")
        })
        .filter_map(|row| {
            let written = field(row, "text")?;
            let time = field(row, "timestamp")?;
            Some(ImportedDictation {
                id: format!("openwhispr-{time}-{}", field(row, "id")?),
                former_id: None,
                // SQLite's CURRENT_TIMESTAMP is in UTC and doesn't say so.
                created_at: timestamp(&format!("{time} +00:00")).or_else(|| timestamp(&time))?,
                raw_text: field(row, "raw_text").unwrap_or_else(|| written.clone()),
                final_text: written,
                app_name: None,
                language: None,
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
pub(crate) struct Copy {
    connection: SqliteConnection,
    _dir: tempfile::TempDir,
}

impl Copy {
    pub(crate) async fn of(database: &Path) -> Result<Self> {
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

    /// These columns of every row, as text. One of `optional` that an older or
    /// newer version of the app lacks is only empty; without the table or one
    /// of `needed` there is nothing to read.
    pub(crate) async fn rows(
        &mut self,
        table: &str,
        needed: &[&str],
        optional: &[&str],
    ) -> Result<Option<Vec<SqliteRow>>> {
        let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
            .bind(table)
            .fetch_all(&mut self.connection)
            .await
            .map_err(damaged)?;
        let known = |name: &&&str| columns.iter().any(|column| column == **name);
        if !needed.iter().all(|name| known(&name)) {
            return Ok(None);
        }
        let select = needed
            .iter()
            .chain(optional.iter().filter(known))
            .map(|name| format!("CAST(\"{name}\" AS TEXT) AS \"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {select} FROM \"{table}\""
        )))
        .fetch_all(&mut self.connection)
        .await
        .map(Some)
        .map_err(damaged)
    }

    /// Before its folder goes: Windows keeps an open file.
    pub(crate) async fn close(self) {
        let _ = self.connection.close().await;
    }
}

fn damaged(error: sqlx::Error) -> Error {
    Error::Damaged(error.to_string())
}

pub(crate) fn field(row: &SqliteRow, name: &str) -> Option<String> {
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
pub(crate) mod tests {
    use super::*;

    pub(crate) async fn database(path: &Path, statements: &[&'static str]) -> SqliteConnection {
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
                    former_id: None,
                    created_at: 1_777_629_600_000,
                    raw_text: "hello there".into(),
                    final_text: "Hello there.".into(),
                    app_name: Some("com.apple.mail".into()),
                    language: None,
                },
                ImportedDictation {
                    id: "wispr-flow-b".into(),
                    former_id: None,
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
    async fn voiceink_dictations_are_the_ones_its_csv_file_brings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("default.store");
        let _open = database(
            &path,
            &[
                "CREATE TABLE ZTRANSCRIPTION (Z_PK INTEGER PRIMARY KEY, ZTIMESTAMP TIMESTAMP,
                 ZTEXT VARCHAR, ZENHANCEDTEXT VARCHAR, ZTRANSCRIPTIONSTATUS VARCHAR)",
                "INSERT INTO ZTRANSCRIPTION VALUES
                 (1, 799322400.75, 'hi, ana', 'Hi, Ana.', 'completed'),
                 (2, 799322401, 'older one', NULL, NULL),
                 (3, 799322402, 'The transcription was canceled.', NULL, 'canceled'),
                 (4, 799322403, 'as heard', 'Enhancement failed: No API key.', 'completed'),
                 (5, 799322404, 'so gehört', 'VERBESSERUNG fehlgeschlagen: Zeit', 'completed'),
                 (6, 799322400, '\"hi\" she said \"ok\"', NULL, 'completed')",
            ],
        )
        .await;
        let found = voice_ink(&path).await.unwrap();
        assert_eq!(found.len(), 5);
        assert_eq!(found[0].created_at, 1_777_629_600_000);
        assert_eq!(
            (found[0].raw_text.as_str(), found[0].final_text.as_str()),
            ("hi, ana", "Hi, Ana.")
        );
        assert_eq!(found[2].final_text, "as heard");
        assert_eq!(found[3].final_text, "so gehört");
        // The same row through import-dictations-csv.ts, in its test.
        assert_eq!(found[0].id, "csv-d5ca22a6b7f037d30486bbb5dc3a7f0c");
        assert_eq!(found[0].former_id, None);
        assert_eq!(found[4].id, "csv-f206a2da1aef858e8aa8fa64ead097b6");
        assert_eq!(
            found[4].former_id.as_deref(),
            Some("csv-746660423d9dfd760e8b4cf765744c12")
        );
    }

    #[test]
    fn quotes_are_misread_as_the_csv_file_was_read_before() {
        assert_eq!(misread("no quotes"), None);
        assert_eq!(misread(r#""a", b"#), None);
        for (heard, read) in [
            (r#"say "hi" now"#, r#"say ""hi"" now"#),
            (r#""hi" she"#, r#"hi"" she"#),
            (r#"" hi"#, "hi"),
        ] {
            assert_eq!(misread(heard).as_deref(), Some(read));
        }
    }

    #[tokio::test]
    async fn handy_and_openwhispr_histories_leave_out_what_is_not_a_dictation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let _handy = database(
            &path,
            &[
                "CREATE TABLE transcription_history (id INTEGER, timestamp INTEGER,
                 transcription_text TEXT, post_processed_text TEXT, source_name TEXT)",
                "INSERT INTO transcription_history VALUES
                 (1, 1777629600, 'bom dia', 'Bom dia.', NULL),
                 (2, 1777629600, 'a file', NULL, 'talk.mp3')",
            ],
        )
        .await;
        let path_open = dir.path().join("transcriptions.db");
        let _open = database(
            &path_open,
            &[
                "CREATE TABLE transcriptions (id INTEGER, text TEXT, timestamp DATETIME,
                 raw_text TEXT, status TEXT, deleted_at TEXT)",
                "INSERT INTO transcriptions VALUES
                 (1, 'Bom dia.', '2026-05-01 10:00:00', 'bom dia', 'completed', NULL),
                 (2, 'gone', '2026-05-01 10:00:00', NULL, 'completed', '2026-05-02'),
                 (3, 'failed', '2026-05-01 10:00:00', NULL, 'failed', NULL)",
            ],
        )
        .await;
        for found in [
            handy(&path).await.unwrap(),
            open_whispr(&path_open).await.unwrap(),
        ] {
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].created_at, 1_777_629_600_000);
            assert_eq!(
                (found[0].raw_text.as_str(), found[0].final_text.as_str()),
                ("bom dia", "Bom dia.")
            );
        }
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
