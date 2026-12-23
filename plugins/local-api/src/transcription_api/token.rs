use sha2::{Digest, Sha256};

const SECRET_SCOPE: &str = "local-api";
const SECRET_KEY: &str = "transcription-api-token";
/// The MCP server over HTTP has its own, so giving an agent access to notes
/// does not let it dictate or record.
pub(crate) const MCP_SECRET_KEY: &str = "mcp-http-token";
const TOKEN_PREFIX: &str = "llt_";

/// A new bearer token: two random UUIDs, 244 random bits, as hex.
pub(crate) fn generate() -> String {
    format!(
        "{TOKEN_PREFIX}{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Compares the digests, so how long the comparison takes says nothing about
/// how much of the token a caller guessed.
pub(crate) fn matches(expected: &str, given: &str) -> bool {
    let expected = Sha256::digest(expected.as_bytes());
    let given = Sha256::digest(given.as_bytes());
    expected
        .iter()
        .zip(given.iter())
        .fold(0u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

/// The saved token, or a new one saved now. It lives in the system's secure
/// store, as the app's other secrets do.
pub(crate) async fn load_or_create<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<String, String> {
    load_or_create_for(app, SECRET_KEY).await
}

pub(crate) async fn load_or_create_for<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    key: &str,
) -> Result<String, String> {
    let saved =
        tauri_plugin_store2::read_secret(app.clone(), SECRET_SCOPE.to_string(), key.to_string())
            .await?;
    match saved {
        Some(token) if token.starts_with(TOKEN_PREFIX) => Ok(token),
        _ => regenerate_for(app, key).await,
    }
}

pub(crate) async fn regenerate<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<String, String> {
    regenerate_for(app, SECRET_KEY).await
}

pub(crate) async fn regenerate_for<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    key: &str,
) -> Result<String, String> {
    let token = generate();
    tauri_plugin_store2::write_secret(
        app.clone(),
        SECRET_SCOPE.to_string(),
        key.to_string(),
        token.clone(),
    )
    .await?;
    Ok(token)
}
