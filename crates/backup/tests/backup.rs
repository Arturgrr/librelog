use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anlg_db_core::Db;
use backup::{Control, CreateOptions, Error, RestoreOptions, Roots};
use sqlx::SqlitePool;

const NOTE: &str = "11111111-1111-4111-8111-111111111111";
const SECRET_NOTE: &str = "22222222-2222-4222-8222-222222222222";
const ADA_THERE: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const ADA_HERE: &str = "aaaaaaaa-0000-4000-8000-000000000002";

struct Library {
    _dir: tempfile::TempDir,
    base: PathBuf,
    db: Db,
}

impl Library {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("librelog");
        let db = Db::connect_local_plain(base.join("app.db")).await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        anlg_db_app::ensure_local_workspace_binding(db.pool())
            .await
            .unwrap();
        Self {
            _dir: dir,
            base,
            db,
        }
    }

    fn pool(&self) -> &SqlitePool {
        self.db.pool()
    }

    fn roots(&self) -> Roots {
        Roots::beside(&self.base)
    }

    async fn run(&self, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(self.pool())
            .await
            .unwrap_or_else(|error| panic!("{error}: {sql}"));
    }

    async fn text(&self, sql: &str) -> String {
        sqlx::query_scalar::<_, Option<String>>(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_optional(self.pool())
            .await
            .unwrap_or_else(|error| panic!("{error}: {sql}"))
            .flatten()
            .unwrap_or_default()
    }

    async fn workspace(&self) -> String {
        self.text("SELECT json_extract(value_json, '$.workspace_id') FROM app_settings WHERE id = 'cloudsync_workspace_binding'").await
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.base.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.base.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    async fn back_up(&self) -> PathBuf {
        let target = self.base.parent().unwrap().join("all.librelog-backup");
        self.create(&target, false).await.unwrap();
        target
    }

    async fn create(&self, target: &Path, sensitive: bool) -> backup::Result<backup::Created> {
        backup::create(
            &self.base.join("app.db"),
            &self.roots(),
            target,
            CreateOptions {
                app_version: "0.22.0".into(),
                recordings: true,
                captures: true,
                dictations: true,
                sensitive,
            },
            Control::default(),
        )
        .await
    }

    async fn restore(&self, file: &Path) -> backup::Result<backup::Restored> {
        backup::restore(
            self.pool(),
            &self.roots(),
            file,
            RestoreOptions::default(),
            Control::default(),
        )
        .await
    }
}

/// A library with one of everything a backup holds, and secrets it must not.
async fn full_library() -> Library {
    let library = Library::new().await;
    let own = library.workspace().await;
    library.run(&format!(r#"
        INSERT INTO humans (id, workspace_id, owner_user_id, name, email) VALUES
          ('{own}', '{own}', '{own}', 'Me', 'me@example.com'),
          ('{ADA_THERE}', '{own}', '{own}', 'Ada', 'ada@example.com');
        INSERT INTO organizations (id, workspace_id, name) VALUES ('org', '{own}', 'Acme');
        INSERT INTO folders (id, workspace_id, path) VALUES ('f1', '{own}', 'Work'), ('f2', '{own}', 'Work/Q&A');
        INSERT INTO folder_attachments (id, folder_path, filename, relative_path) VALUES ('m1', 'Work/Q&A', 'plan.pdf', 'materials/plan.pdf');
        INSERT INTO tags (id, workspace_id, name) VALUES ('t1', '{own}', 'launch');
        INSERT INTO templates (id, title, sections_json) VALUES ('tpl', 'Mine', '[]');
        INSERT INTO sessions (id, workspace_id, owner_user_id, title, folder_path, created_at)
          VALUES ('{NOTE}', '{own}', '{own}', 'Reunião', 'Work', '2026-05-01T10:00:00.000Z');
        INSERT INTO sessions (id, workspace_id, owner_user_id, title, sensitive)
          VALUES ('{SECRET_NOTE}', '{own}', '{own}', 'Private', 1);
        INSERT INTO sessions (id, workspace_id, owner_user_id, title, deleted_at, trashed_at)
          VALUES ('trashed', '{own}', '{own}', 'Old', '2026-12-01', '2026-12-01');
        INSERT INTO session_documents (id, workspace_id, session_id, kind, body_format, body, created_by)
          VALUES ('{NOTE}', '{own}', '{NOTE}', 'note', 'markdown', 'olá', '{own}');
        INSERT INTO transcripts (id, workspace_id, session_id, words_json, speaker_hints_json)
          VALUES ('tr', '{own}', '{NOTE}', '[{{"text":"oi"}}]', '[{{"value":"{{\"human_id\":\"{ADA_THERE}\"}}"}}]');
        INSERT INTO transcript_live_state (transcript_id) VALUES ('tr');
        INSERT INTO transcript_live_deltas (id, transcript_id, sequence, delta_json) VALUES ('d', 'tr', 1, '{{}}');
        INSERT INTO session_participants (id, workspace_id, session_id, human_id) VALUES
          ('p1', '{own}', '{NOTE}', '{own}'), ('p2', '{own}', '{NOTE}', '{ADA_THERE}');
        INSERT INTO session_tags (id, workspace_id, session_id, tag_id) VALUES ('st', '{own}', '{NOTE}', 't1');
        INSERT INTO session_attachments (id, workspace_id, session_id, filename, relative_path, source_type) VALUES
          ('session-audio:{NOTE}', '{own}', '{NOTE}', 'audio.mp3', 'audio.mp3', 'session_audio'),
          ('att', '{own}', '{NOTE}', 'a.png', 'attachments/a.png', 'note_upload');
        INSERT INTO action_items (id, workspace_id, session_id, text) VALUES
          ('task', '{own}', '{NOTE}', 'Call Ada'), ('alone', '{own}', '', 'Buy milk');
        INSERT INTO item_folders (item_type, item_id, folder_path) VALUES
          ('task', 'task', 'Work'), ('task', 'alone', 'Work/Q&A'), ('dictation', 'dict', 'Work'), ('template', 'tpl', 'Work');
        INSERT INTO chat_groups (id, workspace_id, title) VALUES ('chat', '{own}', 'Chat');
        INSERT INTO chat_messages (id, workspace_id, chat_group_id, content) VALUES ('msg', '{own}', 'chat', 'hi');
        INSERT INTO dictation_history (id, created_at, raw_text, final_text, audio_path)
          VALUES ('dict', 1, 'a', 'a', 'dict.wav');
        INSERT INTO webhook_endpoints (id, url, secret) VALUES ('hook', 'https://hook.example/TOPSECRET', 'whsec_TOPSECRET');
        INSERT INTO app_settings (id, value_json) VALUES
          ('theme', '"dark"'),
          ('personalization_dictionary_terms', '"[\"Acme\",\"Zeta\"]"'),
          ('legacy_settings_document', '{{"ai":{{"llm":{{"openai":{{"api_key":"TOPSECRET"}}}}}}}}'),
          ('chat_mcp_servers', '"[{{\"env\":\"TOPSECRET\"}}]"'),
          ('hook_after_meeting', '"curl -H TOPSECRET"'),
          ('llm:openai', '{{"type":"llm","base_url":"https://api.example/v1","api_key":"TOPSECRET"}}');
    "#)).await;
    library.write(&format!("sessions/{NOTE}/audio.mp3"), &[7; 300_000]);
    library.write(&format!("sessions/{NOTE}/attachments/a.png"), b"png");
    library.write(&format!("sessions/{SECRET_NOTE}/attachments/s.png"), b"no");
    library.write("sessions/Work/Q&A/materials/plan.pdf", b"pdf");
    library.write("dictation-history/dict.wav", b"wav");
    library.write("annotations/annotation-1/annotation.json", b"{}");
    library.write("annotations/annotation-1/keyframes/1.png", b"k");
    library.write("annotations/unfinished/recording.mp4", b"mp4");
    library.write("captures/files/Shot.png", b"shot");
    library.write("captures/thumbs/cap-1-abcd.png", b"thumb");
    let path = |name: &str| library.base.join(name).to_string_lossy().into_owned();
    let capture = |id: &str, file: String, in_library: bool| {
        serde_json::json!({
            "id": id, "kind": "screenshot", "path": file,
            "thumbnail_path": path("captures/thumbs/cap-1-abcd.png"), "created_ms": 1,
            "width": 1, "height": 1, "scale": 1.0, "duration_ms": 0, "bytes": 4,
            "in_library": in_library, "from_a_newer_build": true,
        })
    };
    library.write(
        "captures/index.json",
        serde_json::json!({ "version": 1, "entries": [
            capture("cap-1-abcd", path("captures/files/Shot.png"), true),
            capture("cap-2-abcd", "/Users/me/Desktop/Shot.png".into(), false),
        ]})
        .to_string()
        .as_bytes(),
    );
    library
}

fn whole_archive(file: &Path) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut all = Vec::new();
    for index in 0..zip.len() {
        zip.by_index(index).unwrap().read_to_end(&mut all).unwrap();
    }
    all
}

/// The archive again, with `change` applied to each file; `None` drops it.
fn rewrite(file: &Path, change: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> PathBuf {
    let target = file.with_extension("changed");
    let mut from = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut to = zip::ZipWriter::new(std::fs::File::create(&target).unwrap());
    for index in 0..from.len() {
        let mut entry = from.by_index(index).unwrap();
        let name = entry.name().to_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if let Some(bytes) = change(&name, bytes) {
            to.start_file(&name, zip::write::SimpleFileOptions::default())
                .unwrap();
            to.write_all(&bytes).unwrap();
        }
    }
    to.finish().unwrap();
    target
}

#[tokio::test]
async fn everything_but_secrets_reaches_a_new_library_once() {
    let old = full_library().await;
    let file = old.back_up().await;
    let everything = whole_archive(&file);
    assert!(!everything.windows(9).any(|bytes| bytes == b"TOPSECRET"));

    let manifest = backup::inspect(&file).unwrap();
    assert_eq!(manifest.counts.notes, 1);
    let left_out: Vec<(&str, u32)> = manifest
        .left_out
        .iter()
        .map(|left| (left.what.as_str(), left.count))
        .collect();
    assert_eq!(
        left_out,
        [
            ("sensitiveNotes", 1),
            ("trashedNotes", 1),
            ("capturesElsewhere", 1)
        ]
    );

    // A new computer, where Ada is a contact under another id.
    let new = Library::new().await;
    let own = new.workspace().await;
    new.run(&format!(
        "INSERT INTO humans (id, workspace_id, name, email) VALUES ('{ADA_HERE}', '{own}', 'Ada L.', 'ADA@example.com');
         INSERT INTO app_settings (id, value_json) VALUES
           ('theme', '\"light\"'), ('personalization_dictionary_terms', '\"[\\\"acme\\\"]\"');"
    ))
    .await;
    let plan = backup::plan(
        new.pool(),
        &new.roots(),
        &file,
        RestoreOptions::default(),
        Control::default(),
    )
    .await
    .unwrap();
    assert_eq!(plan.titles, ["Reunião"]);
    assert!(
        !new.base.join("sessions").exists(),
        "a preview adds nothing"
    );

    let restored = new.restore(&file).await.unwrap();
    assert_eq!(restored.failures, []);
    assert_eq!(restored.added, plan.to_add);
    assert_eq!(restored.added.notes, 1);
    assert_eq!(restored.added.tasks, 2);
    assert_eq!(restored.added.captures, 1);

    assert_eq!(
        new.read(&format!("sessions/{NOTE}/audio.mp3")),
        [7; 300_000]
    );
    assert_eq!(
        new.read(&format!("sessions/{NOTE}/attachments/a.png")),
        b"png"
    );
    assert_eq!(new.read("sessions/Work/Q&A/materials/plan.pdf"), b"pdf");
    assert_eq!(new.read("dictation-history/dict.wav"), b"wav");
    assert_eq!(new.read("annotations/annotation-1/keyframes/1.png"), b"k");
    assert_eq!(new.read("captures/files/Shot.png"), b"shot");
    assert_eq!(
        new.text(
            "SELECT group_concat(item_id || ':' || folder_path) FROM (SELECT * FROM item_folders ORDER BY item_id)"
        )
        .await,
        "alone:Work/Q&A,dict:Work,task:Work,tpl:Work"
    );
    let index = String::from_utf8(new.read("captures/index.json")).unwrap();
    assert!(index.contains("from_a_newer_build"));
    assert!(index.contains(&*new.base.join("captures").to_string_lossy()));
    // The note is this library's now, and names the Ada there is.
    let note =
        "SELECT workspace_id || owner_user_id || title || folder_path || created_at FROM sessions";
    assert_eq!(
        new.text(note).await,
        format!("{own}{own}ReuniãoWork2026-05-01T10:00:00.000Z")
    );
    assert_eq!(
        new.text("SELECT human_id FROM session_participants WHERE id = 'p2'")
            .await,
        ADA_HERE
    );
    let hints = new.text("SELECT speaker_hints_json FROM transcripts").await;
    assert!(hints.contains(ADA_HERE) && !hints.contains(ADA_THERE));
    assert_eq!(
        new.text("SELECT group_concat(name) FROM (SELECT name FROM humans ORDER BY name)")
            .await,
        "Ada L.,Me"
    );
    // What was chosen here stays, and the Dictionary gains the missing word.
    assert_eq!(
        new.text("SELECT value_json FROM app_settings WHERE id = 'theme'")
            .await,
        "\"light\""
    );
    assert_eq!(
        new.text(
            "SELECT value_json FROM app_settings WHERE id = 'personalization_dictionary_terms'"
        )
        .await,
        r#""[\"acme\",\"Zeta\"]""#
    );
    assert_eq!(
        new.text("SELECT value_json FROM app_settings WHERE id = 'llm:openai'")
            .await,
        r#"{"base_url":"https://api.example/v1","type":"llm"}"#
    );

    let again = new.restore(&file).await.unwrap();
    assert!(again.added.is_empty(), "{:?}", again.added);
    assert_eq!(again.failures, []);
}

#[tokio::test]
async fn what_is_here_is_kept_and_what_was_deleted_stays_deleted() {
    let library = full_library().await;
    let file = library.back_up().await;
    library
        .run(&format!(
            "UPDATE sessions SET title = 'Edited since' WHERE id = '{NOTE}';
             UPDATE session_documents SET body = 'newer' WHERE session_id = '{NOTE}';
             DELETE FROM transcripts;
             DELETE FROM tags;
             DELETE FROM item_folders WHERE item_id = 'alone';"
        ))
        .await;
    library.write(&format!("sessions/{NOTE}/attachments/a.png"), b"newer png");
    std::fs::remove_file(library.base.join(format!("sessions/{NOTE}/audio.mp3"))).unwrap();

    let restored = library.restore(&file).await.unwrap();
    // The note's own parts are not mixed with the backup's; only its lost
    // recording comes back.
    assert_eq!(restored.added.notes, 0);
    assert_eq!(restored.added.transcripts, 0);
    assert_eq!(restored.added.recordings, 1);
    assert_eq!(restored.added.tags, 1);
    assert_eq!(
        library
            .text("SELECT title FROM sessions WHERE sensitive = 0 AND deleted_at IS NULL")
            .await,
        "Edited since"
    );
    assert_eq!(
        library.text("SELECT body FROM session_documents").await,
        "newer"
    );
    // A task taken out of its folder is not put back in it.
    assert_eq!(
        library
            .text("SELECT count(*) || '' FROM item_folders WHERE item_id = 'alone'")
            .await,
        "0"
    );
    assert_eq!(
        library.read(&format!("sessions/{NOTE}/attachments/a.png")),
        b"newer png"
    );

    // A recording deleted on purpose, and a note in the Trash.
    std::fs::remove_file(library.base.join(format!("sessions/{NOTE}/audio.mp3"))).unwrap();
    library.run("UPDATE session_attachments SET deleted_at = '2026-12-20' WHERE source_type = 'session_audio'").await;
    assert_eq!(library.restore(&file).await.unwrap().added.recordings, 0);
    library.run(&format!("UPDATE sessions SET deleted_at = '2026-12-20', trashed_at = '2026-12-20' WHERE id = '{NOTE}'")).await;
    let restored = library.restore(&file).await.unwrap();
    assert_eq!((restored.added.notes, restored.deleted_here), (0, 1));
}

#[tokio::test]
async fn a_restore_that_was_cut_short_is_finished_by_the_next() {
    let old = full_library().await;
    let file = old.back_up().await;
    let new = Library::new().await;
    let control = std::sync::Arc::new(std::sync::OnceLock::<Control>::new());
    let stop = control.clone();
    let cancelling = control.get_or_init(|| {
        Control::new(move |progress| {
            if progress.done_bytes > 0
                && let Some(control) = stop.get()
            {
                control.cancel();
            }
        })
    });
    let first = backup::restore(
        new.pool(),
        &new.roots(),
        &file,
        RestoreOptions::default(),
        cancelling.clone(),
    )
    .await
    .unwrap();
    assert!(first.cancelled);
    assert_eq!(new.text("SELECT count(*) || '' FROM sessions").await, "0");
    let second = new.restore(&file).await.unwrap();
    assert_eq!((second.cancelled, second.added.notes), (false, 1));
    assert_eq!(
        new.read(&format!("sessions/{NOTE}/audio.mp3")).len(),
        300_000
    );
    let leftovers = std::fs::read_dir(new.base.join("sessions").join(NOTE))
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with('.')
        })
        .count();
    assert_eq!(leftovers, 0);
}

#[tokio::test]
async fn a_cancelled_backup_leaves_the_old_file_and_nothing_else() {
    let library = full_library().await;
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("b.librelog-backup");
    std::fs::write(&target, b"the last good one").unwrap();
    let control = Control::default();
    control.cancel();
    let result = backup::create(
        &library.base.join("app.db"),
        &library.roots(),
        &target,
        CreateOptions {
            app_version: String::new(),
            recordings: true,
            captures: true,
            dictations: true,
            sensitive: true,
        },
        control,
    )
    .await;
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(std::fs::read(&target).unwrap(), b"the last good one");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn damaged_hostile_and_newer_files_are_refused_before_anything_is_added() {
    let old = full_library().await;
    let file = old.back_up().await;
    let new = Library::new().await;
    let edited = |from: &str, to: &str| {
        let (from, to) = (from.to_owned(), to.to_owned());
        rewrite(&file, move |name, bytes| {
            Some(if name == "manifest.json" {
                let text = String::from_utf8(bytes).unwrap();
                assert!(text.contains(&from), "{from}");
                text.replace(&from, &to).into_bytes()
            } else {
                bytes
            })
        })
    };

    let bytes = std::fs::read(&file).unwrap();
    let cut = file.with_extension("cut");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    assert!(matches!(new.restore(&cut).await, Err(Error::Damaged(_))));
    std::fs::write(&cut, b"%PDF-1.7 not a backup").unwrap();
    assert!(matches!(new.restore(&cut).await, Err(Error::NotABackup)));

    let newer = edited("\"formatVersion\":1", "\"formatVersion\":2");
    assert!(matches!(
        new.restore(&newer).await,
        Err(Error::NewerFormat { found: 2, .. })
    ));
    for escape in [
        "../../escape.mp3",
        "/tmp/escape.mp3",
        "notes\\\\..\\\\escape",
    ] {
        let file = edited(&format!("notes/{NOTE}/audio.mp3"), escape);
        assert!(
            matches!(new.restore(&file).await, Err(Error::Damaged(_))),
            "{escape}"
        );
    }
    // Sizes that don't match the file, and a database with a trigger.
    let bomb = edited("\"size\":300000", "\"size\":1");
    assert!(matches!(new.restore(&bomb).await, Err(Error::Damaged(_))));
    assert_eq!(new.text("SELECT count(*) || '' FROM sessions").await, "0");

    // One changed byte in a recording: the rest is restored, and it is said.
    let changed = rewrite(&file, |name, mut bytes| {
        if name.ends_with("audio.mp3") {
            bytes[1000] ^= 1;
        }
        Some(bytes)
    });
    assert!(matches!(
        backup::verify(&changed, &Control::default()),
        Err(Error::Damaged(_))
    ));
    let restored = new.restore(&changed).await.unwrap();
    assert_eq!((restored.added.notes, restored.added.recordings), (1, 0));
    assert_eq!(restored.failures.len(), 1);
    assert!(!new.base.join(format!("sessions/{NOTE}/audio.mp3")).exists());
    // The intact file then gives the recording back.
    assert_eq!(new.restore(&file).await.unwrap().added.recordings, 1);
}

#[tokio::test]
async fn a_database_from_a_file_can_hold_only_plain_tables() {
    use sha2::Digest;
    let old = full_library().await;
    let file = old.back_up().await;
    let new = Library::new().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name("library.db")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let hex = |bytes: &[u8]| -> String {
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    for (sql, refused) in [
        (
            "CREATE TRIGGER t AFTER INSERT ON sessions BEGIN DELETE FROM sessions; END",
            true,
        ),
        ("CREATE VIEW v AS SELECT load_extension('x') AS id", true),
        ("CREATE TABLE g (a, b AS (abs(a)))", true),
        // Tables and columns of a newer version are left out, and the note
        // keeps the rest.
        (
            "CREATE TABLE from_the_future (id TEXT); ALTER TABLE sessions ADD COLUMN mood TEXT",
            false,
        ),
    ] {
        std::fs::write(&path, &bytes).unwrap();
        let db = Db::connect_local_plain(&path).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(db.pool())
            .await
            .unwrap();
        db.pool().close().await;
        let edited = std::fs::read(&path).unwrap();
        let (old_hash, old_size) = (hex(&bytes), bytes.len());
        let (new_hash, new_size) = (hex(&edited), edited.len());
        let changed = rewrite(&file, |name, bytes| match name {
            "library.db" => Some(edited.clone()),
            "manifest.json" => Some(
                String::from_utf8(bytes)
                    .unwrap()
                    .replace(&old_hash, &new_hash)
                    .replace(
                        &format!("\"size\":{old_size}"),
                        &format!("\"size\":{new_size}"),
                    )
                    .into_bytes(),
            ),
            _ => Some(bytes),
        });
        let result = new.restore(&changed).await;
        if refused {
            assert!(
                matches!(result, Err(Error::Damaged(_))),
                "{sql}: {result:?}"
            );
        } else {
            assert_eq!(result.unwrap().added.notes, 1);
        }
    }
}

/// The next version keeps the team a note belongs to in a table of its own.
/// Copied from its migration, which this version doesn't have.
const NOTE_SPACES: &str = "CREATE TABLE session_spaces (
  session_id TEXT PRIMARY KEY NOT NULL, space_id TEXT NOT NULL, held INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL DEFAULT '') STRICT, WITHOUT ROWID;";

#[tokio::test]
async fn a_note_keeps_its_space_between_versions_that_have_them() {
    let old = full_library().await;
    old.run(NOTE_SPACES).await;
    old.run(&format!(
        "INSERT INTO session_spaces (session_id, space_id, held) VALUES ('{NOTE}', 'team', 0)"
    ))
    .await;
    let file = old.back_up().await;
    let without = Library::new().await;
    assert_eq!(without.restore(&file).await.unwrap().added.notes, 1);
    let with = Library::new().await;
    with.run(NOTE_SPACES).await;
    assert_eq!(with.restore(&file).await.unwrap().added.notes, 1);
    assert_eq!(
        with.text("SELECT session_id || space_id || held FROM session_spaces")
            .await,
        format!("{NOTE}team0")
    );
}

/// A new table must be put in one of the lists of `tables.rs`: in the backup,
/// or out of it with the reason.
#[tokio::test]
async fn every_table_of_the_app_is_in_the_backup_or_left_out_on_purpose() {
    let library = Library::new().await;
    let file = library.back_up().await;
    let manifest = backup::inspect(&file).unwrap();
    assert!(
        !manifest
            .left_out
            .iter()
            .any(|left| left.what == "unknownTables"),
        "a migration added a table that crates/backup/src/tables.rs doesn't list"
    );
}
