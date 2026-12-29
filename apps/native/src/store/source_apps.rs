//! The apps a meeting was in, which the summary is told about.

use anlg_db_core::Db;
use serde::{Deserialize, Serialize};

use super::now;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceApp {
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// The ids of the same app on other systems.
const SAME: &[(&str, &[&str])] = &[
    ("zoom", &["us.zoom.xos"]),
    (
        "teams",
        &[
            "com.microsoft.teams",
            "com.microsoft.teams2",
            "ms-teams",
            "msteams",
            "teams-for-linux",
        ],
    ),
    (
        "slack",
        &[
            "com.slack.slack",
            "com.tinyspeck.slackmacgap",
            "slack-desktop",
        ],
    ),
    ("discord", &["com.hnc.discord", "com.discordapp.discord"]),
    (
        "webex",
        &[
            "cisco-systems.spark",
            "com.cisco.webex",
            "com.cisco.webexmeetingsapp",
            "ciscocollabhost",
        ],
    ),
    (
        "chrome",
        &[
            "com.google.chrome",
            "google-chrome",
            "google-chrome-beta",
            "google-chrome-stable",
        ],
    ),
    (
        "edge",
        &[
            "com.microsoft.edgemac",
            "microsoft-edge",
            "microsoft-edge-stable",
            "msedge",
        ],
    ),
    ("firefox", &["org.mozilla.firefox", "firefox-bin"]),
    ("chromium", &["org.chromium.chromium", "chromium-browser"]),
    ("safari", &["com.apple.safari"]),
    ("brave", &["com.brave.browser", "brave-browser"]),
    ("opera", &["com.operasoftware.opera"]),
    ("vivaldi", &["com.vivaldi.vivaldi"]),
    ("aside", &["at.studio.asidebrowser"]),
    ("browseros", &["com.browseros.browseros"]),
    ("comet", &["ai.perplexity.comet"]),
    ("dia", &["company.thebrowser.dia"]),
    ("helium", &["net.imput.helium"]),
    ("hermes", &["com.nousresearch.hermes"]),
    ("zen", &["app.zen-browser.zen"]),
];

fn same_app(id: &str) -> String {
    let id = id
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(id)
        .trim()
        .to_lowercase();
    let id = id.strip_suffix(".exe").unwrap_or(&id).to_owned();
    SAME.iter()
        .find(|(_, others)| others.contains(&&*id))
        .map_or(id, |(name, _)| (*name).to_owned())
}

fn merge(apps: &mut Vec<SourceApp>, more: Vec<SourceApp>) {
    let said = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
    for new in more {
        if new.app.trim().is_empty() {
            continue;
        }
        let new = SourceApp {
            app: new.app,
            name: said(new.name),
            platform: said(new.platform),
        };
        match apps
            .iter_mut()
            .find(|app| same_app(&app.app) == same_app(&new.app))
        {
            Some(known) => {
                known.name = new.name.or(known.name.take());
                known.platform = new.platform.or(known.platform.take());
            }
            None => apps.push(new),
        }
    }
}

pub async fn add_source_apps(db: &Db, note: &str, more: Vec<SourceApp>) -> anyhow::Result<()> {
    let mut writing = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let stored: Option<String> = sqlx::query_scalar(
        "SELECT source_apps_json FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(&mut *writing)
    .await?;
    let Some(stored) = stored else {
        return Ok(());
    };
    let before: Vec<serde_json::Value> = serde_json::from_str(&stored).unwrap_or_default();
    let before: Vec<SourceApp> = before
        .into_iter()
        .filter_map(|app| serde_json::from_value(app).ok())
        .collect();
    let mut apps = before.clone();
    merge(&mut apps, more);
    if apps == before {
        return Ok(());
    }
    sqlx::query("UPDATE sessions SET source_apps_json = ?, updated_at = ? WHERE id = ?")
        .bind(serde_json::to_string(&apps)?)
        .bind(now())
        .bind(note)
        .execute(&mut *writing)
        .await?;
    writing.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: Option<&str>, platform: Option<&str>) -> SourceApp {
        SourceApp {
            app: id.into(),
            name: name.map(str::to_owned),
            platform: platform.map(str::to_owned),
        }
    }

    #[test]
    fn the_same_app_is_listed_once() {
        let mut apps = vec![app("us.zoom.xos", Some("zoom.us"), None)];
        merge(
            &mut apps,
            vec![
                app("zoom", Some(" "), Some("Zoom")),
                app("chrome", Some("Chrome"), None),
                app(" ", None, None),
            ],
        );
        assert_eq!(
            apps,
            [
                app("us.zoom.xos", Some("zoom.us"), Some("Zoom")),
                app("chrome", Some("Chrome"), None)
            ]
        );
    }
}
