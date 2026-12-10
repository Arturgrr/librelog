//! Keeps a folder with one Markdown file per meeting, rewritten after every
//! edit, for notes apps such as Obsidian and Logseq. It renders the same
//! Markdown as the export, finds its files again by the meeting ID inside
//! them, and keeps the properties people add to their YAML header.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::SqlitePool;
use tauri::Manager;

use crate::MarkdownExportOptions;
use crate::commands::{
    configured_markdown_filename, load_setting, persist_markdown_export, record_automation_run,
    selected_export_content, sha256_hex,
};

const ENABLED_KEY: &str = "automation_markdown_mirror_enabled";
const DIRECTORY_KEY: &str = "automation_markdown_mirror_directory";
const OPTIONS_KEY: &str = "automation_markdown_mirror_options";
const LAST_RUN_KEY: &str = "automation_markdown_mirror_last_run";

/// Edits come in bursts, such as typing in a note; rewrite once they settle.
const DEBOUNCE: Duration = Duration::from_secs(3);
/// The tables a mirrored file is rendered from. `search_index_dirty` changes
/// with every meeting, note and transcript edit.
const WATCHED_TABLES: &[&str] = &[
    "search_index_dirty",
    "sessions",
    "session_participants",
    "session_tags",
    "tags",
    "action_items",
    "humans",
    "app_settings",
];
/// The header keys Librelog writes. Every other key is someone's own and is
/// kept when the file is rewritten.
const OWNED_PROPERTIES: &[&str] = &[
    "title",
    "date",
    "end",
    "id",
    "folder",
    "series",
    "participants",
    "tags",
    "action_items",
    "decisions",
];

pub(crate) fn spawn<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        let runtime = loop {
            if let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() {
                break runtime.inner().clone();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        if let Err(error) = runtime.wait_until_ready().await {
            tracing::error!(%error, "markdown mirror waiting for the database failed");
            return;
        }
        let mut changes = runtime.subscribe_changes();
        let mut mirror = Mirror::default();
        loop {
            mirror.sync(runtime.pool()).await;
            loop {
                match changes.recv().await {
                    Ok(change) if WATCHED_TABLES.contains(&change.table.as_str()) => break,
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
            tokio::time::sleep(DEBOUNCE).await;
            while let Ok(_) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) =
                changes.try_recv()
            {}
        }
    });
}

#[derive(Debug, Clone, PartialEq)]
struct Config {
    directory: PathBuf,
    options: MarkdownExportOptions,
}

struct Mirrored {
    path: PathBuf,
    /// What the meeting's file was rendered from; `None` for a file found in
    /// the folder that this run has not rendered yet.
    fingerprint: Option<String>,
}

#[derive(Default)]
pub(crate) struct Mirror {
    config: Option<Config>,
    files: HashMap<String, Mirrored>,
}

#[derive(sqlx::FromRow)]
struct SessionState {
    id: String,
    withheld: bool,
    recording: bool,
    fingerprint: String,
}

impl Mirror {
    /// Brings the folder up to date and records the run when it changed
    /// anything or failed.
    pub(crate) async fn sync(&mut self, pool: &SqlitePool) {
        let Some(config) = load_config(pool).await else {
            self.config = None;
            self.files.clear();
            return;
        };
        if self.config.as_ref() != Some(&config) {
            // A new folder or format: find the files already there and
            // render every meeting again. Files left in an old folder stay.
            self.files = scan(&config.directory);
            self.config = Some(config.clone());
        }
        let (written, removed, errors) = match self.apply(pool, &config).await {
            Ok(outcome) => outcome,
            Err(error) => (0, 0, vec![error]),
        };
        if let Some(error) = errors.first() {
            tracing::warn!("[local-api] markdown mirror failed: {error}");
            let detail = if errors.len() > 1 {
                format!("{error} (and {} more)", errors.len() - 1)
            } else {
                error.clone()
            };
            record_automation_run(pool, LAST_RUN_KEY, "error", &detail).await;
        } else if written + removed > 0 {
            let detail = format!(
                "{written} updated, {removed} removed in {}",
                config.directory.display()
            );
            record_automation_run(pool, LAST_RUN_KEY, "success", &detail).await;
        }
    }

    async fn apply(
        &mut self,
        pool: &SqlitePool,
        config: &Config,
    ) -> Result<(usize, usize, Vec<String>), String> {
        let sessions = session_states(pool).await?;
        let mut written = 0;
        let mut removed = 0;
        let mut errors = Vec::new();

        let present = sessions
            .iter()
            .map(|session| session.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        // Only files this run wrote: one found in the folder for a meeting
        // this database never had, such as an export from another computer,
        // is someone else's.
        let purged = self
            .files
            .iter()
            .filter(|(id, file)| file.fingerprint.is_some() && !present.contains(id.as_str()))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in purged {
            match self.remove(&id) {
                Ok(true) => removed += 1,
                Ok(false) => {}
                Err(error) => errors.push(error),
            }
        }

        for session in sessions {
            if session.withheld {
                match self.remove(&session.id) {
                    Ok(true) => removed += 1,
                    Ok(false) => {}
                    Err(error) => errors.push(error),
                }
                continue;
            }
            // A meeting being recorded changes every few seconds; it is
            // written once the recording ends.
            if session.recording
                || self
                    .files
                    .get(&session.id)
                    .and_then(|file| file.fingerprint.as_deref())
                    == Some(session.fingerprint.as_str())
            {
                continue;
            }
            match self.write(pool, config, &session).await {
                Ok(true) => written += 1,
                Ok(false) => {}
                Err(error) => errors.push(error),
            }
        }
        Ok((written, removed, errors))
    }

    async fn write(
        &mut self,
        pool: &SqlitePool,
        config: &Config,
        session: &SessionState,
    ) -> Result<bool, String> {
        let export = anlg_agent_access::get_meeting_export(pool, session.id.clone())
            .await
            .map_err(|error| error.to_string())?;
        let filename = configured_markdown_filename(&export.meeting, &config.options);
        let path = config.directory.join(&filename);
        let previous = self.files.get(&session.id).map(|file| file.path.clone());

        if previous.as_deref() != Some(path.as_path())
            && path.exists()
            && !previous
                .as_deref()
                .is_some_and(|previous| same_file::is_same_file(previous, &path).unwrap_or(false))
            && mirrored_meeting_id(&path).as_deref() != Some(session.id.as_str())
        {
            return Err(format!(
                "{filename} already exists for another file; include the meeting ID in the filename"
            ));
        }

        let existing = previous
            .as_deref()
            .and_then(|previous| std::fs::read_to_string(previous).ok())
            .or_else(|| std::fs::read_to_string(&path).ok());
        let content = render(&export, &config.options, existing.as_deref());
        let unchanged = previous.as_deref() == Some(path.as_path())
            && existing.as_deref().map(str::as_bytes).map(sha256_hex)
                == Some(sha256_hex(content.as_bytes()));

        if !unchanged {
            std::fs::create_dir_all(&config.directory)
                .map_err(|error| format!("could not create the mirror folder: {error}"))?;
            persist_markdown_export(&path, path.exists(), |file| {
                use std::io::Write;
                file.write_all(content.as_bytes())
            })
            .map_err(|error| format!("could not write {filename}: {error}"))?;
            // A renamed meeting moves to its new filename. On a disk that
            // ignores case, a case-only rename is the same file.
            if let Some(previous) = previous.as_deref()
                && previous != path
                && !same_file::is_same_file(previous, &path).unwrap_or(true)
            {
                let _ = std::fs::remove_file(previous);
            }
        }
        self.files.insert(
            session.id.clone(),
            Mirrored {
                path,
                fingerprint: Some(session.fingerprint.clone()),
            },
        );
        Ok(!unchanged)
    }

    /// Removes the meeting's file, if it is still the one the mirror wrote.
    fn remove(&mut self, meeting_id: &str) -> Result<bool, String> {
        let Some(file) = self.files.remove(meeting_id) else {
            return Ok(false);
        };
        if mirrored_meeting_id(&file.path).as_deref() != Some(meeting_id) {
            return Ok(false);
        }
        match std::fs::remove_file(&file.path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => {
                let message = format!("could not remove {}: {error}", file.path.display());
                self.files.insert(meeting_id.to_string(), file);
                Err(message)
            }
        }
    }
}

async fn load_config(pool: &SqlitePool) -> Option<Config> {
    let enabled = load_setting(pool, ENABLED_KEY)
        .await
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let directory = load_setting(pool, DIRECTORY_KEY)
        .await
        .and_then(|value| value.as_str().map(|value| value.trim().to_string()))
        .unwrap_or_default();
    if !enabled || directory.is_empty() {
        return None;
    }
    let options = match load_setting(pool, OPTIONS_KEY).await {
        // The settings layer stores the options as a JSON-encoded string.
        Some(serde_json::Value::String(raw)) => serde_json::from_str(&raw).ok(),
        Some(value @ serde_json::Value::Object(_)) => serde_json::from_value(value).ok(),
        _ => None,
    };
    let mut options: MarkdownExportOptions = options.unwrap_or_default();
    // One file per meeting: the mirror finds it again by the ID inside.
    options.separate_notes_file = false;
    if !(options.include_memo
        || options.include_summary
        || options.include_transcript
        || options.include_action_items)
    {
        options = MarkdownExportOptions {
            filename: options.filename,
            include_id_suffix: options.include_id_suffix,
            include_frontmatter: options.include_frontmatter,
            ..MarkdownExportOptions::default()
        };
    }
    Some(Config {
        directory: PathBuf::from(directory),
        options,
    })
}

/// Every meeting with what its file is rendered from. Meeting, note and
/// transcript edits bump the meeting's search index generation; people, tags
/// and action items are read directly.
async fn session_states(pool: &SqlitePool) -> Result<Vec<SessionState>, String> {
    sqlx::query_as::<_, SessionState>(
        "SELECT s.id,
           (s.sensitive <> 0 OR s.deleted_at IS NOT NULL) AS withheld,
           EXISTS (SELECT 1 FROM app_settings
                   WHERE id = 'capture_lifecycle_pending:' || s.id) AS recording,
           s.title || char(31) || s.updated_at || char(31) || s.folder_path || char(31)
             || COALESCE((SELECT d.generation FROM search_index_dirty AS d
                          WHERE d.entity_type = 'session' AND d.entity_id = s.id), 0)
             || char(31) || COALESCE((SELECT group_concat(
                    p.id || ':' || p.human_id || ':' || p.display_name || ':'
                      || COALESCE(p.deleted_at, ''), ',')
                  FROM session_participants AS p WHERE p.session_id = s.id), '')
             || char(31) || COALESCE((SELECT group_concat(
                    t.name || ':' || COALESCE(link.deleted_at, '') || ':'
                      || COALESCE(t.deleted_at, ''), ',')
                  FROM session_tags AS link JOIN tags AS t ON t.id = link.tag_id
                  WHERE link.session_id = s.id), '')
             || char(31) || COALESCE((SELECT group_concat(
                    a.id || ':' || a.status || ':' || a.text || ':' || a.assignee_human_id
                      || ':' || a.due_at || ':' || a.updated_at || ':'
                      || COALESCE(a.deleted_at, ''), ',')
                  FROM action_items AS a WHERE a.session_id = s.id), '') AS fingerprint
         FROM sessions AS s",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| format!("could not list meetings: {error}"))
}

/// The meetings' files already in the folder, found by the ID line every
/// export carries.
fn scan(directory: &Path) -> HashMap<String, Mirrored> {
    let mut files = HashMap::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("md") {
            continue;
        }
        if let Some(id) = mirrored_meeting_id(&path) {
            files.insert(
                id,
                Mirrored {
                    path,
                    fingerprint: None,
                },
            );
        }
    }
    files
}

fn mirrored_meeting_id(path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut lines = content.lines();
    let id = lines
        .find_map(|line| line.trim_end_matches('\r').strip_prefix("- ID: `"))?
        .strip_suffix('`')?
        .to_string();
    lines
        .next()
        .is_some_and(|line| line.starts_with("- Date: "))
        .then_some(id)
}

/// The meeting's Markdown, with the header properties someone added to the
/// previous file kept below the ones Librelog writes.
fn render(
    export: &anlg_agent_access::MeetingExport,
    options: &MarkdownExportOptions,
    existing: Option<&str>,
) -> String {
    let filtered = selected_export_content(export, options);
    let mut body = filtered.to_markdown();
    body.push('\n');
    let kept = existing.map(own_properties).unwrap_or_default();
    let header = if options.include_frontmatter {
        let generated = filtered.meeting.frontmatter();
        if kept.is_empty() {
            generated
        } else {
            let closing = generated
                .rfind("---\n")
                .expect("frontmatter ends with a closing line");
            format!(
                "{}{}\n{}",
                &generated[..closing],
                kept,
                &generated[closing..]
            )
        }
    } else if kept.is_empty() {
        String::new()
    } else {
        format!("---\n{kept}\n---\n\n")
    };
    format!("{header}{body}")
}

/// The top-level YAML properties in a file's header that Librelog does not
/// write, each with its nested lines.
fn own_properties(content: &str) -> String {
    let content = content.replace("\r\n", "\n");
    let Some(header) = content
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n").map(|(header, _)| header))
    else {
        return String::new();
    };
    let mut kept = Vec::new();
    let mut keep = false;
    for line in header.lines() {
        let starts_property = !line.starts_with([' ', '\t', '-', '#']) && !line.is_empty();
        if starts_property {
            let key = line
                .split_once(':')
                .map_or(line, |(key, _)| key)
                .trim()
                .trim_matches(['"', '\'']);
            keep = !OWNED_PROPERTIES.contains(&key);
        }
        if keep {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|line| line.trim().is_empty()) {
        kept.pop();
    }
    kept.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> (anlg_db_core::Db, tempfile::TempDir) {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let folder = tempfile::tempdir().unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at)
             VALUES ('meeting-1', 'Roadmap', '2026-07-13T10:00:00Z')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO app_settings (id, value_json) VALUES
               ('automation_markdown_mirror_enabled', 'true'),
               ('automation_markdown_mirror_directory', ?)",
        )
        .bind(serde_json::Value::String(folder.path().to_string_lossy().into_owned()).to_string())
        .execute(db.pool())
        .await
        .unwrap();
        (db, folder)
    }

    fn markdown_files(folder: &Path) -> Vec<String> {
        let mut names = std::fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".md"))
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[tokio::test]
    async fn a_renamed_meeting_moves_its_file_and_keeps_the_properties_added_to_it() {
        let (db, folder) = pool().await;
        let mut mirror = Mirror::default();
        mirror.sync(db.pool()).await;
        let first = folder.path().join("2026-07-13 Roadmap [meeting-].md");
        assert_eq!(
            markdown_files(folder.path()),
            ["2026-07-13 Roadmap [meeting-].md"]
        );

        let written = std::fs::read_to_string(&first).unwrap();
        let edited = written.replacen(
            "\n---\n",
            "\nstatus: reviewed\naliases:\n  - roadmap\n---\n",
            1,
        );
        std::fs::write(&first, edited).unwrap();
        sqlx::query("UPDATE sessions SET title = 'Roadmap 2027' WHERE id = 'meeting-1'")
            .execute(db.pool())
            .await
            .unwrap();
        mirror.sync(db.pool()).await;

        assert_eq!(
            markdown_files(folder.path()),
            ["2026-07-13 Roadmap 2027 [meeting-].md"]
        );
        let renamed =
            std::fs::read_to_string(folder.path().join("2026-07-13 Roadmap 2027 [meeting-].md"))
                .unwrap();
        assert!(renamed.starts_with("---\ntitle: \"Roadmap 2027\"\n"));
        assert!(renamed.contains("\nstatus: reviewed\naliases:\n  - roadmap\n---\n"));
        assert!(renamed.contains("# Roadmap 2027"));
    }

    #[tokio::test]
    async fn sensitive_and_trashed_meetings_leave_the_folder_until_restored() {
        let (db, folder) = pool().await;
        let mut mirror = Mirror::default();
        mirror.sync(db.pool()).await;
        assert_eq!(markdown_files(folder.path()).len(), 1);

        sqlx::query("UPDATE sessions SET sensitive = 1 WHERE id = 'meeting-1'")
            .execute(db.pool())
            .await
            .unwrap();
        mirror.sync(db.pool()).await;
        assert!(markdown_files(folder.path()).is_empty());

        sqlx::query(
            "UPDATE sessions SET sensitive = 0, deleted_at = '2026-07-14T00:00:00Z',
               trashed_at = '2026-07-14T00:00:00Z' WHERE id = 'meeting-1'",
        )
        .execute(db.pool())
        .await
        .unwrap();
        mirror.sync(db.pool()).await;
        assert!(markdown_files(folder.path()).is_empty());

        sqlx::query(
            "UPDATE sessions SET deleted_at = NULL, trashed_at = NULL WHERE id = 'meeting-1'",
        )
        .execute(db.pool())
        .await
        .unwrap();
        // A restart finds the folder again without the earlier run's state.
        let mut restarted = Mirror::default();
        restarted.sync(db.pool()).await;
        assert_eq!(
            markdown_files(folder.path()),
            ["2026-07-13 Roadmap [meeting-].md"]
        );
    }

    #[tokio::test]
    async fn a_file_for_a_meeting_this_database_never_had_is_left_in_the_folder() {
        let (db, folder) = pool().await;
        let foreign = folder.path().join("2026-01-02 Other computer.md");
        std::fs::write(
            &foreign,
            "# Other computer\n\n- ID: `from-another-database`\n- Date: 2026-01-02\n",
        )
        .unwrap();
        Mirror::default().sync(db.pool()).await;
        assert!(foreign.exists());
        assert_eq!(markdown_files(folder.path()).len(), 2);
    }

    #[tokio::test]
    async fn the_mirror_stays_off_until_a_folder_is_chosen() {
        let (db, folder) = pool().await;
        sqlx::query(
            "UPDATE app_settings SET value_json = '\"\"'
             WHERE id = 'automation_markdown_mirror_directory'",
        )
        .execute(db.pool())
        .await
        .unwrap();
        Mirror::default().sync(db.pool()).await;
        assert!(markdown_files(folder.path()).is_empty());
    }
}
