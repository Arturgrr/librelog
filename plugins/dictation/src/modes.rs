//! The dictation mode the app or website in focus selects, read as a dictation starts. A
//! browser's page is read only when a mode lists websites, and never from a private window or
//! browser; its address stays here, only the chosen mode's id leaves.

use std::future::Future;
use std::time::Duration;

use anlg_dictation_core::context::{WindowFacts, may_read_page, normalize_host};
use anlg_dictation_core::modes::{ModeRule, reads_page, select_mode};

/// How long reading a browser's page may hold up the start of a dictation.
const PAGE_TIMEOUT: Duration = Duration::from_millis(300);

/// The app in focus and the page it shows.
pub trait FocusSource {
    /// The app and its window, or `None` when they can't be told.
    fn facts(&self) -> impl Future<Output = Option<WindowFacts>> + Send;
    /// The address of the page the focused browser window shows.
    fn page_url(&self) -> impl Future<Output = Option<String>> + Send;
}

pub async fn mode_for(source: &impl FocusSource, rules: &[ModeRule]) -> Option<String> {
    if rules.is_empty() {
        return None;
    }
    let facts = source.facts().await?;
    if crate::target_app::own_id().is_some_and(|own| {
        facts
            .bundle_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(own))
    }) {
        return None;
    }
    let host = if reads_page(rules) && may_read_page(&facts) {
        tokio::time::timeout(PAGE_TIMEOUT, source.page_url())
            .await
            .ok()
            .flatten()
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
            .and_then(|url| normalize_host(&url))
    } else {
        None
    };
    select_mode(
        rules,
        facts.app_name.as_deref(),
        facts.bundle_id.as_deref(),
        host.as_deref(),
    )
    .map(str::to_owned)
}

/// The app and window in front whatever has the focus, with what a browser itself says of its
/// page: whether the window is private and the page's host. What can't be told stays `None`.
pub(crate) async fn front_facts() -> Option<WindowFacts> {
    front_facts_of(&native().await).await
}

pub(crate) async fn front_facts_of(source: &impl FocusSource) -> Option<WindowFacts> {
    let mut facts = source.facts().await?;
    let browser = facts
        .bundle_id
        .as_deref()
        .is_some_and(anlg_dictation_core::context::is_browser);
    if !browser {
        // Only browsers have private windows.
        facts.private_window = facts.private_window.or(Some(false));
    } else if may_read_page(&facts) {
        facts.private_window = Some(false);
        facts.browser_host = tokio::time::timeout(PAGE_TIMEOUT, source.page_url())
            .await
            .ok()
            .flatten()
            .and_then(|url| normalize_host(&url));
    }
    Some(facts)
}

/// The mode the focus selects now.
pub async fn read_mode(rules: Vec<ModeRule>) -> Option<String> {
    mode_for(&native().await, &rules).await
}

#[cfg(target_os = "macos")]
async fn native() -> impl FocusSource {
    Native
}

#[cfg(target_os = "macos")]
struct Native;

#[cfg(target_os = "macos")]
impl FocusSource for Native {
    async fn facts(&self) -> Option<WindowFacts> {
        use crate::insertion::field::FieldSource as _;
        match crate::insertion::mac_field().facts().await {
            Some(facts) => Some(facts),
            None => app_facts(crate::target_app::frontmost().await?, None),
        }
    }

    async fn page_url(&self) -> Option<String> {
        tauri::async_runtime::spawn_blocking(anlg_dictation_ui_macos::browser_url)
            .await
            .ok()
            .flatten()
    }
}

#[cfg(target_os = "linux")]
async fn native() -> impl FocusSource {
    crate::insertion::focused_field().await
}

#[cfg(target_os = "windows")]
async fn native() -> impl FocusSource {
    Native
}

#[cfg(target_os = "windows")]
struct Native;

#[cfg(target_os = "windows")]
impl FocusSource for Native {
    async fn facts(&self) -> Option<WindowFacts> {
        tauri::async_runtime::spawn_blocking(|| {
            let app = crate::target_app::frontmost_now()?;
            app_facts(app, crate::insertion::foreground_title())
        })
        .await
        .ok()
        .flatten()
    }

    async fn page_url(&self) -> Option<String> {
        crate::insertion::foreground_page_url().await
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn native() -> impl FocusSource {
    Nowhere
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
struct Nowhere;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
impl FocusSource for Nowhere {
    fn facts(&self) -> impl Future<Output = Option<WindowFacts>> + Send {
        std::future::ready(None)
    }

    fn page_url(&self) -> impl Future<Output = Option<String>> + Send {
        std::future::ready(None)
    }
}

/// The facts a mode is chosen by when only the app in front is known.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub(crate) fn app_facts(
    app: crate::target_app::TargetApp,
    title: Option<String>,
) -> Option<WindowFacts> {
    Some(WindowFacts {
        bundle_id: app.id.map(|id| id.to_lowercase()),
        app_name: Some(app.name),
        title,
        ..WindowFacts::default()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    struct Fake {
        facts: WindowFacts,
        url: &'static str,
        read: AtomicBool,
    }

    impl FocusSource for Fake {
        async fn facts(&self) -> Option<WindowFacts> {
            Some(self.facts.clone())
        }

        async fn page_url(&self) -> Option<String> {
            self.read.store(true, Ordering::SeqCst);
            Some(self.url.into())
        }
    }

    fn browser(title: &str) -> Fake {
        Fake {
            facts: WindowFacts {
                bundle_id: Some("org.mozilla.firefox".into()),
                app_name: Some("Firefox".into()),
                title: Some(title.into()),
                ..WindowFacts::default()
            },
            url: "https://mail.google.com/mail/u/0/#inbox",
            read: AtomicBool::new(false),
        }
    }

    fn rules(websites: &[&str]) -> Vec<ModeRule> {
        vec![
            ModeRule {
                id: "browser".into(),
                apps: vec!["firefox".into()],
                websites: Vec::new(),
            },
            ModeRule {
                id: "mail".into(),
                apps: Vec::new(),
                websites: websites.iter().map(|site| (*site).into()).collect(),
            },
        ]
    }

    #[tokio::test]
    async fn a_page_is_read_only_for_website_modes_and_never_in_a_private_window() {
        let window = browser("Inbox — Mozilla Firefox");
        assert_eq!(
            mode_for(&window, &rules(&["mail.google.com"]))
                .await
                .as_deref(),
            Some("mail")
        );
        assert!(window.read.load(Ordering::SeqCst));

        let apps_only = browser("Inbox — Mozilla Firefox");
        assert_eq!(
            mode_for(&apps_only, &rules(&[])).await.as_deref(),
            Some("browser")
        );
        assert!(!apps_only.read.load(Ordering::SeqCst));

        let private = browser("Inbox — Mozilla Firefox Private Browsing");
        assert_eq!(
            mode_for(&private, &rules(&["mail.google.com"]))
                .await
                .as_deref(),
            Some("browser")
        );
        assert!(!private.read.load(Ordering::SeqCst));
    }
}
