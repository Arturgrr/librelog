//! The files of the Dictionary: CSV in the columns that the custom dictionary of
//! Microsoft Teams has (only the first two are read), and the word lists of
//! Dragon. Adapted from Hex and OpenWhispr, as in the current app.

use std::sync::LazyLock;

use regex::Regex;

use super::{
    LONGEST_PHRASE, LONGEST_TERM, LONGEST_TEXT, MOST_REPLACEMENTS, MOST_SPELLINGS, MOST_TERMS,
    Replacement, Term, same, tidy,
};

pub const LARGEST_FILE: u64 = 4 * 1024 * 1024;
const TERMS_HEADER: &str =
    "Term (required),Sounds like,Long form of the term (for acronyms),Definition and context";
const REPLACEMENTS_HEADER: &str = "When I say,Write";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    TooLarge,
    NotText,
    UnclosedQuote,
}

/// What a file changes in a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    /// What did not fit.
    pub skipped: usize,
}

pub type NewTerm = (String, Vec<String>);

/// Text in one byte for each letter has no NUL, so a file with them is UTF-16.
/// What is ASCII has it second in little-endian.
fn utf16(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return (encoding != encoding_rs::UTF_8).then_some(encoding);
    }
    let mut nuls = [0; 2];
    for (at, byte) in bytes.iter().take(4096).enumerate() {
        nuls[at % 2] += usize::from(*byte == 0);
    }
    match nuls {
        [0, 0] => None,
        [first, second] if second >= first => Some(encoding_rs::UTF_16LE),
        _ => Some(encoding_rs::UTF_16BE),
    }
}

/// UTF-8, the UTF-16 of Dragon and Excel, or Windows-1252, as old lists are.
pub fn read(bytes: &[u8]) -> Result<String, Refusal> {
    let text = match (utf16(bytes), std::str::from_utf8(bytes)) {
        (Some(wide), _) => {
            let (text, _, wrong) = wide.decode(bytes);
            if wrong {
                return Err(Refusal::NotText);
            }
            text.into_owned()
        }
        (None, Ok(text)) => text.to_owned(),
        (None, Err(_)) => {
            let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
            text.into_owned()
        }
    };
    let text = text.trim_start_matches('\u{feff}');
    let odd = |letter: char| letter.is_control() && !('\t'..='\r').contains(&letter);
    if text.contains(odd) {
        return Err(Refusal::NotText);
    }
    Ok(text.to_owned())
}

/// The records of RFC 4180: a quote only opens a field where it starts, and what
/// follows a closing quote is kept.
fn records(text: &str) -> Result<Vec<Vec<String>>, Refusal> {
    let (mut records, mut record, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted => {
                if letters.next_if_eq(&'"').is_some() {
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            _ if quoted => field.push(letter),
            '"' if field.is_empty() => quoted = true,
            ',' => record.push(std::mem::take(&mut field)),
            '\r' | '\n' => {
                if letter == '\r' {
                    letters.next_if_eq(&'\n');
                }
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            _ => field.push(letter),
        }
    }
    if quoted {
        return Err(Refusal::UnclosedQuote);
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

/// The rows that name something, without a header that starts with one of
/// `headers`.
fn rows(text: &str, headers: [&str; 2]) -> Result<Vec<Vec<String>>, Refusal> {
    let mut rows = records(text)?;
    rows.retain(|row| row.iter().any(|field| !field.trim().is_empty()));
    let first = rows.first().map(|row| row[0].trim().to_lowercase());
    if first.is_some_and(|first| headers.contains(&&*first)) {
        rows.remove(0);
    }
    rows.retain(|row| !row[0].trim().is_empty());
    Ok(rows)
}

pub fn terms(text: &str) -> Result<Vec<NewTerm>, Refusal> {
    if let Some(words) = dragon(text) {
        return Ok(words);
    }
    let rows = rows(text, ["term", "term (required)"])?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let misheard = row.get(1).map_or("", |field| field);
            let misheard = misheard.split(',').map(tidy);
            (
                row[0].trim().to_owned(),
                misheard.filter(|it| !it.is_empty()).collect(),
            )
        })
        .collect())
}

/// From a CSV file, or from a list with one in each line, such as
/// "phrase -> text", whose text keeps its commas. A file with the header that is
/// written here is only read as CSV.
pub fn replacements(text: &str) -> Result<Vec<Replacement>, Refusal> {
    static HEADED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)^\s*"?(when i say|from)"?\s*,"#).expect("it is right"));
    static BETWEEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\t|\s*(?:->|=>|→)\s*|\s+=\s+").expect("it is right"));
    let headed = HEADED.is_match(text);
    let rows = rows(text, ["when i say", "from"])?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let (from, to) = match BETWEEN.find(&row[0]).filter(|_| !headed) {
                Some(between) => {
                    let line = row.join(",");
                    let to = line[between.end()..].to_owned();
                    (line[..between.start()].to_owned(), to)
                }
                None => (row[0].clone(), row.get(1).cloned().unwrap_or_default()),
            };
            Replacement {
                from: from.trim().to_owned(),
                to: to.trim().to_owned(),
            }
        })
        .collect())
}

/// The words of a list of Dragon, or None when it isn't one: "written\\spoken"
/// in each line, or in the names of an XML file.
fn dragon(text: &str) -> Option<Vec<NewTerm>> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*@version\s*=\s*plato(-utf8)?\s*$").expect("it is right")
    });
    static EXPORT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)^\s*<[?!A-Za-z].*?<WordExport\b").expect("it is right"));
    static SEPARATED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?m)^[^",\r\n]*\S\\\\\S"#).expect("it is right"));
    let lines = || text.split(['\r', '\n']);
    let words: Vec<String> = if EXPORT.is_match(text) {
        names(text)
    } else if HEADER.is_match(lines().next()?) || SEPARATED.is_match(text) {
        let words = lines().filter(|line| !HEADER.is_match(line));
        words.map(str::to_owned).collect()
    } else {
        return None;
    };
    let words = words.iter().map(|word| word.trim());
    Some(words.filter(|it| !it.is_empty()).filter_map(word).collect())
}

/// The last separator counts, for what is written can have one too.
fn word(word: &str) -> Option<NewTerm> {
    let parts = word.rsplit_once(r"\\").or_else(|| word.rsplit_once('\\'));
    let Some((written, spoken)) = parts else {
        return Some((word.to_owned(), Vec::new()));
    };
    let (written, spoken) = (written.trim(), spoken.trim());
    let misheard = (!spoken.is_empty()).then(|| spoken.to_owned());
    (!written.is_empty()).then(|| (written.to_owned(), misheard.into_iter().collect()))
}

/// The names in the `<Word name="…">` of a file, without following what its
/// DOCTYPE says.
fn names(text: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<Word\b((?:[^">]|"[^"]*")*)>"#).expect("it is right"));
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\sname="([^"]*)""#).expect("it is right"));
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos);").expect("it is right")
    });
    let decoded = |found: &regex::Captures| {
        let of = found[1].to_lowercase();
        let letter = match &*of {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            code => match code.strip_prefix("#x") {
                Some(code) => u32::from_str_radix(code, 16).ok(),
                None => code[1..].parse().ok(),
            }
            .and_then(char::from_u32),
        };
        letter.map_or_else(|| found[0].to_owned(), String::from)
    };
    WORD.captures_iter(text)
        .filter_map(|word| NAME.captures(word.get(1)?.as_str()))
        .map(|name| ENTITY.replace_all(&name[1], decoded).into_owned())
        .collect()
}

/// A term that is there keeps what it has, on or off, and gains the spellings
/// that it lacks.
pub fn merge_terms(mut list: Vec<Term>, new: &[NewTerm]) -> (Vec<Term>, Summary) {
    let mut summary = Summary::default();
    let mut refused: Vec<String> = Vec::new();
    for (term, misheard) in new {
        let term = tidy(term);
        if term.is_empty() {
            continue;
        }
        let known = list.iter().position(|entry| same(&entry.term, &term));
        let fits = (2..=LONGEST_TERM).contains(&term.chars().count());
        if !fits || (known.is_none() && list.len() >= MOST_TERMS) {
            if !refused.iter().any(|other| same(other, &term)) {
                refused.push(term);
                summary.skipped += 1;
            }
            continue;
        }
        let at = known.unwrap_or_else(|| {
            summary.added.push(term.clone());
            list.push(Term {
                term,
                misheard: Vec::new(),
                on: true,
            });
            list.len() - 1
        });
        let entry = &mut list[at];
        let before = entry.misheard.len();
        for spelling in misheard.iter().map(|it| tidy(it)) {
            let known = spelling.is_empty()
                || same(&spelling, &entry.term)
                || entry.misheard.iter().any(|other| same(other, &spelling));
            if spelling.chars().count() > LONGEST_TERM
                || (!known && entry.misheard.len() >= MOST_SPELLINGS)
            {
                summary.skipped += 1;
            } else if !known {
                entry.misheard.push(spelling);
            }
        }
        let told = summary.added.iter().chain(&summary.updated);
        if entry.misheard.len() > before && !told.into_iter().any(|it| same(it, &entry.term)) {
            summary.updated.push(entry.term.clone());
        }
    }
    (list, summary)
}

/// A phrase that is there takes the text of the file.
pub fn merge_replacements(
    mut list: Vec<Replacement>,
    new: &[Replacement],
) -> (Vec<Replacement>, Summary) {
    let key = |text: &str| tidy(text).to_lowercase();
    let mut summary = Summary::default();
    for entry in new {
        let (from, to) = (entry.from.trim(), entry.to.trim());
        let fits = !from.is_empty()
            && !to.is_empty()
            && from.chars().count() <= LONGEST_PHRASE
            && to.chars().count() <= LONGEST_TEXT;
        let full = list.len() >= MOST_REPLACEMENTS;
        let known = list.iter_mut().find(|other| key(&other.from) == key(from));
        match known {
            _ if !fits => summary.skipped += 1,
            Some(known) if known.to == to => {}
            Some(known) => {
                known.to = to.to_owned();
                if !summary.updated.iter().any(|it| key(it) == key(from)) {
                    summary.updated.push(known.from.clone());
                }
            }
            None if full => summary.skipped += 1,
            None => {
                list.push(Replacement {
                    from: from.to_owned(),
                    to: to.to_owned(),
                });
                summary.added.push(from.to_owned());
            }
        }
    }
    (list, summary)
}

fn field(text: &str) -> String {
    if text.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

pub fn write_terms(list: &[Term]) -> String {
    let rows = list.iter().map(|entry| {
        format!(
            "{},{},,\n",
            field(&entry.term),
            field(&entry.misheard.join(", "))
        )
    });
    format!("{TERMS_HEADER}\n{}", rows.collect::<String>())
}

pub fn write_replacements(list: &[Replacement]) -> String {
    let rows = list
        .iter()
        .map(|entry| format!("{},{}\n", field(&entry.from), field(&entry.to)));
    format!("{REPLACEMENTS_HEADER}\n{}", rows.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(term: &str, misheard: &[&str]) -> NewTerm {
        (
            term.into(),
            misheard.iter().map(|it| (*it).into()).collect(),
        )
    }

    fn replacement(from: &str, to: &str) -> Replacement {
        Replacement {
            from: from.into(),
            to: to.into(),
        }
    }

    #[test]
    fn what_is_written_is_read_again() {
        let (list, _) = merge_terms(
            Vec::new(),
            &[
                term("Acme, \"Inc\"", &["acme inc", "ack me"]),
                term("Ana", &[]),
            ],
        );
        let text = write_terms(&list);
        assert!(text.starts_with("Term (required),"));
        let (again, summary) = merge_terms(Vec::new(), &terms(&text).unwrap());
        assert_eq!(again, list);
        assert_eq!(summary.added.len(), 2);

        let list = [replacement("a -> b", "one,\ntwo"), replacement("c", "d")];
        assert_eq!(replacements(&write_replacements(&list)).unwrap(), list);
    }

    #[test]
    fn a_list_in_lines_has_replacements_too() {
        let text = "my email -> me@example.com, or so\nomw = on my way\ntab\tkept\nplain,text";
        let expected = [
            ("my email", "me@example.com, or so"),
            ("omw", "on my way"),
            ("tab", "kept"),
            ("plain", "text"),
        ];
        let expected = expected.map(|(from, to)| replacement(from, to));
        assert_eq!(replacements(text).unwrap(), expected);
    }

    #[test]
    fn files_are_read_in_the_encodings_that_apps_write() {
        let wide =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        assert_eq!(read(&wide("Ação")).unwrap(), "Ação");
        assert_eq!(read(&wide("\u{feff}Ana")).unwrap(), "Ana");
        assert_eq!(read(b"\xef\xbb\xbfAna").unwrap(), "Ana");
        assert_eq!(read(b"A\xe7\xe3o").unwrap(), "Ação");
        assert_eq!(read(b"\x89PNG\r\n\x1a\n"), Err(Refusal::NotText));
        assert_eq!(terms("a,\"b"), Err(Refusal::UnclosedQuote));
    }

    #[test]
    fn the_words_of_dragon_keep_how_they_are_said() {
        let list =
            "@Version=Plato-UTF8\r\nKubernetes\\\\cooper netties\r\nC:\\dir\\\\see dir\r\nAna\r\n";
        let expected = [
            term("Kubernetes", &["cooper netties"]),
            term(r"C:\dir", &["see dir"]),
            term("Ana", &[]),
        ];
        assert_eq!(terms(list).unwrap(), expected);
        let xml = r#"<?xml version="1.0"?><!DOCTYPE x SYSTEM "http://x"><WordExport>
            <Word name="AT&amp;T\\a t and t"/><Words name="no"/><Word a=">" name="&#65;na"></Word></WordExport>"#;
        let expected = [term("AT&T", &["a t and t"]), term("Ana", &[])];
        assert_eq!(terms(xml).unwrap(), expected);
    }

    #[test]
    fn a_file_adds_to_what_is_there() {
        let list = vec![Term {
            term: "Kubernetes".into(),
            misheard: vec!["k8s".into()],
            on: false,
        }];
        let long = "a".repeat(65);
        let new = [
            term("kubernetes", &["K8s", "cooper netties", &long]),
            term("Ana", &["Anna"]),
            term("ana", &["Hanna"]),
            term("x", &[]),
            term("X", &[]),
        ];
        let (merged, summary) = merge_terms(list, &new);
        assert_eq!(
            summary,
            Summary {
                added: vec!["Ana".into()],
                updated: vec!["Kubernetes".into()],
                skipped: 2,
            }
        );
        assert!(!merged[0].on);
        assert_eq!(merged[0].misheard, ["k8s", "cooper netties"]);
        assert_eq!(merged[1].misheard, ["Anna", "Hanna"]);

        let (merged, summary) = merge_replacements(
            vec![replacement("omw", "on my way")],
            &[
                replacement("OMW", "Coming"),
                replacement("empty", ""),
                replacement("brb", "Be right back"),
            ],
        );
        assert_eq!(merged[0], replacement("omw", "Coming"));
        assert_eq!(
            (summary.added.len(), summary.updated.len(), summary.skipped),
            (1, 1, 1)
        );
    }
}
