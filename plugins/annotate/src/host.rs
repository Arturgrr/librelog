use std::future::Future;

use anlg_annotate_engine::{AnnotateEvent, Host};
use tauri_specta::Event;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

type App = tauri::AppHandle<tauri::Wry>;

/// Emits what a recording does as the app's events, holds its shortcuts
/// through the shortcut plugin, and draws its windows.
pub(crate) struct AppHost {
    app: App,
    escape: UnboundedSender<bool>,
    pen: UnboundedSender<bool>,
}

impl AppHost {
    pub fn new(app: App) -> Self {
        let (shortcuts, pens) = (app.clone(), app.clone());
        Self {
            app,
            escape: in_order(move |on| {
                let app = shortcuts.clone();
                async move {
                    if let Err(error) = tauri_plugin_shortcut::set_annotate_escape(&app, on).await {
                        tracing::warn!(%error, "annotate escape");
                    }
                }
            }),
            pen: in_order(move |recording| {
                let app = pens.clone();
                async move {
                    if let Err(error) =
                        tauri_plugin_shortcut::set_annotate_pen(&app, recording).await
                    {
                        tracing::warn!(%error, "annotate pen shortcut");
                    }
                }
            }),
        }
    }
}

/// Changes reach the shortcut in the order the session made them.
fn in_order<F>(change: impl Fn(bool) -> F + Send + 'static) -> UnboundedSender<bool>
where
    F: Future<Output = ()> + Send,
{
    let (send, mut changes) = unbounded_channel();
    tauri::async_runtime::spawn(async move {
        while let Some(on) = changes.recv().await {
            change(on).await;
        }
    });
    send
}

impl Host for AppHost {
    fn emit(&self, event: AnnotateEvent) {
        let _ = crate::events::AnnotateEvent::from(event).emit(&self.app);
    }

    fn hold_escape(&self, on: bool) {
        let _ = self.escape.send(on);
    }

    fn hold_pen(&self, recording: bool) {
        let _ = self.pen.send(recording);
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    fn windows(&self) -> std::sync::Arc<dyn anlg_annotate_engine::overlay::Windows> {
        std::sync::Arc::new(crate::windows::AppWindows(self.app.clone()))
    }

    #[cfg(target_os = "linux")]
    fn recorder(
        &self,
        token_file: &std::path::Path,
    ) -> std::io::Result<anlg_annotate_engine::Recorder> {
        let app = self.app.clone();
        anlg_annotate_engine::capture::recorder(token_file, move || {
            tauri_plugin_capture::recorder::area_picker(&app)
        })
    }
}
