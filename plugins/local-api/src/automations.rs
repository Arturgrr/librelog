//! The app's automations (`automation-runtime`) behind commands: any window tells what happened
//! to a note, a timer here says when to look at the schedule, and the main window attaches as
//! the one that carries out the effects. It fetches them itself, so an effect it was not told
//! of waits for its next call.

use std::{sync::Mutex, time::Duration};

use anlg_automation_runtime::{
    AutomationEffect, AutomationEvent, AutomationTrigger, Runtime as Automation,
};
use chrono::Local;
use tauri::Manager;
use tauri_specta::Event;

/// The model and settings load just after the window opens.
const FIRST_CHECK: Duration = Duration::from_secs(15);
const CHECK_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Automations(Mutex<Automation>);

impl Automations {
    fn with<T>(&self, run: impl FnOnce(&mut Automation) -> T) -> T {
        run(&mut self.0.lock().unwrap_or_else(|error| error.into_inner()))
    }
}

/// Effects wait for the window that carries them out.
#[derive(Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct AutomationsWaiting;

fn tell<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: AutomationEvent) {
    let waiting = app
        .state::<Automations>()
        .with(|automation| automation.tell(&Local::now(), event));
    if waiting {
        let _ = AutomationsWaiting.emit(app);
    }
}

/// Runs the automations that `trigger` sets off for a note, after those already asked for.
#[tauri::command]
#[specta::specta]
pub(crate) async fn trigger_automations<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    trigger: AutomationTrigger,
    session: String,
) -> Result<(), String> {
    tell(&app, AutomationEvent::Triggered { trigger, session });
    Ok(())
}

/// Makes the calling window the one that carries out the automations' effects, and returns the
/// number to dispatch with.
#[tauri::command]
#[specta::specta]
pub(crate) async fn attach_automations<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<u32, String> {
    let executor = app.state::<Automations>().with(Automation::attach);
    tauri::async_runtime::spawn(async move {
        let first = tokio::time::Instant::now() + FIRST_CHECK;
        let mut timer = tokio::time::interval_at(first, CHECK_INTERVAL);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            timer.tick().await;
            let current = app
                .state::<Automations>()
                .with(|automation| automation.executor());
            if current != executor {
                return;
            }
            tell(&app, AutomationEvent::Tick);
        }
    });
    Ok(executor)
}

/// Applies `events` in order and hands over every effect that waits; `None` once another window
/// has attached.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dispatch_automations(
    state: tauri::State<'_, Automations>,
    executor: u32,
    events: Vec<AutomationEvent>,
) -> Result<Option<Vec<AutomationEffect>>, String> {
    Ok(state.with(|automation| automation.dispatch(executor, &Local::now(), events)))
}

/// Keeps the folder with the meetings' Markdown files, once the database is ready.
pub(crate) fn follow_mirror<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        let runtime = loop {
            if let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() {
                break runtime.inner().clone();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        if let Err(error) = runtime.wait_until_ready().await {
            tracing::error!(%error, "markdown mirror waiting for the database failed");
            return;
        }
        let changes = runtime.subscribe_changes();
        anlg_meeting_files::follow(runtime.pool().clone(), changes).await;
    });
}
