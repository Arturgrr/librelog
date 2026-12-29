//! The wake word's listener, with the speech model that the app gives it.

use anlg_dictation_core::WakePhrases;
use futures_util::future::BoxFuture;
use tauri::{Manager, async_runtime::JoinHandle};

use anlg_dictation_engine::wake::listen;
pub use anlg_dictation_engine::wake::{Recognize, WakeUpdate};

use crate::recorder::Recorder;

type Load =
    dyn Fn(String, Vec<String>) -> BoxFuture<'static, Result<Recognize, String>> + Send + Sync;

/// Loads the model named, for speech in the languages given (BCP 47). The app manages one, so
/// this plugin needs no speech engine of its own.
pub struct WakeRecognizer(pub Box<Load>);

/// The listener running, if any. Dropping its task stops it.
#[derive(Default)]
pub struct Wake(std::sync::Mutex<Option<Task>>);

struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Wake {
    fn set(&self, task: Option<Task>) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = task;
    }

    pub fn stop(&self) {
        self.set(None);
    }

    /// Listens until stopped, replacing a listener before it.
    pub fn start<R: tauri::Runtime>(
        &self,
        app: tauri::AppHandle<R>,
        model: String,
        phrases: WakePhrases,
        emit: impl Fn(WakeUpdate) -> bool + Send + Sync + 'static,
    ) {
        let task = tauri::async_runtime::spawn(async move {
            let loading = app
                .try_state::<WakeRecognizer>()
                .map(|load| (load.0)(model, phrases.languages.clone()));
            let loaded = match loading {
                Some(loading) => loading.await,
                None => Err("This build has no local speech engine.".into()),
            };
            let recognize = match loaded {
                Ok(recognize) => recognize,
                Err(message) => {
                    emit(WakeUpdate::Failed { message });
                    return;
                }
            };
            if let Err(message) = listen(&app.state::<Recorder>(), recognize, &phrases, &emit).await
            {
                emit(WakeUpdate::Failed { message });
            }
        });
        self.set(Some(Task(task)));
    }
}
