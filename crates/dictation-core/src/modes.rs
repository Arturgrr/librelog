//! Which dictation mode the app or website in focus selects: a website a mode lists wins over
//! an app one lists, and with neither the person's own settings (Global) apply. Only the
//! matching lives here; what a mode changes is applied where the dictation is processed.
//!
//! Selection order adapted from Hex at 96d8ed31 (`src/dictation/modes.rs`,
//! `src/dictation/context.rs`), MIT, Copyright (c) 2026 Christopher Langton.

use serde::{Deserialize, Serialize};

use crate::context::normalize_host;

/// What a mode is chosen by.
#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModeRule {
    pub id: String,
    /// App names, bundle ids or executables, matched case-insensitively.
    pub apps: Vec<String>,
    /// Website domains; a subdomain of a listed domain matches too.
    pub websites: Vec<String>,
}

/// Whether any mode needs the page a browser shows to be chosen.
pub fn reads_page(rules: &[ModeRule]) -> bool {
    rules.iter().any(|rule| {
        rule.websites
            .iter()
            .any(|site| normalize_host(site).is_some())
    })
}

/// The mode for the app in focus, named by `app_name` and `app_id`, showing `host` when it is a
/// browser whose page could be read. The most specific website a mode lists wins, then the first
/// mode that lists the app; `None` keeps the Global settings.
pub fn select_mode<'a>(
    rules: &'a [ModeRule],
    app_name: Option<&str>,
    app_id: Option<&str>,
    host: Option<&str>,
) -> Option<&'a str> {
    if let Some(host) = host.and_then(normalize_host) {
        let site = rules
            .iter()
            .filter_map(|rule| {
                rule.websites
                    .iter()
                    .filter_map(|site| normalize_host(site))
                    .filter(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
                    .map(|domain| domain.len())
                    .max()
                    .map(|length| (length, rule))
            })
            // The first of equally specific ones: `max_by_key` would keep the last.
            .fold(
                None::<(usize, &ModeRule)>,
                |best, (length, rule)| match best {
                    Some((best_length, _)) if best_length >= length => best,
                    _ => Some((length, rule)),
                },
            );
        if let Some((_, rule)) = site {
            return Some(&rule.id);
        }
    }
    let names: Vec<String> = [app_name, app_id]
        .into_iter()
        .flatten()
        .map(app_key)
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return None;
    }
    rules
        .iter()
        .find(|rule| {
            rule.apps
                .iter()
                .map(|app| app_key(app))
                .any(|app| !app.is_empty() && names.contains(&app))
        })
        .map(|rule| rule.id.as_str())
}

/// An app's name as listed or reported: Finder may show `Ghostty.app` and Windows `Code.exe`
/// for the app that calls itself `Ghostty` or `Code`.
pub fn app_key(name: &str) -> String {
    let name = name.trim().to_lowercase();
    [".app", ".exe", ".desktop"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(&name)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, apps: &[&str], websites: &[&str]) -> ModeRule {
        ModeRule {
            id: id.into(),
            apps: apps.iter().map(|app| (*app).into()).collect(),
            websites: websites.iter().map(|site| (*site).into()).collect(),
        }
    }

    #[test]
    fn a_website_wins_over_an_app_and_the_most_specific_website_over_its_domain() {
        let rules = [
            rule("chrome", &["Google Chrome"], &[]),
            rule("google", &[], &["google.com"]),
            rule("mail", &[], &["https://mail.google.com/mail/u/0"]),
            rule("code", &["code.EXE", "com.microsoft.VSCode"], &[]),
        ];
        let chrome = Some("Google Chrome");
        let chrome_id = Some("com.google.Chrome");
        assert_eq!(
            select_mode(&rules, chrome, chrome_id, Some("mail.google.com")),
            Some("mail")
        );
        assert_eq!(
            select_mode(
                &rules,
                chrome,
                chrome_id,
                Some("https://www.docs.google.com/d/1")
            ),
            Some("google")
        );
        // A host no mode lists, or no host at all, falls back to the app's mode.
        assert_eq!(
            select_mode(&rules, chrome, chrome_id, Some("example.com")),
            Some("chrome")
        );
        assert_eq!(select_mode(&rules, chrome, chrome_id, None), Some("chrome"));
        // Windows reports the executable, macOS the bundle id; either picks the app's mode.
        assert_eq!(
            select_mode(&rules, Some("Visual Studio Code"), Some("Code.exe"), None),
            Some("code")
        );
        assert_eq!(
            select_mode(&rules, None, Some("COM.MICROSOFT.VSCODE"), None),
            Some("code")
        );
        // An app no mode lists, or one that can't be told, keeps the Global settings.
        assert_eq!(select_mode(&rules, Some("Notes"), None, None), None);
        assert_eq!(select_mode(&rules, None, None, Some("example.com")), None);
    }

    #[test]
    fn equally_specific_modes_choose_the_first_listed() {
        let rules = [
            rule("first", &["Slack"], &["slack.com"]),
            rule("second", &["slack"], &["slack.com"]),
        ];
        assert_eq!(
            select_mode(&rules, Some("Slack"), None, Some("app.slack.com")),
            Some("first")
        );
        assert_eq!(
            select_mode(&rules, Some("slack.app"), None, None),
            Some("first")
        );
        assert!(reads_page(&rules));
        assert!(!reads_page(&[rule("apps", &["Slack"], &["  "])]));
    }
}
