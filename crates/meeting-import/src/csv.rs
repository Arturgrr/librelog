//! The dictations of a CSV file such as the one VoiceInk's history exports. Its columns are
//! found by their words, as `import-dictations-csv.ts` does, and a dictation gets the same id.

use std::path::Path;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};

use crate::{
    Error, ImportedDictation, Result,
    local::{csv_id, enhancement_failed, misread},
    text,
};

/// A history of years, not a word list.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const VOICE_INK: &str = "original transcript,enhanced transcript,";

/// `None` when the file has no columns with the original text and the date.
pub async fn read_dictations_csv(path: &Path) -> Result<Option<Vec<ImportedDictation>>> {
    if tokio::fs::metadata(path).await?.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let bytes = tokio::fs::read(path).await?;
    let text = text::decode(&bytes);
    // Only a file that isn't text, or was misread, holds control characters.
    let odd = |letter: char| letter.is_control() && !('\t'..='\r').contains(&letter);
    if text.contains(odd) {
        return Err(Error::Unsupported);
    }
    dictations(&text)
}

fn dictations(text: &str) -> Result<Option<Vec<ImportedDictation>>> {
    let text = text.trim_start_matches('\u{feff}');
    let voice_ink = text
        .get(..VOICE_INK.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(VOICE_INK));
    let mut rows = parse(text, voice_ink)
        .ok_or(Error::Unsupported)?
        .into_iter();
    let names: Vec<Vec<String>> = rows
        .next()
        .unwrap_or_default()
        .iter()
        .map(|name| {
            let words = name.split(|letter: char| !letter.is_alphanumeric() && letter != '_');
            let words = words.filter(|word| !word.is_empty());
            words.map(str::to_lowercase).collect()
        })
        .collect();
    let is_text = |word: &String| matches!(&**word, "text" | "transcript" | "transcription");
    let is_date = |word: &String| matches!(&**word, "timestamp" | "date");
    let first = |test: &dyn Fn(&[String]) -> bool| names.iter().position(|name| test(name));
    let has = |name: &[String], word: &str| name.iter().any(|it| it == word);
    let raw = first(&|name| has(name, "original"))
        .or_else(|| first(&|name| matches!(name, [only] if is_text(only))));
    let date = first(&|name| matches!(name, [only] if is_date(only)))
        .or_else(|| first(&|name| name.iter().any(|it| is_date(it) || it == "created")));
    let enhanced = first(&|name| {
        let at = name.iter().position(|it| it == "enhanced");
        at.is_some_and(|at| name[at + 1..].iter().any(is_text))
    })
    .or_else(|| first(&|name| matches!(name, [only] if only == "enhanced")));
    let (Some(raw), Some(date)) = (raw, date) else {
        return Ok(None);
    };
    let found = rows.filter_map(|row| {
        let cell = |at: usize| row.get(at).map_or("", |cell| cell.trim());
        let heard = cell(raw);
        let improved = enhanced.map_or("", cell);
        let written = Some(improved)
            .filter(|text| !text.is_empty() && !enhancement_failed(text))
            .unwrap_or(heard);
        if written.is_empty() {
            return None;
        }
        let heard = if heard.is_empty() { written } else { heard };
        let created_at = moment(cell(date))?;
        let former = misread(heard).filter(|_| voice_ink);
        Some(ImportedDictation {
            id: csv_id(created_at, heard),
            former_id: former.map(|text| csv_id(created_at, &text)),
            created_at,
            raw_text: heard.to_owned(),
            final_text: written.to_owned(),
            app_name: None,
            language: None,
        })
    });
    Ok(Some(found.collect()))
}

/// In milliseconds. A date without a zone is of this computer's.
fn moment(text: &str) -> Option<i64> {
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.timestamp_millis());
    }
    if let Ok(date) = DateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S %z") {
        return Some(date.timestamp_millis());
    }
    let date = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())?;
    let date = Local.from_local_datetime(&date).earliest()?;
    Some(date.with_timezone(&Utc).timestamp_millis())
}

/// Records of RFC 4180, with quotes doubled also in a field that isn't quoted when `bare`, as
/// VoiceInk writes them. `None` when the text ends inside a quoted field.
fn parse(text: &str, bare: bool) -> Option<Vec<Vec<String>>> {
    let (mut records, mut record, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut letters = text.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        let doubled = letter == '"' && letters.peek().is_some_and(|(_, next)| *next == '"');
        match letter {
            '"' if doubled
                && (quoted || bare && (!field.is_empty() || starts_bare(&text[at..]))) =>
            {
                field.push('"');
                letters.next();
            }
            '"' if quoted => quoted = false,
            _ if quoted => field.push(letter),
            '"' if field.is_empty() => quoted = true,
            ',' => record.push(std::mem::take(&mut field)),
            '\r' | '\n' => {
                if letter == '\r' {
                    letters.next_if(|(_, next)| *next == '\n');
                }
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            _ => field.push(letter),
        }
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    (!quoted).then_some(records)
}

/// Whether the quotes where a field starts are all of its text and none around it.
fn starts_bare(field: &str) -> bool {
    let rest = field.trim_start_matches('"');
    // Nothing but two quotes is an empty field.
    (field.len() - rest.len()).is_multiple_of(2)
        && !rest.is_empty()
        && !rest.starts_with([',', '\r', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "2026-05-01T10:00:00Z";

    fn voice_ink(rows: &[&str]) -> Vec<ImportedDictation> {
        let mut text =
            "Original Transcript,Enhanced Transcript,Enhancement Model,Timestamp\n".to_owned();
        for row in rows {
            text += &format!("{row},,{AT}\n");
        }
        dictations(&text).unwrap().unwrap()
    }

    fn texts(found: &[ImportedDictation]) -> Vec<(&str, &str)> {
        let texts = |one| -> (&str, &str) {
            let one: &ImportedDictation = one;
            (&one.raw_text, &one.final_text)
        };
        found.iter().map(texts).collect()
    }

    // The cases of `import-dictations-csv.test.ts`.
    #[test]
    fn the_quotes_that_voiceink_doubles_are_read() {
        let found = voice_ink(&[
            r#"""hi"" she said ""ok"",""Hi"" she said"#,
            r#""""hi"", she said","say ""hi"", Ana""#,
            r#"""""hi,"""#,
        ]);
        assert_eq!(
            texts(&found),
            [
                (r#""hi" she said "ok""#, r#""Hi" she said"#),
                (r#""hi", she said"#, r#"say "hi", Ana"#),
                (r#"""hi"#, r#"""hi"#),
            ]
        );
        assert_eq!(found[0].id, "csv-f206a2da1aef858e8aa8fa64ead097b6");
        assert_eq!(
            found[0].former_id.as_deref(),
            Some("csv-746660423d9dfd760e8b4cf765744c12")
        );
        assert_eq!(found[1].former_id, None);
    }

    #[test]
    fn other_files_are_read_by_the_names_of_their_columns() {
        let found = dictations(&format!("Original text,Date\nsay \"\"hi\"\",{AT}")).unwrap();
        let found = found.unwrap();
        assert_eq!(found[0].raw_text, r#"say ""hi"""#);
        assert_eq!(found[0].former_id, None);
        assert!(dictations("Name,Age\nAna,3").unwrap().is_none());
        assert!(dictations("Text,Date\n\"open,").is_err());
    }

    #[test]
    fn what_was_heard_stays_where_the_enhancement_failed() {
        let found = voice_ink(&[
            "as heard,Enhancement failed: No API key.",
            "so gehört,VERBESSERUNG fehlgeschlagen: Zeit",
            "tel quel,Échec de l'amélioration\u{a0}: délai",
            ",Enhancement failed: No API key.",
        ]);
        let written: Vec<_> = found.iter().map(|one| &*one.final_text).collect();
        assert_eq!(written, ["as heard", "so gehört", "tel quel"]);
    }
}
