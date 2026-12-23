use std::sync::Arc;

use anlg_e2ee::RecoveryKey;
use anlg_server_client::{Client, CopyStep, CopyTarget, SyncOutcome, SyncTarget};
use anlg_server_protocol::{
    AnnotationInfo, Audience, CreateApiToken, CreateFile, CreatePublication, CreatedApiToken,
    FileInfo, FileKind, McpApproval, PairRequest, Publication, PublicationKind, RecordVersion,
    ServerInfo, ServerKind, Space, StartLogin, TokenScope, UserRole, VerifyLogin,
};
use anlg_server_sync::{Scope, Team, teams};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Manager;

use crate::State;
use crate::store::{Connection, Upload};

fn state<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<Arc<State>, String> {
    app.try_state::<Arc<State>>()
        .map(|s| Arc::clone(&s))
        .ok_or_else(|| "The server plugin is not ready.".to_string())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

fn platform() -> String {
    std::env::consts::OS.to_string()
}

fn error(error: anlg_server_client::Error) -> String {
    error.to_string()
}

fn client(state: &State, connection: &Connection) -> Result<Client, String> {
    let token = state.store.token(&connection.id)?;
    Client::new(&connection.url, Some(token)).map_err(error)
}

/// What one sync did, for the app to show.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ServerSynced {
    pub connection_id: String,
    pub pushed: u32,
    pub pulled: u32,
    pub applied: u32,
    pub kept_local: u32,
    pub unreadable: u32,
    pub at: i64,
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn probe<R: tauri::Runtime>(
    _app: tauri::AppHandle<R>,
    url: String,
) -> Result<ServerInfo, String> {
    Client::new(&url, None)
        .map_err(error)?
        .info()
        .await
        .map_err(error)
}

async fn save_paired(
    state: &State,
    client: &Client,
    paired: anlg_server_protocol::PairResponse,
) -> Result<Connection, String> {
    let connection = Connection {
        id: uuid::Uuid::new_v4().to_string(),
        url: client.base_url().to_string(),
        name: paired.server.name.clone(),
        kind: paired.server.kind,
        // A server someone else runs could be a company's: personal notes stay
        // away from it until the person says it is theirs.
        personal: paired.server.kind == ServerKind::Cloud || paired.user.role == UserRole::Owner,
        user: paired.user,
        device_id: paired.device.id,
        space_id: None,
        encrypted: false,
        cursor: 0,
        last_sync_at: None,
        last_error: None,
    };
    state.store.insert(connection.clone(), &paired.token)?;
    Ok(connection)
}

/// Pairs this device with a server using a code from the server or another device.
#[tauri::command]
#[specta::specta]
pub(crate) async fn pair<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    url: String,
    code: String,
    device_name: String,
    user_name: Option<String>,
) -> Result<Connection, String> {
    let state = state(&app)?;
    let client = Client::new(&url, None).map_err(error)?;
    client.info().await.map_err(error)?;
    let paired = client
        .pair(&PairRequest {
            code,
            device_name,
            platform: platform(),
            public_key: None,
            user_name,
        })
        .await
        .map_err(error)?;
    save_paired(&state, &client, paired).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cloud_login_start<R: tauri::Runtime>(
    _app: tauri::AppHandle<R>,
    url: String,
    email: String,
) -> Result<(), String> {
    Client::new(&url, None)
        .map_err(error)?
        .post::<Value>("/v1/cloud/login", &StartLogin { email })
        .await
        .map(drop)
        .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cloud_login_verify<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    url: String,
    email: String,
    code: String,
    device_name: String,
) -> Result<Connection, String> {
    let state = state(&app)?;
    let client = Client::new(&url, None).map_err(error)?;
    let paired = client
        .post(
            "/v1/cloud/login/verify",
            &VerifyLogin {
                email,
                code,
                device_name,
                platform: platform(),
                public_key: None,
            },
        )
        .await
        .map_err(error)?;
    save_paired(&state, &client, paired).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn connections<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<Connection>, String> {
    state(&app)?.store.list()
}

/// Removes this device from the server, then forgets the server here.
#[tauri::command]
#[specta::specta]
pub(crate) async fn disconnect<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<(), String> {
    let state = state(&app)?;
    if let Ok(connection) = state.store.get(&id)
        && let Ok(client) = client(&state, &connection)
    {
        // The server may be gone for good; forgetting it here still works.
        let _ = client
            .delete(&format!("/v1/devices/{}", connection.device_id))
            .await;
    }
    let _no_sync_meanwhile = state.syncing.lock().await;
    for team in team_rows(&state, &id).await? {
        teams::leave(state.db.pool(), &team.space_id, false)
            .await
            .map_err(|e| e.to_string())?;
    }
    state.store.remove(&id)?;
    changed(&app);
    Ok(())
}

/// Calls the server's API as this device. `path` starts with `/v1/`.
#[tauri::command]
#[specta::specta]
pub(crate) async fn request<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    method: String,
    path: String,
    body: Option<Value>,
) -> Result<Value, String> {
    if !path.starts_with("/v1/") || path.contains("..") {
        return Err("Only the server's /v1/ API can be called.".into());
    }
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let client = client(&state, &connection)?;
    let body = body.unwrap_or(Value::Null);
    match method.to_ascii_uppercase().as_str() {
        "GET" => client.get(&path).await,
        "POST" => client.post(&path, &body).await,
        "PATCH" => client.patch(&path, &body).await,
        "PUT" => client.put(&path, &body).await,
        "DELETE" => client.delete(&path).await.map(|_| Value::Null),
        _ => return Err("Use GET, POST, PATCH, PUT or DELETE.".into()),
    }
    .map_err(error)
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BoundSpace {
    pub connection: Connection,
    /// A recovery key made now for an encrypted space: show it once so the
    /// person can keep it; without it, other devices cannot read the space.
    pub new_recovery_key: Option<String>,
}

/// Chooses the space the personal notes sync with, or stops syncing them. A
/// team's space is never it: see [`join_team`].
///
/// For an end-to-end encrypted space the key comes from the account's
/// recovery key: the one given, the one this device keeps, or a new one.
#[tauri::command]
#[specta::specta]
pub(crate) async fn bind_space<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    space_id: Option<String>,
    recovery_key: Option<String>,
) -> Result<BoundSpace, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let Some(space_id) = space_id else {
        let connection = state.store.update(&id, |c| {
            c.space_id = None;
            c.cursor = 0;
        })?;
        return Ok(BoundSpace {
            connection,
            new_recovery_key: None,
        });
    };
    let client = client(&state, &connection)?;
    let space: anlg_server_protocol::Space = client
        .get(&format!("/v1/spaces/{space_id}"))
        .await
        .map_err(error)?;
    if space.team || space.member_count > 1 {
        return Err("Personal notes cannot sync with a team's space.".into());
    }
    if !connection.personal {
        return Err(
            "This server is marked as a company's, so personal notes stay out of it.".into(),
        );
    }
    let mut new_recovery_key = None;
    if space.encrypted {
        let code = match recovery_key {
            Some(code) => {
                RecoveryKey::parse(&code)
                    .map_err(|_| "This recovery key is not valid.".to_string())?;
                code
            }
            None => match state.store.recovery(&id)? {
                Some(code) => code,
                None => {
                    let key = RecoveryKey::generate().map_err(|e| e.to_string())?;
                    let code = key.expose_code().to_string();
                    new_recovery_key = Some(code.clone());
                    code
                }
            },
        };
        state.store.set_recovery(&id, &code)?;
    }
    if connection.space_id.as_deref() != Some(space.id.as_str()) {
        // One library, one space: changes wait in a single queue, so a second
        // bound space would take changes the first one needs. A space new to
        // this library gets all of it, not only what changes from now on.
        let _no_sync_meanwhile = state.syncing.lock().await;
        state.store.unbind_others(&id)?;
        anlg_server_sync::queue_everything(state.db.pool())
            .await
            .map_err(|e| e.to_string())?;
    }
    let connection = state.store.update(&id, |c| {
        c.space_id = Some(space.id.clone());
        c.encrypted = space.encrypted;
        c.cursor = 0;
        c.last_error = None;
    })?;
    Ok(BoundSpace {
        connection,
        new_recovery_key,
    })
}

/// A team on this device, with where its last sync stopped.
struct TeamRow {
    space_id: String,
    root_folder: String,
    cursor: i64,
}

async fn team_rows(state: &State, connection_id: &str) -> Result<Vec<TeamRow>, String> {
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT space_id, root_folder, cursor FROM team_spaces WHERE connection_id = ? ORDER BY created_at",
    )
    .bind(connection_id)
    .fetch_all(state.db.pool())
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(space_id, root_folder, cursor)| TeamRow {
            space_id,
            root_folder,
            cursor,
        })
        .collect())
}

/// Tells the app's live queries that notes or their spaces changed.
fn changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() {
        let tables: Vec<String> = anlg_server_sync::SYNCED_TABLES
            .iter()
            .chain(&["session_spaces", "team_spaces", "session_extra_folders"])
            .map(|table| table.to_string())
            .collect();
        runtime.notify_external_change(&tables);
    }
}

async fn sync_personal(
    state: &State,
    client: &Client,
    connection: &Connection,
) -> Result<Option<SyncOutcome>, String> {
    let Some(space_id) = connection.space_id.clone() else {
        return Ok(None);
    };
    if !connection.personal {
        return Err(
            "This server is marked as a company's, so personal notes stay out of it.".into(),
        );
    }
    let key = if connection.encrypted {
        let code = state
            .store
            .recovery(&connection.id)?
            .ok_or_else(|| "Enter the recovery key to read this encrypted space.".to_string())?;
        let recovery = RecoveryKey::parse(&code).map_err(|e| e.to_string())?;
        Some(
            recovery
                .workspace_key(&space_id)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let outcome = anlg_server_client::sync_space(
        client,
        state.db.pool(),
        SyncTarget {
            space_id: &space_id,
            scope: &Scope::Library,
            own_devices: &[],
            writes: true,
            key: key.as_ref(),
            device_id: &connection.device_id,
            cursor: connection.cursor,
        },
    )
    .await
    .map_err(error)?;
    state
        .store
        .update(&connection.id, |c| c.cursor = outcome.cursor)?;
    Ok(Some(outcome))
}

async fn sync_team(
    state: &State,
    client: &Client,
    connection: &Connection,
    row: &TeamRow,
) -> Result<SyncOutcome, String> {
    let space: Space = client
        .get(&format!("/v1/spaces/{}", row.space_id))
        .await
        .map_err(error)?;
    if !space.team || space.encrypted {
        return Err("This space is not a team's space any more.".into());
    }
    sqlx::query("UPDATE team_spaces SET name = ?, role = ?, member_count = ? WHERE space_id = ?")
        .bind(&space.name)
        .bind(anlg_server_protocol::enum_str(&space.role))
        .bind(space.member_count)
        .bind(&row.space_id)
        .execute(state.db.pool())
        .await
        .map_err(|e| e.to_string())?;
    let devices: Vec<anlg_server_protocol::Device> =
        client.get("/v1/devices").await.map_err(error)?;
    let own_devices: Vec<String> = devices.into_iter().map(|device| device.id).collect();
    let scope = Scope::Team(Team {
        space_id: row.space_id.clone(),
        root_folder: row.root_folder.clone(),
        user_id: connection.user.id.clone(),
        user_name: connection.user.name.clone(),
    });
    anlg_server_client::sync_space(
        client,
        state.db.pool(),
        SyncTarget {
            space_id: &row.space_id,
            scope: &scope,
            own_devices: &own_devices,
            writes: space.role.can_write(),
            key: None,
            device_id: &connection.device_id,
            cursor: row.cursor,
        },
    )
    .await
    .map_err(error)
}

/// Syncs the personal space bound to a connection and every team on it. Each
/// one fails by itself: a team that is away does not hold the others back.
pub(crate) async fn sync_connection<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &State,
    id: &str,
) -> Result<ServerSynced, String> {
    let _one_at_a_time = state.syncing.lock().await;
    let connection = state.store.get(id)?;
    let client = client(state, &connection)?;
    let teams = team_rows(state, id).await?;
    if connection.space_id.is_none() && teams.is_empty() {
        return Err("Choose a space to sync with first.".into());
    }
    let mut total = SyncOutcome::default();
    let mut add = |outcome: &SyncOutcome| {
        total.pushed += outcome.pushed;
        total.pulled += outcome.pulled;
        total.applied += outcome.applied;
        total.kept_local += outcome.kept_local;
        total.unreadable += outcome.unreadable;
    };
    let mut failure = None;
    match sync_personal(state, &client, &connection).await {
        Ok(Some(outcome)) => add(&outcome),
        Ok(None) => {}
        Err(message) => failure = Some(message),
    }
    let mut team_failure = None;
    for row in &teams {
        let saved = match sync_team(state, &client, &connection, row).await {
            Ok(outcome) => {
                add(&outcome);
                sqlx::query(
                    "UPDATE team_spaces SET cursor = ?, last_sync_at = ?, last_error = NULL WHERE space_id = ?",
                )
                .bind(outcome.cursor)
                .bind(now_ms())
                .bind(&row.space_id)
                .execute(state.db.pool())
                .await
            }
            Err(message) => {
                let saved = sqlx::query("UPDATE team_spaces SET last_error = ? WHERE space_id = ?")
                    .bind(&message)
                    .bind(&row.space_id)
                    .execute(state.db.pool())
                    .await;
                team_failure.get_or_insert(message);
                saved
            }
        };
        saved.map_err(|e| e.to_string())?;
    }
    if total.applied > 0 || !teams.is_empty() {
        changed(app);
    }
    let at = now_ms();
    state.store.update(id, |c| {
        c.last_error = failure.clone();
        if failure.is_none() && c.space_id.is_some() {
            c.last_sync_at = Some(at);
        }
    })?;
    if let Some(message) = failure.or(team_failure) {
        return Err(message);
    }
    Ok(ServerSynced {
        connection_id: id.to_string(),
        pushed: total.pushed as u32,
        pulled: total.pulled as u32,
        applied: total.applied as u32,
        kept_local: total.kept_local as u32,
        unreadable: total.unreadable as u32,
        at,
    })
}

/// Whether a connection has anything to sync.
pub(crate) async fn syncs(state: &State, connection: &Connection) -> bool {
    connection.space_id.is_some()
        || team_rows(state, &connection.id)
            .await
            .is_ok_and(|teams| !teams.is_empty())
}

/// Says whether the person's own notes may use a server. Turning it off also
/// stops syncing them there.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_personal_use<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    allowed: bool,
) -> Result<Connection, String> {
    let state = state(&app)?;
    let _no_sync_meanwhile = state.syncing.lock().await;
    state.store.update(&id, |c| {
        c.personal = allowed;
        if !allowed {
            c.space_id = None;
            c.cursor = 0;
        }
    })
}

/// Keeps a team's notes on this computer, in a folder of their own, next to
/// the personal ones. Returns the folder.
#[tauri::command]
#[specta::specta]
pub(crate) async fn join_team<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    space_id: String,
) -> Result<String, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let space: Space = client(&state, &connection)?
        .get(&format!("/v1/spaces/{space_id}"))
        .await
        .map_err(error)?;
    if !space.team {
        return Err("This space holds one person's notes. Choose a team space.".into());
    }
    if space.encrypted {
        return Err("End-to-end encrypted team spaces are not supported yet.".into());
    }
    let _no_sync_meanwhile = state.syncing.lock().await;
    let folder = teams::join(state.db.pool(), &space.id, &id, &space.name)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("UPDATE team_spaces SET role = ?, member_count = ? WHERE space_id = ?")
        .bind(anlg_server_protocol::enum_str(&space.role))
        .bind(space.member_count)
        .bind(&space.id)
        .execute(state.db.pool())
        .await
        .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(folder)
}

/// Stops keeping a team's notes up to date here. Returns the notes taken out
/// of this computer, whose files the app deletes next.
#[tauri::command]
#[specta::specta]
pub(crate) async fn leave_team<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    space_id: String,
    remove_notes: bool,
) -> Result<Vec<String>, String> {
    let state = state(&app)?;
    let _no_sync_meanwhile = state.syncing.lock().await;
    let removed = teams::leave(state.db.pool(), &space_id, remove_notes)
        .await
        .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(removed)
}

/// Gives a personal note to a team, into a folder inside the team's.
#[tauri::command]
#[specta::specta]
pub(crate) async fn give_note<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    session_id: String,
    space_id: String,
    folder: String,
) -> Result<(), String> {
    let state = state(&app)?;
    let _no_sync_meanwhile = state.syncing.lock().await;
    teams::give(state.db.pool(), &session_id, &space_id, &folder)
        .await
        .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(())
}

/// Makes a team's note personal again, unless the team already has it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn take_back_note<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    session_id: String,
) -> Result<bool, String> {
    let state = state(&app)?;
    let _no_sync_meanwhile = state.syncing.lock().await;
    let back = teams::take_back(state.db.pool(), &session_id)
        .await
        .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(back)
}

/// Keeps a team's note here (`held`) or lets the next sync send it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn hold_note<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    session_id: String,
    held: bool,
) -> Result<(), String> {
    let state = state(&app)?;
    let _no_sync_meanwhile = state.syncing.lock().await;
    let pool = state.db.pool();
    if held {
        teams::hold(pool, &session_id).await
    } else {
        teams::release(pool, &session_id).await
    }
    .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(())
}

/// Copies a team's note into the personal ones and returns the new note.
#[tauri::command]
#[specta::specta]
pub(crate) async fn copy_note<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    session_id: String,
) -> Result<String, String> {
    let state = state(&app)?;
    let copy = teams::copy_to_library(state.db.pool(), &session_id)
        .await
        .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(copy)
}

/// Which models a team's notes use on this computer: the team server's
/// (`true`) or the ones chosen in Settings.
#[tauri::command]
#[specta::specta]
pub(crate) async fn use_team_models<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    space_id: String,
    on: bool,
) -> Result<(), String> {
    let state = state(&app)?;
    sqlx::query("UPDATE team_spaces SET models = ? WHERE space_id = ?")
        .bind(if on { "team" } else { "own" })
        .bind(&space_id)
        .execute(state.db.pool())
        .await
        .map_err(|e| e.to_string())?;
    changed(&app);
    Ok(())
}

/// Downloads a file, such as the recording of a colleague's meeting, to a
/// temporary place and returns its path.
#[tauri::command]
#[specta::specta]
pub(crate) async fn download_file<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    file_id: String,
) -> Result<String, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let client = client(&state, &connection)?;
    let file: FileInfo = client
        .get(&format!("/v1/files/{file_id}/info"))
        .await
        .map_err(error)?;
    let bytes = client.download(&file.id).await.map_err(error)?;
    // The name comes from someone else's computer: only its ending is used.
    let extension: String = std::path::Path::new(&file.name)
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    let path = std::env::temp_dir().join(format!("librelog-{}.{extension}", uuid::Uuid::new_v4()));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Refuses to send a note's file anywhere but to the space the note belongs to.
async fn check_note_space(
    state: &State,
    connection: &Connection,
    session_id: &str,
    space_id: &str,
) -> Result<(), String> {
    let home: Option<(String, i64)> =
        sqlx::query_as("SELECT space_id, held FROM session_spaces WHERE session_id = ?")
            .bind(session_id)
            .fetch_optional(state.db.pool())
            .await
            .map_err(|e| e.to_string())?;
    let allowed = match home {
        Some((home, held)) => home == space_id && held == 0,
        None => connection.personal && connection.space_id.as_deref() == Some(space_id),
    };
    if allowed {
        Ok(())
    } else {
        Err("This note belongs to another space.".into())
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_now<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<ServerSynced, String> {
    let state = state(&app)?;
    let outcome = sync_connection(&app, &state, &id).await?;
    use tauri_specta::Event;
    let _ = outcome.emit(&app);
    Ok(outcome)
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into())
}

fn file_size(path: &std::path::Path) -> Result<i64, String> {
    std::fs::metadata(path)
        .map(|m| m.len() as i64)
        .map_err(|e| e.to_string())
}

/// Sends a file from this computer to the server, part by part.
#[tauri::command]
#[specta::specta]
pub(crate) async fn upload_file<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    path: String,
    kind: FileKind,
    mime: String,
    space_id: Option<String>,
) -> Result<FileInfo, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let path = std::path::PathBuf::from(path);
    client(&state, &connection)?
        .upload_path(
            &CreateFile {
                space_id,
                kind,
                name: file_name(&path),
                mime,
                size_bytes: file_size(&path)?,
                sha256: None,
                encrypted: false,
                parent_id: None,
            },
            &path,
        )
        .await
        .map_err(error)
}

/// Sends a file that belongs to a meeting, once: `None` when this computer
/// already sent it, even if the server deleted it since.
#[tauri::command]
#[specta::specta]
pub(crate) async fn upload_once<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    path: String,
    kind: FileKind,
    mime: String,
    space_id: String,
    parent_id: String,
) -> Result<Option<FileInfo>, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    check_note_space(&state, &connection, &parent_id, &space_id).await?;
    let path = std::path::PathBuf::from(path);
    let name = file_name(&path);
    let size = file_size(&path)?;
    let key = format!(
        "{space_id}:{}:{parent_id}:{name}:{size}",
        anlg_server_protocol::enum_str(&kind)
    );
    if size == 0 || state.store.uploaded(&id, &key).is_some() {
        return Ok(None);
    }
    let info = client(&state, &connection)?
        .upload_path(
            &CreateFile {
                space_id: Some(space_id),
                kind,
                name,
                mime,
                size_bytes: size,
                sha256: None,
                encrypted: false,
                parent_id: Some(parent_id),
            },
            &path,
        )
        .await
        .map_err(error)?;
    state.store.remember_upload(Upload {
        connection_id: id,
        key,
        remote_id: info.id.clone(),
        at: now_ms(),
    })?;
    Ok(Some(info))
}

/// Sends an annotation's folder to a space, where agents read it through the
/// server's MCP. Sending it again completes what is missing.
#[tauri::command]
#[specta::specta]
pub(crate) async fn send_annotation<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    space_id: String,
    dir: String,
) -> Result<AnnotationInfo, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let info = anlg_server_client::upload_annotation(
        &client(&state, &connection)?,
        &space_id,
        std::path::Path::new(&dir),
    )
    .await
    .map_err(error)?;
    state.store.remember_upload(Upload {
        connection_id: id,
        key: format!("annotation:{}", info.id),
        remote_id: info.id.clone(),
        at: now_ms(),
    })?;
    Ok(info)
}

/// What this computer already sent to the servers.
#[tauri::command]
#[specta::specta]
pub(crate) async fn uploads<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<Upload>, String> {
    Ok(state(&app)?.store.uploads())
}

/// How far a move between servers is.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ServerCopying {
    pub to_id: String,
    /// `notes`, `files` or `annotations`.
    pub step: String,
    pub name: String,
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerCopied {
    pub notes: u32,
    pub files: u32,
    pub annotations: u32,
    /// What could not be copied, in words.
    pub problems: Vec<String>,
    /// The new server's copy of the space this library synced with.
    pub space_id: Option<String>,
}

/// Copies everything this account owns on one server to another. The old
/// server is only read; running it again copies what is missing.
#[tauri::command]
#[specta::specta]
pub(crate) async fn copy_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    from_id: String,
    to_id: String,
) -> Result<ServerCopied, String> {
    if from_id == to_id {
        return Err("Choose another server to move to.".into());
    }
    let state = state(&app)?;
    let from = state.store.get(&from_id)?;
    let to = state.store.get(&to_id)?;
    let code = state.store.recovery(&from_id)?;
    let recovery = code
        .as_deref()
        .map(RecoveryKey::parse)
        .transpose()
        .map_err(|e| e.to_string())?;
    if let Some(code) = &code
        && state.store.recovery(&to_id)?.is_none()
    {
        state.store.set_recovery(&to_id, code)?;
    }
    let report = anlg_server_client::copy_account(
        &client(&state, &from)?,
        &client(&state, &to)?,
        CopyTarget {
            recovery: recovery.as_ref(),
            device_id: &to.device_id,
        },
        |progress| {
            use tauri_specta::Event;
            let _ = ServerCopying {
                to_id: to_id.clone(),
                step: match progress.step {
                    CopyStep::Notes => "notes",
                    CopyStep::Files => "files",
                    CopyStep::Annotations => "annotations",
                }
                .into(),
                name: progress.name,
                done: progress.done as u32,
                total: progress.total as u32,
            }
            .emit(&app);
        },
    )
    .await
    .map_err(error)?;
    Ok(ServerCopied {
        notes: report.records as u32,
        files: report.files as u32,
        annotations: report.annotations as u32,
        problems: report.problems,
        space_id: from
            .space_id
            .and_then(|space| report.spaces.get(&space).cloned()),
    })
}

/// Claims the code an agent's browser page shows, to approve it next.
#[tauri::command]
#[specta::specta]
pub(crate) async fn claim_mcp<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    user_code: String,
) -> Result<McpApproval, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    client(&state, &connection)?
        .claim_mcp(&user_code)
        .await
        .map_err(error)
}

/// Publishes a file from this computer as a link, uploading it part by part.
#[tauri::command]
#[specta::specta]
pub(crate) async fn publish_file<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    path: String,
    kind: PublicationKind,
    mime: String,
    audience: Audience,
    space_id: Option<String>,
) -> Result<Publication, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let client = client(&state, &connection)?;
    let path = std::path::PathBuf::from(path);
    let size = file_size(&path)?;
    // The server names audio and video from what they say.
    let title = match kind {
        PublicationKind::Image | PublicationKind::Gif => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned()),
        _ => None,
    };
    let created = client
        .publish(&CreatePublication {
            kind,
            name: file_name(&path),
            mime,
            size_bytes: Some(size),
            title,
            space_id,
            enrich: true,
            audience,
            source_file_id: None,
        })
        .await
        .map_err(error)?;
    client
        .send_path(&created.file, &path)
        .await
        .map_err(error)?;
    client
        .complete_upload(&created.file.id)
        .await
        .map_err(error)?;
    client
        .get(&format!("/v1/publications/{}", created.publication.id))
        .await
        .map_err(error)
}

/// Where the app's transcription and AI settings reach this server, as an
/// OpenAI-compatible endpoint with a token kept only for that.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiEndpoint {
    pub base_url: String,
    pub api_key: String,
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn ai_endpoint<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<AiEndpoint, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let api_key = match state.store.ai_token(&id)? {
        Some(token) => token,
        None => {
            let created: CreatedApiToken = client(&state, &connection)?
                .post(
                    "/v1/tokens",
                    &CreateApiToken {
                        name: "Librelog app: transcription and AI".into(),
                        scopes: vec![TokenScope::Read, TokenScope::Write],
                        expires_at: None,
                    },
                )
                .await
                .map_err(error)?;
            state.store.set_ai_token(&id, &created.token)?;
            created.token
        }
    };
    Ok(AiEndpoint {
        base_url: format!("{}/openai/v1", connection.url.trim_end_matches('/')),
        api_key,
    })
}

/// The recovery key this device keeps for the connection's encrypted space.
#[tauri::command]
#[specta::specta]
pub(crate) async fn recovery_key<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<Option<String>, String> {
    state(&app)?.store.recovery(&id)
}

/// Renames a connection on this device.
#[tauri::command]
#[specta::specta]
pub(crate) async fn rename<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    name: String,
) -> Result<Connection, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Give the server a name.".into());
    }
    state(&app)?.store.update(&id, |c| c.name = name)
}

/// One saved version of a row, opened for this device to show.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RowVersion {
    pub seq: i64,
    pub deleted: bool,
    pub device_id: Option<String>,
    pub created_at: i64,
    pub row: Option<Value>,
}

async fn space_key(
    state: &State,
    connection: &Connection,
    team: Option<String>,
) -> Result<(String, Option<anlg_e2ee::WorkspaceKey>), String> {
    if let Some(team) = team {
        let known = team_rows(state, &connection.id)
            .await?
            .iter()
            .any(|row| row.space_id == team);
        return if known {
            Ok((team, None))
        } else {
            Err("This team is not on this computer.".into())
        };
    }
    let space_id = connection
        .space_id
        .clone()
        .ok_or_else(|| "Choose a space to sync with first.".to_string())?;
    if !connection.encrypted {
        return Ok((space_id, None));
    }
    let code = state
        .store
        .recovery(&connection.id)?
        .ok_or_else(|| "Enter the recovery key to read this encrypted space.".to_string())?;
    let key = RecoveryKey::parse(&code)
        .map_err(|e| e.to_string())?
        .workspace_key(&space_id)
        .map_err(|e| e.to_string())?;
    Ok((space_id, Some(key)))
}

fn record_id(key: Option<&anlg_e2ee::WorkspaceKey>, table: &str, row_id: &str) -> String {
    match key {
        Some(key) => key.blind_field_id(table, row_id, anlg_server_sync::ROW_FIELD),
        None => anlg_server_sync::plain_record_id(table, row_id),
    }
}

/// The versions the server keeps of one synced row, newest first.
#[tauri::command]
#[specta::specta]
pub(crate) async fn row_versions<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    table: String,
    row_id: String,
    team: Option<String>,
) -> Result<Vec<RowVersion>, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let (space_id, key) = space_key(&state, &connection, team).await?;
    let record = record_id(key.as_ref(), &table, &row_id);
    let versions: Vec<RecordVersion> = client(&state, &connection)?
        .get(&format!("/v1/spaces/{space_id}/records/{record}"))
        .await
        .map_err(error)?;
    Ok(versions
        .into_iter()
        .map(|version| {
            let change = anlg_server_protocol::SyncChange {
                record_id: record.clone(),
                table: key.is_none().then(|| table.clone()),
                row_id: key.is_none().then(|| row_id.clone()),
                deleted: version.deleted,
                payload: version.payload,
                edited_at: version.created_at,
            };
            let row = anlg_server_sync::open_change(&change, &space_id, key.as_ref())
                .ok()
                .and_then(|opened| opened.row)
                .map(Value::Object);
            RowVersion {
                seq: version.seq,
                deleted: version.deleted,
                device_id: version.device_id,
                created_at: version.created_at,
                row,
            }
        })
        .collect())
}

/// Makes an earlier version of a row the current one, then syncs it here.
#[tauri::command]
#[specta::specta]
pub(crate) async fn restore_row<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    table: String,
    row_id: String,
    seq: i64,
    team: Option<String>,
) -> Result<ServerSynced, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let (space_id, key) = space_key(&state, &connection, team).await?;
    let record = record_id(key.as_ref(), &table, &row_id);
    let _: Value = client(&state, &connection)?
        .post(
            &format!("/v1/spaces/{space_id}/restore"),
            &serde_json::json!({ "recordId": record, "seq": seq }),
        )
        .await
        .map_err(error)?;
    let outcome = sync_connection(&app, &state, &id).await?;
    use tauri_specta::Event;
    let _ = outcome.emit(&app);
    Ok(outcome)
}
