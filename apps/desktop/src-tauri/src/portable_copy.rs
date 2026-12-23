//! What a portable copy does differently: see `anlg_portable`.

use anlg_portable::Portable;

/// Checks the drive before anything opens a file on it. A copy that can't write there says so
/// and ends, rather than keep notes that would be lost.
pub fn prepare() {
    let Some(portable) = anlg_portable::current() else {
        return;
    };
    if let Err(error) = portable.prepare() {
        let message = format!(
            "Librelog can't write to {}.\n\nThis portable copy keeps everything in that folder. If the drive is write-protected or full, or the folder is read-only, change that or copy Librelog to another folder, then open it again.\n\n{error}",
            portable.data_dir().display()
        );
        eprintln!("{message}");
        show_error(&message);
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn show_error(message: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::{HSTRING, w};

    // SAFETY: both strings live through the call, which returns when the person closes it.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("Librelog"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn show_error(_message: &str) {}

/// Points paths saved on another computer, where the drive had another letter, to this one.
pub async fn follow_the_drive(pool: &sqlx::SqlitePool) {
    let Some(portable) = anlg_portable::current() else {
        return;
    };
    portable.clean_temp();
    if let Err(error) = move_saved_paths(portable, pool).await {
        // The next start tries again: the new place is remembered only after it worked.
        eprintln!("failed to update the paths saved on another computer: {error}");
    }
}

async fn move_saved_paths(portable: &Portable, pool: &sqlx::SqlitePool) -> Result<(), String> {
    if let Some(before) = portable.moved_from()
        && let (Some(before), Some(now)) = (before.to_str(), portable.root().to_str())
    {
        let spellings: Vec<_> = anlg_portable::spellings(before)
            .into_iter()
            .zip(anlg_portable::spellings(now))
            .collect();
        anlg_db_app::replace_saved_path_prefixes(pool, &spellings)
            .await
            .map_err(|error| error.to_string())?;
    }
    portable.remember_place().map_err(|error| error.to_string())
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PortableCopy {
    pub data_folder: String,
}

/// The folder a portable copy keeps everything in; null in an installed one.
#[tauri::command]
#[specta::specta]
pub fn portable_copy() -> Option<PortableCopy> {
    anlg_portable::current().map(|portable| PortableCopy {
        data_folder: portable.data_dir().display().to_string(),
    })
}
