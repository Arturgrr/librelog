//! Librelog's actions in the macOS Shortcuts app (App Intents). They are written in Swift and
//! linked into the app itself, which macOS starts when it isn't running; each asks the handler
//! given to [`install`] to do the work. The Shortcuts app finds them through the
//! `Metadata.appintents` in the bundle's resources, which `metadata.sh` extracts from the same
//! source, as Xcode would.
#![cfg(target_os = "macos")]

use std::ffi::{CStr, CString, c_char};
use std::sync::OnceLock;

unsafe extern "C" {
    fn librelog_app_intents_install(handler: extern "C" fn(u64, *const c_char));
    fn librelog_app_intents_answer(id: u64, succeeded: bool, text: *const c_char);
}

type Handler = Box<dyn Fn(u64, String) + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();

/// Takes the actions run from now on, and those that started the app, as an id to [`answer`]
/// and the action's name. Only the first call counts.
pub fn install(handler: impl Fn(u64, String) + Send + Sync + 'static) {
    if HANDLER.set(Box::new(handler)).is_ok() {
        // Safety: `receive` lives as long as the process.
        unsafe { librelog_app_intents_install(receive) };
    }
}

extern "C" fn receive(id: u64, action: *const c_char) {
    // Safety: Swift passes a string that is valid during the call.
    let action = unsafe { CStr::from_ptr(action) }
        .to_string_lossy()
        .into_owned();
    if let Some(handler) = HANDLER.get() {
        handler(id, action);
    }
}

/// Ends action `id` with the text it returns, or why it failed.
pub fn answer(id: u64, result: Result<&str, &str>) {
    let (succeeded, text) = match result {
        Ok(text) => (true, text),
        Err(message) => (false, message),
    };
    let text = CString::new(text.replace('\0', "")).unwrap_or_default();
    // Safety: Swift copies the string before returning.
    unsafe { librelog_app_intents_answer(id, succeeded, text.as_ptr()) };
}
