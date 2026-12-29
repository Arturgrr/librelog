//! What a link that opens the app asks for, as the current app reads them.

use url::Url;

const LONGEST: usize = 2048;
const LONGEST_NAME: usize = 64;

/// `librelog://settings/<page>[#<setting>]`.
#[derive(Debug, PartialEq)]
pub struct SettingsLink {
    pub page: String,
    pub setting: Option<String>,
}

pub fn settings(link: &str) -> Option<SettingsLink> {
    if link.len() > LONGEST {
        return None;
    }
    let link = Url::parse(link).ok()?;
    if !link.scheme().starts_with("librelog") || link.host_str() != Some("settings") {
        return None;
    }
    Some(SettingsLink {
        page: name(link.path().trim_matches('/'))?,
        setting: link.fragment().and_then(name),
    })
}

fn name(value: &str) -> Option<String> {
    let value = value.to_ascii_lowercase();
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    (!value.is_empty() && value.len() <= LONGEST_NAME && value.bytes().all(plain)).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_to_a_page_of_the_settings_are_read() {
        let of = |link: &str| settings(link).map(|it| (it.page, it.setting));
        assert_eq!(
            of("librelog-native://settings/Dictation-History/#keep-audio"),
            Some(("dictation-history".into(), Some("keep-audio".into())))
        );
        assert_eq!(
            of("librelog://settings/app#bad%20name"),
            Some(("app".into(), None))
        );
        for refused in [
            "librelog://settings",
            "librelog://settings/a/b",
            "librelog://settings/%2e%2e",
            "librelog://auth/callback?code=1",
            "https://settings/app",
            "settings",
        ] {
            assert_eq!(of(refused), None, "{refused}");
        }
        assert_eq!(
            of(&format!("librelog://settings/a#{}", "a".repeat(LONGEST))),
            None
        );
    }
}
