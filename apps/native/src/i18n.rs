use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        LazyLock, Mutex, PoisonError,
        atomic::{AtomicU8, AtomicUsize, Ordering},
    },
};

use chrono::Locale;
use gpui::SharedString;
use intl_pluralrules::{PluralCategory, PluralRuleType, PluralRules};

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

const SOURCE: &str = "en";

static ACTIVE: AtomicUsize = AtomicUsize::new(usize::MAX);
/// How the names of days and months are written.
static DATES: Mutex<Locale> = Mutex::new(Locale::en_US);
/// What the person chose over what the language does: 1 for no, 2 for yes.
static WHOLE_DAY_CLOCK: AtomicU8 = AtomicU8::new(0);
static SUNDAY_FIRST: AtomicU8 = AtomicU8::new(0);

fn choice(of: Option<bool>) -> u8 {
    of.map_or(0, |yes| if yes { 2 } else { 1 })
}

fn chosen(of: &AtomicU8) -> Option<bool> {
    match of.load(Ordering::Relaxed) {
        0 => None,
        yes => Some(yes == 2),
    }
}

/// Shows times as 14:00 or as 2:00 PM, whatever the language does.
pub fn set_24_hour_clock(on: Option<bool>) {
    WHOLE_DAY_CLOCK.store(choice(on), Ordering::Relaxed);
}

pub fn has_24_hour_clock() -> bool {
    chosen(&WHOLE_DAY_CLOCK)
        .unwrap_or_else(|| !matches!(dates(), Locale::en_US | Locale::en_CA | Locale::en_AU))
}

/// Starts the weeks of the calendars on Sunday or on Monday.
pub fn set_sunday_first(on: Option<bool>) {
    SUNDAY_FIRST.store(choice(on), Ordering::Relaxed);
}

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
    let tag = language
        .split('.')
        .next()
        .unwrap_or(SOURCE)
        .replace('-', "_");
    *DATES.lock().unwrap_or_else(PoisonError::into_inner) =
        [tag, format!("{base}_{}", base.to_uppercase())]
            .iter()
            .find_map(|name| Locale::try_from(name.as_str()).ok())
            .unwrap_or(Locale::en_US);
}

fn dates() -> Locale {
    *DATES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `December 2026`.
pub fn month_name(date: chrono::NaiveDate) -> String {
    date.format_localized("%B %Y", dates()).to_string()
}

/// `Mon`.
pub fn weekday_name(date: chrono::NaiveDate) -> String {
    date.format_localized("%a", dates()).to_string()
}

/// `Monday`.
pub fn whole_weekday_name(date: chrono::NaiveDate) -> String {
    date.format_localized("%A", dates()).to_string()
}

/// A date and a time as they are written there.
pub fn date_text(date: chrono::NaiveDate) -> String {
    date.format_localized("%x", dates()).to_string()
}

pub fn time_text(time: chrono::NaiveTime) -> String {
    let format = if has_24_hour_clock() {
        "%H:%M"
    } else {
        "%-I:%M %p"
    };
    time.format(format).to_string()
}

pub fn starts_on_sunday() -> bool {
    chosen(&SUNDAY_FIRST).unwrap_or_else(usually_on_sunday)
}

/// Whether calendars there start the week on Sunday.
pub fn usually_on_sunday() -> bool {
    let name = format!("{:?}", dates());
    matches!(
        name.rsplit('_').next(),
        Some(
            "US" | "BR"
                | "CA"
                | "MX"
                | "CO"
                | "PE"
                | "JP"
                | "KR"
                | "TW"
                | "HK"
                | "IN"
                | "IL"
                | "ZA"
        )
    )
}

/// The languages that people speak in, by the code that models know them by,
/// named in the language of the interface.
static LANGUAGES: LazyLock<HashMap<String, BTreeMap<String, String>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/languages.json")).expect("the names of languages")
});

pub fn spoken_languages() -> impl Iterator<Item = &'static str> {
    LANGUAGES[SOURCE].keys().map(String::as_str)
}

/// `code` in the words of the interface, or itself when it is not a known one.
pub fn language_name(code: &str) -> SharedString {
    LANGUAGES
        .get(language())
        .and_then(|names| names.get(language_code(code)))
        .map_or(code, String::as_str)
        .to_owned()
        .into()
}

/// `code` in its own words, such as "Português".
pub fn own_language_name(code: &str) -> String {
    let name = LANGUAGES["own"].get(language_code(code));
    let mut letters = name.map_or(code, String::as_str).chars();
    letters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// `pt` for `pt-BR`.
pub fn language_code(tag: &str) -> &str {
    let base = tag.split(['-', '_', '.']).next().unwrap_or(tag);
    if base == "fil" { "tl" } else { base }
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

/// The form of a plural message for `count`, with `#` replaced by it.
pub fn plural(message: SharedString, count: usize) -> SharedString {
    let category = language()
        .parse::<unic_langid::LanguageIdentifier>()
        .ok()
        .and_then(|language| PluralRules::create(language, PluralRuleType::CARDINAL).ok())
        .and_then(|rules| rules.select(count).ok())
        .unwrap_or(if count == 1 {
            PluralCategory::ONE
        } else {
            PluralCategory::OTHER
        });
    let wanted = match category {
        PluralCategory::ZERO => "zero",
        PluralCategory::ONE => "one",
        PluralCategory::TWO => "two",
        PluralCategory::FEW => "few",
        PluralCategory::MANY => "many",
        PluralCategory::OTHER => "other",
    };
    let form = plural_form(&message, &format!("={count}"))
        .or_else(|| plural_form(&message, wanted))
        .or_else(|| plural_form(&message, "other"))
        .unwrap_or(&message);
    form.replace('#', &count.to_string()).into()
}

/// How long ago it was, to go inside a sentence.
pub fn ago(at: chrono::DateTime<chrono::Utc>) -> SharedString {
    let since = chrono::Utc::now() - at;
    let some = |text, name, count: i64| fill(tr(text), name, &count.to_string());
    match since.num_days() {
        0 if since.num_minutes() < 1 => tr("Just now").to_lowercase().into(),
        0 if since.num_hours() < 1 => some("{minutes} min ago", "minutes", since.num_minutes()),
        0 => some("{hours} h ago", "hours", since.num_hours()),
        1 => tr("Yesterday").to_lowercase().into(),
        days @ 2..7 => some("{days} days ago", "days", days),
        7..14 => tr("a week ago"),
        days @ 14..30 => some("{weeks} weeks ago", "weeks", days / 7),
        30..60 => tr("a month ago"),
        days => some("{months} months ago", "months", days / 30),
    }
}

/// The text of `name` in `{count, plural, one {…} other {…}}`.
fn plural_form<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    let forms = message.split_once(" plural,")?.1;
    forms.split('}').find_map(|form| {
        let (form, text) = form.split_once('{')?;
        (form.trim() == name).then_some(text)
    })
}

/// A size, as `1.2 GB`.
pub fn size_text(bytes: u64) -> String {
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1000. && unit < 4 {
        value /= 1000.;
        unit += 1;
    }
    let mut number = if unit < 2 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    if number.ends_with(".0") {
        number.truncate(number.len() - 2);
    }
    if language() != SOURCE && !matches!(language(), "ja" | "ko" | "zh") {
        number = number.replace('.', ",");
    }
    format!("{number} {}", ["byte", "kB", "MB", "GB", "TB"][unit])
}

/// A number with the marks of the language and at most `places` decimals.
pub fn number(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    let (whole, rest) = text.split_once('.').unwrap_or((&text, ""));
    let (group, point) = match language() {
        SOURCE | "ja" | "ko" | "zh" => (',', '.'),
        "fr" | "ru" | "uk" | "pl" | "cs" | "sv" => ('\u{a0}', ','),
        _ => ('.', ','),
    };
    let digits = whole.trim_start_matches('-');
    let mut number = String::from(if digits.len() < whole.len() { "-" } else { "" });
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            number.push(group);
        }
        number.push(digit);
    }
    let rest = rest.trim_end_matches('0');
    if !rest.is_empty() {
        number.push(point);
        number.push_str(rest);
    }
    number
}

/// `January 5, 2026`.
pub fn long_date(date: chrono::NaiveDate) -> String {
    let format = match language() {
        SOURCE => "%B %-d, %Y",
        "pt" | "es" => "%-d de %B de %Y",
        _ => "%-d %B %Y",
    };
    date.format_localized(format, dates()).to_string()
}

/// `Jan 5, 2026`.
pub fn medium_date(date: chrono::NaiveDate) -> String {
    let format = match language() {
        SOURCE => "%b %-d, %Y",
        "pt" | "es" => "%-d de %b de %Y",
        _ => "%-d %b %Y",
    };
    date.format_localized(format, dates()).to_string()
}

/// `Jan`.
pub fn short_month_name(date: chrono::NaiveDate) -> String {
    date.format_localized("%b", dates()).to_string()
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
    fn a_plural_uses_the_form_of_the_count() {
        let message = "{days, plural, one {# day left} other {# days left}}";
        assert_eq!(plural(message.into(), 1), "1 day left");
        assert_eq!(plural(message.into(), 30), "30 days left");
        assert_eq!(plural_form(message, "few"), None);
        let message = "{0, plural, =0 {None left} one {# left} other {# left}}";
        assert_eq!(plural(message.into(), 0), "None left");
        assert_eq!(plural(message.into(), 2), "2 left");
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size_text(0), "0 byte");
        assert_eq!(size_text(1_499), "1 kB");
        assert_eq!(size_text(12_000_000), "12 MB");
        assert_eq!(size_text(1_260_000_000), "1.3 GB");
    }

    #[test]
    fn numbers_have_the_marks_of_the_language() {
        assert_eq!(number(1_234_567., 0), "1,234,567");
        assert_eq!(number(-1_234.56, 1), "-1,234.6");
        assert_eq!(number(12., 1), "12");
        let day = chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        assert_eq!(long_date(day), "January 5, 2026");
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
