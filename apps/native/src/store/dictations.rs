use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use anlg_db_core::Db;
use anlg_dictation_engine::{history, target_app::TargetApp};
use anyhow::Context as _;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Row as _, SqliteConnection, sqlite::SqliteRow};
use tokio::sync::Mutex;

use super::{folders, now, paths, settings::Settings, sorted, write_note};
use crate::identity;

/// Every change of the history waits for the one before: a kept recording that
/// is not linked yet would be deleted as one that nothing needs.
pub(super) static WRITES: Mutex<()> = Mutex::const_new(());

const MOST_VERSIONS: usize = 5;
const LONGEST_TITLE: usize = 60;
const GB: f64 = 1024. * 1024. * 1024.;
const HAS_TEXT: &str = "(raw_text <> '' OR final_text <> '')";
const COLUMNS: &str = "id, created_at, target_app_name, model, provider, language, raw_text,
    final_text, inserted, audio_path, transcribed_at, versions_json, kind, pinned,
    transcribe_ms, refine_ms";

/// A dictation that ended, however it did.
#[derive(Clone, Debug)]
pub struct FinishedDictation {
    pub id: String,
    pub created_at: String,
    pub duration_ms: u64,
    /// Where the text went.
    pub app: Option<TargetApp>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub language: Option<String>,
    /// As it was heard.
    pub raw_text: String,
    pub final_text: String,
    pub inserted: bool,
    /// The temporary recording.
    pub audio: Option<PathBuf>,
    /// Typed as heard because the person asked for it.
    pub raw: bool,
    pub cancelled: bool,
    pub transcribe_ms: Option<u32>,
    pub refine_ms: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecentDictation {
    pub id: String,
    pub text: String,
    pub raw_text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DictationVersion {
    pub raw_text: String,
    pub final_text: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub language: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dictation {
    pub id: String,
    pub created_at: String,
    pub app: Option<String>,
    /// Its text now, from `transcribed_at` when it was replaced.
    pub text: DictationVersion,
    pub inserted: bool,
    pub audio: Option<String>,
    /// The texts it had before, the newest first.
    pub versions: Vec<DictationVersion>,
    pub raw: bool,
    pub cancelled: bool,
    pub pinned: bool,
    pub transcribe_ms: Option<i64>,
    pub refine_ms: Option<i64>,
}

impl Dictation {
    /// Whether it has no text, and is kept to be transcribed again.
    pub fn failed(&self) -> bool {
        self.text.raw_text.trim().is_empty() && self.text.final_text.trim().is_empty()
    }

    pub fn shown_text(&self) -> &str {
        if self.text.final_text.is_empty() {
            &self.text.raw_text
        } else {
            &self.text.final_text
        }
    }
}

/// Which dictations a screen shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DictationQuery {
    pub search: String,
    pub limit: usize,
    /// The one on screen, wherever it is in the list.
    pub opened: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dictations {
    /// The pinned ones first, and then the newest.
    pub list: Vec<Dictation>,
    pub more: bool,
    pub opened: Option<Dictation>,
    pub folders: HashMap<String, Vec<String>>,
    pub shows_folders: bool,
    /// The person chose not to keep dictations.
    pub off: bool,
}

/// What a recording says when it is transcribed again.
#[derive(Clone, Debug)]
pub struct NewText {
    pub text: String,
    pub provider: Option<String>,
    pub model: Option<String>,
}

pub(super) struct Rules {
    pub(super) retention: String,
    pub(super) most: i64,
    keep_audio: bool,
    audio_retention: String,
    audio_bytes: u64,
    excluded: Vec<String>,
    pub(super) privacy: bool,
}

impl Rules {
    pub(super) async fn load(db: &Db) -> anyhow::Result<Self> {
        let settings = Settings::load(db).await?;
        let known = |key, options: &[&str], other: &str| {
            let chosen = settings.text(key);
            if options.contains(&chosen.as_str()) {
                chosen
            } else {
                other.to_owned()
            }
        };
        Ok(Self {
            retention: known(
                "dictation_history_retention",
                &["off", "day", "week", "month", "forever"],
                "week",
            ),
            most: settings.number("dictation_history_max_count").floor() as i64,
            keep_audio: settings.is_on("dictation_history_keep_audio"),
            audio_retention: known(
                "dictation_audio_retention",
                &["history", "day", "week", "month"],
                "history",
            ),
            audio_bytes: (settings.number("dictation_audio_max_gb") * GB) as u64,
            excluded: settings
                .list("dictation_history_excluded_apps")
                .iter()
                .filter_map(|app| app.as_str())
                .map(app_key)
                .filter(|app| !app.is_empty())
                .collect(),
            privacy: settings.is_on("privacy_mode"),
        })
    }

    pub(super) fn off(&self) -> bool {
        self.retention == "off"
    }

    pub(super) fn excludes(&self, app: &TargetApp) -> bool {
        [Some(&app.name), app.id.as_ref()]
            .into_iter()
            .flatten()
            .any(|name| self.excluded.contains(&app_key(name)))
    }
}

/// For how long the history keeps dictations, and the oldest it has.
pub(super) async fn kept_since(
    db: &Db,
    now: DateTime<Utc>,
) -> anyhow::Result<(String, Option<String>)> {
    let rules = Rules::load(db).await?;
    let since = cutoff(&rules.retention, now);
    Ok((rules.retention, since))
}

/// What is older than this goes. Nothing for what stays.
pub(super) fn cutoff(retention: &str, now: DateTime<Utc>) -> Option<String> {
    let days = match retention {
        "day" => 1,
        "week" => 7,
        "month" => 30,
        _ => return None,
    };
    Some(iso(now - Duration::days(days)))
}

pub(super) fn iso(date: DateTime<Utc>) -> String {
    date.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// The name or the id of an app, however the system writes it.
fn app_key(name: &str) -> String {
    let name = name.trim().to_lowercase();
    [".app", ".exe", ".desktop"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(&name)
        .to_owned()
}

/// Whether the history would take the name of a recording.
fn is_audio(name: &str) -> bool {
    name.strip_suffix(".wav").is_some_and(|id| {
        (1..=64).contains(&id.len())
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// Works with the recordings away from the threads of the database.
async fn with_audio<T: Send + 'static>(
    folder: &Path,
    work: impl FnOnce(&Path) -> Result<T, anlg_dictation_engine::Error> + Send + 'static,
) -> anyhow::Result<T> {
    let folder = history::directory(&identity::own_files(folder));
    Ok(tokio::task::spawn_blocking(move || work(&folder)).await??)
}

/// Where a kept recording is, or an error when it is gone.
pub fn dictation_audio(folder: &Path, name: &str) -> anyhow::Result<PathBuf> {
    Ok(history::resolve(
        &history::directory(&identity::own_files(folder)),
        name,
    )?)
}

/// Shorter ones say more of how a model starts than of how fast it is.
const SHORTEST_SAMPLE: i64 = 3000;

/// The recording of the last dictation that has one, and its seconds.
pub async fn last_kept_dictation(db: &Db) -> anyhow::Result<Option<(String, f64)>> {
    let last: Option<(String, i64)> = sqlx::query_as(
        "SELECT audio_path, duration_ms FROM dictation_history
         WHERE audio_path IS NOT NULL AND audio_path <> '' AND duration_ms >= ?
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(SHORTEST_SAMPLE)
    .fetch_optional(db.pool())
    .await?;
    Ok(last.map(|(audio, length)| (audio, length as f64 / 1000.)))
}

/// Saves a dictation, unless the settings say that it is not to be. One without
/// text, or that was cancelled, is only saved with its recording, to transcribe
/// it later.
///
/// Says whether the history took the recording. The caller deletes it when it
/// didn't.
pub async fn record_dictation(
    db: &Db,
    folder: &Path,
    entry: FinishedDictation,
) -> anyhow::Result<bool> {
    let _turn = WRITES.lock().await;
    let failed =
        entry.cancelled || (entry.raw_text.trim().is_empty() && entry.final_text.trim().is_empty());
    if failed && entry.audio.is_none() {
        return Ok(false);
    }
    let rules = Rules::load(db).await?;
    if rules.off() || rules.privacy || entry.app.as_ref().is_some_and(|app| rules.excludes(app)) {
        return Ok(false);
    }

    let created_at = DateTime::parse_from_rfc3339(&entry.created_at)
        .map_or_else(|_| Utc::now(), |date| date.with_timezone(&Utc));
    let text = |text: String| if failed { String::new() } else { text };
    let kind = match (entry.cancelled, entry.raw) {
        (true, _) => "cancelled",
        (false, true) => "raw",
        (false, false) => "dictation",
    };
    let (app, app_id) = entry
        .app
        .map_or((None, None), |app| (Some(app.name), app.id));
    sqlx::query(
        "INSERT INTO dictation_history (
           id, created_at, duration_ms, target_app_name, target_app_id, provider, model,
           language, raw_text, final_text, inserted, kind, transcribe_ms, refine_ms
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&entry.id)
    .bind(iso(created_at))
    .bind(i64::try_from(entry.duration_ms).unwrap_or(0))
    .bind(app)
    .bind(app_id)
    .bind(entry.provider)
    .bind(entry.model)
    .bind(entry.language)
    .bind(text(entry.raw_text))
    .bind(text(entry.final_text))
    .bind(entry.inserted)
    .bind(kind)
    .bind(entry.transcribe_ms)
    .bind(entry.refine_ms)
    .execute(db.pool())
    .await?;

    let Some(audio) = entry.audio.filter(|_| rules.keep_audio || failed) else {
        return Ok(false);
    };
    let id = entry.id.clone();
    let kept = with_audio(folder, move |history| {
        let audio = audio.to_string_lossy().into_owned();
        history::keep(history, &id, audio, |audio| {
            std::fs::remove_file(audio)
                .map_err(|error| anlg_dictation_engine::Error::Recording(error.to_string()))
        })
    })
    .await;
    let kept = match kept {
        Ok(kept) => kept,
        Err(error) => {
            tracing::error!(%error, "the audio of a dictation was not kept");
            if failed {
                sqlx::query("DELETE FROM dictation_history WHERE id = ?")
                    .bind(&entry.id)
                    .execute(db.pool())
                    .await?;
            }
            return Ok(false);
        }
    };
    let linked = sqlx::query("UPDATE dictation_history SET audio_path = ? WHERE id = ?")
        .bind(kept)
        .bind(&entry.id)
        .execute(db.pool())
        .await;
    if let Err(error) = linked {
        // The next cleaning deletes the file.
        tracing::error!(%error, "the audio of a dictation was not linked");
    }
    Ok(true)
}

/// The newest dictations with a text, newest first, while the history is on. A
/// voice edit that failed only has what was asked, and is left out.
pub async fn recent_dictations(
    db: &Db,
    since: Option<DateTime<Utc>>,
    limit: usize,
) -> anyhow::Result<Vec<RecentDictation>> {
    let _turn = WRITES.lock().await;
    let rules = Rules::load(db).await?;
    if rules.off() {
        return Ok(Vec::new());
    }
    let since = since.map(iso).max(cutoff(&rules.retention, Utc::now()));
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, raw_text, final_text FROM dictation_history
         WHERE created_at >= ? AND final_text <> ''
         ORDER BY created_at DESC, id DESC
         LIMIT ?",
    )
    .bind(since.unwrap_or_default())
    .bind(limit as i64)
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, raw_text, final_text)| RecentDictation {
            id,
            text: if final_text.trim().is_empty() {
                raw_text.clone()
            } else {
                final_text
            },
            raw_text,
        })
        .collect())
}

/// Deletes the dictations that are too old or too many, and the recordings past
/// their own limits or that no dictation has. The pinned ones stay. One that
/// was not transcribed goes after a day, whatever the settings say.
pub async fn purge_dictations(db: &Db, folder: &Path) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    let now = Utc::now();
    let rules = Rules::load(db).await?;
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    if let Some(cutoff) = cutoff(&rules.retention, now) {
        sqlx::query("DELETE FROM dictation_history WHERE created_at < ? AND pinned = 0")
            .bind(cutoff)
            .execute(&mut *transaction)
            .await?;
    }
    if rules.most > 0 && !rules.off() {
        sqlx::query(
            "DELETE FROM dictation_history
             WHERE pinned = 0 AND id NOT IN (
               SELECT id FROM dictation_history WHERE pinned = 0
               ORDER BY created_at DESC, id DESC LIMIT ?
             )",
        )
        .bind(rules.most)
        .execute(&mut *transaction)
        .await?;
    }
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM dictation_history WHERE NOT {HAS_TEXT} AND created_at < ?"
    )))
    .bind(cutoff("day", now))
    .execute(&mut *transaction)
    .await?;
    if let Some(cutoff) = cutoff(&rules.audio_retention, now) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE dictation_history SET audio_path = NULL
             WHERE audio_path IS NOT NULL AND pinned = 0 AND {HAS_TEXT} AND created_at < ?"
        )))
        .bind(cutoff)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;

    if rules.audio_bytes > 0 {
        let names: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT audio_path FROM dictation_history
             WHERE audio_path IS NOT NULL AND pinned = 0 AND {HAS_TEXT}
             ORDER BY created_at DESC, id DESC"
        )))
        .fetch_all(db.pool())
        .await?;
        let names: Vec<_> = names.into_iter().filter(|name| is_audio(name)).collect();
        let over = with_audio(folder, move |history| {
            history::over_limit(history, &names, rules.audio_bytes)
        })
        .await?;
        if !over.is_empty() {
            sqlx::query(
                "UPDATE dictation_history SET audio_path = NULL
                 WHERE audio_path IN (SELECT value FROM json_each(?))",
            )
            .bind(json!(over).to_string())
            .execute(db.pool())
            .await?;
        }
    }

    let needed: Vec<String> =
        sqlx::query_scalar("SELECT audio_path FROM dictation_history WHERE audio_path IS NOT NULL")
            .fetch_all(db.pool())
            .await?;
    let needed: Vec<_> = needed.into_iter().filter(|name| is_audio(name)).collect();
    with_audio(folder, move |history| history::prune(history, &needed)).await
}

/// Deletes dictations and then their recordings. One that can't be deleted now
/// is left for the next cleaning.
pub async fn delete_dictations(db: &Db, folder: &Path, ids: &[String]) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    let ids = json!(ids).to_string();
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let audio: Vec<String> = sqlx::query_scalar(
        "SELECT audio_path FROM dictation_history
         WHERE audio_path IS NOT NULL AND id IN (SELECT value FROM json_each(?))",
    )
    .bind(&ids)
    .fetch_all(&mut *transaction)
    .await?;
    sqlx::query("DELETE FROM dictation_history WHERE id IN (SELECT value FROM json_each(?))")
        .bind(&ids)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    let audio = audio.into_iter().filter(|name| is_audio(name)).collect();
    delete_audio(folder, audio).await;
    Ok(())
}

pub async fn clear_dictations(db: &Db, folder: &Path) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    sqlx::query("DELETE FROM dictation_history")
        .execute(db.pool())
        .await?;
    if let Err(error) = with_audio(folder, |history| history::prune(history, &[])).await {
        tracing::error!(%error, "the audio of the dictations was not deleted");
    }
    Ok(())
}

async fn delete_audio(folder: &Path, names: Vec<String>) {
    let deleted = with_audio(folder, move |history| history::delete(history, &names));
    if let Err(error) = deleted.await {
        tracing::error!(%error, "the audio of a dictation was not deleted");
    }
}

/// Keeps a dictation whatever its age, or stops keeping it.
pub async fn pin_dictation(db: &Db, id: &str, pinned: bool) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    sqlx::query("UPDATE dictation_history SET pinned = ? WHERE id = ?")
        .bind(pinned)
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Gives a dictation what its recording says now. The text it had becomes a
/// version. One that had none only keeps its recording when the settings keep
/// them all.
pub async fn replace_dictation_text(
    db: &Db,
    folder: &Path,
    id: &str,
    new: NewText,
) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    let mut recovered = None;
    change_text(db, id, |entry| {
        if entry.failed() {
            recovered = entry.audio.clone();
        } else {
            entry.versions.insert(0, entry.text.clone());
        }
        entry.text = DictationVersion {
            raw_text: new.text.clone(),
            final_text: new.text,
            provider: new.provider,
            model: new.model,
            language: entry.text.language.clone(),
            created_at: now(),
        };
        Ok(())
    })
    .await?;
    let Some(audio) = recovered else {
        return Ok(());
    };
    if Rules::load(db).await?.keep_audio {
        return Ok(());
    }
    sqlx::query("UPDATE dictation_history SET audio_path = NULL WHERE id = ?")
        .bind(id)
        .execute(db.pool())
        .await?;
    if is_audio(&audio) {
        delete_audio(folder, vec![audio]).await;
    }
    Ok(())
}

/// Gives a dictation another final text. The one it had becomes a version.
pub async fn keep_dictation_text(db: &Db, id: &str, text: String) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    change_text(db, id, |entry| {
        entry.versions.insert(0, entry.text.clone());
        entry.text.final_text = text;
        entry.text.created_at = now();
        Ok(())
    })
    .await
}

/// Swaps the text of a dictation with one of its versions.
pub async fn restore_dictation(
    db: &Db,
    id: &str,
    version: &DictationVersion,
) -> anyhow::Result<()> {
    let _turn = WRITES.lock().await;
    change_text(db, id, |entry| {
        let at = entry.versions.iter().position(|other| other == version);
        let version = entry.versions.remove(at.context("the version is gone")?);
        let left = std::mem::replace(&mut entry.text, version);
        entry.versions.insert(0, left);
        Ok(())
    })
    .await
}

async fn change_text(
    db: &Db,
    id: &str,
    change: impl FnOnce(&mut Dictation) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let mut entry = find(&mut transaction, id)
        .await?
        .context("the dictation is gone")?;
    change(&mut entry)?;
    entry.versions.truncate(MOST_VERSIONS);
    let versions: Vec<_> = entry.versions.iter().map(StoredVersion::from).collect();
    let text = entry.text;
    let transcribed_at = (text.created_at != entry.created_at).then_some(text.created_at);
    sqlx::query(
        "UPDATE dictation_history SET
           raw_text = ?, final_text = ?, provider = ?, model = ?, language = ?,
           transcribed_at = ?, versions_json = ?
         WHERE id = ?",
    )
    .bind(text.raw_text)
    .bind(text.final_text)
    .bind(text.provider)
    .bind(text.model)
    .bind(text.language)
    .bind(transcribed_at)
    .bind(serde_json::to_string(&versions)?)
    .bind(id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

#[derive(Deserialize, Serialize)]
struct StoredVersion {
    raw_text: Option<String>,
    final_text: String,
    provider: Option<String>,
    model: Option<String>,
    language: Option<String>,
    created_at: Option<String>,
}

impl From<&DictationVersion> for StoredVersion {
    fn from(version: &DictationVersion) -> Self {
        let version = version.clone();
        Self {
            raw_text: Some(version.raw_text),
            final_text: version.final_text,
            provider: version.provider,
            model: version.model,
            language: version.language,
            created_at: Some(version.created_at),
        }
    }
}

fn versions(json: &str) -> Vec<DictationVersion> {
    let stored: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
    stored
        .into_iter()
        .filter_map(|version| serde_json::from_value::<StoredVersion>(version).ok())
        .map(|version| DictationVersion {
            raw_text: version
                .raw_text
                .unwrap_or_else(|| version.final_text.clone()),
            final_text: version.final_text,
            provider: version.provider,
            model: version.model,
            language: version.language,
            created_at: version.created_at.unwrap_or_default(),
        })
        .collect()
}

fn read(row: &SqliteRow) -> Result<Dictation, sqlx::Error> {
    let created_at: String = row.try_get("created_at")?;
    let transcribed_at: Option<String> = row.try_get("transcribed_at")?;
    let kind: String = row.try_get("kind")?;
    Ok(Dictation {
        id: row.try_get("id")?,
        app: row.try_get("target_app_name")?,
        text: DictationVersion {
            raw_text: row.try_get("raw_text")?,
            final_text: row.try_get("final_text")?,
            provider: row.try_get("provider")?,
            model: row.try_get("model")?,
            language: row.try_get("language")?,
            created_at: transcribed_at.unwrap_or_else(|| created_at.clone()),
        },
        created_at,
        inserted: row.try_get("inserted")?,
        audio: row.try_get("audio_path")?,
        versions: versions(row.try_get("versions_json")?),
        raw: kind == "raw",
        cancelled: kind == "cancelled",
        pinned: row.try_get("pinned")?,
        transcribe_ms: row.try_get("transcribe_ms")?,
        refine_ms: row.try_get("refine_ms")?,
    })
}

async fn find(connection: &mut SqliteConnection, id: &str) -> anyhow::Result<Option<Dictation>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM dictation_history WHERE id = ?"
    )))
    .bind(id)
    .fetch_optional(connection)
    .await?;
    Ok(row.as_ref().map(read).transpose()?)
}

pub async fn load_dictation(db: &Db, id: &str) -> anyhow::Result<Option<Dictation>> {
    let mut connection = db.pool().acquire().await?;
    find(&mut connection, id).await
}

/// The dictations whose text, app or model has what is searched.
pub async fn load_dictations(db: &Db, query: &DictationQuery) -> anyhow::Result<Dictations> {
    let settings = Settings::load(db).await?;
    let search = query.search.trim().to_lowercase();
    let mut list = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM dictation_history
         WHERE ?1 = '' OR instr(lower(
           raw_text || char(10) || final_text || char(10) ||
           COALESCE(target_app_name, '') || char(10) || COALESCE(model, '')
         ), ?1) > 0
         ORDER BY pinned DESC, created_at DESC, id DESC
         LIMIT ?2"
    )))
    .bind(search)
    .bind(query.limit as i64 + 1)
    .fetch_all(db.pool())
    .await?
    .iter()
    .map(read)
    .collect::<Result<Vec<_>, _>>()?;
    let more = list.len() > query.limit;
    list.truncate(query.limit);

    let opened = match &query.opened {
        Some(id) => match list.iter().find(|entry| entry.id == *id) {
            Some(entry) => Some(entry.clone()),
            None => load_dictation(db, id).await?,
        },
        None => None,
    };
    let shows_folders = settings.is_on("tag_captures_and_dictations");
    let folders = if shows_folders {
        folders_of(db, list.iter().chain(&opened)).await?
    } else {
        HashMap::new()
    };
    Ok(Dictations {
        list,
        more,
        opened,
        folders,
        shows_folders,
        off: settings.text("dictation_history_retention") == "off",
    })
}

async fn folders_of(
    db: &Db,
    entries: impl Iterator<Item = &Dictation>,
) -> anyhow::Result<HashMap<String, Vec<String>>> {
    let ids: HashSet<_> = entries.map(|entry| &entry.id).collect();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT item_id, json_group_array(folder_path) FROM item_folders
         WHERE item_type = 'dictation' AND item_id IN (SELECT value FROM json_each(?))
         GROUP BY item_id",
    )
    .bind(json!(ids).to_string())
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, folders)| (id, sorted(paths(&folders))))
        .collect())
}

/// The dictations in a folder or under it, with the folders they are in.
pub async fn dictations_in(db: &Db, folder: &str) -> anyhow::Result<Vec<(Dictation, Vec<String>)>> {
    let filed: Vec<(String, String)> = sqlx::query_as(
        "SELECT item_id, json_group_array(folder_path) FROM item_folders
         WHERE item_type = 'dictation' GROUP BY item_id",
    )
    .fetch_all(db.pool())
    .await?;
    let mut found = Vec::new();
    for (id, folders) in filed {
        let folders = sorted(paths(&folders));
        if folders.iter().any(|path| super::is_under(path, folder))
            && let Some(entry) = load_dictation(db, &id).await?
        {
            found.push((entry, folders));
        }
    }
    Ok(found)
}

pub async fn add_dictation_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let path = folders::ensure(&mut transaction, path).await?;
    anlg_db_app::file_item_in_folder(&mut transaction, "dictation", id, &path).await?;
    transaction.commit().await?;
    folders::tell(db);
    Ok(())
}

pub async fn remove_dictation_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM item_folders
         WHERE item_type = 'dictation' AND item_id = ? AND folder_path = ?",
    )
    .bind(id)
    .bind(path)
    .execute(db.pool())
    .await?;
    folders::tell(db);
    Ok(())
}

/// Writes what was dictated as a new note: its first words are the title and
/// each line is a paragraph.
pub async fn dictation_note(db: &Db, text: &str) -> anyhow::Result<String> {
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let paragraphs: Vec<_> = lines
        .iter()
        .map(|line| json!({ "type": "paragraph", "content": [{ "type": "text", "text": line }] }))
        .collect();
    let body = json!({ "type": "doc", "content": paragraphs }).to_string();
    write_note(db, "", &note_title(lines.first().unwrap_or(&"")), &body).await
}

fn note_title(line: &str) -> String {
    let Some((end, _)) = line.char_indices().nth(LONGEST_TITLE) else {
        return line.to_owned();
    };
    // A word may end right where the title does.
    let cut = match line[end..].starts_with(' ') {
        true => end,
        false => line[..end].rfind(' ').filter(|cut| *cut > 0).unwrap_or(end),
    };
    let kept = line[..cut].trim_end_matches(|last: char| {
        last.is_whitespace() || matches!(last, ',' | ';' | ':' | '.')
    });
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{
        audio::testing::write_call,
        store::{Store, load, set_setting},
    };

    fn dictation(id: &str) -> FinishedDictation {
        FinishedDictation {
            id: id.into(),
            created_at: now(),
            duration_ms: 1200,
            app: Some(TargetApp {
                name: "Notes".into(),
                id: Some("com.apple.Notes".into()),
            }),
            provider: Some("soniqo".into()),
            model: Some("parakeet".into()),
            language: Some("en".into()),
            raw_text: format!("um {id}"),
            final_text: format!("{id}."),
            inserted: true,
            audio: None,
            raw: false,
            cancelled: false,
            transcribe_ms: None,
            refine_ms: None,
        }
    }

    fn failed(id: &str) -> FinishedDictation {
        FinishedDictation {
            raw_text: String::new(),
            final_text: String::new(),
            inserted: false,
            ..dictation(id)
        }
    }

    fn ago(days: f64) -> String {
        iso(Utc::now() - Duration::milliseconds((days * 86_400_000.) as i64))
    }

    /// Runs with a new profile, and a folder for the recordings of dictations.
    fn run<F: Future<Output = ()>>(test: impl FnOnce(Arc<Db>, PathBuf, PathBuf) -> F) {
        let profile = tempfile::tempdir().unwrap();
        let recordings = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        let (folder, recorded) = (profile.path().to_owned(), recordings.path().to_owned());
        store.block_on(|db| test(db, folder, recorded));
    }

    fn sound(folder: &Path, id: &str) -> Option<PathBuf> {
        let path = folder.join(format!("{id}.wav"));
        write_call(&path, 1).unwrap();
        Some(path)
    }

    fn kept(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(history::directory(&identity::own_files(folder)))
            .into_iter()
            .flatten()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    async fn list(db: &Db) -> Vec<Dictation> {
        let query = DictationQuery {
            limit: 50,
            ..Default::default()
        };
        load_dictations(db, &query).await.unwrap().list
    }

    async fn ids(db: &Db) -> Vec<String> {
        list(db).await.into_iter().map(|entry| entry.id).collect()
    }

    async fn set(db: &Db, key: &str, value: impl Into<serde_json::Value>) {
        set_setting(db, key, value.into()).await.unwrap();
    }

    #[test]
    fn dictations_are_recorded_as_the_settings_say() {
        run(|db, folder, recorded| async move {
            let record = async |entry| record_dictation(&db, &folder, entry).await.unwrap();
            let with_sound = |id: &str| FinishedDictation {
                audio: sound(&recorded, id),
                ..dictation(id)
            };
            // The recording only stays when it is asked for.
            assert!(!record(with_sound("text")).await);
            assert!(recorded.join("text.wav").exists());
            set(&db, "dictation_history_keep_audio", true).await;
            assert!(record(with_sound("sound")).await);
            assert!(!recorded.join("sound.wav").exists());
            assert_eq!(kept(&folder), ["sound.wav"]);

            set(
                &db,
                "dictation_history_excluded_apps",
                r#"[" 1Password.app "]"#,
            )
            .await;
            let secret = FinishedDictation {
                app: Some(TargetApp {
                    name: "1password".into(),
                    id: None,
                }),
                ..with_sound("secret")
            };
            assert!(!record(secret).await);
            set(&db, "privacy_mode", true).await;
            assert!(!record(with_sound("private")).await);
            set(&db, "privacy_mode", false).await;
            set(&db, "dictation_history_retention", "off").await;
            assert!(!record(with_sound("off")).await);
            assert!(recent_dictations(&db, None, 5).await.unwrap().is_empty());
            assert_eq!(ids(&db).await, ["sound", "text"]);
            assert_eq!(kept(&folder), ["sound.wav"]);
        });
    }

    #[test]
    fn one_without_text_is_kept_with_its_recording_until_it_has_one() {
        run(|db, folder, recorded| async move {
            let record = async |entry| record_dictation(&db, &folder, entry).await.unwrap();
            assert!(!record(failed("silent")).await);
            let cancelled = FinishedDictation {
                cancelled: true,
                audio: sound(&recorded, "cancelled"),
                ..dictation("cancelled")
            };
            assert!(record(cancelled).await);
            let entry = list(&db).await.remove(0);
            assert!(entry.failed() && entry.cancelled);
            // Not one of the temporary recordings: nothing to try again with.
            let lost = FinishedDictation {
                audio: Some(folder.join("app.db")),
                ..failed("lost")
            };
            assert!(!record(lost).await);
            assert_eq!(ids(&db).await, ["cancelled"]);
            let edit = FinishedDictation {
                final_text: String::new(),
                ..dictation("edit")
            };
            record(edit).await;
            assert!(recent_dictations(&db, None, 5).await.unwrap().is_empty());

            let new = NewText {
                text: "Recovered words".into(),
                provider: None,
                model: Some("whisper".into()),
            };
            replace_dictation_text(&db, &folder, "cancelled", new)
                .await
                .unwrap();
            let recent = recent_dictations(&db, None, 5).await.unwrap();
            assert_eq!(recent[0].text, "Recovered words");
            let entry = load_dictation(&db, "cancelled").await.unwrap().unwrap();
            assert_eq!((entry.audio, entry.versions.len()), (None, 0));
            assert_eq!(entry.text.language.as_deref(), Some("en"));
            assert!(kept(&folder).is_empty());
        });
    }

    #[test]
    fn cleaning_keeps_the_pinned_ones_and_what_fits() {
        run(|db, folder, recorded| async move {
            set(&db, "dictation_history_keep_audio", true).await;
            for (id, days) in [("pin", 9.), ("old", 8.), ("c", 3.), ("b", 2.), ("a", 0.5)] {
                let entry = FinishedDictation {
                    created_at: ago(days),
                    audio: sound(&recorded, id),
                    ..dictation(id)
                };
                record_dictation(&db, &folder, entry).await.unwrap();
            }
            for (id, days) in [("stale", 1.1), ("retry", 0.9)] {
                let entry = FinishedDictation {
                    created_at: ago(days),
                    audio: sound(&recorded, id),
                    ..failed(id)
                };
                record_dictation(&db, &folder, entry).await.unwrap();
            }
            pin_dictation(&db, "pin", true).await.unwrap();
            let clean = async || purge_dictations(&db, &folder).await.unwrap();
            clean().await;
            assert_eq!(ids(&db).await, ["pin", "a", "retry", "b", "c"]);
            assert_eq!(kept(&folder).len(), 5);

            set(&db, "dictation_audio_retention", "day").await;
            clean().await;
            assert_eq!(kept(&folder), ["a.wav", "pin.wav", "retry.wav"]);
            set(&db, "dictation_audio_max_gb", 0.00001).await;
            clean().await;
            // Neither the pinned one nor the one to try again counts.
            assert_eq!(kept(&folder), ["pin.wav", "retry.wav"]);
            set(&db, "dictation_history_max_count", 2).await;
            clean().await;
            assert_eq!(ids(&db).await, ["pin", "a", "retry"]);

            set(&db, "dictation_history_retention", "off").await;
            sqlx::query("UPDATE dictation_history SET created_at = '1970-01-01T00:00:00.000Z'")
                .execute(db.pool())
                .await
                .unwrap();
            clean().await;
            assert_eq!(ids(&db).await, ["pin", "a"]);

            delete_dictations(&db, &folder, &["pin".into()])
                .await
                .unwrap();
            assert!(kept(&folder).is_empty());
            clear_dictations(&db, &folder).await.unwrap();
            assert!(ids(&db).await.is_empty());
        });
    }

    #[test]
    fn a_version_comes_back_with_its_own_model_and_five_stay() {
        run(|db, folder, _| async move {
            record_dictation(&db, &folder, dictation("one"))
                .await
                .unwrap();
            let again = async |index: usize| {
                let new = NewText {
                    text: format!("take {index}"),
                    provider: None,
                    model: Some(format!("model {index}")),
                };
                replace_dictation_text(&db, &folder, "one", new)
                    .await
                    .unwrap();
            };
            let one = async || load_dictation(&db, "one").await.unwrap().unwrap();
            let first = one().await;
            again(1).await;
            restore_dictation(&db, "one", &first.text).await.unwrap();
            let entry = one().await;
            assert_eq!(entry.text, first.text);
            assert_eq!(entry.versions[0].final_text, "take 1");
            assert!(restore_dictation(&db, "one", &first.text).await.is_err());
            let before = one().await.text;
            keep_dictation_text(&db, "one", "better".into())
                .await
                .unwrap();
            let entry = one().await;
            assert_eq!(entry.versions[0], before);
            assert_eq!(entry.text.final_text, "better");
            assert_eq!(entry.text.raw_text, before.raw_text);
            for index in 2..=6 {
                again(index).await;
            }
            let models: Vec<_> = one()
                .await
                .versions
                .into_iter()
                .map(|version| version.model.unwrap())
                .collect();
            assert_eq!(
                models,
                ["model 5", "model 4", "model 3", "model 2", "parakeet"]
            );
        });
    }

    #[test]
    fn a_page_of_the_list_has_what_is_searched_and_the_open_one() {
        run(|db, folder, _| async move {
            for (id, days) in [("one", 3.), ("two", 2.), ("three", 1.)] {
                let entry = FinishedDictation {
                    created_at: ago(days),
                    ..dictation(id)
                };
                record_dictation(&db, &folder, entry).await.unwrap();
            }
            add_dictation_folder(&db, "one", "work/team").await.unwrap();
            let find = async |search: &str, limit| {
                let query = DictationQuery {
                    search: search.into(),
                    limit,
                    opened: Some("one".into()),
                };
                load_dictations(&db, &query).await.unwrap()
            };
            let page = find("", 2).await;
            assert!(page.more && page.shows_folders && !page.off);
            assert_eq!([&page.list[0].id, &page.list[1].id], ["three", "two"]);
            assert_eq!(page.opened.unwrap().id, "one");
            assert_eq!(page.folders["one"], ["work/team"]);
            assert_eq!(find(" UM T", 5).await.list.len(), 2);
            assert_eq!(find("parakeet", 5).await.list.len(), 3);
            assert!(find("nothing", 5).await.list.is_empty());
            remove_dictation_folder(&db, "one", "work/team")
                .await
                .unwrap();
            assert!(find("", 2).await.folders.is_empty());
        });
    }

    #[test]
    fn a_dictation_becomes_a_note_named_after_its_first_words() {
        run(|db, _, _| async move {
            dictation_note(&db, "Buy milk\n\n and bread ")
                .await
                .unwrap();
            let note = load(&db).await.unwrap().notes.remove(0);
            assert_eq!(note.title, "Buy milk");
            let text = crate::store::load_note(&db, &note.id, false).await.unwrap();
            assert!(text.pages.unwrap()[0].body.contains("and bread"));
        });
        let long = "word ".repeat(11) + "whole rest of it";
        assert_eq!(note_title(&long), format!("{}whole…", "word ".repeat(11)));
        assert_eq!(note_title(&"é".repeat(61)), "é".repeat(60) + "…");
    }
}
