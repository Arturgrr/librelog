use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anlg_backup::Control;
use sqlx::Connection as _;

use super::{check::Guard, *};
use crate::{
    flags,
    identity::{CURRENT_APP, CURRENT_FOLDER, NIGHTLY, VERSION},
    instance,
    store::{Keys, Store},
    view_state,
};

const PIECE: &str = "sessions/6b1f0a52-5c3e-4d8a-9f10-2a7d3c4e5f60/audio-recovery/0-1-2-3.mp3";

fn no_keys() -> Keys {
    Arc::new(|_| Ok(None))
}

fn put(folder: &Path, name: &str, text: &str) {
    let file = folder.join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

async fn write(database: &Path, statements: &'static str) {
    let mut open = SqliteConnectOptions::new()
        .filename(database)
        .connect()
        .await
        .unwrap();
    sqlx::raw_sql(statements).execute(&mut open).await.unwrap();
    open.close().await.unwrap();
}

/// A data folder as a release of the current app leaves it.
pub(crate) struct Left {
    pub(crate) data: tempfile::TempDir,
}

impl Left {
    pub(crate) async fn new() -> Self {
        let left = Self {
            data: tempfile::tempdir().unwrap(),
        };
        let library = left.library();
        std::fs::create_dir(&library).unwrap();
        prepare(&library.join(DATABASE))
            .await
            .unwrap()
            .pool()
            .close()
            .await;
        left.write(
            "INSERT INTO sessions (id, title, owner_user_id) VALUES ('6b1f0a52-5c3e-4d8a-9f10-2a7d3c4e5f60', 'Weekly', 'me');
             INSERT INTO dictation_history (id, created_at, raw_text, final_text, audio_path)
                 VALUES ('d', 1, 'said', 'said', 'd.wav');
             INSERT INTO app_settings (id, value_json) VALUES ('current_stt_provider', '\"deepgram\"');",
        )
        .await;
        put(&library, SETTINGS, r#"{"general":{}}"#);
        put(
            &library,
            flags::FILE,
            r#"{"desktop":"{\"OnboardingNeeded2\":false,\"PinnedTabs\":\"[1]\"}"}"#,
        );
        put(
            &library,
            view_state::FILE,
            r#"{"version":1,"values":{"librelog:list-width":"300"}}"#,
        );
        put(
            &library,
            "sessions/6b1f0a52-5c3e-4d8a-9f10-2a7d3c4e5f60/audio.mp3",
            "sound",
        );
        left
    }

    fn library(&self) -> PathBuf {
        self.data.path().join(CURRENT_FOLDER)
    }

    async fn write(&self, statements: &'static str) {
        write(&self.library().join(DATABASE), statements).await;
    }

    async fn enter(&self) -> Result<Guard, Vec<Problem>> {
        enter(&self.library(), &no_keys()).await
    }

    async fn problems(&self) -> Vec<Problem> {
        let before = files(self.data.path());
        let problems = self.enter().await.unwrap_err();
        for problem in &problems {
            assert!(!problem.text().contains('{'), "{}", problem.text());
        }
        assert_eq!(files(self.data.path()), before, "something was written");
        problems
    }
}

/// Everything in a folder, but the locks, which say nothing.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else if path.extension().is_none_or(|end| end != "lock") {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

#[tokio::test]
async fn a_healthy_profile_is_copied_once_and_opened() {
    let left = Left::new().await;
    let before = files(&left.library());
    let guard = left.enter().await.unwrap();
    let after = files(&left.library());
    for (path, bytes) in &before {
        assert_eq!(&after[path], bytes, "{}", path.display());
    }

    let copy = left.library().join(COPY);
    let names: Vec<_> = files(&copy)
        .into_keys()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            DATABASE,
            SETTINGS,
            flags::FILE,
            "version.txt",
            view_state::FILE
        ]
    );
    assert_eq!(
        std::fs::read_to_string(copy.join("version.txt")).unwrap(),
        VERSION
    );
    for name in [SETTINGS, flags::FILE, view_state::FILE] {
        let kept = std::fs::read(copy.join(name)).unwrap();
        assert_eq!(kept, before[&left.library().join(name)]);
    }
    let mut kept = look(&copy.join(DATABASE)).await.unwrap();
    let title: String = sqlx::query_scalar("SELECT title FROM sessions")
        .fetch_one(&mut kept)
        .await
        .unwrap();
    assert_eq!(title, "Weekly");
    kept.close().await.unwrap();

    // The current app can't open it meanwhile.
    let running = left.library().join(format!("{CURRENT_APP}.running.lock"));
    assert!(instance::lock(&running).unwrap().is_none());
    drop(guard);
    assert!(instance::lock(&running).unwrap().is_some());

    // The copy is of before the first time, whatever happens later.
    left.write("UPDATE sessions SET title = 'Changed'").await;
    let kept = files(&copy);
    drop(left.enter().await.unwrap());
    assert_eq!(files(&copy), kept);
}

#[tokio::test]
async fn an_empty_folder_has_nothing_to_check() {
    let folder = tempfile::tempdir().unwrap();
    enter(folder.path(), &no_keys()).await.unwrap();
    assert!(files(folder.path()).is_empty());
}

#[tokio::test]
async fn files_that_were_never_written_are_not_missed() {
    let left = Left::new().await;
    for name in [SETTINGS, flags::FILE, view_state::FILE] {
        std::fs::remove_file(left.library().join(name)).unwrap();
    }
    left.enter().await.unwrap();
}

#[tokio::test]
async fn what_a_crash_left_in_the_journal_is_in_the_copy() {
    let left = Left::new().await;
    let database = left.library().join(DATABASE);
    let mut open = SqliteConnectOptions::new()
        .filename(&database)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .connect()
        .await
        .unwrap();
    sqlx::raw_sql("PRAGMA wal_autocheckpoint = 0; UPDATE sessions SET title = 'Late'")
        .execute(&mut open)
        .await
        .unwrap();
    assert!(!is_closed(&database));
    left.enter().await.unwrap();
    let mut kept = look(&left.library().join(COPY).join(DATABASE))
        .await
        .unwrap();
    let title: String = sqlx::query_scalar("SELECT title FROM sessions")
        .fetch_one(&mut kept)
        .await
        .unwrap();
    assert_eq!(title, "Late");
}

#[tokio::test]
async fn a_database_of_a_newer_version_is_not_opened() {
    let left = Left::new().await;
    left.write("UPDATE _anlg_schema_compat SET min_supported_version = 99999999999999")
        .await;
    assert_eq!(left.problems().await, [Problem::NewerDatabase]);

    // Ahead in one and without another: two versions that grew apart.
    let left = Left::new().await;
    left.write(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (99999999999999, 'later', 1, x'00', 0);
         DELETE FROM _sqlx_migrations WHERE version =
             (SELECT MIN(version) FROM _sqlx_migrations);",
    )
    .await;
    assert_eq!(left.problems().await, [Problem::NewerDatabase]);
}

#[tokio::test]
async fn a_newer_database_that_adds_is_opened() {
    let left = Left::new().await;
    left.write(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (99999999999999, 'later', 1, x'00', 0);
         ALTER TABLE sessions ADD COLUMN later TEXT;",
    )
    .await;
    left.enter().await.unwrap();
}

#[tokio::test]
async fn a_damaged_database_is_not_opened() {
    let left = Left::new().await;
    left.write(
        "UPDATE _sqlx_migrations SET success = 0 WHERE version =
             (SELECT MAX(version) FROM _sqlx_migrations)",
    )
    .await;
    assert!(matches!(&left.problems().await[..], [Problem::Database(why)] if why.contains("cut")));

    let left = Left::new().await;
    std::fs::write(left.library().join(DATABASE), "not a database at all").unwrap();
    assert!(matches!(&left.problems().await[..], [Problem::Database(_)]));
}

#[tokio::test]
async fn every_file_that_cannot_be_read_is_said() {
    let left = Left::new().await;
    put(&left.library(), SETTINGS, "{");
    put(&left.library(), flags::FILE, r#"{"desktop":"{"}"#);
    put(
        &left.library(),
        view_state::FILE,
        r#"{"version":2,"views":{}}"#,
    );
    let problems = left.problems().await;
    assert!(matches!(
        &problems[..],
        [
            Problem::File(SETTINGS, _),
            Problem::File(flags::FILE, _),
            Problem::NewerWindow
        ]
    ));
}

#[tokio::test]
async fn a_recording_to_recover_waits_for_the_current_app() {
    let left = Left::new().await;
    put(&left.library(), PIECE, "sound");
    assert_eq!(left.problems().await, [Problem::Recordings(1)]);

    // Later they are of this app, which recovers them itself.
    std::fs::remove_file(left.library().join(PIECE)).unwrap();
    drop(left.enter().await.unwrap());
    put(&left.library(), PIECE, "sound");
    left.enter().await.unwrap();
}

#[tokio::test]
async fn another_copy_that_has_it_open_is_named() {
    let left = Left::new().await;
    for (app, name) in [(CURRENT_APP, "Librelog"), (NIGHTLY, "Librelog Nightly")] {
        let lock = left.library().join(format!("{app}.running.lock"));
        let held = instance::lock(&lock).unwrap().unwrap();
        assert_eq!(left.problems().await, [Problem::InUse(name)]);
        drop(held);
    }
    left.enter().await.unwrap();
}

#[tokio::test]
async fn the_key_of_the_provider_in_use_is_read() {
    let left = Left::new().await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let locked: Keys = {
        let asked = asked.clone();
        Arc::new(move |name| {
            asked.lock().unwrap().push(name.to_owned());
            anyhow::bail!("the keychain is locked")
        })
    };
    let before = files(&left.library());
    let problems = enter(&left.library(), &locked).await.unwrap_err();
    assert_eq!(
        problems,
        [Problem::Keychain("the keychain is locked".into())]
    );
    assert_eq!(*asked.lock().unwrap(), ["stt:deepgram"]);
    assert_eq!(files(&left.library()), before);
    assert!(!left.library().join(COPY).exists());

    enter(&left.library(), &no_keys()).await.unwrap();
}

#[tokio::test]
async fn a_copy_cut_short_is_made_again() {
    let left = Left::new().await;
    put(&left.library(), "before-native.partial/app.db", "half");
    left.enter().await.unwrap();
    assert!(!left.library().join("before-native.partial").exists());
    assert!(left.library().join(COPY).join(DATABASE).exists());
}

/// The preview's own store, opened outside of the runtime of the test.
fn preview() -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    (folder, store)
}

pub(crate) fn made(work: impl Future<Output = Left>) -> Left {
    tokio::runtime::Runtime::new().unwrap().block_on(work)
}

fn count(store: &Store) -> i64 {
    store.block_on(|db| async move {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM sessions WHERE id = '6b1f0a52-5c3e-4d8a-9f10-2a7d3c4e5f60'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap()
    })
}

#[test]
fn the_library_is_copied_and_the_original_stays() {
    let left = made(Left::new());
    put(
        &left.data.path().join(CURRENT_APP),
        "dictation-history/d.wav",
        "said",
    );
    let (folder, store) = preview();
    let current = Current::find(left.data.path()).unwrap();
    let before = files(left.data.path());
    let steps = Arc::new(Mutex::new(Vec::new()));
    let control = Control::new({
        let steps = steps.clone();
        move |step| {
            steps
                .lock()
                .unwrap()
                .push((step.done_bytes, step.total_bytes))
        }
    });
    let brought = {
        let (store, current) = (store.clone(), current.clone());
        store
            .clone()
            .block_on(|_| async move { bring(&current, &store, &control).await })
            .unwrap()
    };
    assert_eq!(brought.restored.added.notes, 1);
    assert_eq!(count(&store), 1);
    let sound = std::fs::read(
        folder
            .path()
            .join("sessions/6b1f0a52-5c3e-4d8a-9f10-2a7d3c4e5f60/audio.mp3"),
    );
    assert_eq!(sound.unwrap(), b"sound");
    assert!(folder.path().join("dictation-history/d.wav").is_file());
    assert_eq!(files(left.data.path()), before);
    let steps = steps.lock().unwrap();
    assert!(steps.is_sorted_by_key(|(done, _)| *done), "{steps:?}");
    assert!(steps.iter().all(|(done, total)| done <= total));

    let pins: Option<String> = flags::get(folder.path(), flags::PINNED);
    assert_eq!(pins.as_deref(), Some("[1]"));
    let values = view_state::read(folder.path()).unwrap();
    assert_eq!(values["librelog:list-width"], "300");
    let working = std::fs::read_dir(folder.path()).unwrap().flatten();
    let mut names = working.map(|entry| entry.file_name());
    assert!(!names.any(|name| name.to_string_lossy().starts_with(".bringing")));

    let again = {
        let store = store.clone();
        store
            .clone()
            .block_on(|_| async move { bring(&current, &store, &Control::default()).await })
            .unwrap()
    };
    assert!(again.restored.added.is_empty());
    assert_eq!(count(&store), 1);
}

#[test]
fn the_library_is_copied_while_the_current_app_is_open() {
    let left = made(Left::new());
    let (_folder, store) = preview();
    let current = Current::find(left.data.path()).unwrap();
    let database = left.library().join(DATABASE);
    let brought = {
        let store = store.clone();
        store.clone().block_on(|_| async move {
            let mut open = SqliteConnectOptions::new()
                .filename(database)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
                .connect()
                .await
                .unwrap();
            sqlx::raw_sql(
                "PRAGMA wal_autocheckpoint = 0;
                 INSERT INTO sessions (id, title, owner_user_id) VALUES ('0c9d2f11-7a44-4b0e-8a55-1f2e3d4c5b6a', 'Now', 'me')",
            )
            .execute(&mut open)
            .await
            .unwrap();
            let brought = bring(&current, &store, &Control::default()).await;
            open.close().await.unwrap();
            brought
        })
    };
    assert_eq!(brought.unwrap().restored.added.notes, 2);
}

#[test]
fn a_library_that_cannot_be_copied_leaves_both_as_they_were() {
    let left = made(async {
        let left = Left::new().await;
        left.write("UPDATE _anlg_schema_compat SET min_supported_version = 99999999999999")
            .await;
        left
    });
    let (_folder, store) = preview();
    let current = Current::find(left.data.path()).unwrap();
    let refused = {
        let store = store.clone();
        store
            .clone()
            .block_on(|_| async move { bring(&current, &store, &Control::default()).await })
    };
    assert!(matches!(refused, Err(NoCopy::Newer)));

    let left = made(Left::new());
    let current = Current::find(left.data.path()).unwrap();
    let stopped = {
        let store = store.clone();
        store.clone().block_on(|_| async move {
            let control = Control::default();
            control.cancel();
            bring(&current, &store, &control).await
        })
    };
    let Err(NoCopy::Backup(anlg_backup::Error::Cancelled)) = stopped else {
        panic!("it was not stopped");
    };
    assert_eq!(count(&store), 0);
}

#[test]
fn the_library_is_found_where_a_release_keeps_it() {
    let data = tempfile::tempdir().unwrap();
    assert_eq!(Current::find(data.path()), None);
    let library = data.path().join(CURRENT_FOLDER);
    put(&library, DATABASE, "");
    let found = Current::find(data.path()).unwrap();
    assert_eq!(found.folder(), library);
}
