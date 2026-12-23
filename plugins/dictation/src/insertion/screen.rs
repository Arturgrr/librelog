//! The text of the window in front, read from its picture on this device: for apps that give
//! accessibility nothing, such as remote desktops, games and canvas editors. The picture and its
//! text are dropped once read.

use std::time::Duration;

use anlg_dictation_core::context::{ContextAccess, ContextExclusions, WindowFacts, decide_context};
use anlg_screen_ocr::{Options, window};

use super::field::{MAX_WINDOW_TEXT_CHARS, Screen};

/// Words are spoken meanwhile, so this delays only a very short dictation.
const TIMEOUT: Duration = Duration::from_secs(3);

pub struct Front;

impl Screen for Front {
    async fn text(
        &self,
        secure_field: Option<bool>,
        exclusions: Option<&ContextExclusions>,
        languages: &[String],
    ) -> Option<(WindowFacts, String)> {
        // Windows reads no field for context, but knows whether it holds a password.
        #[cfg(target_os = "windows")]
        let secure_field = {
            use super::field::FieldSource as _;
            let focused = super::windows::FocusedField::new(exclusions.cloned());
            focused
                .facts()
                .await
                .map_or(secure_field, |facts| facts.secure_field)
        };
        // Found before its facts, and pictured by its id: a window that comes to the front
        // meanwhile is never the one read.
        let front = blocking(|| {
            (window::allowed() && anlg_screen_ocr::available().is_ok())
                .then(window::front)
                .flatten()
        })
        .await??;
        let facts = crate::modes::front_facts().await?;
        if !same_window(&front, &facts) || !allowed(&facts, secure_field, exclusions) {
            return None;
        }
        let options = Options {
            languages: languages.to_vec(),
            timeout: Some(TIMEOUT),
        };
        let text = blocking(move || {
            let picture = window::picture(&front).ok()?;
            match anlg_screen_ocr::recognize(&picture, &options) {
                Ok(read) => Some(read.text()),
                Err(error) => {
                    tracing::warn!(%error, "reading the window's picture");
                    None
                }
            }
        })
        .await??;
        let kept: String = text.chars().take(MAX_WINDOW_TEXT_CHARS).collect();
        (!kept.trim().is_empty()).then_some((facts, kept))
    }
}

/// The same rules as for accessibility, but for a field nothing says is secure: a password shows
/// as dots in a picture, so only a field known to be secure denies it.
fn allowed(
    facts: &WindowFacts,
    secure_field: Option<bool>,
    exclusions: Option<&ContextExclusions>,
) -> bool {
    let facts = WindowFacts {
        secure_field: Some(facts.secure_field == Some(true) || secure_field == Some(true)),
        ..facts.clone()
    };
    decide_context(true, &facts, exclusions) == ContextAccess::Allowed
}

/// Titles that differ are of two windows; one without a title says nothing.
fn same_window(front: &window::Window, facts: &WindowFacts) -> bool {
    let told = facts.title.as_deref().map(str::trim).unwrap_or_default();
    let seen = front.title.trim();
    told.is_empty() || seen.is_empty() || told == seen
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tauri::async_runtime::spawn_blocking(work).await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_denied_where_context_is() {
        let facts = WindowFacts {
            bundle_id: Some("citrix.exe".into()),
            app_name: Some("Citrix".into()),
            private_window: Some(false),
            ..WindowFacts::default()
        };
        let none = ContextExclusions::default();
        assert!(allowed(&facts, None, Some(&none)));
        assert!(!allowed(&facts, Some(true), Some(&none)));
        assert!(!allowed(&facts, None, None));
        let citrix = ContextExclusions {
            apps: vec!["Citrix".into()],
            websites: Vec::new(),
        };
        assert!(!allowed(&facts, None, Some(&citrix)));
        let private = WindowFacts {
            bundle_id: Some("com.google.chrome".into()),
            private_window: None,
            ..facts
        };
        assert!(!allowed(&private, None, Some(&none)));
    }
}
