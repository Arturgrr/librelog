use anlg_local_llm::{LlmModel, ServerState};
use anlg_model_downloader::DownloadStatus;

#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct LlmDownloadProgress {
    pub model: LlmModel,
    pub status: DownloadStatus,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct LlmServerStateChanged {
    pub state: ServerState,
}
