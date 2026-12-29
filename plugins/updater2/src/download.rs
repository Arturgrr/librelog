use std::path::Path;

use reqwest::header;

use crate::Error;

/// See `anlg_update_files::download_to_path`. The caller must serialize
/// downloads and cleanup for this destination.
pub async fn download_to_path(
    client: reqwest::ClientBuilder,
    url: &reqwest::Url,
    headers: &header::HeaderMap,
    signature: &str,
    pubkey: &str,
    destination: &Path,
    on_chunk: impl FnMut(u64, Option<u64>),
) -> Result<(), Error> {
    anlg_update_files::download_to_path(
        client,
        url,
        headers,
        signature,
        pubkey,
        destination,
        on_chunk,
    )
    .await?;
    Ok(())
}
