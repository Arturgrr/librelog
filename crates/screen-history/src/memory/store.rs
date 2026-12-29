//! The screen memory on disk: a SQLite file with a full-text index, and one
//! small JPEG per moment beside it. It is apart from Librelog's own database,
//! so it is never synced or backed up, and deleting it is deleting a folder.

use std::path::{Path, PathBuf};

use sqlx::Row;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions, SqliteRow};

use crate::Error;

const DATABASE: &str = "memory.db";
const PICTURES: &str = "pictures";
/// The most moments one search answers.
const MOST_FOUND: u32 = 200;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS moments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  started_at INTEGER NOT NULL,
  ended_at INTEGER NOT NULL,
  app TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  site TEXT NOT NULL DEFAULT '',
  text TEXT NOT NULL DEFAULT '',
  bytes INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS moments_started_at ON moments (started_at);
CREATE VIRTUAL TABLE IF NOT EXISTS moments_text USING fts5 (
  app, title, site, text,
  content = 'moments', content_rowid = 'id',
  tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS moments_added AFTER INSERT ON moments BEGIN
  INSERT INTO moments_text (rowid, app, title, site, text)
  VALUES (new.id, new.app, new.title, new.site, new.text);
END;
CREATE TRIGGER IF NOT EXISTS moments_removed AFTER DELETE ON moments BEGIN
  INSERT INTO moments_text (moments_text, rowid, app, title, site, text)
  VALUES ('delete', old.id, old.app, old.title, old.site, old.text);
END;
CREATE TABLE IF NOT EXISTS recaps (
  day TEXT PRIMARY KEY,
  text TEXT NOT NULL,
  model TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
";

/// A window that was in front, from when to when.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub id: i64,
    /// Milliseconds since 1970.
    pub started_at: i64,
    pub ended_at: i64,
    pub app: String,
    pub title: String,
    pub site: String,
    /// What was read in it; for a search, only around what was found.
    pub text: String,
    pub has_picture: bool,
}

/// A day's recap, by the person's chosen model.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Recap {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub text: String,
    pub model: String,
    pub created_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub moments: i64,
    pub bytes: i64,
    pub oldest_at: Option<i64>,
}

pub struct NewMoment<'a> {
    pub at: i64,
    pub app: &'a str,
    pub title: &'a str,
    pub site: &'a str,
    pub text: &'a str,
    pub jpeg: &'a [u8],
}

pub struct Store {
    dir: PathBuf,
    pool: SqlitePool,
}

fn moment(row: &SqliteRow) -> Moment {
    Moment {
        id: row.get("id"),
        started_at: row.get("started_at"),
        ended_at: row.get("ended_at"),
        app: row.get("app"),
        title: row.get("title"),
        site: row.get("site"),
        text: row.get("text"),
        has_picture: row.get::<i64, _>("bytes") > 0,
    }
}

/// The words as an FTS5 query: each has to be there, the last as the start of
/// one. Quoted, so nothing the person types is syntax.
fn query(words: &str) -> Option<String> {
    let mut terms: Vec<String> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\""))
        .collect();
    terms.last_mut()?.push('*');
    Some(terms.join(" "))
}

impl Store {
    /// Whether anything was ever kept in `dir`.
    pub fn exists(dir: &Path) -> bool {
        dir.join(DATABASE).exists()
    }

    pub async fn open(dir: &Path) -> Result<Self, Error> {
        crate::private_dir(dir)?;
        crate::private_dir(&dir.join(PICTURES))?;
        let options = SqliteConnectOptions::new()
            .filename(dir.join(DATABASE))
            .create_if_missing(true)
            // What is deleted is overwritten, not only forgotten.
            .pragma("secure_delete", "ON")
            .pragma("auto_vacuum", "FULL")
            .pragma("journal_mode", "TRUNCATE");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        sqlx::raw_sql(SCHEMA).execute(&pool).await?;
        sqlx::query("INSERT INTO moments_text (moments_text, rank) VALUES ('secure-delete', 1)")
            .execute(&pool)
            .await?;
        Ok(Self {
            dir: dir.to_owned(),
            pool,
        })
    }

    fn picture_path(&self, id: i64) -> PathBuf {
        self.dir.join(PICTURES).join(format!("{id}.jpg"))
    }

    pub async fn add(&self, new: NewMoment<'_>) -> Result<i64, Error> {
        let id = sqlx::query(
            "INSERT INTO moments (started_at, ended_at, app, title, site, text, bytes)
             VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(new.at)
        .bind(new.app)
        .bind(new.title)
        .bind(new.site)
        .bind(new.text)
        .bind(new.jpeg.len() as i64)
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        if let Err(error) = crate::write_private(&self.picture_path(id), new.jpeg) {
            self.delete(id).await?;
            return Err(error.into());
        }
        Ok(id)
    }

    /// The same window was still there at `at`.
    pub async fn still(&self, id: i64, at: i64) -> Result<(), Error> {
        sqlx::query("UPDATE moments SET ended_at = ?2 WHERE id = ?1")
            .bind(id)
            .bind(at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The moments with every word of `words`, or all of them without any,
    /// newest first, started before `before`.
    pub async fn search(&self, words: &str, before: Option<i64>) -> Result<Vec<Moment>, Error> {
        let before = before.unwrap_or(i64::MAX);
        let rows = match query(words) {
            Some(query) => {
                sqlx::query(
                    "SELECT m.id, m.started_at, m.ended_at, m.app, m.title, m.site, m.bytes,
                       snippet(moments_text, 3, '', '', '…', 24) AS text
                     FROM moments_text JOIN moments m ON m.id = moments_text.rowid
                     WHERE moments_text MATCH ?1 AND m.started_at < ?2
                     ORDER BY m.started_at DESC LIMIT ?3",
                )
                .bind(query)
                .bind(before)
                .bind(MOST_FOUND)
                .fetch_all(&self.pool)
                .await?
            }
            None => {
                sqlx::query(
                    "SELECT id, started_at, ended_at, app, title, site, bytes,
                       substr(text, 1, 200) AS text
                     FROM moments WHERE started_at < ?1 ORDER BY started_at DESC LIMIT ?2",
                )
                .bind(before)
                .bind(MOST_FOUND)
                .fetch_all(&self.pool)
                .await?
            }
        };
        Ok(rows.iter().map(moment).collect())
    }

    /// Every moment from `from` until `until`, in order, with its whole text.
    pub async fn between(&self, from: i64, until: i64) -> Result<Vec<Moment>, Error> {
        let rows = sqlx::query(
            "SELECT * FROM moments WHERE started_at >= ?1 AND started_at < ?2 ORDER BY started_at",
        )
        .bind(from)
        .bind(until)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(moment).collect())
    }

    pub fn picture(&self, id: i64) -> std::io::Result<Vec<u8>> {
        std::fs::read(self.picture_path(id))
    }

    pub async fn recap(&self, day: &str) -> Result<Option<Recap>, Error> {
        let row = sqlx::query("SELECT * FROM recaps WHERE day = ?1")
            .bind(day)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|row| Recap {
            day: row.get("day"),
            text: row.get("text"),
            model: row.get("model"),
            created_at: row.get("created_at"),
        }))
    }

    pub async fn save_recap(&self, recap: &Recap) -> Result<(), Error> {
        sqlx::query(
            "INSERT OR REPLACE INTO recaps (day, text, model, created_at) VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(&recap.day)
        .bind(&recap.text)
        .bind(&recap.model)
        .bind(recap.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn usage(&self) -> Result<Usage, Error> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS moments, COALESCE(SUM(bytes + length(text)), 0) AS bytes,
               MIN(started_at) AS oldest_at FROM moments",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(Usage {
            moments: row.get("moments"),
            bytes: row.get("bytes"),
            oldest_at: row.get("oldest_at"),
        })
    }

    pub async fn delete(&self, id: i64) -> Result<(), Error> {
        match std::fs::remove_file(self.picture_path(id)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        sqlx::query("DELETE FROM moments WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Deletes what started before `oldest`, then the oldest until the rest
    /// takes at most `most_bytes`, with the recaps of days that are gone
    /// (`first_day` is `oldest`'s).
    pub async fn prune(&self, oldest: i64, first_day: &str, most_bytes: i64) -> Result<(), Error> {
        let gone = sqlx::query(
            "SELECT id FROM (
               SELECT id, started_at,
                 SUM(bytes + length(text)) OVER (ORDER BY started_at DESC, id DESC) AS total
               FROM moments
             ) WHERE started_at < ?1 OR total > ?2",
        )
        .bind(oldest)
        .bind(most_bytes)
        .fetch_all(&self.pool)
        .await?;
        for row in gone {
            self.delete(row.get("id")).await?;
        }
        sqlx::query("DELETE FROM recaps WHERE day < ?1")
            .bind(first_day)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Closes the file and deletes the whole folder.
    pub async fn destroy(self) -> Result<(), Error> {
        self.pool.close().await;
        remove_all(&self.dir)
    }
}

pub fn remove_all(dir: &Path) -> Result<(), Error> {
    match std::fs::remove_dir_all(dir) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store(dir: &Path) -> Store {
        let store = Store::open(dir).await.unwrap();
        for (at, app, text) in [
            (1_000, "Mail", "Invoice from the café, due Friday"),
            (2_000, "Browser", "Release notes \"quoted\""),
            (3_000, "Mail", "Reunião sobre faturas"),
        ] {
            store
                .add(NewMoment {
                    at,
                    app,
                    title: "",
                    site: "",
                    text,
                    jpeg: &[7; 100],
                })
                .await
                .unwrap();
        }
        store
    }

    #[tokio::test]
    async fn search_ignores_accents_and_takes_typed_punctuation_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir.path().join("memory")).await;
        for (words, found) in [
            ("cafe", vec![1]),
            ("REUNIAO fat", vec![3]),
            ("mail", vec![3, 1]),
            ("\"quoted\" OR (", vec![]),
            ("\"quoted", vec![2]),
            ("  ", vec![3, 2, 1]),
        ] {
            let ids: Vec<_> = store
                .search(words, None)
                .await
                .unwrap()
                .iter()
                .map(|moment| moment.id)
                .collect();
            assert_eq!(ids, found, "{words}");
        }
        assert_eq!(store.search("mail", Some(3_000)).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn what_is_pruned_or_deleted_leaves_no_picture_and_is_no_longer_found() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("memory");
        let store = store(&root).await;
        let pictures = || std::fs::read_dir(root.join(PICTURES)).unwrap().count();
        store.prune(1_500, "2026-01-01", i64::MAX).await.unwrap();
        assert!(store.search("invoice", None).await.unwrap().is_empty());
        assert_eq!(pictures(), 2);
        // Room for one moment only: the newest stays.
        store.prune(0, "2026-01-01", 150).await.unwrap();
        assert_eq!(store.search("", None).await.unwrap()[0].id, 3);
        assert_eq!((pictures(), store.usage().await.unwrap().moments), (1, 1));
        let file = std::fs::read(root.join(DATABASE)).unwrap();
        assert!(
            !file
                .windows(7)
                .any(|part| part.eq_ignore_ascii_case(b"invoice"))
        );
        store.destroy().await.unwrap();
        assert!(!root.exists());
    }
}
