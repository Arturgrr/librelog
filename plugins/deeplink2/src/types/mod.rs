mod auth_callback;

pub use auth_callback::*;

use serde::{Deserialize, Serialize};
use specta::Type;
use std::str::FromStr;

#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
pub struct DeepLinkEvent(pub DeepLink);

/// Links longer than this are ignored, as Hex ignores them.
const MAX_LINK: usize = 2048;
const MAX_NAME: usize = 64;

/// `librelog://settings/<page>[#<setting>]`. Names are checked when the app
/// opens the page, so an unknown one still opens Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SettingsSearch {
    pub page: String,
    pub setting: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(tag = "to", content = "search")]
pub enum DeepLink {
    #[serde(rename = "/auth/callback")]
    AuthCallback(AuthCallbackSearch),
    #[serde(rename = "/settings")]
    Settings(SettingsSearch),
}

impl DeepLink {
    pub fn path(&self) -> &'static str {
        match self {
            DeepLink::AuthCallback(_) => "/auth/callback",
            DeepLink::Settings(_) => "/settings",
        }
    }
}

/// A page or setting name: lowercase letters, digits and dashes.
fn link_name(value: &str) -> Option<String> {
    let value = value.to_ascii_lowercase();
    (!value.is_empty()
        && value.len() <= MAX_NAME
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'))
    .then_some(value)
}

impl FromStr for DeepLink {
    type Err = crate::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() > MAX_LINK {
            return Err(crate::Error::TooLong(s.len()));
        }
        let parsed = url::Url::parse(s)?;

        let host = parsed.host_str().unwrap_or("");
        let path = parsed.path().trim_start_matches('/');
        let full_path = if path.is_empty() {
            host.to_string()
        } else {
            format!("{}/{}", host, path)
        };

        let query = parsed.query().unwrap_or("");

        if let Some(page) = full_path
            .strip_prefix("settings/")
            .map(|page| page.trim_end_matches('/'))
        {
            let page =
                link_name(page).ok_or_else(|| crate::Error::UnknownPath(full_path.clone()))?;
            let setting = parsed.fragment().and_then(link_name);
            return Ok(DeepLink::Settings(SettingsSearch { page, setting }));
        }

        match full_path.as_str() {
            "auth/callback" => Ok(DeepLink::AuthCallback(serde_qs::from_str(query)?)),
            _ => Err(crate::Error::UnknownPath(full_path)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_authorization_code_callbacks() {
        for (url, code, state) in [
            (
                "local://auth/callback?code=codex-code&state=s1&scope=openid",
                "codex-code",
                "s1",
            ),
            (
                "librelog://auth/callback?code=ac_nf5hq&state=xYc5ZmNlqtWTu3BIbfbVQg",
                "ac_nf5hq",
                "xYc5ZmNlqtWTu3BIbfbVQg",
            ),
        ] {
            let DeepLink::AuthCallback(search) = DeepLink::from_str(url).unwrap() else {
                panic!("expected an auth callback: {url}");
            };

            assert_eq!(search.code.as_deref(), Some(code), "{url}");
            assert_eq!(search.state.as_deref(), Some(state), "{url}");
        }
    }

    #[test]
    fn reads_settings_page_links_and_refuses_odd_names_and_long_links() {
        let settings = |url: &str| match DeepLink::from_str(url) {
            Ok(DeepLink::Settings(search)) => Some((search.page, search.setting)),
            _ => None,
        };
        assert_eq!(
            settings("librelog://settings/dictation"),
            Some(("dictation".into(), None))
        );
        assert_eq!(
            settings("librelog-nightly://settings/Dictation-History/#keep-audio"),
            Some(("dictation-history".into(), Some("keep-audio".into())))
        );
        assert_eq!(
            settings("librelog://settings/app#bad%20name"),
            Some(("app".into(), None))
        );
        for refused in [
            "librelog://settings",
            "librelog://settings/",
            "librelog://settings/a/b",
            "librelog://settings/%2e%2e",
        ] {
            assert_eq!(settings(refused), None, "{refused}");
        }
        let long = format!("librelog://settings/app#{}", "a".repeat(MAX_LINK));
        assert!(matches!(
            DeepLink::from_str(&long),
            Err(crate::Error::TooLong(_))
        ));
    }

    #[test]
    fn rejects_removed_hosted_service_links() {
        for url in [
            "librelog://billing/refresh",
            "librelog://integration/callback?integration_id=x&status=success",
            "librelog://onboarding-demo/complete",
            "librelog://share/open?mode=account&share_id=x",
        ] {
            assert!(DeepLink::from_str(url).is_err(), "{url}");
        }
    }
}
