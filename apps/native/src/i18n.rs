use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::SharedString;

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

const SOURCE: &str = "en";

static ACTIVE: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Shows the interface in `language`, a tag such as `pt-BR`, or in English when
/// there is no translation for it.
pub fn set_language(language: &str) {
    let base = language
        .split(['-', '_', '.'])
        .next()
        .unwrap_or(SOURCE)
        .to_ascii_lowercase();
    let index = CATALOGS
        .iter()
        .position(|(locale, _)| *locale == base)
        .or_else(|| CATALOGS.iter().position(|(locale, _)| *locale == SOURCE))
        .expect("the source catalog");
    ACTIVE.store(index, Ordering::Relaxed);
}

pub fn language() -> &'static str {
    CATALOGS
        .get(ACTIVE.load(Ordering::Relaxed))
        .map_or(SOURCE, |(locale, _)| locale)
}

/// A message of the interface. The build looks these calls up in the catalogs of
/// the current app, so `message` must be a literal that is there.
pub fn tr(message: &'static str) -> SharedString {
    lookup(message).unwrap_or(message).into()
}

/// A message that means something else in another place, such as "Open".
pub fn tr_in(context: &'static str, message: &'static str) -> SharedString {
    lookup(&format!("{context}\u{4}{message}"))
        .unwrap_or(message)
        .into()
}

pub fn fill(message: SharedString, name: &str, value: &str) -> SharedString {
    message.replace(&format!("{{{name}}}"), value).into()
}

/// A day in the order the language writes it, without the year when `short`.
pub fn day(date: chrono::NaiveDate, short: bool) -> String {
    let format = match (language(), short) {
        (SOURCE, true) => "%m/%d",
        (SOURCE, false) => "%m/%d/%Y",
        ("hu" | "ja" | "ko" | "lt" | "zh", true) => "%m/%d",
        ("hu" | "ja" | "ko" | "lt" | "zh", false) => "%Y/%m/%d",
        (_, true) => "%d/%m",
        (_, false) => "%d/%m/%Y",
    };
    date.format(format).to_string()
}

fn lookup(key: &str) -> Option<&'static str> {
    let (_, messages) = CATALOGS.get(ACTIVE.load(Ordering::Relaxed))?;
    messages
        .binary_search_by(|(candidate, _)| (*candidate).cmp(key))
        .ok()
        .map(|index| messages[index].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_from_the_shared_catalogs() {
        let portuguese = CATALOGS
            .iter()
            .find(|(locale, _)| *locale == "pt")
            .map(|(_, messages)| *messages)
            .unwrap();
        let text = |key: &str| {
            portuguese
                .iter()
                .find(|(candidate, _)| *candidate == key)
                .map(|(_, text)| *text)
        };
        assert_eq!(text("Tasks"), Some("Tarefas"));
        assert_eq!(text("task status\u{4}Done"), Some("Concluídas"));
        assert!(CATALOGS.iter().all(|(_, messages)| messages.is_sorted()));
    }

    #[test]
    fn every_portuguese_message_is_translated() {
        let count = |wanted: &str| {
            CATALOGS
                .iter()
                .find(|(locale, _)| *locale == wanted)
                .map(|(_, messages)| messages.len())
        };
        assert_eq!(count("pt"), count("en"));
    }
}
