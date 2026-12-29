use std::collections::HashMap;

use reqwest::StatusCode;
use serde::Deserialize;

use crate::Error;

/// A version that is out, and its file for one kind of install.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub signature: String,
}

#[derive(Deserialize)]
struct Feed {
    version: String,
    platforms: HashMap<String, Platform>,
}

#[derive(Deserialize)]
struct Platform {
    url: String,
    signature: String,
}

fn parse(text: &str, platform: &str) -> Result<Option<Release>, Error> {
    let mut feed: Feed = serde_json::from_str(text)?;
    Ok(feed.platforms.remove(platform).map(|file| Release {
        version: feed.version,
        url: file.url,
        signature: file.signature,
    }))
}

/// What a feed in the format of Tauri's updater says is out. `None` where there
/// is no feed, or nothing for the platform in it.
pub async fn latest(
    client: &reqwest::Client,
    feed: &str,
    platform: &str,
) -> Result<Option<Release>, Error> {
    let response = client.get(feed).send().await?;
    match response.status() {
        StatusCode::NOT_FOUND => Ok(None),
        status if status.is_success() => parse(&response.text().await?, platform),
        status => Err(Error::DownloadStatus(status.as_u16())),
    }
}

/// The release feed of `version`: the configured feed of the latest GitHub
/// release, pointed at that version's own release, whose feed lists its signed
/// updates.
pub fn of_version(latest: &str, version: &str) -> Option<String> {
    semver::Version::parse(version).ok()?;
    let (repo, file) = latest.split_once("/releases/latest/download/")?;
    Some(format!(
        "{repo}/releases/download/desktop_v{version}/{file}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_says_the_file_of_a_platform() {
        let text = r#"{"version":"1.2.0","notes":"","pub_date":"","platforms":{
            "linux-x86_64":{"url":"https://x/a","signature":"s"}}}"#;
        let release = Release {
            version: "1.2.0".into(),
            url: "https://x/a".into(),
            signature: "s".into(),
        };
        assert_eq!(parse(text, "linux-x86_64").unwrap(), Some(release));
        assert_eq!(parse(text, "darwin-aarch64").unwrap(), None);
        assert!(parse("<html>", "linux-x86_64").is_err());
    }

    #[test]
    fn going_back_reads_the_previous_release_feed_and_only_for_a_semver() {
        let latest = "https://github.com/Arturgrr/librelog/releases/latest/download/latest.json";
        assert_eq!(
            of_version(latest, "0.16.0-beta.1").as_deref(),
            Some(
                "https://github.com/Arturgrr/librelog/releases/download/desktop_v0.16.0-beta.1/latest.json"
            )
        );
        assert_eq!(of_version(latest, "../x"), None);
        assert_eq!(of_version("https://example.com/feed.json", "0.16.0"), None);
    }
}
