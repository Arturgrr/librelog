use std::path::Path;

/// Sends a downloaded model to the system Trash, so a multi-gigabyte download deleted by
/// mistake can be put back (it is recognized again where it was). Where there is no Trash, or
/// it refuses the file, the file is deleted. A file that is already gone is not an error.
pub fn remove_to_trash(path: &Path) -> Result<(), crate::Error> {
    if !path.exists() {
        return Ok(());
    }
    if let Err(error) = trash::delete(path) {
        tracing::warn!(%error, "model_trash_failed_deleting_instead");
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(crate::Error::DeleteFailed(error.to_string())),
        }
    }
    Ok(())
}
