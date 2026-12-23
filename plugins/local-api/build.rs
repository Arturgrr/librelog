const COMMANDS: &[&str] = &[
    "list_webhooks",
    "create_webhook",
    "delete_webhook",
    "set_webhook_active",
    "test_webhook",
    "dispatch_event",
    "export_meeting_markdown",
    "meeting_markdown_frontmatter",
    "start_transcription_api",
    "stop_transcription_api",
    "transcription_api_status",
    "transcription_api_token",
    "regenerate_transcription_api_token",
    "set_transcription_api_model",
    "complete_transcription_api_job",
    "complete_dictation_control",
    "set_meeting_status",
    "set_annotation_request",
    "start_browser_meeting_bridge",
    "stop_browser_meeting_bridge",
    "browser_meeting_status",
    "send_browser_meeting_event",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
