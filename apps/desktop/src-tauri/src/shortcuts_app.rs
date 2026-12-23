//! The actions people add in the macOS Shortcuts app, done by the frontend as its own buttons
//! do. macOS may start Librelog for one, so those run before the frontend listens wait for it.

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ShortcutsAction {
    pub id: u32,
    pub kind: ShortcutsActionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutsActionKind {
    StartDictation,
    StopDictation,
    StartMeeting,
    StopMeeting,
    LastDictation,
}

#[cfg(target_os = "macos")]
mod inbox {
    use std::sync::Mutex;

    use super::{ShortcutsAction, ShortcutsActionKind};

    struct Inbox {
        listener: Option<tauri::ipc::Channel<ShortcutsAction>>,
        waiting: Vec<ShortcutsAction>,
    }

    static INBOX: Mutex<Inbox> = Mutex::new(Inbox {
        listener: None,
        waiting: Vec::new(),
    });

    pub(super) fn install() {
        anlg_app_intents_macos::install(|id, name| {
            let kind = serde_json::from_value::<ShortcutsActionKind>(name.into());
            let (Ok(kind), Ok(id)) = (kind, u32::try_from(id)) else {
                anlg_app_intents_macos::answer(id, Err("Librelog doesn't know this action."));
                return;
            };
            let action = ShortcutsAction { id, kind };
            let mut inbox = INBOX.lock().unwrap_or_else(|error| error.into_inner());
            match &inbox.listener {
                Some(listener) => {
                    if listener.send(action).is_err() {
                        anlg_app_intents_macos::answer(id.into(), Err("Librelog didn't answer."));
                    }
                }
                None => inbox.waiting.push(action),
            }
        });
    }

    pub(super) fn listen(listener: tauri::ipc::Channel<ShortcutsAction>) {
        let mut inbox = INBOX.lock().unwrap_or_else(|error| error.into_inner());
        for action in inbox.waiting.drain(..) {
            let _ = listener.send(action);
        }
        inbox.listener = Some(listener);
    }
}

/// Offers the actions to macOS; nothing on other systems.
pub fn install() {
    #[cfg(target_os = "macos")]
    inbox::install();
}

/// Sends each action run in the Shortcuts app to `actions`, to be ended with
/// [`answer_shortcuts_action`].
#[tauri::command]
#[specta::specta]
pub async fn listen_for_shortcuts_actions(actions: tauri::ipc::Channel<ShortcutsAction>) {
    #[cfg(target_os = "macos")]
    inbox::listen(actions);
    #[cfg(not(target_os = "macos"))]
    let _ = actions;
}

/// Ends an action with the text it returns, or with `error`, which the Shortcuts app shows.
#[tauri::command]
#[specta::specta]
pub async fn answer_shortcuts_action(id: u32, text: String, error: Option<String>) {
    #[cfg(target_os = "macos")]
    anlg_app_intents_macos::answer(id.into(), error.as_deref().map_or(Ok(&text), Err));
    #[cfg(not(target_os = "macos"))]
    let _ = (id, text, error);
}
