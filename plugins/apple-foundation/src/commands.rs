#[tauri::command]
#[specta::specta]
pub async fn foundation_model_availability() -> Result<crate::FoundationModelAvailability, String> {
    anlg_apple_foundation::availability()
}

#[tauri::command]
#[specta::specta]
pub async fn foundation_model_begin(request_id: String) -> Result<(), String> {
    anlg_apple_foundation::begin(request_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn foundation_model_cancel(request_id: String) -> Result<(), String> {
    anlg_apple_foundation::cancel(request_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn foundation_model_generate(
    request: crate::FoundationModelRequest,
) -> Result<crate::FoundationModelResponse, String> {
    anlg_apple_foundation::generate(request).await
}
