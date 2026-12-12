use std::sync::Arc;

use anlg_e2ee::RecoveryKey;
use anlg_server_client::{Client, SyncTarget};
use anlg_server_protocol::{
    CreateApiToken, CreatePublication, CreateFile, CreatedApiToken, FileInfo, FileKind,
    McpApproval, PairRequest, Publication, PublicationKind, RecordVersion, ServerInfo,
    StartLogin, TokenScope, VerifyLogin,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Manager;
use tokio::io::AsyncReadExt;

use crate::State;
use crate::store::Connection;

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
    state.store.remove(&id)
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

/// Chooses the space the local library syncs with, or stops syncing.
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

pub(crate) async fn sync_connection<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &State,
    id: &str,
) -> Result<ServerSynced, String> {
    let _one_at_a_time = state.syncing.lock().await;
    let connection = state.store.get(id)?;
    let space_id = connection
        .space_id
        .clone()
        .ok_or_else(|| "Choose a space to sync with first.".to_string())?;
    let client = client(state, &connection)?;
    let key = if connection.encrypted {
        let code = state
            .store
            .recovery(id)?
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
    let result = anlg_server_client::sync_space(
        &client,
        state.db.pool(),
        SyncTarget {
            space_id: &space_id,
            key: key.as_ref(),
            device_id: &connection.device_id,
            cursor: connection.cursor,
        },
    )
    .await;
    match result {
        Ok(outcome) => {
            if outcome.applied > 0
                && let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>()
            {
                let tables: Vec<String> = anlg_server_sync::SYNCED_TABLES
                    .iter()
                    .map(|t| t.to_string())
                    .collect();
                runtime.notify_external_change(&tables);
            }
            let at = now_ms();
            state.store.update(id, |c| {
                c.cursor = outcome.cursor;
                c.last_sync_at = Some(at);
                c.last_error = None;
            })?;
            Ok(ServerSynced {
                connection_id: id.to_string(),
                pushed: outcome.pushed as u32,
                pulled: outcome.pulled as u32,
                applied: outcome.applied as u32,
                kept_local: outcome.kept_local as u32,
                unreadable: outcome.unreadable as u32,
                at,
            })
        }
        Err(failure) => {
            let message = failure.to_string();
            let _ = state
                .store
                .update(id, |c| c.last_error = Some(message.clone()));
            Err(message)
        }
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
    let client = client(&state, &connection)?;
    let mut file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| e.to_string())?;
    let size = file.metadata().await.map_err(|e| e.to_string())?.len() as i64;
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let info = client
        .start_upload(&CreateFile {
            space_id,
            kind,
            name,
            mime,
            size_bytes: size,
            sha256: None,
            encrypted: false,
        })
        .await
        .map_err(error)?;
    send_parts(&client, &info, &mut file).await?;
    client.complete_upload(&info.id).await.map_err(error)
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

async fn send_parts(
    client: &Client,
    info: &FileInfo,
    file: &mut tokio::fs::File,
) -> Result<(), String> {
    let part_size = info.part_size.max(1) as usize;
    let mut index = 0;
    loop {
        let mut buffer = Vec::with_capacity(part_size);
        let read = (&mut *file)
            .take(part_size as u64)
            .read_to_end(&mut buffer)
            .await
            .map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        client
            .upload_part(&info.id, index, buffer)
            .await
            .map_err(error)?;
        index += 1;
    }
    Ok(())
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
    title: Option<String>,
) -> Result<Publication, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let client = client(&state, &connection)?;
    let mut file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| e.to_string())?;
    let size = file.metadata().await.map_err(|e| e.to_string())?.len() as i64;
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let created = client
        .publish(&CreatePublication {
            kind,
            name,
            mime,
            size_bytes: Some(size),
            title,
            space_id: None,
            enrich: true,
        })
        .await
        .map_err(error)?;
    send_parts(&client, &created.file, &mut file).await?;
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

fn space_key(
    state: &State,
    connection: &Connection,
) -> Result<(String, Option<anlg_e2ee::WorkspaceKey>), String> {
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
) -> Result<Vec<RowVersion>, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let (space_id, key) = space_key(&state, &connection)?;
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
) -> Result<ServerSynced, String> {
    let state = state(&app)?;
    let connection = state.store.get(&id)?;
    let (space_id, key) = space_key(&state, &connection)?;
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
