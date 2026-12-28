use std::sync::mpsc;
use std::time::Duration;

use tauri::Runtime;

use crate::Error;

const AUTH_TIMEOUT: Duration = Duration::from_secs(120);

pub fn available<R: Runtime>(app: &tauri::AppHandle<R>) -> Result<bool, Error> {
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(anlg_local_auth::available());
    })?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|error| Error::Platform(error.to_string()))
}

pub fn authenticate<R: Runtime>(app: &tauri::AppHandle<R>, reason: &str) -> Result<bool, Error> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(Error::Platform(
            "authentication reason must not be empty".into(),
        ));
    }

    let (tx, rx) = mpsc::channel();
    let localized_reason = reason.to_string();
    app.run_on_main_thread(move || {
        anlg_local_auth::authenticate(&localized_reason, move |ok| {
            let _ = tx.send(ok);
        });
    })?;
    rx.recv_timeout(AUTH_TIMEOUT)
        .map_err(|error| Error::Platform(error.to_string()))
}
