use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SKEW: Duration = Duration::from_secs(120);

/// What signs in to a subscription, kept in the keychain as the current app
/// writes it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename = "oauth", rename_all = "camelCase")]
pub struct Credential {
    pub refresh: String,
    pub access: String,
    /// In milliseconds.
    pub expires: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as u64)
}

impl Credential {
    /// None for a key.
    pub fn read(text: &str) -> Option<Self> {
        let found: Value = serde_json::from_str(text.trim()).ok()?;
        let found: Self =
            (found["type"] == "oauth").then(|| serde_json::from_value(found).ok())??;
        (!found.refresh.is_empty()).then_some(found)
    }

    pub fn write(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn is_fresh(&self) -> bool {
        !self.access.is_empty() && self.expires > now() + SKEW.as_millis() as u64
    }
}

fn claims(token: &str) -> Option<Value> {
    let body = token.split('.').nth(1)?.trim_end_matches('=');
    serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(body).ok()?).ok()
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str().filter(|text| !text.is_empty());
    text.map(str::to_owned)
}

const CLAIMS: &str = "https://api.openai.com/auth";

/// The account of ChatGPT that a token is of.
pub fn account_of(token: &str) -> Option<String> {
    let claims = claims(token)?;
    text(&claims[CLAIMS]["chatgpt_account_id"])
        .or_else(|| text(&claims["chatgpt_account_id"]))
        .or_else(|| text(&claims["organizations"][0]["id"]))
}

/// Where ChatGPT has to answer from, when that matters.
pub fn residency_of(token: &str) -> Option<String> {
    let claims = claims(token)?;
    text(&claims[CLAIMS]["chatgpt_compute_residency"])
        .or_else(|| text(&claims["chatgpt_compute_residency"]))
        .filter(|place| place != "no_constraint")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_credential_is_the_one_of_the_current_app() {
        let text = r#"{"type":"oauth","refresh":"r","access":"a","expires":9,"accountId":"x"}"#;
        let credential = Credential::read(&format!(" {text}\n")).unwrap();
        assert_eq!(credential.write(), text);
        assert!(!credential.is_fresh());
        for other in [
            "sk-key",
            "{",
            r#"{"type":"api","refresh":"r","access":"a","expires":9}"#,
            r#"{"type":"oauth","refresh":"","access":"a","expires":9}"#,
        ] {
            assert_eq!(Credential::read(other), None, "{other}");
        }
        let soon = |ahead: u64| Credential {
            expires: now() + ahead,
            ..credential.clone()
        };
        assert!(soon(180_000).is_fresh() && !soon(60_000).is_fresh());
    }

    #[test]
    fn a_token_tells_its_account() {
        let token = |claims: Value| {
            let body = BASE64_URL_SAFE_NO_PAD.encode(claims.to_string());
            format!("head.{body}.sign")
        };
        let nested = token(json!({ CLAIMS: {
            "chatgpt_account_id": "one",
            "chatgpt_compute_residency": "eu",
        }}));
        assert_eq!(account_of(&nested).as_deref(), Some("one"));
        assert_eq!(residency_of(&nested).as_deref(), Some("eu"));
        let of = token(json!({ "organizations": [{ "id": "two" }] }));
        assert_eq!(account_of(&of).as_deref(), Some("two"));
        let anywhere = token(json!({ "chatgpt_compute_residency": "no_constraint" }));
        assert_eq!(residency_of(&anywhere), None);
        assert_eq!(account_of("not a token"), None);
    }
}
