//! Where connections are kept: their details in a JSON file, their secrets
//! in the system's secure store (Keychain, Credential Manager, Secret Service).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anlg_server_protocol::{ServerKind, User};
use serde::{Deserialize, Serialize};

/// A server this app is paired with.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: String,
    pub url: String,
    pub name: String,
    pub kind: ServerKind,
    pub user: User,
    pub device_id: String,
    /// The space the local library syncs with.
    pub space_id: Option<String>,
    pub encrypted: bool,
    /// Whether the person's own notes may use this server, to sync or to be
    /// processed. Off for one that a company runs.
    #[serde(default)]
    pub personal: bool,
    /// The last change this device applied.
    pub cursor: i64,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
}

/// A file or annotation this computer already sent to a server, so it is not
/// sent again after the server deletes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub connection_id: String,
    /// What was sent: `annotation:<id>`, or the file's kind, parent, name and size.
    pub key: String,
    /// Its id on the server.
    pub remote_id: String,
    pub at: i64,
}

pub struct Store {
    path: PathBuf,
    service: String,
    lock: Mutex<()>,
}

fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

const TOKEN: &str = "token";
const RECOVERY: &str = "recovery";
const AI: &str = "ai";

impl Store {
    pub fn new(path: PathBuf, service: String) -> Self {
        Self {
            path,
            service,
            lock: Mutex::new(()),
        }
    }

    pub fn list(&self) -> Result<Vec<Connection>, String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        self.read()
    }

    fn read(&self) -> Result<Vec<Connection>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn write(&self, connections: &[Connection]) -> Result<(), String> {
        write_json(&self.path, connections)
    }

    fn uploads_path(&self) -> PathBuf {
        self.path.with_file_name("server-uploads.json")
    }

    fn read_uploads(&self) -> Vec<Upload> {
        // A list that cannot be read only means sending again.
        std::fs::read(self.uploads_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn uploads(&self) -> Vec<Upload> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        self.read_uploads()
    }

    pub fn uploaded(&self, connection_id: &str, key: &str) -> Option<Upload> {
        self.uploads()
            .into_iter()
            .find(|upload| upload.connection_id == connection_id && upload.key == key)
    }

    pub fn remember_upload(&self, upload: Upload) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut uploads = self.read_uploads();
        uploads.retain(|u| u.connection_id != upload.connection_id || u.key != upload.key);
        uploads.push(upload);
        write_json(&self.uploads_path(), &uploads)
    }

    pub fn get(&self, id: &str) -> Result<Connection, String> {
        self.list()?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| "This server is no longer connected.".to_string())
    }

    /// Leaves `id` as the only connection the library syncs with.
    pub fn unbind_others(&self, id: &str) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut connections = self.read()?;
        for connection in connections.iter_mut().filter(|c| c.id != id) {
            connection.space_id = None;
            connection.cursor = 0;
        }
        self.write(&connections)
    }

    /// Adds or replaces a connection, changing it with `edit`.
    pub fn update(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Connection),
    ) -> Result<Connection, String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut connections = self.read()?;
        let connection = connections
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| "This server is no longer connected.".to_string())?;
        edit(connection);
        let updated = connection.clone();
        self.write(&connections)?;
        Ok(updated)
    }

    pub fn insert(&self, connection: Connection, token: &str) -> Result<(), String> {
        self.set_secret(&connection.id, TOKEN, token)?;
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut connections = self.read()?;
        connections.retain(|c| c.id != connection.id);
        connections.push(connection);
        self.write(&connections)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut connections = self.read()?;
        connections.retain(|c| c.id != id);
        self.write(&connections)?;
        let mut uploads = self.read_uploads();
        uploads.retain(|upload| upload.connection_id != id);
        let _ = write_json(&self.uploads_path(), &uploads);
        let _ = self.delete_secret(id, TOKEN);
        let _ = self.delete_secret(id, RECOVERY);
        let _ = self.delete_secret(id, AI);
        Ok(())
    }

    pub fn token(&self, id: &str) -> Result<String, String> {
        self.secret(id, TOKEN)?.ok_or_else(|| {
            "This device's key for the server is missing. Pair it again.".to_string()
        })
    }

    pub fn recovery(&self, id: &str) -> Result<Option<String>, String> {
        self.secret(id, RECOVERY)
    }

    pub fn set_recovery(&self, id: &str, code: &str) -> Result<(), String> {
        self.set_secret(id, RECOVERY, code)
    }

    pub fn ai_token(&self, id: &str) -> Result<Option<String>, String> {
        self.secret(id, AI)
    }

    pub fn set_ai_token(&self, id: &str, token: &str) -> Result<(), String> {
        self.set_secret(id, AI, token)
    }

    fn entry(&self, id: &str, what: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, &format!("{id}:{what}")).map_err(|e| e.to_string())
    }

    fn secret(&self, id: &str, what: &str) -> Result<Option<String>, String> {
        match self.entry(id, what)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn set_secret(&self, id: &str, what: &str, value: &str) -> Result<(), String> {
        self.entry(id, what)?
            .set_password(value)
            .map_err(|e| e.to_string())
    }

    fn delete_secret(&self, id: &str, what: &str) -> Result<(), String> {
        match self.entry(id, what)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload(connection_id: &str, key: &str, remote_id: &str) -> Upload {
        Upload {
            connection_id: connection_id.into(),
            key: key.into(),
            remote_id: remote_id.into(),
            at: 1,
        }
    }

    #[test]
    fn uploads_are_remembered_once_per_server() {
        let dir = std::env::temp_dir().join(format!("anlg-servers-{}", uuid::Uuid::new_v4()));
        let store = Store::new(dir.join("servers.json"), "test".into());
        assert!(store.uploaded("a", "annotation:1").is_none());
        store
            .remember_upload(upload("a", "annotation:1", "x"))
            .unwrap();
        store
            .remember_upload(upload("b", "annotation:1", "y"))
            .unwrap();
        store
            .remember_upload(upload("a", "annotation:1", "z"))
            .unwrap();
        assert_eq!(store.uploads().len(), 2);
        assert_eq!(store.uploaded("a", "annotation:1").unwrap().remote_id, "z");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
