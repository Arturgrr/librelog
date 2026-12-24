//! Markdown, Word and PDF files.

use std::io::{Cursor, Read};

use anlg_agent_access::ImportedPerson;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use quick_xml::events::{BytesStart, Event};
use serde_json::Value;

use crate::{Error, ImportedMeeting, Result, folder_path, text};

/// The most text one part of a Word file may unpack to.
const MAX_PART_BYTES: u64 = 100 * 1024 * 1024;

pub(crate) fn markdown(content: &str, meeting: &mut ImportedMeeting) {
    let content = content.trim_start_matches('\u{feff}');
    let (fields, body) = match content.parse::<anlg_frontmatter::Document<Value>>() {
        Ok(document) => (document.frontmatter, document.content),
        Err(_) => (Value::Null, content.to_owned()),
    };
    let field = |name: &str| match &fields[name] {
        Value::String(value) => value.trim().to_owned(),
        _ => String::new(),
    };
    let mut body = body.trim();
    let title = field("title");
    // The title is the note's name, not also its first line.
    if let Some((first, rest)) = body
        .strip_prefix("# ")
        .map(|body| body.split_once('\n').unwrap_or((body, "")))
        && (title.is_empty() || title == first.trim())
    {
        meeting.title = first.trim().to_owned();
        body = rest.trim();
    }
    if !title.is_empty() {
        meeting.title = title;
    }
    if let Some(date) = ["date", "created", "created_at"]
        .iter()
        .find_map(|name| parse_date(&field(name)))
    {
        meeting.started_at = Some(date);
        meeting.ended_at = parse_date(&field("end")).filter(|end| *end > date);
    }
    let folder = field("folder");
    if !folder.is_empty() {
        meeting.folders = vec![folder_path(folder.split('/'))];
    }
    for person in fields["participants"].as_array().into_iter().flatten() {
        let person = match person {
            Value::String(name) => person_from(name),
            person => ImportedPerson {
                name: person["name"].as_str().unwrap_or_default().to_owned(),
                email: person["email"].as_str().unwrap_or_default().to_owned(),
            },
        };
        meeting.participants.push(person);
    }
    meeting.note = body.to_owned();
}

/// The text of a page, with its headings, lists, links and tables. Pictures
/// stay behind: a note can't hold one from outside.
pub(crate) fn html(content: &str, meeting: &mut ImportedMeeting) -> Result<()> {
    let text = htmd::HtmlToMarkdown::builder()
        .skip_tags(vec!["head", "script", "style", "img", "svg"])
        .build()
        .convert(content)?;
    markdown(&text, meeting);
    Ok(())
}

/// `Ana Lima <ana@acme.com>`, a name, or an email.
pub(crate) fn person_from(text: &str) -> ImportedPerson {
    let text = text.trim();
    if let Some((name, email)) = text
        .strip_suffix('>')
        .and_then(|text| text.rsplit_once('<'))
    {
        return ImportedPerson {
            name: name.trim().to_owned(),
            email: email.trim().to_owned(),
        };
    }
    let is_email = text.contains('@') && !text.contains(char::is_whitespace);
    ImportedPerson {
        name: if is_email { "" } else { text }.to_owned(),
        email: if is_email { text } else { "" }.to_owned(),
    }
}

/// Unix milliseconds of a date as YAML headers and Word write them, on this
/// computer's clock when it names no time zone. Dates such as 03/04/2026 are
/// left alone: which is the day depends on who wrote it.
pub(crate) fn parse_date(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.timestamp_millis());
    }
    let local = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ]
    .iter()
    .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
    .or_else(|| {
        NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .ok()?
            .and_hms_opt(12, 0, 0)
    })?;
    local_ms(local)
}

pub(crate) fn local_ms(date: NaiveDateTime) -> Option<i64> {
    Local
        .from_local_datetime(&date)
        .earliest()
        .map(|date| date.timestamp_millis())
}

/// The paragraphs of a Word document, with its headings and lists.
pub(crate) fn docx(bytes: &[u8], meeting: &mut ImportedMeeting) -> Result<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    let mut plain = String::new();
    let mut markdown: Vec<String> = Vec::new();
    let mut paragraph = Paragraph::default();
    let mut in_text = false;
    each_event(
        &part(&mut archive, "word/document.xml")?,
        |event| match event {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == b"w:pStyle" => {
                let style = attribute(tag, b"w:val");
                paragraph.heading = match style.to_lowercase().as_str() {
                    "title" => 1,
                    style => style
                        .strip_prefix("heading")
                        .and_then(|level| level.trim().parse::<usize>().ok())
                        .map_or(0, |level| level.clamp(1, 6)),
                };
            }
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == b"w:numPr" => {
                paragraph.list = true;
            }
            Event::Start(tag) if tag.name().as_ref() == b"w:t" => in_text = true,
            Event::End(tag) if tag.name().as_ref() == b"w:t" => in_text = false,
            Event::Empty(tag) if tag.name().as_ref() == b"w:tab" => paragraph.text.push(' '),
            Event::Empty(tag) if matches!(tag.name().as_ref(), b"w:br" | b"w:cr") => {
                paragraph.text.push('\n');
            }
            Event::Text(text) if in_text => {
                paragraph.text.push_str(&text.decode().unwrap_or_default());
            }
            Event::GeneralRef(reference) if in_text => {
                let named = reference
                    .decode()
                    .ok()
                    .and_then(|name| quick_xml::escape::resolve_predefined_entity(&name));
                match (reference.resolve_char_ref(), named) {
                    (Ok(Some(character)), _) => paragraph.text.push(character),
                    (_, Some(text)) => paragraph.text.push_str(text),
                    _ => {}
                }
            }
            Event::End(tag) if tag.name().as_ref() == b"w:p" => {
                let done = std::mem::take(&mut paragraph);
                plain.push_str(&done.text);
                plain.push('\n');
                markdown.extend(done.markdown());
            }
            _ => {}
        },
    )?;
    if plain.trim().is_empty() {
        return Err(Error::NoText);
    }
    text::read(&plain, meeting);
    if meeting.turns.is_empty() {
        meeting.note = markdown.join("\n\n");
    }

    if let Ok(properties) = part(&mut archive, "docProps/core.xml") {
        let mut field = Vec::new();
        let _ = each_event(&properties, |event| match event {
            Event::Start(tag) => field = tag.name().as_ref().to_vec(),
            Event::End(_) => field.clear(),
            Event::Text(text) if field == b"dcterms:created" => {
                if let Some(date) = text.decode().ok().and_then(|text| parse_date(&text)) {
                    meeting.started_at = Some(date);
                }
            }
            _ => {}
        });
    }
    Ok(())
}

#[derive(Default)]
struct Paragraph {
    text: String,
    heading: usize,
    list: bool,
}

impl Paragraph {
    fn markdown(&self) -> Option<String> {
        let lines: Vec<String> = self
            .text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(text::escape)
            .collect();
        if lines.is_empty() {
            return None;
        }
        Some(if self.heading > 0 {
            format!("{} {}", "#".repeat(self.heading), lines.join(" "))
        } else if self.list {
            format!("- {}", lines.join(" "))
        } else {
            lines.join("\n\n")
        })
    }
}

fn part(archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>> {
    let file = archive.by_name(name).map_err(damaged)?;
    let mut content = Vec::new();
    file.take(MAX_PART_BYTES + 1).read_to_end(&mut content)?;
    if content.len() as u64 > MAX_PART_BYTES {
        return Err(Error::TooLarge);
    }
    Ok(content)
}

fn each_event(xml: &[u8], mut hear: impl FnMut(&Event)) -> Result<()> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer).map_err(damaged)? {
            Event::Eof => return Ok(()),
            event => hear(&event),
        }
        buffer.clear();
    }
}

fn attribute(tag: &BytesStart, name: &[u8]) -> String {
    tag.attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == name)
        .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned())
        .unwrap_or_default()
}

/// The text of a PDF that has any: pictures of pages are not read.
pub(crate) fn pdf(bytes: &[u8], meeting: &mut ImportedMeeting) -> Result<()> {
    // The reader gives up on some odd files by panicking, and follows the
    // file's nesting on the stack.
    let owned = bytes.to_vec();
    let (content, created) = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let created = pdf_extract::Document::load_mem(&owned)
                .ok()
                .and_then(|document| pdf_date(&document));
            pdf_extract::extract_text_from_mem(&owned)
                .map(|text| (text, created))
                .map_err(damaged)
        })?
        .join()
        .map_err(|_| Error::Damaged("the PDF could not be read".into()))??;
    if content.trim().is_empty() {
        return Err(Error::NoText);
    }
    text::read(&content, meeting);
    if meeting.turns.is_empty() {
        // Lines end where the page did; a paragraph ends at an empty one.
        let mut paragraphs: Vec<String> = vec![String::new()];
        for line in content.lines().map(str::trim) {
            match (line.is_empty(), paragraphs.last_mut()) {
                (true, _) => paragraphs.push(String::new()),
                (false, Some(last)) => {
                    if !last.is_empty() {
                        last.push(' ');
                    }
                    last.push_str(line);
                }
                (false, None) => {}
            }
        }
        meeting.note = text::to_markdown(&paragraphs.join("\n"));
    }
    if created.is_some() {
        meeting.started_at = created;
    }
    Ok(())
}

/// `D:20260131143000-03'00'` in the document's information.
fn pdf_date(document: &pdf_extract::Document) -> Option<i64> {
    let info = document.trailer.get(b"Info").ok()?;
    let info = match info.as_reference() {
        Ok(id) => document.get_object(id).ok()?,
        Err(_) => info,
    };
    let date = info
        .as_dict()
        .ok()?
        .get(b"CreationDate")
        .ok()?
        .as_str()
        .ok()?;
    parse_pdf_date(std::str::from_utf8(date).ok()?)
}

fn parse_pdf_date(date: &str) -> Option<i64> {
    let date = date.strip_prefix("D:").unwrap_or(date);
    let (digits, zone) = date.split_at_checked(14)?;
    let naive = NaiveDateTime::parse_from_str(digits, "%Y%m%d%H%M%S").ok()?;
    let zone = zone.replace('\'', "");
    if zone.is_empty() {
        return local_ms(naive);
    }
    if zone.starts_with('Z') {
        return Some(naive.and_utc().timestamp_millis());
    }
    DateTime::parse_from_str(&format!("{digits}{zone}"), "%Y%m%d%H%M%S%z")
        .ok()
        .map(|date| date.timestamp_millis())
}

fn damaged(error: impl std::fmt::Display) -> Error {
    Error::Damaged(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_markdown_header_gives_title_date_folder_and_people() {
        let mut meeting = ImportedMeeting::default();
        markdown(
            "---\ntitle: \"Kickoff\"\ndate: \"2026-01-31T14:30:00-03:00\"\nfolder: \"Clients/ACME\"\nparticipants: [\"Ana Lima <ana@acme.test>\", \"Bob\"]\n---\n\n# Kickoff\n\n**Plan**\n",
            &mut meeting,
        );
        assert_eq!(meeting.title, "Kickoff");
        assert_eq!(meeting.started_at, Some(1_769_880_600_000));
        assert_eq!(meeting.folders, ["Clients/ACME"]);
        assert_eq!(meeting.participants[0].email, "ana@acme.test");
        assert_eq!(meeting.participants[1].name, "Bob");
        assert_eq!(meeting.note, "**Plan**");
        assert_eq!(parse_date("03/04/2026"), None);
    }

    #[test]
    fn a_word_file_keeps_headings_lists_and_its_date() {
        let mut file = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in [
            (
                "word/document.xml",
                r#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Pauta</w:t></w:r></w:p><w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>Preço &amp; prazo</w:t></w:r></w:p></w:body></w:document>"#,
            ),
            (
                "docProps/core.xml",
                "<cp:coreProperties><dcterms:created>2026-01-31T17:30:00Z</dcterms:created></cp:coreProperties>",
            ),
        ] {
            file.start_file(name, options).unwrap();
            file.write_all(content.as_bytes()).unwrap();
        }
        let bytes = file.finish().unwrap().into_inner();
        let mut meeting = ImportedMeeting::default();
        docx(&bytes, &mut meeting).unwrap();
        assert_eq!(meeting.note, "## Pauta\n\n- Preço \\& prazo");
        assert_eq!(meeting.started_at, Some(1_769_880_600_000));
        assert!(matches!(
            docx(b"not a word file", &mut meeting),
            Err(Error::Damaged(_))
        ));
    }

    #[test]
    fn pdf_dates_and_broken_pdfs() {
        assert_eq!(
            parse_pdf_date("D:20260131143000-03'00'"),
            Some(1_769_880_600_000)
        );
        assert_eq!(parse_pdf_date("D:20260131173000Z"), Some(1_769_880_600_000));
        assert_eq!(parse_pdf_date("D:2026"), None);
        assert!(pdf(b"%PDF-1.4 broken", &mut ImportedMeeting::default()).is_err());
    }

    /// A one-page PDF with a line of text per entry; an empty one leaves a gap.
    fn pdf_file(lines: &[&str]) -> Vec<u8> {
        use pdf_extract::{Document, Object, Stream, dictionary};

        let mut document = Document::with_version("1.4");
        let mut content = String::from("BT /F1 12 Tf 14 TL 50 780 Td\n");
        for line in lines {
            content.push_str(&format!("({line}) Tj T*\n"));
        }
        content.push_str("ET");
        let content = document.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let font = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        let pages = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        });
        document.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
            }),
        );
        let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        let info = document.add_object(dictionary! {
            "CreationDate" => Object::string_literal("D:20260131143000-03'00'"),
        });
        document.trailer.set("Root", catalog);
        document.trailer.set("Info", info);
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_pdf_gives_its_text_date_and_transcript() {
        let mut note = ImportedMeeting::default();
        pdf(&pdf_file(&["The launch moves", "to May."]), &mut note).unwrap();
        assert_eq!(note.note, "The launch moves to May.");
        assert_eq!(note.started_at, Some(1_769_880_600_000));

        let mut transcript = ImportedMeeting::default();
        let lines = ["[00:00:05] Ana: Good morning.", "[00:01:02] Bob: Hello."];
        pdf(&pdf_file(&lines), &mut transcript).unwrap();
        assert_eq!(transcript.turns.len(), 2);
        assert_eq!(transcript.speakers[0].name, "Ana");
        assert_eq!(transcript.turns[1].start_ms, 62_000);
        assert_eq!(transcript.turns[1].text, "Hello.");
    }
}
