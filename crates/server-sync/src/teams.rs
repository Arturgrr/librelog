//! Notes of a team next to the person's own, in one library.
//!
//! Each note belongs to one space. Without a row in `session_spaces` it is
//! personal, and only [`Scope::Library`] sends it. With one it is that team's,
//! and what hangs from it (documents, transcripts, tasks) goes with it. Rows
//! that hang from no note, such as contacts, daily notes and preferences, are
//! always personal. A team gets only what is named here as its own, so a row
//! this code does not know stays on the device.

use std::collections::BTreeSet;

use serde_json::{Map, Value};
use sqlx::{SqliteConnection, SqlitePool};

use crate::{
    Error, IncomingRow, OutgoingRow, Result, SYNCED_TABLES, local_workspace_id, quote, read_rows,
};

/// The generation of a delete owed to the personal space for a row that moved
/// to a team.
pub(crate) const RETRACTED: i64 = -1;
/// The generation of a row sent along with another, not taken from the queue.
const ALONG: i64 = -2;

/// The tables whose rows hang from a note, by their `session_id`.
pub const NOTE_TABLES: &[&str] = &[
    "session_documents",
    "session_participants",
    "session_attachments",
    "session_tags",
    "transcripts",
    "action_items",
];

/// Columns of a note that say how this person works with it, not what it holds.
const PRIVATE_COLUMNS: &[&str] = &["share_activation_json"];

/// One team space on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    pub space_id: String,
    /// The folder that holds the team's notes in this library.
    pub root_folder: String,
    /// This person on the team's server.
    pub user_id: String,
    pub user_name: String,
}

/// Which notes a sync round is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Everything personal.
    Library,
    Team(Team),
}

impl Team {
    /// How the person appears in the team's rows. On each device the local
    /// person has a different id, and the same one could mean someone else on
    /// a colleague's.
    fn member_id(&self) -> String {
        format!("member-{}", self.user_id)
    }

    /// The path a folder has inside the team, or `None` outside of it.
    fn inside<'a>(&self, path: &'a str) -> Option<&'a str> {
        let rest = path.strip_prefix(self.root_folder.as_str())?;
        if rest.is_empty() {
            return Some("");
        }
        rest.strip_prefix('/')
    }

    fn outside(&self, path: &str) -> String {
        let clean = path
            .split(['/', '\\'])
            .map(str::trim)
            .filter(|part| !part.is_empty() && *part != "." && *part != "..")
            .collect::<Vec<_>>()
            .join("/");
        if clean.is_empty() {
            self.root_folder.clone()
        } else {
            format!("{}/{clean}", self.root_folder)
        }
    }
}

const NOBODY: &str = "00000000-0000-0000-0000-000000000000";

/// Puts one id in place of another wherever a row mentions it.
fn replace_id(row: Map<String, Value>, from: &str, to: &str) -> Result<Map<String, Value>> {
    // A short id could be part of ordinary text.
    if from.len() < 32 || from == to {
        return Ok(row);
    }
    let text = Value::Object(row).to_string();
    match serde_json::from_str(&text.replace(from, to)) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(Error::Invalid("the row does not survive a new id".into())),
    }
}

fn text<'a>(row: &'a Map<String, Value>, column: &str) -> &'a str {
    row.get(column).and_then(Value::as_str).unwrap_or_default()
}

/// The space of every row that belongs to a team, by what the library says
/// now. A team's own folder is listed as held: it is named by each member.
fn homes_sql() -> String {
    let mut sql = String::from(
        "SELECT 'sessions' AS table_name, session_id AS row_id, space_id, held FROM session_spaces",
    );
    for table in NOTE_TABLES {
        sql.push_str(&format!(
            " UNION ALL SELECT '{table}', child.id, home.space_id, home.held
              FROM {table} AS child JOIN session_spaces AS home ON home.session_id = child.session_id"
        ));
    }
    sql.push_str(
        " UNION ALL SELECT 'folders', folder.id, team.space_id, folder.path = team.root_folder
          FROM folders AS folder JOIN team_spaces AS team
            ON folder.path = team.root_folder
            OR substr(folder.path, 1, length(team.root_folder) + 1) = team.root_folder || '/'",
    );
    sql
}

/// The team a row belongs to here, if any, and whether it waits on this device.
async fn home(
    conn: &mut SqliteConnection,
    table: &str,
    row_id: &str,
) -> Result<Option<(String, bool)>> {
    let live: Option<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT space_id, held FROM ({}) WHERE table_name = ? AND row_id = ? LIMIT 1",
        homes_sql()
    )))
    .bind(table)
    .bind(row_id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((space_id, held)) = live {
        return Ok(Some((space_id, held != 0)));
    }
    let sent: Option<String> =
        sqlx::query_scalar("SELECT space_id FROM space_rows WHERE table_name = ? AND row_id = ?")
            .bind(table)
            .bind(row_id)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(sent.map(|space_id| (space_id, false)))
}

/// Rows of one space written since its last push, oldest first.
pub async fn pending(pool: &SqlitePool, scope: &Scope, limit: i64) -> Result<Vec<OutgoingRow>> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut conn = pool.acquire().await?;
    let homes = homes_sql();
    let query = "SELECT table_name, row_id, generation FROM e2ee_dirty_rows AS dirty
                 WHERE workspace_id = ?1";
    let same = "home.table_name = dirty.table_name AND home.row_id = dirty.row_id";
    let dirty: Vec<(String, String, i64)> = match scope {
        Scope::Library => {
            let mut dirty: Vec<(String, String, i64)> =
                sqlx::query_as("SELECT table_name, row_id, ?1 FROM space_retractions LIMIT ?2")
                    .bind(RETRACTED)
                    .bind(limit)
                    .fetch_all(&mut *conn)
                    .await?;
            let room = limit - dirty.len() as i64;
            if room > 0 {
                let personal: Vec<(String, String, i64)> =
                    sqlx::query_as(sqlx::AssertSqlSafe(format!(
                        "{query}
                           AND NOT EXISTS (SELECT 1 FROM ({homes}) AS home WHERE {same})
                           AND NOT EXISTS (SELECT 1 FROM space_rows AS home WHERE {same})
                         ORDER BY dirty.rowid LIMIT ?2"
                    )))
                    .bind(&workspace_id)
                    .bind(room)
                    .fetch_all(&mut *conn)
                    .await?;
                dirty.extend(personal);
            }
            dirty
        }
        Scope::Team(team) => {
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "{query}
                   AND (EXISTS (SELECT 1 FROM ({homes}) AS home
                                WHERE {same} AND home.space_id = ?2 AND home.held = 0)
                     OR (EXISTS (SELECT 1 FROM space_rows AS home
                                 WHERE {same} AND home.space_id = ?2)
                       AND NOT EXISTS (SELECT 1 FROM ({homes}) AS home WHERE {same})))
                 ORDER BY dirty.rowid LIMIT ?3"
            )))
            .bind(&workspace_id)
            .bind(&team.space_id)
            .bind(limit)
            .fetch_all(&mut *conn)
            .await?
        }
    };
    let (retracted, dirty): (Vec<_>, Vec<_>) = dirty
        .into_iter()
        .partition(|(_, _, generation)| *generation == RETRACTED);
    let mut out: Vec<OutgoingRow> = retracted
        .into_iter()
        .map(|(table, row_id, generation)| OutgoingRow {
            table,
            row_id,
            generation,
            row: None,
        })
        .collect();
    let rows = read_rows(&mut conn, &workspace_id, dirty).await?;
    let Scope::Team(team) = scope else {
        out.extend(rows);
        return Ok(out);
    };

    let mut tags = BTreeSet::new();
    for mut row in rows {
        if let Some(values) = row.row.take() {
            // Read again after the queue: only a row that is the team's now goes.
            if home(&mut conn, &row.table, &row.row_id).await?
                != Some((team.space_id.clone(), false))
            {
                continue;
            }
            if row.table == "session_tags" {
                tags.insert(text(&values, "tag_id").to_string());
            }
            row.row = Some(for_team(&mut conn, team, &workspace_id, &row.table, values).await?);
        }
        out.push(row);
    }
    // A tag is the person's; the team gets a copy of the ones its notes use.
    let tags = tags
        .into_iter()
        .map(|id| ("tags".to_string(), id, ALONG))
        .collect();
    for mut tag in read_rows(&mut conn, &workspace_id, tags).await? {
        if let Some(values) = tag.row.take() {
            tag.row = Some(for_team(&mut conn, team, &workspace_id, "tags", values).await?);
            out.push(tag);
        }
    }
    Ok(out)
}

async fn for_team(
    conn: &mut SqliteConnection,
    team: &Team,
    workspace_id: &str,
    table: &str,
    mut row: Map<String, Value>,
) -> Result<Map<String, Value>> {
    match table {
        "sessions" => {
            let path = team
                .inside(text(&row, "folder_path"))
                .unwrap_or_default()
                .to_string();
            row.insert("folder_path".into(), Value::String(path));
            for column in PRIVATE_COLUMNS {
                row.remove(*column);
            }
        }
        "folders" => {
            let path = team
                .inside(text(&row, "path"))
                .ok_or_else(|| Error::Invalid("a folder outside the team".into()))?
                .to_string();
            row.insert("path".into(), Value::String(path));
        }
        "session_participants" => {
            // Contacts are personal, so the team gets the name and e-mail only.
            let human = text(&row, "human_id").to_string();
            let known: Option<(String, String)> =
                sqlx::query_as("SELECT name, email FROM humans WHERE id = ?")
                    .bind(&human)
                    .fetch_optional(&mut *conn)
                    .await?;
            let (mut name, email) = known.unwrap_or_default();
            if name.is_empty() && (human == workspace_id || human == NOBODY) {
                name = team.user_name.clone();
            }
            for (column, value) in [("display_name", name), ("email", email)] {
                if text(&row, column).is_empty() {
                    row.insert(column.into(), Value::String(value));
                }
            }
        }
        _ => {}
    }
    let member = team.member_id();
    let row = replace_id(row, workspace_id, &member)?;
    replace_id(row, NOBODY, &member)
}

/// Marks what a team's server now has, after a push it accepted.
pub async fn sent(pool: &SqlitePool, team: &Team, rows: &[OutgoingRow]) -> Result<()> {
    let mut tx = pool.begin().await?;
    for row in rows.iter().filter(|row| row.generation != ALONG) {
        remember(
            &mut tx,
            &team.space_id,
            &row.table,
            &row.row_id,
            row.deleted(),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn remember(
    conn: &mut SqliteConnection,
    space_id: &str,
    table: &str,
    row_id: &str,
    deleted: bool,
) -> Result<()> {
    if deleted {
        return Ok(());
    }
    sqlx::query(
        "INSERT OR REPLACE INTO space_rows (table_name, row_id, space_id) VALUES (?, ?, ?)",
    )
    .bind(table)
    .bind(row_id)
    .bind(space_id)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) enum Admission {
    /// Apply this row, with its ids and folders as they are on this device.
    Take(IncomingRow),
    /// It belongs to another space here.
    Refuse,
    /// Nothing to do.
    Skip,
}

/// Whether a row from a space may be written into this library.
pub(crate) async fn admit(
    conn: &mut SqliteConnection,
    scope: &Scope,
    row: &IncomingRow,
    workspace_id: &str,
) -> Result<Admission> {
    let team = match scope {
        Scope::Library => return admit_personal(conn, row).await,
        Scope::Team(team) => team,
    };
    let known = ["sessions", "folders", "tags"].contains(&row.table.as_str())
        || NOTE_TABLES.contains(&row.table.as_str());
    if !known {
        return Ok(Admission::Refuse);
    }
    let home = home(conn, &row.table, &row.row_id).await?;
    let ours = home
        .as_ref()
        .is_some_and(|(space_id, _)| *space_id == team.space_id);
    let Some(values) = &row.row else {
        return Ok(if ours && row.table != "tags" {
            Admission::Take(row.clone())
        } else {
            Admission::Refuse
        });
    };
    let exists = SYNCED_TABLES.contains(&row.table.as_str())
        && sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
            "SELECT 1 FROM {} WHERE id = ?",
            quote(&row.table)
        )))
        .bind(&row.row_id)
        .fetch_optional(&mut *conn)
        .await?
        .is_some();
    let mut values = replace_id(values.clone(), &team.member_id(), workspace_id)?;
    values.insert("id".into(), Value::String(row.row_id.clone()));
    match row.table.as_str() {
        // The person's own tag of that name stays as it is.
        "tags" if exists => return Ok(Admission::Skip),
        "tags" => {}
        "sessions" => {
            // A note that is personal here becomes the team's only when this
            // person moved it, on another device.
            if home.is_some() && !ours || home.is_none() && exists && !row.mine {
                return Ok(Admission::Refuse);
            }
            sqlx::query(
                "INSERT INTO session_spaces (session_id, space_id, held) VALUES (?, ?, 0)
                 ON CONFLICT (session_id) DO NOTHING",
            )
            .bind(&row.row_id)
            .bind(&team.space_id)
            .execute(&mut *conn)
            .await?;
            let path = team.outside(text(&values, "folder_path"));
            values.insert("folder_path".into(), Value::String(path));
            for column in PRIVATE_COLUMNS {
                values.remove(*column);
            }
        }
        "folders" => {
            if exists && !ours {
                return Ok(Admission::Refuse);
            }
            let path = team.outside(text(&values, "path"));
            if path == team.root_folder {
                return Ok(Admission::Skip);
            }
            let twin: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM folders WHERE path = ? AND id <> ? AND deleted_at IS NULL",
            )
            .bind(&path)
            .bind(&row.row_id)
            .fetch_optional(&mut *conn)
            .await?;
            if twin.is_some() && values.get("deleted_at").is_none_or(Value::is_null) {
                return Ok(Admission::Skip);
            }
            values.insert("path".into(), Value::String(path));
        }
        _ => {
            let note: Option<String> =
                sqlx::query_scalar("SELECT space_id FROM session_spaces WHERE session_id = ?")
                    .bind(text(&values, "session_id"))
                    .fetch_optional(&mut *conn)
                    .await?;
            if note.as_deref() != Some(team.space_id.as_str()) || exists && !ours {
                return Ok(Admission::Refuse);
            }
        }
    }
    Ok(Admission::Take(IncomingRow {
        table: row.table.clone(),
        row_id: row.row_id.clone(),
        row: Some(values),
        mine: row.mine,
    }))
}

async fn admit_personal(conn: &mut SqliteConnection, row: &IncomingRow) -> Result<Admission> {
    if home(conn, &row.table, &row.row_id).await?.is_some() {
        return Ok(Admission::Refuse);
    }
    let Some(values) = &row.row else {
        return Ok(Admission::Take(row.clone()));
    };
    if NOTE_TABLES.contains(&row.table.as_str())
        && home(conn, "sessions", text(values, "session_id"))
            .await?
            .is_some()
    {
        return Ok(Admission::Refuse);
    }
    let column = match row.table.as_str() {
        "sessions" => "folder_path",
        "folders" => "path",
        _ => return Ok(Admission::Take(row.clone())),
    };
    let path = text(values, column);
    let of_a_team = !path.is_empty()
        && sqlx::query_scalar::<_, i64>(
            "SELECT 1 FROM team_spaces
             WHERE ?1 = root_folder OR substr(?1, 1, length(root_folder) + 1) = root_folder || '/'",
        )
        .bind(path)
        .fetch_optional(&mut *conn)
        .await?
        .is_some();
    if !of_a_team {
        return Ok(Admission::Take(row.clone()));
    }
    // Another device has a personal folder of the same name as a team's here.
    if row.table == "folders" {
        return Ok(Admission::Skip);
    }
    let mut row = row.clone();
    if let Some(values) = row.row.as_mut() {
        values.insert("folder_path".into(), Value::String(String::new()));
    }
    Ok(Admission::Take(row))
}

/// Notes whose a row is, once it is written.
pub(crate) async fn applied(
    conn: &mut SqliteConnection,
    scope: &Scope,
    row: &IncomingRow,
    workspace_id: &str,
) -> Result<()> {
    let Scope::Team(team) = scope else {
        return Ok(());
    };
    if row.table == "tags" {
        return Ok(());
    }
    remember(
        conn,
        &team.space_id,
        &row.table,
        &row.row_id,
        row.row.is_none(),
    )
    .await?;
    let Some(values) = row
        .row
        .as_ref()
        .filter(|_| row.table == "session_participants")
    else {
        return Ok(());
    };
    // The app shows people from the contacts: one who is only in a team's
    // note gets a name here, without becoming a change of the person's own.
    let human = text(values, "human_id");
    if human.is_empty() {
        return Ok(());
    }
    for guard in [
        "INSERT OR IGNORE INTO e2ee_apply_guard (workspace_id, table_name, row_id) VALUES (?1, 'humans', ?2)",
        "INSERT OR IGNORE INTO humans (id, workspace_id, name, email) VALUES (?2, ?1, ?3, ?4)",
        "DELETE FROM e2ee_apply_guard WHERE workspace_id = ?1 AND table_name = 'humans' AND row_id = ?2",
    ] {
        let mut query = sqlx::query(guard).bind(workspace_id).bind(human);
        if guard.contains("?3") {
            query = query
                .bind(text(values, "display_name"))
                .bind(text(values, "email"));
        }
        query.execute(&mut *conn).await?;
    }
    Ok(())
}

/// Starts keeping a team's notes in this library, in a folder of their own,
/// and returns that folder. A folder the person already has is never taken.
pub async fn join(
    pool: &SqlitePool,
    space_id: &str,
    connection_id: &str,
    name: &str,
) -> Result<String> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let existing: Option<String> =
        sqlx::query_scalar("SELECT root_folder FROM team_spaces WHERE space_id = ?")
            .bind(space_id)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(folder) = existing {
        sqlx::query("UPDATE team_spaces SET connection_id = ?, name = ? WHERE space_id = ?")
            .bind(connection_id)
            .bind(name)
            .bind(space_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(folder);
    }
    let base: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let base = base.trim_matches('.').trim();
    let base = if base.is_empty() { "Team" } else { base };
    let mut folder = base.to_string();
    for number in 2.. {
        // Notes kept from an earlier time in this team are its own.
        let taken: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM (
               SELECT path AS path FROM folders WHERE deleted_at IS NULL
               UNION ALL SELECT folder_path FROM sessions
                 WHERE id NOT IN (SELECT session_id FROM session_spaces WHERE space_id = ?2)
               UNION ALL SELECT folder_path FROM session_extra_folders
               UNION ALL SELECT root_folder FROM team_spaces
             ) WHERE lower(path) = lower(?1)
                OR substr(lower(path), 1, length(?1) + 1) = lower(?1) || '/' LIMIT 1",
        )
        .bind(&folder)
        .bind(space_id)
        .fetch_optional(&mut *tx)
        .await?;
        if taken.is_none() {
            break;
        }
        folder = format!("{base} {number}");
    }
    sqlx::query(
        "INSERT INTO team_spaces (space_id, connection_id, name, root_folder) VALUES (?, ?, ?, ?)",
    )
    .bind(space_id)
    .bind(connection_id)
    .bind(name)
    .bind(&folder)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO folders (id, workspace_id, path) VALUES (lower(hex(randomblob(16))), ?, ?)",
    )
    .bind(&workspace_id)
    .bind(&folder)
    .execute(&mut *tx)
    .await?;
    // Notes kept from an earlier time go back under the team's folder.
    sqlx::query(
        "UPDATE sessions SET folder_path = ?1
         WHERE id IN (SELECT session_id FROM session_spaces WHERE space_id = ?2)",
    )
    .bind(&folder)
    .bind(space_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(folder)
}

/// Stops keeping up with a team. Its notes stay here, still marked as the
/// team's and sent nowhere, or leave this device when `remove_notes` is true.
/// The team keeps its copy either way. Returns the notes taken out, for their
/// files to be deleted.
pub async fn leave(pool: &SqlitePool, space_id: &str, remove_notes: bool) -> Result<Vec<String>> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let folder: Option<String> =
        sqlx::query_scalar("DELETE FROM team_spaces WHERE space_id = ? RETURNING root_folder")
            .bind(space_id)
            .fetch_optional(&mut *tx)
            .await?;
    let mut removed: Vec<String> = Vec::new();
    if remove_notes {
        // Only what the team has: a note still waiting here has no other copy.
        removed = sqlx::query_scalar(
            "SELECT home.session_id FROM session_spaces AS home
             JOIN space_rows AS sent ON sent.table_name = 'sessions' AND sent.row_id = home.session_id
             WHERE home.space_id = ?1 AND sent.space_id = ?1",
        )
        .bind(space_id)
        .fetch_all(&mut *tx)
        .await?;
        for id in &removed {
            anlg_db_app::remove_session_rows(&mut tx, id).await?;
            sqlx::query("DELETE FROM session_spaces WHERE session_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(folder) = &folder {
            sqlx::query(
                "DELETE FROM folders WHERE (path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/')
                   AND NOT EXISTS (SELECT 1 FROM sessions
                     WHERE folder_path = folders.path
                       OR substr(folder_path, 1, length(folders.path) + 1) = folders.path || '/')",
            )
            .bind(folder)
            .execute(&mut *tx)
            .await?;
        }
        // The rows are gone from this device only: no delete may be sent if
        // the person joins again. What was never sent stays queued.
        for table in SYNCED_TABLES {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM e2ee_dirty_rows
                 WHERE workspace_id = ?1 AND table_name = '{table}'
                   AND row_id IN (SELECT row_id FROM space_rows WHERE table_name = '{table}' AND space_id = ?2)
                   AND NOT EXISTS (SELECT 1 FROM {} WHERE id = e2ee_dirty_rows.row_id)",
                quote(table)
            )))
            .bind(&workspace_id)
            .bind(space_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM space_rows WHERE table_name = '{table}' AND space_id = ?1
                   AND NOT EXISTS (SELECT 1 FROM {} WHERE id = space_rows.row_id)",
                quote(table)
            )))
            .bind(space_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(removed)
}

/// Queues a note and everything that hangs from it.
async fn queue_note(conn: &mut SqliteConnection, workspace_id: &str, id: &str) -> Result<()> {
    for (table, column) in
        std::iter::once(("sessions", "id")).chain(NOTE_TABLES.iter().map(|t| (*t, "session_id")))
    {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO e2ee_dirty_rows (workspace_id, table_name, row_id)
             SELECT ?1, '{table}', id FROM {} WHERE {column} = ?2
             ON CONFLICT (workspace_id, table_name, row_id) DO UPDATE SET
               generation = e2ee_dirty_rows.generation + 1",
            quote(table)
        )))
        .bind(workspace_id)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Gives a personal note to a team, into `folder` inside the team's folder.
/// It still waits here until [`release`].
pub async fn give(pool: &SqlitePool, id: &str, space_id: &str, folder: &str) -> Result<()> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let root: String = sqlx::query_scalar("SELECT root_folder FROM team_spaces WHERE space_id = ?")
        .bind(space_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::Invalid("this team is not on this computer".into()))?;
    match home(&mut tx, "sessions", id).await? {
        Some((current, _)) if current == space_id => return Ok(()),
        Some(_) => return Err(Error::Invalid("the note belongs to another team".into())),
        None => {}
    }
    let folder = Team {
        space_id: space_id.into(),
        root_folder: root,
        user_id: String::new(),
        user_name: String::new(),
    }
    .outside(folder);
    sqlx::query("INSERT INTO session_spaces (session_id, space_id) VALUES (?, ?)")
        .bind(id)
        .bind(space_id)
        .execute(&mut *tx)
        .await?;
    let moved = sqlx::query(
        "UPDATE sessions SET folder_path = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(&folder)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if moved.rows_affected() == 0 {
        return Err(Error::Invalid("the note no longer exists".into()));
    }
    // It leaves the personal space, which may have it already.
    for (table, column) in
        std::iter::once(("sessions", "id")).chain(NOTE_TABLES.iter().map(|t| (*t, "session_id")))
    {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT OR IGNORE INTO space_retractions (table_name, row_id)
             SELECT '{table}', id FROM {} WHERE {column} = ?",
            quote(table)
        )))
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM session_extra_folders WHERE session_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    queue_note(&mut tx, &workspace_id, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Takes back a note its team never received. `false` once it was sent: from
/// then on the team has a copy, and only [`copy_to_library`] makes sense.
pub async fn take_back(pool: &SqlitePool, id: &str) -> Result<bool> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let sent: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM space_rows WHERE row_id = ?1
         UNION ALL SELECT 1 FROM session_spaces WHERE session_id = ?1 AND held = 0",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if sent.is_some() {
        return Ok(false);
    }
    sqlx::query("DELETE FROM session_spaces WHERE session_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE sessions SET folder_path = '' WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (table, column) in
        std::iter::once(("sessions", "id")).chain(NOTE_TABLES.iter().map(|t| (*t, "session_id")))
    {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM space_retractions
             WHERE table_name = '{table}' AND row_id IN (SELECT id FROM {} WHERE {column} = ?)",
            quote(table)
        )))
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    queue_note(&mut tx, &workspace_id, id).await?;
    tx.commit().await?;
    Ok(true)
}

/// Keeps a team's note on this device while it is being recorded.
pub async fn hold(pool: &SqlitePool, id: &str) -> Result<()> {
    sqlx::query("UPDATE session_spaces SET held = 1 WHERE session_id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Lets a team's note go out with the next sync.
pub async fn release(pool: &SqlitePool, id: &str) -> Result<()> {
    sqlx::query("UPDATE session_spaces SET held = 0 WHERE session_id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Copies a team's note into the personal library, as a new note, and returns
/// its id. Its files are not rows: whoever calls copies them.
pub async fn copy_to_library(pool: &SqlitePool, id: &str) -> Result<String> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let mut rows: Vec<(String, String, i64)> = vec![("sessions".into(), id.into(), 0)];
    for table in NOTE_TABLES {
        if *table == "session_attachments" {
            continue;
        }
        let ids: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM {} WHERE session_id = ? AND deleted_at IS NULL",
            quote(table)
        )))
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        rows.extend(ids.into_iter().map(|row_id| (table.to_string(), row_id, 0)));
    }
    let rows = read_rows(&mut tx, &workspace_id, rows).await?;
    let mut ids = Vec::new();
    for row in &rows {
        let new: String = sqlx::query_scalar("SELECT lower(hex(randomblob(16)))")
            .fetch_one(&mut *tx)
            .await?;
        // The same shape as the app's own ids.
        let new = format!(
            "{}-{}-4{}-a{}-{}",
            &new[..8],
            &new[8..12],
            &new[13..16],
            &new[17..20],
            &new[20..]
        );
        ids.push((row.row_id.clone(), new));
    }
    let copy = ids
        .first()
        .map(|(_, new)| new.clone())
        .ok_or_else(|| Error::Invalid("the note no longer exists".into()))?;
    for row in rows {
        let mut values = row
            .row
            .ok_or_else(|| Error::Invalid("the note no longer exists".into()))?;
        for (old, new) in &ids {
            values = replace_id(values, old, new)?;
        }
        // An id too short to replace in text is still the row's own and its note's.
        for (column, old) in [("id", &row.row_id), ("session_id", &id.to_string())] {
            if text(&values, column) == old
                && let Some((_, new)) = ids.iter().find(|(from, _)| from == old)
            {
                values.insert(column.into(), Value::String(new.clone()));
            }
        }
        if row.table == "sessions" {
            values.insert("folder_path".into(), Value::String(String::new()));
        }
        let cols = crate::columns(&mut tx, &row.table).await?;
        crate::upsert(&mut tx, &row.table, &cols, &values, &workspace_id).await?;
    }
    tx.commit().await?;
    Ok(copy)
}
