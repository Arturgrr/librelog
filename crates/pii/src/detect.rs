use std::sync::LazyLock;

use regex::Regex;

use crate::numbers::{Piece, Run, runs};
use crate::{Found, Kind, Label, checksum, secrets};

/// What the words before a number say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hint {
    Card,
    CardCode,
    Cpf,
    Cnpj,
    Rg,
    Ssn,
    Id,
    Phone,
}

static HINTS: LazyLock<Vec<(Hint, Regex)>> = LazyLock::new(|| {
    let words = |hint, pattern: &str| {
        (
            hint,
            Regex::new(&format!(r"(?i)\b(?:{pattern})\b")).unwrap(),
        )
    };
    vec![
        words(
            Hint::Card,
            r"cart(?:ão|ao|ões|oes)|(?:credit|debit) cards?|cards?|visa|mastercard|amex|american express",
        ),
        words(
            Hint::CardCode,
            r"cvv2?|cvc2?|c[óo]digo de seguran[çc]a|security code",
        ),
        words(Hint::Cpf, r"cpf|c\.p\.f"),
        words(Hint::Cnpj, r"cnpj"),
        words(
            Hint::Rg,
            r"rg|registro geral|(?:carteira|c[ée]dula|documento) de identidade|identidade",
        ),
        words(Hint::Ssn, r"ssn|social security(?: number)?|social"),
        words(
            Hint::Id,
            r"cnh|habilita[çc][ãa]o|carteira de motorista|pis|pasep|nis|nit|t[íi]tulo de eleitor|cart[ãa]o sus|cns|driver'?s licen[sc]e|licen[sc]e number|national insurance|tax id|itin|ein|nif",
        ),
        words(
            Hint::Phone,
            r"telefones?|tel|fone|celular|cel|whats(?:app)?|zap|liga(?:r)?|ligue|contato|phone(?: number)?|mobile|cell(?: ?phone)?|call|text me|reach me",
        ),
    ]
});

/// How far before a number a word still says what the number is.
const HINT_REACH: usize = 60;

fn hint(text: &str, start: usize) -> Option<Hint> {
    let mut from = start.saturating_sub(HINT_REACH);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let before = &text[from..start];
    HINTS
        .iter()
        .filter_map(|(hint, words)| {
            words
                .find_iter(before)
                .last()
                .map(|found| (found.end(), found.len(), *hint))
        })
        // The nearest word wins, and the longer of two that end together.
        .max_by_key(|(end, length, _)| (*end, *length))
        .map(|(_, _, hint)| hint)
}

pub(crate) fn find(text: &str, kinds: &[Kind]) -> Vec<Found> {
    let on = |kind| kinds.contains(&kind);
    let mut found = Vec::new();
    if on(Kind::Secrets) {
        found.extend(secrets::known(text));
    }
    if on(Kind::Emails) {
        found.extend(emails(text));
    }
    if on(Kind::Cards) {
        found.extend(ibans(text));
    }
    if on(Kind::Documents) {
        found.extend(cnpjs_with_letters(text));
        found.extend(passports(text));
        found.extend(rgs(text));
    }
    if on(Kind::Cards) || on(Kind::Documents) || on(Kind::Phones) {
        for run in runs(text) {
            numbers_in(text, &run, kinds, &mut found);
        }
    }
    if on(Kind::Secrets) {
        found.extend(secrets::told(text));
    }

    // The first finder to claim a stretch of text keeps it; what a told password adds around a
    // number already found is still hidden.
    let mut kept: Vec<Found> = Vec::new();
    for candidate in found {
        if kept
            .iter()
            .all(|other| candidate.end <= other.start || candidate.start >= other.end)
        {
            kept.push(candidate);
        } else if candidate.label == Label::Secret {
            let inside = kept
                .iter()
                .any(|other| other.start <= candidate.start && other.end >= candidate.end);
            let whole = kept
                .iter()
                .filter(|other| candidate.end > other.start && candidate.start < other.end)
                .all(|other| candidate.start <= other.start && candidate.end >= other.end);
            if !inside && whole {
                kept.retain(|other| candidate.end <= other.start || candidate.start >= other.end);
                kept.push(candidate);
            }
        }
    }
    kept.sort_by_key(|found| found.start);
    kept
}

/// Consecutive pieces of a run that may be one number.
struct Candidate<'a> {
    pieces: &'a [Piece],
    digits: String,
    groups: Vec<usize>,
    whole: bool,
    /// Its groups are joined by a mark with no space, as amounts and dates are.
    tight: bool,
    spelled: bool,
}

impl Candidate<'_> {
    fn found(&self, label: Label, value: impl FnOnce(&str) -> String, text: &str) -> Found {
        let (start, end) = (self.pieces[0].start, self.pieces[self.pieces.len() - 1].end);
        let words = self.pieces.iter().any(|piece| piece.words);
        // Digits said one by one read better as one number than as they were transcribed.
        let value = if words || (self.pieces.len() > 5 && self.spelled) {
            value(&self.digits)
        } else {
            text[start..end].to_string()
        };
        Found {
            start,
            end,
            label,
            key: self.digits.clone(),
            value,
        }
    }

    fn grouped(&self, shapes: &[&[usize]]) -> bool {
        shapes.contains(&self.groups.as_slice())
    }

    /// Whether its groups can belong to one number rather than to several in a row.
    fn natural(&self) -> bool {
        self.pieces.len() == 1 || (!self.tight && (self.whole || self.spelled))
    }
}

fn grouped(digits: &str, sizes: &[usize], marks: &[&str]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (index, size) in sizes.iter().enumerate() {
        out.push_str(&digits[at..at + size]);
        out.push_str(marks.get(index).copied().unwrap_or_default());
        at += size;
    }
    out.push_str(&digits[at..]);
    out
}

fn card_value(digits: &str) -> String {
    let groups: Vec<&str> = digits
        .as_bytes()
        .chunks(4)
        .map(|group| std::str::from_utf8(group).unwrap_or_default())
        .collect();
    groups.join(" ")
}

const LONGEST: usize = 19;

fn numbers_in(text: &str, run: &Run, kinds: &[Kind], found: &mut Vec<Found>) {
    let mut start = 0;
    while start < run.pieces.len() {
        let hint = hint(text, run.pieces[start].start);
        let mut best: Option<(u8, usize, Found)> = None;
        let mut digits = String::new();
        for end in start..run.pieces.len() {
            digits.push_str(&run.pieces[end].digits);
            if digits.len() > LONGEST {
                break;
            }
            let pieces = &run.pieces[start..=end];
            let candidate = Candidate {
                pieces,
                digits: digits.clone(),
                groups: pieces.iter().map(|piece| piece.digits.len()).collect(),
                whole: start == 0 && end + 1 == run.pieces.len(),
                tight: pieces[1..]
                    .iter()
                    .any(|piece| matches!(piece.gap.as_str(), "." | "," | "/")),
                spelled: pieces
                    .iter()
                    .all(|piece| piece.words || piece.digits.len() == 1),
            };
            let plus = run.plus && start == 0;
            if let Some((rank, item)) = classify(text, &candidate, hint, plus, kinds)
                && best.as_ref().is_none_or(|(least, _, _)| rank <= *least)
            {
                best = Some((rank, end, item));
            }
        }
        match best {
            Some((_, end, item)) => {
                found.push(item);
                start = end + 1;
            }
            None => start += 1,
        }
    }
}

/// What a number is, with how sure that is: 0 is a checksum with its own format or a word that
/// names it, higher is less sure.
fn classify(
    text: &str,
    number: &Candidate,
    hint: Option<Hint>,
    plus: bool,
    kinds: &[Kind],
) -> Option<(u8, Found)> {
    let on = |kind| kinds.contains(&kind);
    let digits = number.digits.as_str();
    let length = digits.len();
    // Only a word that names it and a run that starts here vouch for a number that fails its
    // checksum, as one transcribed with a wrong digit does.
    let named = |wanted: Hint| hint == Some(wanted);

    if on(Kind::Cards) {
        let shaped = number.grouped(&[&[4, 4, 4, 4], &[4, 6, 5], &[4, 6, 4], &[4, 4, 4, 4, 3]]);
        if (13..=19).contains(&length)
            && (number.natural() || shaped || named(Hint::Card))
            && ((checksum::luhn(digits) && checksum::card_shape(digits))
                || (named(Hint::Card) && (14..=16).contains(&length) && !number.tight))
        {
            let rank = if checksum::luhn(digits) && (length == 16 || length == 15) {
                0
            } else {
                3
            };
            return Some((rank, number.found(Label::Card, card_value, text)));
        }
        if named(Hint::CardCode) && (3..=4).contains(&length) && number.natural() {
            return Some((1, number.found(Label::CardCode, str::to_string, text)));
        }
    }

    if on(Kind::Documents) {
        let phone_like = number.grouped(&[&[2, 5, 4], &[2, 1, 4, 4]]) || named(Hint::Phone);
        let cpf = |digits: &str| grouped(digits, &[3, 3, 3], &[".", ".", "-"]);
        if length == 11 {
            let shaped = number.grouped(&[&[3, 3, 3, 2], &[9, 2]]);
            if checksum::cpf(digits)
                && !phone_like
                && (number.natural() || shaped || named(Hint::Cpf))
            {
                return Some((0, number.found(Label::Cpf, cpf, text)));
            }
            if (named(Hint::Cpf) && !number.tight) || (named(Hint::Cpf) && shaped) {
                return Some((1, number.found(Label::Cpf, cpf, text)));
            }
        }
        if length == 14 {
            let shaped = number.grouped(&[&[2, 3, 3, 4, 2], &[8, 4, 2], &[12, 2]]);
            let cnpj = |digits: &str| grouped(digits, &[2, 3, 3, 4], &[".", ".", "/", "-"]);
            if (checksum::cnpj(digits) && (number.natural() || shaped))
                || (named(Hint::Cnpj) && (shaped || !number.tight))
            {
                return Some((0, number.found(Label::Cnpj, cnpj, text)));
            }
        }
        if length == 9 && checksum::ssn(digits) {
            let dashed = number.grouped(&[&[3, 2, 4]])
                && number.pieces[1..].iter().all(|piece| piece.gap == "-");
            if dashed || (named(Hint::Ssn) && !number.tight) {
                let ssn = |digits: &str| grouped(digits, &[3, 2], &["-", "-"]);
                return Some((0, number.found(Label::Ssn, ssn, text)));
            }
        }
        if named(Hint::Rg) && (7..=10).contains(&length) && (number.whole || number.spelled) {
            return Some((2, number.found(Label::Rg, str::to_string, text)));
        }
        if named(Hint::Id) && (8..=15).contains(&length) && (number.whole || number.spelled) {
            return Some((2, number.found(Label::Id, str::to_string, text)));
        }
    }

    if on(Kind::Phones) && !matches!(hint, Some(Hint::Cpf | Hint::Rg | Hint::Id | Hint::Card)) {
        let date = number.grouped(&[&[4, 2, 2], &[4, 2, 2, 2], &[4, 2, 2, 2, 2]]);
        let shaped = !date && phone_shape(number, plus);
        let said = named(Hint::Phone)
            && !date
            && !number.tight
            && (8..=13).contains(&length)
            && (number.whole || number.spelled);
        if shaped || said {
            let mut found = number.found(Label::Phone, phone_value, text);
            // The "+" and "(" that open a phone number are a part of it.
            let opening = text[..found.start].trim_end_matches(['(', '+']).len();
            if text[opening..found.end].starts_with(['(', '+'])
                && text[found.start..].starts_with(found.value.as_str())
            {
                found.value = text[opening..found.end].to_string();
            }
            found.start = opening;
            return Some((4, found));
        }
    }
    None
}

/// The area codes in use in Brazil.
fn brazilian_area(code: &str) -> bool {
    code.parse::<u32>().is_ok_and(|code| {
        code % 10 != 0
            && matches!(code, 11..=19 | 21 | 22 | 24 | 27 | 28 | 31..=35 | 37 | 38 | 41..=49 | 51 | 53..=55
                | 61..=69 | 71 | 73..=75 | 77 | 79 | 81..=89 | 91..=99)
    })
}

fn american(digits: &str) -> bool {
    let first = |at: usize| (b'2'..=b'9').contains(&digits.as_bytes()[at]);
    digits.len() == 10 && first(0) && first(3)
}

fn phone_shape(number: &Candidate, plus: bool) -> bool {
    let digits = number.digits.as_str();
    if plus && (8..=15).contains(&digits.len()) && number.whole {
        return true;
    }
    let commas = number.pieces[1..]
        .iter()
        .any(|piece| piece.gap.contains([',', '/']));
    let local = digits
        .strip_prefix("55")
        .filter(|rest| matches!(rest.len(), 10 | 11))
        .or_else(|| {
            digits
                .strip_prefix('0')
                .filter(|rest| matches!(rest.len(), 10 | 11))
        })
        .unwrap_or(digits);
    let brazilian = local.get(..2).is_some_and(brazilian_area)
        && match local.len() {
            11 => local.as_bytes()[2] == b'9',
            10 => (b'2'..=b'5').contains(&local.as_bytes()[2]),
            _ => false,
        };
    let ends = |shape: &[usize]| number.groups.ends_with(shape);
    if brazilian && (number.natural() || ends(&[4, 4]) || ends(&[5, 4])) {
        // Ten digits in a row could be any number; a landline is written in groups.
        return local.len() == 11 || number.pieces.len() > 1;
    }
    let dashed_last = number.pieces.last().is_some_and(|piece| piece.gap == "-");
    if number.groups == [5, 4] && digits.starts_with('9') && dashed_last {
        return true;
    }
    let american_groups = matches!(number.groups.as_slice(), [3, 3, 4] | [1, 3, 3, 4]);
    let american_number = american(digits) || digits.strip_prefix('1').is_some_and(american);
    american_number && !commas && (american_groups || (number.spelled && number.whole))
}

fn phone_value(digits: &str) -> String {
    match digits.len() {
        11 if brazilian_area(&digits[..2]) => {
            format!("({}) {}-{}", &digits[..2], &digits[2..7], &digits[7..])
        }
        10 if american(digits) => {
            format!("({}) {}-{}", &digits[..3], &digits[3..6], &digits[6..])
        }
        10 => format!("({}) {}-{}", &digits[..2], &digits[2..6], &digits[6..]),
        _ => digits.to_string(),
    }
}

fn plain(text: &str, start: usize, end: usize, label: Label) -> Found {
    let value = &text[start..end];
    Found {
        start,
        end,
        label,
        key: value
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_uppercase)
            .collect(),
        value: value.to_string(),
    }
}

fn ibans(text: &str) -> Vec<Found> {
    static START: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b[A-Z]{2}\d{2}[ -]?[A-Z0-9]{2,}").unwrap());
    let mut found = Vec::new();
    for start in START.find_iter(text).map(|start| start.start()) {
        // The letters and digits from there on, and where each ends in the text.
        let mut compact = String::new();
        let mut ends = Vec::new();
        for (at, c) in text[start..].char_indices() {
            match c {
                'A'..='Z' | '0'..='9' => {
                    compact.push(c);
                    ends.push(start + at + 1);
                }
                ' ' | '-' => {}
                _ => break,
            }
            if compact.len() == 34 {
                break;
            }
        }
        if let Some(length) = checksum::iban(&compact) {
            let end = ends[length - 1];
            if !text[end..].starts_with(|c: char| c.is_alphanumeric()) {
                found.push(plain(text, start, end, Label::Iban));
            }
        }
    }
    found
}

/// CNPJs with letters; the numeric ones are found with the other numbers.
fn cnpjs_with_letters(text: &str) -> Vec<Found> {
    static CNPJ: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b[0-9A-Z]{2}\.?[0-9A-Z]{3}\.?[0-9A-Z]{3}/?[0-9A-Z]{4}-?\d{2}\b").unwrap()
    });
    CNPJ.find_iter(text)
        .map(|found| plain(text, found.start(), found.end(), Label::Cnpj))
        .filter(|found| {
            checksum::cnpj(&found.key)
                && found.key.bytes().any(|b| b.is_ascii_uppercase())
                && found.key.bytes().filter(u8::is_ascii_digit).count() > 3
        })
        .collect()
}

fn passports(text: &str) -> Vec<Found> {
    static PASSPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bpass(?:aporte|port)s?\b[^\n\d]{0,30}?\b((?-i:[A-Z]{2}[ -])?[a-z]{0,2}\d{6,9})\b")
            .unwrap()
    });
    PASSPORT
        .captures_iter(text)
        .filter_map(|found| found.get(1))
        .map(|number| plain(text, number.start(), number.end(), Label::Passport))
        .collect()
}

/// RGs in their usual form, which nothing else has, and any after a word that names one. Each
/// state numbers its own, so there is no checksum to trust.
fn rgs(text: &str) -> Vec<Found> {
    static WRITTEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b\d{1,2}\.\d{3}\.\d{3}-[\dXx]\b").unwrap());
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:rg|identidade|registro geral)\b[^\n\d]{0,20}?\b((?:[a-z]{2}-?)?\d[\d.]{5,11}(?:-?[\dx])?)\b").unwrap()
    });
    WRITTEN
        .find_iter(text)
        .map(|found| (found.start(), found.end()))
        .chain(
            NAMED
                .captures_iter(text)
                .filter_map(|found| found.get(1))
                .map(|number| (number.start(), number.end())),
        )
        .map(|(start, end)| plain(text, start, end, Label::Rg))
        // A CPF next to the word "RG" is still a CPF.
        .filter(|found| !checksum::cpf(&found.key))
        .collect()
}

fn emails(text: &str) -> Vec<Found> {
    const ENDINGS: &str = "com|net|org|edu|gov|mil|int|info|biz|io|ai|dev|app|co|me|tech|cloud|online|site|br|pt|us|uk|ca|de|fr|es|it|nl|ch|eu|ie|au|nz|in|jp|ar|cl|mx|uy|py";
    static WRITTEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[\p{L}\d_][\p{L}\d._%+'-]*\s?@\s?(?:[\p{L}\d-]+\.)+\p{L}{2,}").unwrap()
    });
    // "joão ponto silva arroba gmail ponto com", also with letters said one by one.
    static SPOKEN: LazyLock<Regex> = LazyLock::new(|| {
        let word = r"[\p{L}\d_-]+";
        let mark = r"(?:\s+(?:ponto|dot|underline|underscore|tra[çc]o|h[íi]fen|dash|hyphen)\s+|\.)";
        Regex::new(&format!(
            r"(?i)\b(?P<local>(?:(?:[\p{{L}}\d]\s+){{2,}}[\p{{L}}\d]{{1,4}}|{word})(?:{mark}{word})*)\s+(?P<at>arroba|at)\s+(?P<domain>{word}(?:{mark}{word})*?(?:(?:\s+(?:ponto|dot)\s+|\.)(?:{ENDINGS}))+)\b"
        ))
        .unwrap()
    });
    static ABOUT_MAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:e-?mails?|mail|address)\b").unwrap());
    static SAID_DOT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s+(?:ponto|dot)\s+").unwrap());

    let mut found: Vec<Found> = WRITTEN
        .find_iter(text)
        .map(|found| Found {
            key: found.as_str().to_lowercase().split_whitespace().collect(),
            ..plain(text, found.start(), found.end(), Label::Email)
        })
        .collect();
    for spoken in SPOKEN.captures_iter(text) {
        let (Some(whole), Some(at)) = (spoken.get(0), spoken.name("at")) else {
            continue;
        };
        // "Look at github dot com" isn't an address, so "at" needs more than its place.
        let mut from = whole.start().saturating_sub(HINT_REACH);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        if at.as_str().eq_ignore_ascii_case("at")
            && !SAID_DOT.is_match(&spoken["local"])
            && !ABOUT_MAIL.is_match(&text[from..whole.start()])
        {
            continue;
        }
        let address = format!("{} @ {}", &spoken["local"], &spoken["domain"]).to_lowercase();
        let address: String = address
            .split_whitespace()
            .map(|word| match word {
                "ponto" | "dot" => ".",
                "underline" | "underscore" => "_",
                "traço" | "traco" | "hífen" | "hifen" | "dash" | "hyphen" => "-",
                other => other,
            })
            .collect();
        found.push(Found {
            start: whole.start(),
            end: whole.end(),
            label: Label::Email,
            key: address.clone(),
            value: address,
        });
    }
    found
}
