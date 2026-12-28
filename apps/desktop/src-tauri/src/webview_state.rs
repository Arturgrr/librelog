//! The view state the webview keeps in localStorage, mirrored to a file in the data folder. A
//! webview's storage belongs to the engine and to the build, so another front end, or a webview
//! whose storage was lost, reads it from here. See `docs/design/native-upgrade.mdx`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use tauri_plugin_store2::Store2PluginExt;

const FILENAME: &str = "webview-state.json";
/// Raised only when an older build could no longer read the file.
const VERSION: u32 = 1;

static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(serde::Serialize, serde::Deserialize)]
struct File {
    version: u32,
    /// What localStorage held, by key and as it held it.
    values: BTreeMap<String, String>,
}

/// `None` where there is none yet, or it can't be read as one.
fn read(path: &Path) -> Result<Option<BTreeMap<String, String>>, String> {
    let content = match std::fs::read(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    #[derive(serde::Deserialize)]
    struct Version {
        version: u32,
    }
    if let Ok(Version { version }) = serde_json::from_slice(&content)
        && version > VERSION
    {
        return Err(format!("{FILENAME} is of version {version}, a newer one"));
    }
    match serde_json::from_slice::<File>(&content) {
        Ok(file) => Ok(Some(file.values)),
        Err(error) => {
            tracing::warn!(%error, "{FILENAME} is damaged and will be written again");
            Ok(None)
        }
    }
}

/// Leaves a file from a newer version as it is.
fn write(path: &Path, values: BTreeMap<String, String>) -> Result<(), String> {
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if read(path)?.as_ref() == Some(&values) {
        return Ok(());
    }
    let content = serde_json::to_string_pretty(&File {
        version: VERSION,
        values,
    })
    .map_err(|error| error.to_string())?;
    anlg_storage::fs::atomic_write(path, &content).map_err(|error| error.to_string())
}

fn path<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<std::path::PathBuf, String> {
    let store = app.store2().path().map_err(|error| error.to_string())?;
    Ok(store.with_file_name(FILENAME))
}

#[tauri::command]
#[specta::specta]
pub async fn load_webview_state<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<BTreeMap<String, String>>, String> {
    read(&path(&app)?)
}

#[tauri::command]
#[specta::specta]
pub async fn save_webview_state<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    values: BTreeMap<String, String>,
) -> Result<(), String> {
    write(&path(&app)?, values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(width: &str) -> BTreeMap<String, String> {
        [("librelog:list-width".to_string(), width.to_string())].into()
    }

    #[test]
    fn the_state_comes_back_and_a_damaged_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILENAME);
        assert_eq!(read(&path), Ok(None));
        write(&path, values("300")).unwrap();
        assert_eq!(read(&path), Ok(Some(values("300"))));
        std::fs::write(&path, "{\"version\":1,").unwrap();
        assert_eq!(read(&path), Ok(None));
        write(&path, values("310")).unwrap();
        assert_eq!(read(&path), Ok(Some(values("310"))));
    }

    #[test]
    fn an_older_build_leaves_a_newer_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILENAME);
        let newer = r#"{"version":2,"views":{}}"#;
        std::fs::write(&path, newer).unwrap();
        assert!(read(&path).is_err());
        assert!(write(&path, values("300")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
    }
}
