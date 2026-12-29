use sha2::{Digest, Sha256};

/// Where the tokens are in the secure store of the system.
pub const SECRET_SCOPE: &str = "local-api";
pub const SECRET_KEY: &str = "transcription-api-token";
/// The MCP server over HTTP has its own, so giving an agent access to notes
/// does not let it dictate or record.
pub const MCP_SECRET_KEY: &str = "mcp-http-token";
const TOKEN_PREFIX: &str = "llt_";

/// A new bearer token: two random UUIDs, 244 random bits, as hex.
pub fn generate() -> String {
    format!(
        "{TOKEN_PREFIX}{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Whether what was saved is a token made here.
pub fn is_token(saved: &str) -> bool {
    saved.starts_with(TOKEN_PREFIX)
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
