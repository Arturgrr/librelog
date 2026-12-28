//! The app's AI tasks (`ai-task-runtime`) behind commands: the main window attaches as the one
//! that carries out the effects, sends what happened and gets each call's effects back in it, so
//! none is lost or reordered on its way.

use std::sync::Mutex;

use anlg_ai_task_runtime::{AiTaskEffect, AiTaskEvent, Runtime};

#[derive(Default)]
pub(crate) struct AiTasks(Mutex<Runtime>);

impl AiTasks {
    fn with<T>(&self, run: impl FnOnce(&mut Runtime) -> T) -> T {
        run(&mut self.0.lock().unwrap_or_else(|error| error.into_inner()))
    }
}

/// Makes the calling window the one that carries out the AI tasks' effects, and returns the
/// number to dispatch with.
#[tauri::command]
#[specta::specta]
pub(crate) async fn attach_ai_tasks(state: tauri::State<'_, AiTasks>) -> Result<u32, String> {
    Ok(state.with(Runtime::attach))
}

/// Applies `events` in order and returns their effects, to carry out in order; `None` once
/// another window has attached. Send one call at a time: calls may be handled out of order.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dispatch_ai_tasks(
    state: tauri::State<'_, AiTasks>,
    executor: u32,
    events: Vec<AiTaskEvent>,
) -> Result<Option<Vec<AiTaskEffect>>, String> {
    Ok(state.with(|tasks| tasks.dispatch(executor, events)))
}
