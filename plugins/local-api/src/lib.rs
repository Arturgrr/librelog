mod ai_tasks;
mod automations;
mod browser_meeting;
mod commands;
mod dispatch;
mod mcp_server;
mod transcription_api;
mod types;

use tauri::Manager;
use tauri_specta::Event;

pub use automations::AutomationsWaiting;
pub use browser_meeting::{
    BrowserMeetingCue, BrowserMeetingEvent, BrowserMeetingMessage, BrowserMeetingPerson,
    BrowserMeetingReceived, BrowserMeetingStatus,
};
pub use dispatch::{EVENT_MEETING_COMPLETED, EVENT_NOTE_ENHANCED, KNOWN_EVENTS};
pub use mcp_server::{LibrelogCli, McpServerStatus};
pub use transcription_api::{
    API_VERSION as TRANSCRIPTION_API_VERSION, AnnotationRequest, AnnotationRequestState,
    AppControlAction, AppControlOutcome, AppControlRequest, DictationControlAbandoned,
    DictationControlAction, DictationControlOutcome, DictationControlRequest,
    DictationControlState, TranscriptionApiConfig, TranscriptionApiJob,
    TranscriptionApiJobCancelled, TranscriptionApiJobOutcome, TranscriptionApiModel,
    TranscriptionApiProcessing, TranscriptionApiSettingsChanged, TranscriptionApiStatus,
    TranscriptionApiWord,
};
pub use types::*;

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
            transcription_api::commands::start_transcription_api::<tauri::Wry>,
            transcription_api::commands::stop_transcription_api,
            transcription_api::commands::transcription_api_status,
            transcription_api::commands::transcription_api_token::<tauri::Wry>,
            transcription_api::commands::regenerate_transcription_api_token::<tauri::Wry>,
            transcription_api::commands::set_transcription_api_model,
            transcription_api::commands::complete_transcription_api_job,
            transcription_api::commands::complete_dictation_control,
            transcription_api::commands::complete_app_control,
            transcription_api::commands::set_meeting_status,
            transcription_api::commands::set_annotation_request,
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
            app.manage(mcp_server::McpServer::default());
            automations::follow_mirror(app.app_handle().clone());
            let handle = app.app_handle().clone();
            app.manage(browser_meeting::BrowserMeeting::new(move |received| {
                if let Err(error) = received.emit(&handle) {
                    tracing::warn!(%error, "browser_meeting_event_failed");
                }
            }));
            let handle = app.app_handle().clone();
            let recordings = handle.clone();
            app.manage(transcription_api::TranscriptionApi::new(
                transcription_api::bridge::Bridge::new(move |event| {
                    let emitted = match event {
                        transcription_api::bridge::BridgeEvent::Job(job) => job.emit(&handle),
                        transcription_api::bridge::BridgeEvent::Cancelled(cancelled) => {
                            cancelled.emit(&handle)
                        }
                        transcription_api::bridge::BridgeEvent::Control(request) => {
                            request.emit(&handle)
                        }
                        transcription_api::bridge::BridgeEvent::ControlAbandoned(abandoned) => {
                            abandoned.emit(&handle)
                        }
                        transcription_api::bridge::BridgeEvent::App(request) => {
                            request.emit(&handle)
                        }
                        transcription_api::bridge::BridgeEvent::SettingsChanged(changed) => {
                            changed.emit(&handle)
                        }
                        transcription_api::bridge::BridgeEvent::Annotation(request) => {
                            request.emit(&handle)
                        }
                        transcription_api::bridge::BridgeEvent::DataChanged(tables) => {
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
                    transcription_api::clips::cut(recordings.clone(), meeting_id, ranges)
                }),
            ));
            Ok(())
        })
        .on_event(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(api) = app.try_state::<transcription_api::TranscriptionApi>() {
                    api.stop_blocking();
                }
                if let Some(bridge) = app.try_state::<browser_meeting::BrowserMeeting>() {
                    bridge.stop_listening();
                }
            }
            if let tauri::RunEvent::Exit = event
                && let Some(server) = app.try_state::<mcp_server::McpServer>()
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

    async fn seeded_pool() -> sqlx::SqlitePool {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at, series_id) \
             VALUES ('meeting-1', 'Planning', '2026-07-13', 'series-1')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO session_documents (id, session_id, kind, body_format, body, title) \
             VALUES ('note-1', 'meeting-1', 'note', 'markdown', 'Launch decision', 'Notes')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, session_id, started_at_ms, words_json) \
             VALUES ('transcript-1', 'meeting-1', 0, '[{\"text\":\"hello\"},{\"text\":\"world\"}]')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().clone()
    }

    #[tokio::test]
    async fn a_sensitive_meeting_is_skipped_by_the_export_automation_and_webhooks() {
        let pool = seeded_pool().await;
        sqlx::query("UPDATE sessions SET sensitive = 1 WHERE id = 'meeting-1'")
            .execute(&pool)
            .await
            .unwrap();
        let directory = std::env::temp_dir().join(format!("anlg-md-auto-{}", uuid::Uuid::new_v4()));
        for (id, value) in [
            (
                "automation_markdown_export_enabled",
                serde_json::json!(true),
            ),
            (
                "automation_markdown_export_directory",
                serde_json::json!(directory.to_string_lossy()),
            ),
        ] {
            sqlx::query("INSERT INTO app_settings (id, value_json) VALUES (?, ?)")
                .bind(id)
                .bind(value.to_string())
                .execute(&pool)
                .await
                .unwrap();
        }
        anlg_db_app::insert_webhook_endpoint(
            &pool,
            "webhook-1",
            "https://example.com",
            "whsec_test",
            "[\"note.enhanced\"]",
        )
        .await
        .unwrap();

        anlg_meeting_files::run_markdown_export_automation(&pool, "meeting-1").await;
        let targeted = dispatch::dispatch_event(&pool, dispatch::EVENT_NOTE_ENHANCED, "meeting-1")
            .await
            .unwrap();

        assert_eq!(targeted, 0);
        assert!(!directory.exists());
        let last_run: Option<String> = sqlx::query_scalar(
            "SELECT value_json FROM app_settings \
             WHERE id = 'automation_markdown_export_last_run'",
        )
        .fetch_optional(&pool)
        .await
        .unwrap();
        assert_eq!(last_run, None);
    }
}
