//! The app or website in front, for a feature that remembers where something was captured and
//! which window it was sent to (Annotate's suggestion of the last agent session). Nothing is told
//! about an app or website the person keeps out of context, nor about a private window.

use std::time::Duration;

use anlg_dictation_core::context::{ContextAccess, ContextExclusions, WindowFacts, decide_context};

use crate::return_to_app::{Front as _, Native, Outcome, ReturnTarget};

/// Between two texts, so the app reads the first before the second replaces the clipboard.
const GAP: Duration = Duration::from_millis(160);

/// What is in front: the place, and the window to come back to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FrontPlace {
    /// `site:<host>` in a browser, `app:<id or name>` elsewhere.
    pub key: String,
    pub app: String,
    pub title: Option<String>,
    pub target: ReturnTarget,
}

/// Whether the window in front may be shown or named: the decision dictation context takes,
/// except that which field has the focus may stay unknown, since a password is never drawn.
pub fn may_show(facts: &WindowFacts, exclusions: Option<&ContextExclusions>) -> bool {
    let mut facts = facts.clone();
    facts.secure_field = facts.secure_field.or(Some(false));
    decide_context(true, &facts, exclusions) == ContextAccess::Allowed
}

/// Whether the window in front is Librelog's own.
pub async fn is_own() -> bool {
    crate::return_to_app::front()
        .await
        .is_some_and(|front| front.pid == std::process::id())
}

/// The app and page in front, for [`may_show`].
/// `None` when the app can't be told.
pub async fn facts() -> Option<WindowFacts> {
    crate::modes::front_facts().await
}

fn key(facts: &WindowFacts, exclusions: Option<&ContextExclusions>) -> Option<String> {
    if !may_show(facts, exclusions) {
        return None;
    }
    if let Some(host) = &facts.browser_host {
        return Some(format!("site:{host}"));
    }
    let app = facts.bundle_id.as_ref().or(facts.app_name.as_ref())?;
    Some(format!("app:{}", app.to_lowercase()))
}

/// The place in front now; `None` for Librelog itself and for whatever may not be read.
pub async fn read(exclusions: Option<ContextExclusions>) -> Option<FrontPlace> {
    let target = crate::return_to_app::front().await?;
    if target.pid == std::process::id() {
        return None;
    }
    let facts = self::facts().await?;
    let key = key(&facts, exclusions.as_ref())?;
    Some(FrontPlace {
        key,
        app: facts.app_name.or(facts.bundle_id)?,
        title: facts.title.filter(|title| !title.trim().is_empty()),
        target,
    })
}

/// Pastes `texts` in order into `place`, only once it is really in front again: unlike a
/// dictation, what was meant for one session never lands in whatever else has the focus.
pub async fn paste(texts: Vec<String>, place: FrontPlace) -> Result<(), String> {
    let gone = || {
        format!(
            "{} is no longer open, or could not be brought back.",
            place.app
        )
    };
    if crate::return_to_app::bring_back(&Native, &place.target).await == Outcome::NotReturned {
        return Err(gone());
    }
    for (index, text) in texts.into_iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(GAP).await;
        }
        let same = Native.current().await.is_some_and(|now| {
            now.pid == place.target.pid
                && (place.target.window.is_none() || now.window == place.target.window)
        });
        // A process id is given again to another app once its own is gone.
        let app = crate::target_app::frontmost().await.map(|app| app.name);
        if !same || app.is_some_and(|app| app != place.app) {
            return Err(gone());
        }
        crate::insertion::insert(text).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_excluded_or_unverified_page_has_no_place() {
        let facts = |host: Option<&str>| WindowFacts {
            bundle_id: Some("com.google.chrome".into()),
            app_name: Some("Google Chrome".into()),
            title: Some("Issue 12".into()),
            secure_field: None,
            private_window: Some(false),
            browser_host: host.map(str::to_owned),
        };
        let exclusions = ContextExclusions {
            apps: Vec::new(),
            websites: vec!["bank.example".into()],
        };
        assert_eq!(
            key(&facts(Some("github.com")), Some(&exclusions)).as_deref(),
            Some("site:github.com")
        );
        assert_eq!(
            key(&facts(Some("my.bank.example")), Some(&exclusions)),
            None
        );
        assert_eq!(key(&facts(None), Some(&exclusions)), None);
        assert_eq!(key(&facts(Some("github.com")), None), None);
    }
}
