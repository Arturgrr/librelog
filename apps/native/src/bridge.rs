//! From the current app to this one: the check of its data before anything is
//! written in it, the copy that is kept of it, and, for the preview, a copy of
//! the whole library. See `docs/design/native-upgrade.mdx`, "The bridge".

mod bring;
mod check;
#[cfg(test)]
pub(crate) mod tests;

pub use bring::{Brought, Current, CurrentLibrary, NoCopy, bring};
pub use check::{COPY, Guard, Problem, enter};

use std::path::Path;

use anlg_db_core::Db;
use sqlx::{
    ConnectOptions as _, Connection as _, Row as _, SqliteConnection, sqlite::SqliteConnectOptions,
};

const DATABASE: &str = "app.db";
const SETTINGS: &str = "settings.json";

/// The last one that closes a database clears what is beside it.
fn is_closed(database: &Path) -> bool {
    ["-wal", "-journal"].iter().all(|end| {
        let mut name = database.as_os_str().to_owned();
        name.push(end);
        !Path::new(&name).exists()
    })
}

/// Reads a database without writing to it, open in the current app or not.
async fn look(database: &Path) -> sqlx::Result<SqliteConnection> {
    SqliteConnectOptions::new()
        .filename(database)
        .read_only(true)
        // Read as a file, it leaves no trace.
        .immutable(is_closed(database))
        .busy_timeout(std::time::Duration::from_secs(10))
        .connect()
        .await
}

/// Copies the database as it is at one moment.
async fn copy_database(from: &Path, to: &Path) -> sqlx::Result<()> {
    loop {
        let closed = is_closed(from);
        let mut database = look(from).await?;
        let copied = sqlx::query("VACUUM INTO ?")
            .bind(to.to_string_lossy().into_owned())
            .execute(&mut database)
            .await;
        database.close().await?;
        // Opened while it was read as a file that nobody has open.
        if closed && !is_closed(from) {
            match std::fs::remove_file(to) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => continue,
            }
        }
        return copied.map(drop);
    }
}

/// Whether this version can open a database. The rules are the ones of
/// `crates/db-migrate`, read without writing.
#[derive(Debug, PartialEq)]
enum Fit {
    Fits,
    /// A newer version changed it in a way this one doesn't know.
    Newer,
    /// A migration was cut short.
    Broken(i64),
}

async fn fit(database: &mut SqliteConnection) -> sqlx::Result<Fit> {
    let known: Vec<i64> = anlg_db_app::APP_MIGRATION_STEPS
        .iter()
        .filter_map(|step| step.id.split('_').next()?.parse().ok())
        .collect();
    let newest = known.iter().max().copied().unwrap_or_default();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&mut *database)
            .await?;
    let has = |name: &str| tables.iter().any(|table| table == name);
    if has("_anlg_schema_compat") {
        let floor: Option<i64> =
            sqlx::query_scalar("SELECT min_supported_version FROM _anlg_schema_compat")
                .fetch_optional(&mut *database)
                .await?;
        if floor.unwrap_or_default() > newest {
            return Ok(Fit::Newer);
        }
    }
    if !has("_sqlx_migrations") {
        return Ok(Fit::Fits);
    }
    let applied = sqlx::query("SELECT version, success FROM _sqlx_migrations")
        .fetch_all(&mut *database)
        .await?;
    let mut versions = Vec::new();
    for row in applied {
        let version: i64 = row.try_get(0)?;
        if !row.try_get::<bool, _>(1)? {
            return Ok(Fit::Broken(version));
        }
        versions.push(version);
    }
    let ahead = versions.iter().any(|version| *version > newest);
    let behind = known.iter().any(|version| !versions.contains(version));
    Ok(if ahead && behind {
        Fit::Newer
    } else {
        Fit::Fits
    })
}

/// Brings a copy of a database to this version, which says if it can be.
async fn prepare(copy: &Path) -> anyhow::Result<Db> {
    let db = Db::connect_local_plain(copy).await?;
    anlg_db_app::prepare_schema(&db)
        .await
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(db)
}
