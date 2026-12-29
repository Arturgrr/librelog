mod ai_tasks;
mod automations;
mod browser_meeting;
mod commands;
mod mcp_server;
mod token;
mod transcription_api;

use anlg_local_api::{
    mcp_server::McpServer,
    transcription_api::{
        TranscriptionApi,
        bridge::{Bridge, BridgeEvent},
    },
};
use tauri::Manager;
use tauri_specta::Event;

pub use anlg_local_api::mcp_server::McpServerStatus;
pub use anlg_local_api::transcription_api::{
    API_VERSION as TRANSCRIPTION_API_VERSION, AnnotationRequest, AnnotationRequestState,
    AppControlAction, AppControlOutcome, AppControlRequest, DictationControlAbandoned,
    DictationControlAction, DictationControlOutcome, DictationControlRequest,
    DictationControlState, TranscriptionApiConfig, TranscriptionApiJob,
    TranscriptionApiJobCancelled, TranscriptionApiJobOutcome, TranscriptionApiModel,
    TranscriptionApiProcessing, TranscriptionApiSettingsChanged, TranscriptionApiStatus,
    TranscriptionApiWord,
};
pub use anlg_local_api::webhooks::{EVENT_MEETING_COMPLETED, EVENT_NOTE_ENHANCED, KNOWN_EVENTS};
pub use anlg_local_api::{CreatedWebhook, WebhookDelivery, WebhookInfo};
pub use anlg_meeting_files::{MarkdownExportFile, MarkdownExportOptions};
pub use automations::AutomationsWaiting;
pub use browser_meeting::{
    BrowserMeetingCue, BrowserMeetingEvent, BrowserMeetingMessage, BrowserMeetingPerson,
    BrowserMeetingReceived, BrowserMeetingStatus,
};
pub use mcp_server::LibrelogCli;

const PLUGIN_NAME: &str = "local-api";

fn make_specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .plugin_name(PLUGIN_NAME)
        .events(tauri_specta::collect_events![
            TranscriptionApiJob,
            TranscriptionApiJobCancelled,
            DictationControlRequest,
            DictationControlAbandoned,
            AppControlRequest,
            TranscriptionApiSettingsChanged,
            AnnotationRequest,
            BrowserMeetingReceived,
            AutomationsWaiting,
        ])
        .commands(tauri_specta::collect_commands![
            commands::list_webhooks::<tauri::Wry>,
            commands::create_webhook::<tauri::Wry>,
            commands::delete_webhook::<tauri::Wry>,
            commands::set_webhook_active::<tauri::Wry>,
            commands::test_webhook::<tauri::Wry>,
            commands::dispatch_event::<tauri::Wry>,
            commands::export_meeting_markdown::<tauri::Wry>,
            commands::meeting_markdown_frontmatter::<tauri::Wry>,
            mcp_server::start_mcp_server::<tauri::Wry>,
            mcp_server::stop_mcp_server,
            mcp_server::mcp_server_status,
            mcp_server::mcp_server_token::<tauri::Wry>,
            mcp_server::regenerate_mcp_server_token::<tauri::Wry>,
            mcp_server::write_mcp_bundle::<tauri::Wry>,
            transcription_api::start_transcription_api::<tauri::Wry>,
            transcription_api::stop_transcription_api,
            transcription_api::transcription_api_status,
            transcription_api::transcription_api_token::<tauri::Wry>,
            transcription_api::regenerate_transcription_api_token::<tauri::Wry>,
            transcription_api::set_transcription_api_model,
            transcription_api::complete_transcription_api_job,
            transcription_api::complete_dictation_control,
            transcription_api::complete_app_control,
            transcription_api::set_meeting_status,
            transcription_api::set_annotation_request,
            browser_meeting::commands::start_browser_meeting_bridge::<tauri::Wry>,
            browser_meeting::commands::stop_browser_meeting_bridge,
            browser_meeting::commands::browser_meeting_status,
            browser_meeting::commands::send_browser_meeting_event,
            automations::trigger_automations::<tauri::Wry>,
            automations::attach_automations::<tauri::Wry>,
            automations::dispatch_automations,
            ai_tasks::attach_ai_tasks,
            ai_tasks::dispatch_ai_tasks,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            app.manage(ai_tasks::AiTasks::default());
            app.manage(automations::Automations::default());
            app.manage(McpServer::default());
            automations::follow_mirror(app.app_handle().clone());
            let handle = app.app_handle().clone();
            app.manage(browser_meeting::BrowserMeeting::new(move |received| {
                if let Err(error) = received.emit(&handle) {
                    tracing::warn!(%error, "browser_meeting_event_failed");
                }
            }));
            let handle = app.app_handle().clone();
            let recordings = handle.clone();
            app.manage(TranscriptionApi::new(
                Bridge::new(move |event| {
                    let emitted = match event {
                        BridgeEvent::Job(job) => job.emit(&handle),
                        BridgeEvent::Cancelled(cancelled) => cancelled.emit(&handle),
                        BridgeEvent::Control(request) => request.emit(&handle),
                        BridgeEvent::ControlAbandoned(abandoned) => abandoned.emit(&handle),
                        BridgeEvent::App(request) => request.emit(&handle),
                        BridgeEvent::SettingsChanged(changed) => changed.emit(&handle),
                        BridgeEvent::Annotation(request) => request.emit(&handle),
                        BridgeEvent::DataChanged(tables) => {
                            if let Some(db) = handle.try_state::<tauri_plugin_db::ManagedState>() {
                                db.notify_external_change(&tables);
                            }
                            Ok(())
                        }
                    };
                    if let Err(error) = emitted {
                        tracing::warn!(%error, "transcription_api_event_failed");
                    }
                })
                .with_clips(move |meeting_id, ranges| {
                    transcription_api::cut_clips(recordings.clone(), meeting_id, ranges)
                }),
            ));
            Ok(())
        })
        .on_event(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(api) = app.try_state::<TranscriptionApi>() {
                    api.stop_blocking();
                }
                if let Some(bridge) = app.try_state::<browser_meeting::BrowserMeeting>() {
                    bridge.stop_listening();
                }
            }
            if let tauri::RunEvent::Exit = event
                && let Some(server) = app.try_state::<McpServer>()
            {
                server.stop_blocking();
            }
        })
        .build()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "./js/bindings.gen.ts";

        make_specta_builder()
            .export(
                specta_typescript::Typescript::default()
                    .formatter(specta_typescript::formatter::prettier)
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                OUTPUT_FILE,
            )
            .unwrap();

        let content = std::fs::read_to_string(OUTPUT_FILE).unwrap();
        std::fs::write(OUTPUT_FILE, format!("// @ts-nocheck\n{content}")).unwrap();
    }
}
