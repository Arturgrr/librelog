//! What is in front right now, and whether the screen history may keep it.
//! Both the replay and the screen memory ask here before they keep anything.

use anlg_dictation_core::context::{
    ContextExclusions, DenyReason, WindowFacts, decide_context, is_browser, known_exclusion,
};
use tauri_plugin_dictation::front_place;

/// Why nothing is kept for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// The person paused it.
    Paused,
    /// The screen is locked.
    Locked,
    /// Nothing tells whether the screen is locked.
    LockUnknown,
    /// An excluded app or website, a private window or a password manager.
    Excluded,
    /// The app in front can't be told.
    UnknownApp,
    /// A browser that doesn't tell which of its windows are private.
    UnverifiedBrowser,
}

/// The window in front, looked at once.
pub struct Look {
    /// Librelog itself.
    pub own: bool,
    pub facts: Option<WindowFacts>,
}

pub async fn look() -> Look {
    Look {
        own: front_place::is_own().await,
        facts: front_place::facts().await,
    }
}

/// `Err` while the screen is locked, or where that can't be told.
pub async fn unlocked() -> Result<(), Hold> {
    match crate::lock::locked().await {
        Some(false) => Ok(()),
        Some(true) => Err(Hold::Locked),
        None => Err(Hold::LockUnknown),
    }
}

fn hold(reason: DenyReason) -> Hold {
    match reason {
        DenyReason::UnknownApp => Hold::UnknownApp,
        _ => Hold::Excluded,
    }
}

impl Look {
    /// For the replay, which holds its seconds in memory only: whatever isn't
    /// known to be excluded.
    pub fn for_replay(&self, exclusions: &ContextExclusions) -> Result<(), Hold> {
        if self.own {
            return Ok(());
        }
        let facts = self.facts.as_ref().ok_or(Hold::UnknownApp)?;
        known_exclusion(facts, exclusions).map_or(Ok(()), |reason| Err(hold(reason)))
    }

    /// For the screen memory, which writes to disk: a browser that can't tell
    /// its private windows is left out unless `any_browser`.
    pub fn for_memory(
        &self,
        exclusions: &ContextExclusions,
        any_browser: bool,
    ) -> Result<&WindowFacts, Hold> {
        let facts = self
            .facts
            .as_ref()
            .filter(|_| !self.own)
            .ok_or(Hold::UnknownApp)?;
        if let Some(reason) = known_exclusion(facts, exclusions) {
            return Err(hold(reason));
        }
        let browser = facts.bundle_id.as_deref().is_some_and(is_browser);
        let verified = !browser
            || decide_context(true, &secure_known(facts), Some(exclusions))
                == anlg_dictation_core::context::ContextAccess::Allowed;
        if verified || any_browser {
            Ok(facts)
        } else {
            Err(Hold::UnverifiedBrowser)
        }
    }
}

/// A password shows as dots in a picture, so only a field known to be secure
/// counts, which [`known_exclusion`] checked already.
fn secure_known(facts: &WindowFacts) -> WindowFacts {
    WindowFacts {
        secure_field: facts.secure_field.or(Some(false)),
        ..facts.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(app: &str, host: Option<&str>, private: Option<bool>) -> Look {
        Look {
            own: false,
            facts: Some(WindowFacts {
                bundle_id: Some(app.into()),
                app_name: Some(app.into()),
                title: Some("Plan".into()),
                secure_field: None,
                private_window: private,
                browser_host: host.map(str::to_owned),
            }),
        }
    }

    #[test]
    fn a_browser_that_hides_which_windows_are_private_is_written_only_when_asked() {
        let none = ContextExclusions::default();
        let safari = look("com.apple.safari", None, None);
        assert_eq!(safari.for_replay(&none), Ok(()));
        assert_eq!(
            safari.for_memory(&none, false).err(),
            Some(Hold::UnverifiedBrowser)
        );
        assert!(safari.for_memory(&none, true).is_ok());
        let firefox = look("org.mozilla.firefox", Some("example.com"), Some(false));
        assert!(firefox.for_memory(&none, false).is_ok());
        let private = look("org.mozilla.firefox", None, Some(true));
        assert_eq!(private.for_replay(&none), Err(Hold::Excluded));
        assert!(private.for_memory(&none, true).is_err());
    }

    #[test]
    fn nothing_is_kept_of_an_app_that_cannot_be_told() {
        let none = ContextExclusions::default();
        let blind = Look {
            own: false,
            facts: None,
        };
        assert_eq!(blind.for_replay(&none), Err(Hold::UnknownApp));
        assert!(blind.for_memory(&none, true).is_err());
    }
}
