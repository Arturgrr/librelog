//! Restoring what is missing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anlg_capture_core::{Entry as CaptureEntry, Index, Layout};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, SqlitePool};

use crate::archive::Archive;
use crate::files::{self, ATTACHMENTS, PARTIAL, RECORDINGS};
use crate::manifest::{Counts, FileEntry, Kind, Manifest};
use crate::settings::{self, Change};
use crate::snapshot::{columns, own_ids};
use crate::tables::{ID_COLUMNS, LIBRARY_TABLES, NOTE_TABLES, NoteTable, Owner, is_known, quote};
use crate::{Control, Error, Phase, Result, Roots};

const LOCK: &str = ".librelog-restore.lock";
const CAPTURE_INDEX_LOCK: &str = "index.lock";
const MAX_CAPTURES_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FAILURES: usize = 200;
const MAX_TITLES: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOptions {
    /// Recordings of meetings and dictations.
    pub recordings: bool,
    /// Screenshots, screen recordings and screen annotations.
    pub captures: bool,
    pub dictations: bool,
    pub settings: bool,
}

impl Default for RestoreOptions {
    fn default() -> Self {
        Self {
            recordings: true,
            captures: true,
            dictations: true,
            settings: true,
        }
    }
}

/// What restoring a backup would add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub to_add: Counts,
    pub bytes_to_add: u64,
    /// Notes of the backup that were deleted here and stay deleted: those in
    /// the Trash can be brought back from there.
    pub deleted_here: u32,
    /// The titles of the first notes it would add.
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub what: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub added: Counts,
    pub deleted_here: u32,
    pub failures: Vec<Failure>,
    /// Stopped before the end; what was added is whole, and restoring again
    /// adds the rest.
    pub cancelled: bool,
}

/// What the file says it holds, without unpacking it.
pub fn inspect(file: &Path) -> Result<Manifest> {
    Ok(Archive::open(file)?.manifest)
}

/// Reads the whole file and checks everything in it.
pub fn verify(file: &Path, control: &Control) -> Result<Manifest> {
    let mut archive = Archive::open(file)?;
    let manifest = archive.manifest.clone();
    let total = manifest.total_bytes();
    let mut done = 0;
    for entry in std::iter::once(&manifest.database)
        .chain(&manifest.captures)
        .chain(&manifest.files)
    {
        archive.unpack(entry, &mut std::io::sink(), file, control, &mut |bytes| {
            done += bytes;
            control.tell(Phase::Copying, done, total);
        })?;
    }
    Ok(manifest)
}

/// Compares the file with what is here, and changes nothing.
pub async fn plan(
    pool: &SqlitePool,
    roots: &Roots,
    file: &Path,
    options: RestoreOptions,
    control: Control,
) -> Result<Plan> {
    on_worker(pool, roots, file, async move |pool, roots, file| {
        let mut restore = Restore::open(&pool, &roots, &file, options, control).await?;
        let result = restore.plan().await;
        restore.close().await;
        result
    })
    .await
}

/// Adds what is missing here. Never changes or deletes what is there.
pub async fn restore(
    pool: &SqlitePool,
    roots: &Roots,
    file: &Path,
    options: RestoreOptions,
    control: Control,
) -> Result<Restored> {
    on_worker(pool, roots, file, async move |pool, roots, file| {
        let vault = roots.vault()?.to_path_buf();
        std::fs::create_dir_all(&vault).map_err(Error::io(&vault))?;
        let path = vault.join(LOCK);
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(Error::io(&path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(Error::Busy),
            Err(std::fs::TryLockError::Error(error)) => return Err(Error::io(&path)(error)),
        }
        clean_libraries(&vault);
        let mut restore = Restore::open(&pool, &roots, &file, options, control).await?;
        let result = restore.run().await;
        restore.close().await;
        result
    })
    .await
}

/// Unpacking blocks, so all of it runs on a thread of its own.
async fn on_worker<T: Send + 'static>(
    pool: &SqlitePool,
    roots: &Roots,
    file: &Path,
    work: impl AsyncFnOnce(SqlitePool, Roots, PathBuf) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (pool, roots, file) = (pool.clone(), roots.clone(), file.to_path_buf());
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(work(pool, roots, file)))
        .await
        .map_err(|error| Error::damaged(format!("interrupted: {error}")))?
}

struct Restore {
    archive: Archive,
    conn: sqlx::pool::PoolConnection<sqlx::Sqlite>,
    roots: Roots,
    options: RestoreOptions,
    control: Control,
    /// The library's ids here.
    workspace: String,
    /// The tables of the backup this version knows and has.
    tables: HashSet<String>,
    /// Holds `library.db` while it is attached.
    _library: tempfile::TempDir,
    done_bytes: u64,
    total_bytes: u64,
    report: Restored,
}

struct Decisions {
    new_notes: Vec<(String, String)>,
    deleted_here: u32,
    /// Files of notes, by note.
    note_files: HashMap<String, Vec<FileEntry>>,
    /// Files missing from notes that are here.
    missing_files: Vec<(String, FileEntry)>,
    materials: Vec<(String, PathBuf, String, FileEntry)>,
    dictations: Vec<FileEntry>,
    captures: Vec<(CaptureEntry, FileEntry, Option<FileEntry>)>,
    annotations: BTreeMap<String, Vec<FileEntry>>,
    settings: Vec<(String, &'static str, Change)>,
}

impl Decisions {
    fn bytes(&self) -> u64 {
        let notes = self
            .new_notes
            .iter()
            .filter_map(|(id, _)| self.note_files.get(id))
            .flatten();
        notes
            .chain(self.missing_files.iter().map(|(_, file)| file))
            .chain(self.materials.iter().map(|(.., file)| file))
            .chain(&self.dictations)
            .chain(
                self.captures
                    .iter()
                    .flat_map(|(_, file, thumbnail)| std::iter::once(file).chain(thumbnail)),
            )
            .chain(self.annotations.values().flatten())
            .fold(0, |total, file| total.saturating_add(file.size))
    }
}

impl Restore {
    async fn open(
        pool: &SqlitePool,
        roots: &Roots,
        file: &Path,
        options: RestoreOptions,
        control: Control,
    ) -> Result<Self> {
        control.tell(Phase::Reading, 0, 0);
        let mut archive = Archive::open(file)?;
        // Beside the notes, so its size counts against the same disk.
        let vault = roots.vault()?;
        let folder = if vault.is_dir() {
            tempfile::Builder::new()
                .prefix(PARTIAL)
                .tempdir_in(vault)
                .map_err(Error::io(vault))?
        } else {
            tempfile::tempdir().map_err(Error::io(vault))?
        };
        let entry = archive.manifest.database.clone();
        crate::require_space(folder.path(), entry.size)?;
        let library = folder.path().join("library.db");
        let mut out = std::fs::File::create_new(&library).map_err(Error::io(&library))?;
        archive.unpack(&entry, &mut out, &library, &control, &mut |_| {})?;
        drop(out);
        let tables = make_safe(&library).await?;

        let mut conn = pool.acquire().await?;
        let mut restore = {
            sqlx::query("ATTACH DATABASE ? AS backup")
                .bind(library.to_string_lossy().into_owned())
                .execute(&mut *conn)
                .await?;
            Self {
                archive,
                conn,
                roots: roots.clone(),
                options,
                control,
                workspace: String::new(),
                tables,
                _library: folder,
                done_bytes: 0,
                total_bytes: 0,
                report: Restored::default(),
            }
        };
        if let Err(error) = restore.prepare().await {
            restore.close().await;
            return Err(error);
        }
        Ok(restore)
    }

    /// Gives the connection back as it was.
    async fn close(&mut self) {
        for sql in [
            "DROP TABLE IF EXISTS temp.backup_ids",
            "DETACH DATABASE backup",
        ] {
            if let Err(error) = sqlx::query(sql).execute(&mut *self.conn).await {
                tracing::warn!(%error, "could not close the backup");
            }
        }
    }

    /// Finds the people, tags and other things of the backup that are here
    /// under another id, so the notes point to the ones that are here.
    async fn prepare(&mut self) -> Result<()> {
        let here: HashSet<String> =
            sqlx::query_scalar("SELECT name FROM main.sqlite_master WHERE type = 'table'")
                .fetch_all(&mut *self.conn)
                .await?
                .into_iter()
                .collect();
        if !here.contains("sessions") {
            return Err(Error::damaged("the app's database has no notes table"));
        }
        self.tables.retain(|table| here.contains(table));

        let own = own_ids(&mut self.conn, "main").await?;
        self.workspace = own.workspace;
        for sql in [
            "DROP TABLE IF EXISTS temp.backup_ids",
            "CREATE TEMP TABLE backup_ids (old TEXT PRIMARY KEY NOT NULL, new TEXT NOT NULL)",
        ] {
            sqlx::query(sql).execute(&mut *self.conn).await?;
        }
        for old in self.archive.manifest.own_ids.clone() {
            if old != own.person && !old.is_empty() && !own.person.is_empty() {
                sqlx::query("INSERT OR IGNORE INTO temp.backup_ids (old, new) VALUES (?, ?)")
                    .bind(old)
                    .bind(&own.person)
                    .execute(&mut *self.conn)
                    .await?;
            }
        }
        let same = [
            (
                "humans",
                "lower(trim(b.email)) <> ''",
                "lower(trim(m.email)) = lower(trim(b.email))",
            ),
            (
                "organizations",
                "trim(b.name) <> ''",
                "lower(trim(m.name)) = lower(trim(b.name))",
            ),
            (
                "tags",
                "trim(b.name) <> ''",
                "lower(trim(m.name)) = lower(trim(b.name))",
            ),
            // Types before their subtypes, which look for the type's id here.
            (
                "note_types",
                "b.parent_id = ''",
                "m.parent_id = '' AND lower(trim(m.name)) = lower(trim(b.name))",
            ),
            (
                "note_types",
                "b.parent_id <> ''",
                "m.parent_id = coalesce((SELECT new FROM temp.backup_ids WHERE old = b.parent_id), b.parent_id)
                 AND lower(trim(m.name)) = lower(trim(b.name))",
            ),
        ];
        for (table, usable, matches) in same {
            if !self.tables.contains(table) {
                continue;
            }
            sqlx::query(AssertSqlSafe(format!(
                "INSERT OR IGNORE INTO temp.backup_ids (old, new)
                 SELECT old, new FROM (
                   SELECT b.id AS old, (
                     SELECT m.id FROM main.{table} AS m
                     WHERE m.deleted_at IS NULL AND {matches}
                     ORDER BY m.created_at, m.id LIMIT 1
                   ) AS new
                   FROM backup.{table} AS b
                   WHERE {usable} AND NOT EXISTS (SELECT 1 FROM main.{table} AS m WHERE m.id = b.id)
                 ) WHERE old IS NOT NULL AND new IS NOT NULL"
            )))
            .execute(&mut *self.conn)
            .await?;
        }
        Ok(())
    }

    fn has(&self, table: &str) -> bool {
        self.tables.contains(table)
    }

    async fn plan(&mut self) -> Result<Plan> {
        let decisions = self.decide().await?;
        let mut to_add = Counts::default();
        for (id, _) in &decisions.new_notes {
            to_add.notes += 1;
            for file in decisions.note_files.get(id).into_iter().flatten() {
                count_file(&mut to_add, file);
            }
        }
        for (_, file) in &decisions.missing_files {
            count_file(&mut to_add, file);
        }
        to_add.attachments += len(&decisions.materials);
        to_add.captures = len(&decisions.captures);
        to_add.annotations = u32::try_from(decisions.annotations.len()).unwrap_or(u32::MAX);
        to_add.settings = decisions
            .settings
            .iter()
            .map(|(.., change)| match change {
                Change::Keep => 0,
                Change::Insert(_) => 1,
                Change::Extend(_, added) => *added,
            })
            .sum();
        for table in ["transcripts", "action_items"] {
            if self.has(table) {
                let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
                    "SELECT count(*) FROM backup.{table} AS s
                     WHERE s.session_id <> '' AND s.session_id IN (SELECT value FROM json_each(?))"
                )))
                .bind(ids_json(&decisions.new_notes))
                .fetch_one(&mut *self.conn)
                .await?;
                add(&mut to_add, table, count);
            }
        }
        for insert in self.library_inserts() {
            let sql = format!(
                "SELECT count(*) FROM backup.{} AS s WHERE {}",
                quote(insert.table),
                insert.count_filter()
            );
            let count: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
                .fetch_one(&mut *self.conn)
                .await?;
            add(&mut to_add, insert.table, count);
        }
        Ok(Plan {
            to_add,
            bytes_to_add: decisions.bytes(),
            deleted_here: decisions.deleted_here,
            titles: decisions
                .new_notes
                .into_iter()
                .rev()
                .take(MAX_TITLES)
                .map(|(_, title)| title)
                .collect(),
        })
    }

    async fn run(&mut self) -> Result<Restored> {
        let decisions = self.decide().await?;
        self.report.deleted_here = decisions.deleted_here;
        self.total_bytes = decisions.bytes();
        let vault = self.roots.vault()?.to_path_buf();
        crate::require_space(&vault, self.total_bytes)?;
        match self.add_all(decisions, &vault).await {
            Ok(()) => {}
            Err(Error::Cancelled) => self.report.cancelled = true,
            Err(error) => return Err(error),
        }
        Ok(std::mem::take(&mut self.report))
    }

    async fn add_all(&mut self, decisions: Decisions, vault: &Path) -> Result<()> {
        // Files come before the rows that name them, so a row never points
        // to a file that isn't there.
        for (_, folder, name, file) in &decisions.materials {
            let added = self.add_file(file, vault, folder, name)?;
            self.report.added.attachments += u32::from(added);
        }
        for file in &decisions.dictations {
            let root = self.roots.dictations.clone();
            let name = file.path.rsplit('/').next().unwrap_or_default().to_owned();
            self.add_file(file, &root, &root, &name)?;
        }
        self.control.check()?;
        self.add_library(&decisions).await?;

        let sessions = vault.join("sessions");
        let folders = files::note_folders(&self.roots.vaults[..1]);
        let folder_of = |id: &str| {
            folders
                .get(id)
                .cloned()
                .unwrap_or_else(|| sessions.join(id))
        };
        for (id, title) in &decisions.new_notes {
            self.control.check()?;
            let folder = folder_of(id);
            for file in decisions.note_files.get(id).into_iter().flatten() {
                let (folder, name) = note_file(&folder, file);
                if self.add_file(file, vault, &folder, &name)? {
                    count_file(&mut self.report.added, file);
                }
            }
            if let Err(error) = self.add_note(id, &folder).await {
                self.failed(title.clone(), error)?;
            }
        }
        for (id, file) in &decisions.missing_files {
            self.control.check()?;
            let note = folder_of(id);
            let (folder, name) = note_file(&note, file);
            if self.add_file(file, vault, &folder, &name)? {
                count_file(&mut self.report.added, file);
                if file.kind == Kind::Recording
                    && let Err(error) = self.add_attachment_rows(id, &note).await
                {
                    self.failed(file.path.clone(), error)?;
                }
            }
        }
        for (name, files) in &decisions.annotations {
            self.control.check()?;
            match self.add_annotation(name, files) {
                Ok(true) => self.report.added.annotations += 1,
                Ok(false) => {}
                Err(error) => self.failed(name.clone(), error)?,
            }
        }
        for (entry, file, thumbnail) in decisions.captures {
            self.control.check()?;
            let (id, name) = (entry.id.clone(), entry.path.clone());
            match self.add_capture(entry, &file, thumbnail.as_ref()) {
                Ok(true) => {
                    self.report.added.captures += 1;
                    let filter = format!("s.item_type = 'capture' AND s.item_id = {}", text(&id));
                    for table in ITEM_TABLES {
                        if self.tables.contains(table) {
                            add_item_rows(&mut self.conn, table, &self.workspace, &filter).await?;
                        }
                    }
                }
                Ok(false) => {}
                Err(error) => self.failed(name, error)?,
            }
        }
        self.control
            .tell(Phase::Finishing, self.total_bytes, self.total_bytes);
        Ok(())
    }

    /// Notes what could not be restored and goes on, unless nothing more can.
    fn failed(&mut self, what: String, error: Error) -> Result<()> {
        if error.is_fatal() {
            return Err(error);
        }
        tracing::warn!(%error, "part of the backup was not restored");
        if self.report.failures.len() < MAX_FAILURES {
            self.report.failures.push(Failure {
                what,
                reason: error.to_string(),
            });
        }
        Ok(())
    }

    /// Restores one file; one that can't be is reported, not fatal.
    fn add_file(
        &mut self,
        entry: &FileEntry,
        root: &Path,
        folder: &Path,
        name: &str,
    ) -> Result<bool> {
        clean_partials(folder);
        let before = self.done_bytes;
        let (total, control) = (self.total_bytes, self.control.clone());
        let mut done = before;
        let result = self
            .archive
            .restore(entry, root, folder, name, &self.control, &mut |bytes| {
                done += bytes;
                control.tell(Phase::Copying, done, total);
            });
        self.done_bytes = before + entry.size;
        match result {
            Ok(added) => Ok(added),
            Err(error) => {
                self.failed(entry.path.clone(), error)?;
                Ok(false)
            }
        }
    }

    async fn decide(&mut self) -> Result<Decisions> {
        let notes: Vec<(String, String, Option<i64>)> = sqlx::query_as(
            "SELECT s.id, s.title,
                    (SELECT m.deleted_at IS NOT NULL FROM main.sessions AS m WHERE m.id = s.id)
             FROM backup.sessions AS s WHERE s.id IS NOT NULL ORDER BY s.created_at, s.id",
        )
        .fetch_all(&mut *self.conn)
        .await?;
        let mut new_notes = Vec::new();
        let mut here = HashSet::new();
        let mut deleted_here = 0;
        for (id, title, deleted) in notes {
            match deleted {
                None => new_notes.push((id, title)),
                Some(0) => {
                    here.insert(id);
                }
                Some(_) => deleted_here += 1,
            }
        }

        let mut note_files: HashMap<String, Vec<FileEntry>> = HashMap::new();
        let mut dictations = Vec::new();
        let mut materials = HashMap::new();
        let mut captures = HashMap::new();
        let mut thumbnails = HashMap::new();
        let mut annotations: BTreeMap<String, Vec<FileEntry>> = BTreeMap::new();
        for file in &self.archive.manifest.files {
            let names: Vec<&str> = file.path.split('/').collect();
            // The place says what it is; a kind or place from a newer version
            // is left out.
            match (file.kind, names.as_slice()) {
                (Kind::Recording, ["notes", id, name])
                    if self.options.recordings
                        && RECORDINGS.contains(name)
                        && files::is_uuid(id) =>
                {
                    note_files
                        .entry((*id).to_owned())
                        .or_default()
                        .push(file.clone());
                }
                (Kind::Attachment, ["notes", id, ATTACHMENTS, _]) if files::is_uuid(id) => {
                    note_files
                        .entry((*id).to_owned())
                        .or_default()
                        .push(file.clone());
                }
                (Kind::Material, ["materials", id]) => {
                    materials.insert((*id).to_owned(), file.clone());
                }
                (Kind::Dictation, ["dictations", name])
                    if self.options.recordings
                        && self.options.dictations
                        && !self.roots.dictations.join(name).exists() =>
                {
                    dictations.push(file.clone());
                }
                (Kind::Capture, ["captures", id, _]) if self.options.captures => {
                    captures.insert((*id).to_owned(), file.clone());
                }
                (Kind::Capture, ["thumbnails", name]) if self.options.captures => {
                    if let Some(id) = name.strip_suffix(".png") {
                        thumbnails.insert(id.to_owned(), file.clone());
                    }
                }
                (Kind::Annotation, ["annotations", name, _, ..]) if self.options.captures => {
                    annotations
                        .entry((*name).to_owned())
                        .or_default()
                        .push(file.clone());
                }
                _ => {}
            }
        }
        annotations.retain(|name, files| {
            !self.roots.annotations.join(name).exists()
                && files
                    .iter()
                    .any(|file| file.path == format!("annotations/{name}/annotation.json"))
        });

        let missing_files = self.missing_files(&here, &note_files).await?;
        let materials = self.missing_materials(materials).await?;
        if !dictations.is_empty() && self.has("dictation_history") {
            // Only the recordings of dictations that will be added.
            let wanted: HashSet<String> = sqlx::query_scalar(
                "SELECT audio_path FROM backup.dictation_history AS s
                 WHERE audio_path IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM main.dictation_history AS m WHERE m.id = s.id)",
            )
            .fetch_all(&mut *self.conn)
            .await?
            .into_iter()
            .collect();
            dictations.retain(|file| {
                file.path
                    .strip_prefix("dictations/")
                    .is_some_and(|name| wanted.contains(name))
            });
        } else {
            dictations.clear();
        }
        Ok(Decisions {
            new_notes,
            deleted_here,
            note_files,
            missing_files,
            materials,
            dictations,
            captures: self.missing_captures(captures, thumbnails)?,
            annotations,
            settings: self.missing_settings().await?,
        })
    }

    /// Recordings and attachments that notes here have lost. What the person
    /// deleted from a note stays deleted, and a sensitive note keeps no audio.
    async fn missing_files(
        &mut self,
        here: &HashSet<String>,
        note_files: &HashMap<String, Vec<FileEntry>>,
    ) -> Result<Vec<(String, FileEntry)>> {
        let folders = files::note_folders(&self.roots.vaults);
        let mut missing = Vec::new();
        let mut ids: Vec<&String> = note_files.keys().filter(|id| here.contains(*id)).collect();
        ids.sort();
        for id in ids {
            let folder = folders.get(id);
            let absent: Vec<&FileEntry> = note_files[id]
                .iter()
                .filter(|file| match file.kind {
                    Kind::Recording => folder.is_none_or(|dir| files::recording(dir).is_none()),
                    _ => folder.is_none_or(|dir| {
                        let (dir, name) = note_file(dir, file);
                        !dir.join(name).exists()
                    }),
                })
                .collect();
            if absent.is_empty() {
                continue;
            }
            let keeps_audio: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS(SELECT 1 FROM main.sessions WHERE id = ?1 AND sensitive <> 0)
                   AND NOT EXISTS(SELECT 1 FROM main.session_attachments
                     WHERE session_id = ?1 AND source_type = 'session_audio' AND deleted_at IS NOT NULL)
                   AND NOT EXISTS(SELECT 1 FROM main.app_settings
                     WHERE id = 'capture_lifecycle_pending:' || ?1)",
            )
            .bind(id)
            .fetch_one(&mut *self.conn)
            .await?;
            let attached: HashSet<String> = sqlx::query_scalar(
                "SELECT relative_path FROM main.session_attachments
                 WHERE session_id = ? AND deleted_at IS NULL",
            )
            .bind(id)
            .fetch_all(&mut *self.conn)
            .await?
            .into_iter()
            .collect();
            missing.extend(
                absent
                    .into_iter()
                    .filter(|file| match file.kind {
                        Kind::Recording => keeps_audio,
                        _ => attached.contains(&file.path[format!("notes/{id}/").len()..]),
                    })
                    .map(|file| (id.clone(), file.clone())),
            );
        }
        Ok(missing)
    }

    async fn missing_materials(
        &mut self,
        mut found: HashMap<String, FileEntry>,
    ) -> Result<Vec<(String, PathBuf, String, FileEntry)>> {
        if !self.has("folder_attachments") {
            return Ok(Vec::new());
        }
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT id, folder_path, relative_path FROM backup.folder_attachments ORDER BY id",
        )
        .fetch_all(&mut *self.conn)
        .await?;
        let sessions = self.roots.vault()?.join("sessions");
        let mut missing = Vec::new();
        for (id, folder, relative) in rows {
            let path = format!("{folder}/{relative}");
            let Some(file) = found.remove(&id) else {
                continue;
            };
            if !is_folder_path(&path) {
                continue;
            }
            let Some((parent, name)) = path.rsplit_once('/') else {
                continue;
            };
            let parent = sessions.join(parent);
            if parent.join(name).exists() {
                continue;
            }
            // One removed from the folder here stays removed.
            let removed: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM main.folder_attachments WHERE id = ? AND deleted_at IS NOT NULL)",
            )
            .bind(&id)
            .fetch_one(&mut *self.conn)
            .await?;
            if !removed {
                missing.push((id, parent, name.to_owned(), file));
            }
        }
        Ok(missing)
    }

    fn missing_captures(
        &mut self,
        mut found: HashMap<String, FileEntry>,
        mut thumbnails: HashMap<String, FileEntry>,
    ) -> Result<Vec<(CaptureEntry, FileEntry, Option<FileEntry>)>> {
        let Some(list) = self.archive.manifest.captures.clone() else {
            return Ok(Vec::new());
        };
        if !self.options.captures {
            return Ok(Vec::new());
        }
        if list.size > MAX_CAPTURES_BYTES {
            return Err(Error::damaged("its list of captures is too large"));
        }
        let mut json = Vec::new();
        let path = self.archive.path().to_path_buf();
        self.archive
            .unpack(&list, &mut json, &path, &self.control, &mut |_| {})?;
        let entries: Vec<serde_json::Value> = serde_json::from_slice(&json)
            .map_err(|error| Error::damaged(format!("captures: {error}")))?;
        let index = std::fs::read(Layout::new(self.roots.captures.clone()).index_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .unwrap_or_default();
        let here: HashSet<&str> = index["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["id"].as_str())
            .collect();
        let room = anlg_capture_core::index::MAX_ENTRIES.saturating_sub(here.len());
        Ok(entries
            .into_iter()
            .filter_map(|entry| serde_json::from_value::<CaptureEntry>(entry).ok())
            .filter(|entry| {
                anlg_capture_core::layout::is_capture_id(&entry.id)
                    && files::is_plain_name(&entry.path)
                    && !here.contains(entry.id.as_str())
            })
            .filter_map(|entry| {
                let file = found.remove(&entry.id)?;
                let thumbnail = thumbnails.remove(&entry.id);
                Some((entry, file, thumbnail))
            })
            // Newest first, so the oldest are the ones there is no room for.
            .take(room)
            .collect())
    }

    async fn missing_settings(&mut self) -> Result<Vec<(String, &'static str, Change)>> {
        if !self.options.settings {
            return Ok(Vec::new());
        }
        // A synced preference wins over a setting with its name, as in the app.
        let mut now: HashMap<String, (String, &'static str)> = HashMap::new();
        for table in ["app_settings", "synced_preferences"] {
            let rows: Vec<(String, String)> = sqlx::query_as(AssertSqlSafe(format!(
                "SELECT id, value_json FROM main.{table}"
            )))
            .fetch_all(&mut *self.conn)
            .await?;
            now.extend(rows.into_iter().map(|(id, value)| (id, (value, table))));
        }
        let mut wanted: BTreeMap<String, (String, &'static str)> = BTreeMap::new();
        for table in ["app_settings", "synced_preferences"] {
            if self.has(table) {
                let rows: Vec<(String, String)> = sqlx::query_as(AssertSqlSafe(format!(
                    "SELECT id, value_json FROM backup.{table}"
                )))
                .fetch_all(&mut *self.conn)
                .await?;
                wanted.extend(rows.into_iter().map(|(id, value)| (id, (value, table))));
            }
        }
        Ok(wanted
            .into_iter()
            .map(|(id, (value, table))| {
                let current = now.get(&id);
                let change = settings::change(
                    &id,
                    &value,
                    current.map(|(value, _)| value.as_str()),
                    &|other| now.get(other).map(|(value, _)| value.clone()),
                );
                let table = current.map_or(table, |(_, table)| *table);
                (id, table, change)
            })
            .filter(|(.., change)| *change != Change::Keep)
            .collect())
    }

    /// The statements that add what isn't a note. Chat messages come before
    /// their chat, since they go in only with a chat that is missing.
    fn library_inserts(&self) -> Vec<Insert> {
        let mut inserts = Vec::new();
        for table in [
            "folders",
            "folder_attachments",
            "note_types",
            "organizations",
            "humans",
            "tags",
            "templates",
            "daily_notes",
            "chat_messages",
            "chat_groups",
            "dictation_history",
            "action_items",
        ] {
            if !self.has(table) || (table == "dictation_history" && !self.options.dictations) {
                continue;
            }
            let filter = match table {
                "folders" => {
                    "s.path <> '' AND NOT EXISTS (
                       SELECT 1 FROM main.folders AS m WHERE m.path = s.path AND m.deleted_at IS NULL)"
                }
                "folder_attachments" => {
                    "NOT EXISTS (
                       SELECT 1 FROM main.folder_attachments AS m
                       WHERE m.folder_path = s.folder_path AND m.relative_path = s.relative_path
                         AND m.deleted_at IS NULL)"
                }
                "templates" => {
                    "NOT EXISTS (
                       SELECT 1 FROM main.templates AS m
                       WHERE m.title = s.title AND m.sections_json = s.sections_json)"
                }
                "daily_notes" => {
                    "NOT EXISTS (
                       SELECT 1 FROM main.daily_notes AS m
                       WHERE m.note_date = s.note_date AND m.deleted_at IS NULL)"
                }
                "chat_messages" => {
                    "s.chat_group_id IN (SELECT id FROM backup.chat_groups)
                     AND NOT EXISTS (SELECT 1 FROM main.chat_groups AS m WHERE m.id = s.chat_group_id)"
                }
                "action_items" => "s.session_id = ''",
                _ => "1",
            };
            inserts.push(Insert { table, filter });
        }
        inserts
    }

    async fn add_library(&mut self, decisions: &Decisions) -> Result<()> {
        let inserts = self.library_inserts();
        let mut added = Counts::default();
        let mut tx = self.conn.begin_with("BEGIN IMMEDIATE").await?;
        let item_tables: Vec<&str> = ITEM_TABLES
            .into_iter()
            .filter(|table| self.tables.contains(*table))
            .collect();
        find_new_items(&mut tx, &item_tables).await?;
        for insert in inserts {
            let mut overrides: Vec<(&str, String)> = Vec::new();
            if insert.table == "folders" {
                // The id can belong to a folder that was deleted here.
                overrides.push((
                    "id",
                    "CASE WHEN EXISTS (SELECT 1 FROM main.folders AS m WHERE m.id = s.id)
                     THEN lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4'
                       || substr(hex(randomblob(2)), 2) || '-8' || substr(hex(randomblob(2)), 2)
                       || '-' || hex(randomblob(6)))
                     ELSE s.id END"
                        .to_owned(),
                ));
            }
            if insert.table == "folder_attachments" {
                overrides.push(("storage_kind", "'local_file'".into()));
                overrides.push(("cloud_object_key", "''".into()));
            }
            if insert.table == "dictation_history" {
                // Only a recording that is there, by a name in its folder.
                let present: Vec<String> = files::files(&self.roots.dictations)
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect();
                overrides.push((
                    "audio_path",
                    format!(
                        "CASE WHEN s.audio_path IN (SELECT value FROM json_each({}))
                         THEN s.audio_path END",
                        text(&serde_json::Value::from(present).to_string())
                    ),
                ));
            }
            let count = insert_rows(
                &mut tx,
                insert.table,
                &self.workspace,
                &overrides,
                &insert.filter(),
                &[],
            )
            .await?;
            add(&mut added, insert.table, count);
        }
        for table in &item_tables {
            add_item_rows(&mut tx, table, &self.workspace, &here_already_sql()).await?;
        }
        for (id, table, change) in &decisions.settings {
            let (sql, value, count) = match change {
                Change::Keep => continue,
                Change::Insert(value) => (
                    format!(
                        "INSERT INTO main.{table} (id, value_json) VALUES (?1, ?2)
                         ON CONFLICT (id) DO NOTHING"
                    ),
                    value,
                    1,
                ),
                Change::Extend(value, added) => (
                    format!(
                        "INSERT INTO main.{table} (id, value_json) VALUES (?1, ?2)
                         ON CONFLICT (id) DO UPDATE SET value_json = excluded.value_json,
                           updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')"
                    ),
                    value,
                    *added,
                ),
            };
            let result = sqlx::query(AssertSqlSafe(sql))
                .bind(id)
                .bind(value)
                .execute(&mut *tx)
                .await?;
            if result.rows_affected() > 0 {
                added.settings += count;
            }
        }
        tx.commit().await?;
        let report = &mut self.report.added;
        // Files of folders are counted as they are written.
        report.folders += added.folders;
        report.contacts += added.contacts;
        report.tags += added.tags;
        report.tasks += added.tasks;
        report.templates += added.templates;
        report.note_types += added.note_types;
        report.chats += added.chats;
        report.daily_notes += added.daily_notes;
        report.dictations += added.dictations;
        report.settings += added.settings;
        Ok(())
    }

    /// Adds a note with everything that belongs to it, or nothing.
    async fn add_note(&mut self, id: &str, folder: &Path) -> Result<()> {
        if id.len() > 128
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c))
        {
            return Err(Error::damaged("unusable id"));
        }
        let has_table = self.has("session_attachments");
        let attachments = present_attachments(&mut self.conn, has_table, id, folder).await?;
        let tables: Vec<&NoteTable> = NOTE_TABLES
            .iter()
            .filter(|table| self.has(table.name))
            .collect();
        let path: Option<String> =
            sqlx::query_scalar("SELECT folder_path FROM backup.sessions WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *self.conn)
                .await?;
        let mut transcripts = 0;
        let mut tasks = 0;
        let mut tx = self.conn.begin_with("BEGIN IMMEDIATE").await?;
        for table in tables {
            let mut overrides: Vec<(&str, String)> = Vec::new();
            let mut filter = match table.owner {
                Owner::Note(column) => format!("s.{} = {}", quote(column), text(id)),
                Owner::Transcript(column) => format!(
                    "s.{} IN (SELECT id FROM backup.transcripts WHERE session_id = {})",
                    quote(column),
                    text(id)
                ),
            };
            match table.name {
                "sessions"
                    if !path
                        .as_deref()
                        .is_none_or(|p| p.is_empty() || is_folder_path(p)) =>
                {
                    overrides.push(("folder_path", "''".into()));
                }
                "session_attachments" => {
                    overrides.push(("storage_kind", "'local_file'".into()));
                    overrides.push(("cloud_object_key", "''".into()));
                    filter = format!(
                        "{filter} AND s.id IN (SELECT value FROM json_each({}))",
                        text(&attachments)
                    );
                }
                "attachment_local_state" => {
                    filter = format!(
                        "{filter} AND s.attachment_id IN (SELECT value FROM json_each({}))",
                        text(&attachments)
                    );
                }
                _ => {}
            }
            let mentions = mentioned(&mut tx, table, &filter).await?;
            let count = insert_rows(
                &mut tx,
                table.name,
                &self.workspace,
                &overrides,
                &filter,
                &mentions,
            )
            .await?;
            match table.name {
                // Made here since the plan, by the app or another restore.
                "sessions" if count == 0 => return Ok(()),
                "transcripts" => transcripts = count,
                "action_items" => tasks = count,
                _ => {}
            }
        }
        for table in ITEM_TABLES {
            if self.tables.contains(table) {
                add_item_rows(&mut tx, table, &self.workspace, &here_already_sql()).await?;
            }
        }
        tx.commit().await?;
        self.report.added.notes += 1;
        add(&mut self.report.added, "transcripts", transcripts);
        add(&mut self.report.added, "action_items", tasks);
        Ok(())
    }

    /// The rows of a recording given back to a note that is here.
    async fn add_attachment_rows(&mut self, id: &str, folder: &Path) -> Result<()> {
        let has_table = self.has("session_attachments");
        let attachments = present_attachments(&mut self.conn, has_table, id, folder).await?;
        let mut tx = self.conn.begin_with("BEGIN IMMEDIATE").await?;
        for (table, key) in [
            ("session_attachments", "id"),
            ("attachment_local_state", "attachment_id"),
        ] {
            if !self.tables.contains(table) {
                continue;
            }
            let mut overrides = Vec::new();
            if table == "session_attachments" {
                overrides.push(("storage_kind", "'local_file'".to_owned()));
                overrides.push(("cloud_object_key", "''".to_owned()));
            }
            let filter = format!(
                "s.session_id = {} AND s.{key} IN (SELECT value FROM json_each({}))
                 AND s.{key} IN (SELECT id FROM backup.session_attachments WHERE source_type = 'session_audio')",
                text(id),
                text(&attachments)
            );
            insert_rows(&mut tx, table, &self.workspace, &overrides, &filter, &[]).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Writes the bundle beside the others under a hidden name, and gives it
    /// its own once it is whole.
    fn add_annotation(&mut self, name: &str, files: &[FileEntry]) -> Result<bool> {
        let root = self.roots.annotations.clone();
        let target = root.join(name);
        let partial = root.join(format!("{PARTIAL}{name}"));
        if partial.symlink_metadata().is_ok() {
            std::fs::remove_dir_all(&partial).map_err(Error::io(&partial))?;
        }
        let result = (|| {
            for file in files {
                let mut names: Vec<&str> = file.path.split('/').skip(2).collect();
                let Some(last) = names.pop() else { continue };
                let folder = names
                    .iter()
                    .fold(partial.clone(), |dir, name| dir.join(name));
                let (total, control) = (self.total_bytes, self.control.clone());
                let done = &mut self.done_bytes;
                self.archive
                    .restore(file, &root, &folder, last, &self.control, &mut |bytes| {
                        *done += bytes;
                        control.tell(Phase::Copying, *done, total);
                    })?;
            }
            if target.exists() {
                return Ok(false);
            }
            std::fs::rename(&partial, &target).map_err(Error::io(&target))?;
            Ok(true)
        })();
        if !matches!(result, Ok(true)) {
            let _ = std::fs::remove_dir_all(&partial);
        }
        result
    }

    fn add_capture(
        &mut self,
        mut entry: CaptureEntry,
        file: &FileEntry,
        thumbnail: Option<&FileEntry>,
    ) -> Result<bool> {
        let layout = Layout::new(self.roots.captures.clone());
        layout.ensure().map_err(Error::io(layout.root()))?;
        let folder = layout.files_dir();
        // Another capture can have the name; one with the same bytes is this
        // one, restored before its place in the list was written.
        let mut name = entry.path.clone();
        if folder.join(&name).exists() && !holds(&folder.join(&name), file) {
            name = format!("{}-{name}", entry.id);
        }
        let target = folder.join(&name);
        if !target.exists() {
            let (total, control) = (self.total_bytes, self.control.clone());
            let done = &mut self.done_bytes;
            self.archive.restore(
                file,
                layout.root(),
                &folder,
                &name,
                &self.control,
                &mut |bytes| {
                    *done += bytes;
                    control.tell(Phase::Copying, *done, total);
                },
            )?;
        } else if !holds(&target, file) {
            return Ok(false);
        }
        let picture = layout.thumbnail_path(&entry.id);
        if let Some(thumbnail) = thumbnail
            && let Err(error) = self.archive.restore(
                thumbnail,
                layout.root(),
                &layout.thumbs_dir(),
                &format!("{}.png", entry.id),
                &self.control,
                &mut |_| {},
            )
            && error.is_fatal()
        {
            return Err(error);
        }
        entry.path = target.to_string_lossy().into_owned();
        entry.thumbnail_path = picture.to_string_lossy().into_owned();
        entry.in_library = true;
        entry.bytes = file.size;

        // The app takes the same lock around the list.
        let lock = layout.root().join(CAPTURE_INDEX_LOCK);
        let _lock = anlg_capture_core::fs::lock_exclusive(&lock).map_err(Error::io(&lock))?;
        let path = layout.index_path();
        let mut index = Index::load(&path).map_err(Error::io(&path))?.index;
        if !index.insert_missing(entry) {
            return Ok(false);
        }
        index.save(&path).map_err(Error::io(&path))?;
        Ok(true)
    }
}

struct Insert {
    table: &'static str,
    filter: &'static str,
}

impl Insert {
    fn filter(&self) -> String {
        self.filter.to_owned()
    }

    /// The filter with the check for the id that `insert_rows` adds.
    fn count_filter(&self) -> String {
        let id = mapped("s.id");
        let named = match self.table {
            // A folder whose id is taken gets a new one.
            "folders" => return self.filter(),
            // The person's own empty card is not a contact to count.
            "humans" => " AND (s.name <> '' OR s.email <> '')",
            _ => "",
        };
        format!(
            "{}{named} AND NOT EXISTS (SELECT 1 FROM main.{} AS m WHERE m.id = {id})",
            self.filter, self.table
        )
    }
}

/// `text` as an SQL literal.
fn text(text: &str) -> String {
    format!("'{}'", text.replace('\0', "").replace('\'', "''"))
}

/// The id in `column`, or the one it has here.
fn mapped(column: &str) -> String {
    format!("coalesce((SELECT new FROM temp.backup_ids WHERE old = {column}), {column})")
}

/// The folders, and in older libraries the tags, of what isn't a note.
const ITEM_TABLES: [&str; 2] = ["item_tags", "item_folders"];
/// Where each kind of item is kept.
const ITEMS: [(&str, &str); 3] = [
    ("task", "action_items"),
    ("dictation", "dictation_history"),
    ("template", "templates"),
];

/// Lists the items with folders that aren't here yet, before any is added:
/// one that is here keeps the folders it has.
async fn find_new_items(conn: &mut SqliteConnection, tables: &[&str]) -> Result<()> {
    for sql in [
        "DROP TABLE IF EXISTS temp.backup_new_items",
        "CREATE TEMP TABLE backup_new_items (
           item_type TEXT NOT NULL, item_id TEXT NOT NULL, PRIMARY KEY (item_type, item_id))",
    ] {
        sqlx::query(sql).execute(&mut *conn).await?;
    }
    for table in tables {
        for (kind, home) in ITEMS {
            sqlx::query(AssertSqlSafe(format!(
                "INSERT OR IGNORE INTO temp.backup_new_items
                 SELECT s.item_type, s.item_id FROM backup.{table} AS s
                 WHERE s.item_type = '{kind}'
                   AND NOT EXISTS (SELECT 1 FROM main.{home} AS m WHERE m.id = s.item_id)"
            )))
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// Selects the rows of the new items that were added by now.
fn here_already_sql() -> String {
    let added = ITEMS
        .map(|(kind, home)| {
            format!("(s.item_type = '{kind}' AND s.item_id IN (SELECT id FROM main.{home}))")
        })
        .join(" OR ");
    format!(
        "(s.item_type, s.item_id) IN (SELECT item_type, item_id FROM temp.backup_new_items)
         AND ({added})"
    )
}

async fn add_item_rows(
    conn: &mut SqliteConnection,
    table: &str,
    workspace: &str,
    filter: &str,
) -> Result<()> {
    insert_rows(conn, table, workspace, &[], filter, &[]).await?;
    Ok(())
}

/// Copies the rows of the backup's `table` that `filter` selects and whose
/// key isn't here. Only the columns both have are copied: one of a newer
/// version is left out, and one the backup lacks takes its default.
async fn insert_rows(
    conn: &mut SqliteConnection,
    table: &str,
    workspace: &str,
    overrides: &[(&str, String)],
    filter: &str,
    mentions: &[(String, String)],
) -> Result<i64> {
    let theirs: HashSet<String> = columns(conn, "backup", table)
        .await?
        .into_iter()
        .map(|column| column.name)
        .collect();
    let ours = columns(conn, "main", table).await?;
    let mentioning = NOTE_TABLES
        .iter()
        .find(|known| known.name == table)
        .map(|known| known.mentions)
        .unwrap_or_default();
    let value = |name: &str| {
        let column = format!("s.{}", quote(name));
        if let Some((_, value)) = overrides.iter().find(|(column, _)| *column == name) {
            value.clone()
        } else if name == "workspace_id" && !workspace.is_empty() {
            format!(
                "CASE WHEN {column} IN (SELECT old FROM temp.backup_ids) THEN {} ELSE {column} END",
                text(workspace)
            )
        } else if ID_COLUMNS.contains(&name) || (table == "humans" && name == "id") {
            mapped(&column)
        } else if mentioning.contains(&name) {
            mentions.iter().fold(column, |value, (old, new)| {
                format!("replace({value}, {}, {})", text(old), text(new))
            })
        } else {
            column
        }
    };
    let shared: Vec<&str> = ours
        .iter()
        .map(|column| column.name.as_str())
        .filter(|name| theirs.contains(*name))
        .collect();
    let keys: Vec<String> = ours
        .iter()
        .filter(|column| column.key && theirs.contains(&column.name))
        .map(|column| format!("m.{} = {}", quote(&column.name), value(&column.name)))
        .collect();
    if keys.is_empty() {
        return Err(Error::damaged(format!("{table} has no key")));
    }
    // A folder's id is made anew when it is taken.
    let missing = if table == "folders" {
        String::new()
    } else {
        format!(
            " AND NOT EXISTS (SELECT 1 FROM main.{table} AS m WHERE {})",
            keys.join(" AND "),
            table = quote(table),
        )
    };
    let result = sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO main.{table} ({}) SELECT {} FROM backup.{table} AS s WHERE {filter}{missing}",
        shared
            .iter()
            .map(|name| quote(name))
            .collect::<Vec<_>>()
            .join(", "),
        shared
            .iter()
            .map(|name| value(name))
            .collect::<Vec<_>>()
            .join(", "),
        table = quote(table),
    )))
    .execute(conn)
    .await?;
    Ok(i64::try_from(result.rows_affected()).unwrap_or(i64::MAX))
}

/// The ids that differ here and that the text of the selected rows names.
async fn mentioned(
    conn: &mut SqliteConnection,
    table: &NoteTable,
    filter: &str,
) -> Result<Vec<(String, String)>> {
    let theirs = columns(conn, "backup", table.name).await?;
    let found: Vec<String> = table
        .mentions
        .iter()
        .filter(|name| theirs.iter().any(|column| column.name == **name))
        .map(|name| format!("instr(s.{}, ids.old) > 0", quote(name)))
        .collect();
    if found.is_empty() {
        return Ok(Vec::new());
    }
    // Short ids could be part of other text; the app's are UUIDs. SQLite
    // nests expressions up to a depth of 1000.
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "SELECT ids.old, ids.new FROM temp.backup_ids AS ids
         WHERE length(ids.old) >= 32
           AND EXISTS (SELECT 1 FROM backup.{} AS s WHERE {filter} AND ({}))
         ORDER BY ids.old LIMIT 500",
        quote(table.name),
        found.join(" OR ")
    )))
    .fetch_all(conn)
    .await?)
}

/// The ids of the note's attachments worth a row, as JSON: a recording only
/// when its file is here, or the note would claim to have one.
async fn present_attachments(
    conn: &mut SqliteConnection,
    has_table: bool,
    id: &str,
    folder: &Path,
) -> Result<String> {
    let rows: Vec<(String, String, String)> = if has_table {
        sqlx::query_as(
            "SELECT id, relative_path, source_type FROM backup.session_attachments
             WHERE session_id = ?",
        )
        .bind(id)
        .fetch_all(conn)
        .await?
    } else {
        Vec::new()
    };
    let ids: Vec<String> = rows
        .into_iter()
        .filter(|(_, path, source)| {
            files::plain_path(path).is_some()
                && (source != "session_audio" || folder.join(path).is_file())
        })
        .map(|(id, ..)| id)
        .collect();
    Ok(serde_json::Value::from(ids).to_string())
}

/// Checks that `library.db` is plain tables of data, and leaves only those
/// this version knows something about. Its indexes are made anew: nothing
/// else from the file is ever run.
async fn make_safe(path: &Path) -> Result<HashSet<String>> {
    let damaged = |error: sqlx::Error| Error::damaged(format!("library: {error}"));
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .pragma("trusted_schema", "OFF")
        .pragma("cell_size_check", "ON")
        .connect()
        .await
        .map_err(damaged)?;
    let check: String = sqlx::query_scalar("PRAGMA quick_check(1)")
        .fetch_one(&mut conn)
        .await
        .map_err(damaged)?;
    if check != "ok" {
        return Err(Error::damaged(format!("library: {check}")));
    }
    let schema: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT type, name, sql FROM sqlite_master")
            .fetch_all(&mut conn)
            .await
            .map_err(damaged)?;
    let mut tables = HashSet::new();
    for (kind, name, sql) in schema {
        match (kind.as_str(), sql) {
            // SQLite's own index of a primary key.
            ("index", None) => {}
            ("index", Some(_)) => {
                sqlx::query(AssertSqlSafe(format!("DROP INDEX {}", quote(&name))))
                    .execute(&mut conn)
                    .await
                    .map_err(damaged)?;
            }
            // One pair of parentheses holds columns alone: no expression, no
            // generated column, no virtual table.
            ("table", Some(sql)) if sql.matches('(').count() == 1 && !has_virtual(&sql) => {
                if is_known(&name) {
                    tables.insert(name);
                }
            }
            _ => return Err(Error::damaged(format!("library: unexpected {kind} {name}"))),
        }
    }
    if !tables.contains("sessions") {
        return Err(Error::damaged("library: no notes table"));
    }
    for table in NOTE_TABLES
        .iter()
        .map(|table| table.name)
        .chain(LIBRARY_TABLES.iter().copied())
        .filter(|table| tables.contains(*table))
    {
        let found = columns(&mut conn, "main", table)
            .await
            .map_err(|error| Error::damaged(format!("library: {error}")))?;
        for column in [
            "id",
            "session_id",
            "transcript_id",
            "attachment_id",
            "chat_group_id",
        ] {
            if found.iter().any(|found| found.name == column) {
                sqlx::query(AssertSqlSafe(format!(
                    "CREATE INDEX {} ON {}({})",
                    quote(&format!("restore_{table}_{column}")),
                    quote(table),
                    quote(column)
                )))
                .execute(&mut conn)
                .await
                .map_err(damaged)?;
            }
        }
    }
    conn.close().await.map_err(damaged)?;
    Ok(tables)
}

fn has_virtual(sql: &str) -> bool {
    sql.to_uppercase().starts_with("CREATE VIRTUAL")
}

/// The folder and name of a note's file from the archive.
fn note_file(note: &Path, file: &FileEntry) -> (PathBuf, String) {
    let name = file.path.rsplit('/').next().unwrap_or_default().to_owned();
    let folder = if file.kind == Kind::Attachment {
        note.join(ATTACHMENTS)
    } else {
        note.to_path_buf()
    };
    (folder, name)
}

/// A folder path as the app makes them: names between slashes, none of which
/// leaves the folder.
fn is_folder_path(path: &str) -> bool {
    let forbidden: &[char] = if cfg!(windows) {
        &['\\', '\0', ':']
    } else {
        &['\\', '\0']
    };
    !path.contains(forbidden)
        && path
            .split('/')
            .all(|name| !matches!(name, "" | "." | "..") && !name.chars().any(char::is_control))
}

/// Whether the file at `path` is the one `entry` describes.
fn holds(path: &Path, entry: &FileEntry) -> bool {
    use sha2::{Digest, Sha256};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    if file
        .metadata()
        .map_or(true, |found| found.len() != entry.size)
    {
        return false;
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match std::io::Read::read(&mut file, &mut buffer) {
            Ok(0) => break,
            Ok(read) => hash.update(&buffer[..read]),
            Err(_) => return false,
        }
    }
    crate::create::hex(&hash.finalize()).eq_ignore_ascii_case(&entry.sha256)
}

/// Removes what a restore that was cut short left in `folder`. The lock says
/// no other one is running.
fn clean_partials(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PARTIAL)
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Removes the unpacked databases of restores and previews that never ended.
fn clean_libraries(vault: &Path) {
    const OLD: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(vault).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|found| found.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > OLD));
        if old
            && entry.file_name().to_string_lossy().starts_with(PARTIAL)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn ids_json(notes: &[(String, String)]) -> String {
    serde_json::Value::from(notes.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>()).to_string()
}

fn len<T>(items: &[T]) -> u32 {
    u32::try_from(items.len()).unwrap_or(u32::MAX)
}

fn count_file(counts: &mut Counts, file: &FileEntry) {
    match file.kind {
        Kind::Recording => counts.recordings += 1,
        Kind::Attachment | Kind::Material => counts.attachments += 1,
        _ => {}
    }
}

fn add(counts: &mut Counts, table: &str, count: i64) {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    let field = match table {
        "sessions" => &mut counts.notes,
        "transcripts" => &mut counts.transcripts,
        "action_items" => &mut counts.tasks,
        "folders" => &mut counts.folders,
        "humans" | "organizations" => &mut counts.contacts,
        "tags" => &mut counts.tags,
        "templates" => &mut counts.templates,
        "note_types" => &mut counts.note_types,
        "chat_groups" => &mut counts.chats,
        "daily_notes" => &mut counts.daily_notes,
        "dictation_history" => &mut counts.dictations,
        _ => return,
    };
    *field += count;
}
