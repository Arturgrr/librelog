//! A Word (.docx) export written by hand: a docx is a zip of a few XML parts,
//! and the notes only need headings, paragraphs, inline styles, lists, quotes,
//! code, links and simple tables, so a document library would add far more
//! than it saves.

use std::io::{Cursor, Write};
use std::path::Path;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use zip::write::SimpleFileOptions;

use crate::{Error, ExportInput};

pub fn export_docx(path: impl AsRef<Path>, input: impl Into<ExportInput>) -> Result<(), Error> {
    let bytes = build_docx(&input.into())?;
    std::fs::write(path.as_ref(), bytes)?;
    Ok(())
}

pub fn build_docx(input: &ExportInput) -> Result<Vec<u8>, Error> {
    let mut doc = DocxWriter::default();
    write_body(&mut doc, input);

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let parts: [(&str, String); 6] = [
        ("[Content_Types].xml", CONTENT_TYPES.to_string()),
        ("_rels/.rels", ROOT_RELS.to_string()),
        ("word/document.xml", doc.document_xml()),
        ("word/styles.xml", STYLES.to_string()),
        ("word/numbering.xml", doc.numbering_xml()),
        ("word/_rels/document.xml.rels", doc.relationships_xml()),
    ];
    for (name, content) in parts {
        zip.start_file(name, options).map_err(zip_error)?;
        zip.write_all(content.as_bytes())?;
    }
    Ok(zip.finish().map_err(zip_error)?.into_inner())
}

fn zip_error(error: zip::result::ZipError) -> Error {
    Error::Docx(error.to_string())
}

fn write_body(doc: &mut DocxWriter, input: &ExportInput) {
    let memo = input
        .memo_md
        .as_deref()
        .filter(|memo| !memo.trim().is_empty());
    let summary = Some(input.enhanced_md.as_str()).filter(|summary| !summary.trim().is_empty());
    let transcript = input
        .transcript
        .as_ref()
        .filter(|transcript| !transcript.items.is_empty());

    if let Some(metadata) = &input.metadata {
        doc.styled_paragraph("Title", &metadata.title);
        let when = match metadata.duration.as_deref() {
            Some(duration) if !duration.is_empty() => {
                format!("{} · {}", metadata.created_at, duration)
            }
            _ => metadata.created_at.clone(),
        };
        if !when.is_empty() {
            doc.styled_paragraph("Subtitle", &when);
        }
        if let Some(event) = metadata.event_title.as_deref().filter(|e| !e.is_empty()) {
            doc.labelled_paragraph("Meeting", event);
        }
        if !metadata.participants.is_empty() {
            doc.labelled_paragraph("Participants", &metadata.participants.join(", "));
        }
    }

    // Section headings take level 1, so the notes' own headings move down a
    // level to stay nested under them, as in the PDF export.
    if let Some(memo) = memo {
        doc.styled_paragraph("Heading1", "Memo");
        doc.markdown(memo, 1);
    }
    if let Some(summary) = summary {
        doc.styled_paragraph("Heading1", "Summary");
        doc.markdown(summary, 1);
    }
    if let Some(transcript) = transcript {
        doc.styled_paragraph("Heading1", "Transcript");
        for item in &transcript.items {
            let speaker = item.speaker.as_deref().unwrap_or("Unknown");
            doc.labelled_paragraph(speaker, &item.text);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct RunStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

#[derive(Default)]
struct Paragraph {
    style: Option<&'static str>,
    numbering: Option<(usize, usize)>,
    indent_level: Option<usize>,
    runs: String,
}

struct ListState {
    num_id: usize,
}

#[derive(Default)]
struct DocxWriter {
    body: String,
    paragraph: Option<Paragraph>,
    /// One `w:num` per list, so every ordered list starts again at its own
    /// first number; `true` marks ordered lists.
    lists: Vec<(bool, u64)>,
    links: Vec<String>,
}

impl DocxWriter {
    fn styled_paragraph(&mut self, style: &'static str, text: &str) {
        self.flush();
        self.paragraph = Some(Paragraph {
            style: Some(style),
            ..Default::default()
        });
        self.text(text, RunStyle::default());
        self.flush();
    }

    fn labelled_paragraph(&mut self, label: &str, text: &str) {
        self.flush();
        self.paragraph = Some(Paragraph::default());
        self.text(
            &format!("{label}: "),
            RunStyle {
                bold: true,
                ..Default::default()
            },
        );
        self.text(text, RunStyle::default());
        self.flush();
    }

    fn open(&mut self, paragraph: Paragraph) {
        self.flush();
        self.paragraph = Some(paragraph);
    }

    fn ensure_open(&mut self, fallback: impl FnOnce() -> Paragraph) {
        if self.paragraph.is_none() {
            self.paragraph = Some(fallback());
        }
    }

    fn flush(&mut self) {
        let Some(paragraph) = self.paragraph.take() else {
            return;
        };
        self.body.push_str("<w:p>");
        let mut properties = String::new();
        if let Some(style) = paragraph.style {
            properties.push_str(&format!(r#"<w:pStyle w:val="{style}"/>"#));
        }
        if let Some((num_id, level)) = paragraph.numbering {
            properties.push_str(&format!(
                r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num_id}"/></w:numPr>"#
            ));
        } else if let Some(level) = paragraph.indent_level {
            properties.push_str(&format!(r#"<w:ind w:left="{}"/>"#, 720 * (level + 1)));
        }
        if !properties.is_empty() {
            self.body.push_str(&format!("<w:pPr>{properties}</w:pPr>"));
        }
        self.body.push_str(&paragraph.runs);
        self.body.push_str("</w:p>");
    }

    fn text(&mut self, text: &str, style: RunStyle) {
        self.ensure_open(Paragraph::default);
        let runs = &mut self.paragraph.as_mut().expect("opened above").runs;
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                runs.push_str("<w:r><w:br/></w:r>");
            }
            if !line.is_empty() {
                runs.push_str(&run_xml(line, style));
            }
        }
    }

    fn raw_runs(&mut self, xml: &str) {
        self.ensure_open(Paragraph::default);
        self.paragraph
            .as_mut()
            .expect("opened above")
            .runs
            .push_str(xml);
    }

    fn new_list(&mut self, start: Option<u64>) -> usize {
        self.lists.push((start.is_some(), start.unwrap_or(1)));
        // numId 0 means "no numbering" in Word, so ids start at 1.
        self.lists.len()
    }

    fn link_id(&mut self, url: &str) -> String {
        self.links.push(url.to_string());
        // rId1 and rId2 are the styles and numbering parts.
        format!("rId{}", self.links.len() + 2)
    }

    fn markdown(&mut self, md: &str, heading_offset: usize) {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);

        let mut style = RunStyle::default();
        let mut lists: Vec<ListState> = Vec::new();
        let mut quote_depth = 0usize;
        let mut in_code_block = false;
        let mut in_table_head = false;
        let mut link_open = false;

        let body_paragraph = |lists: &[ListState], quote_depth: usize| Paragraph {
            style: if quote_depth > 0 { Some("Quote") } else { None },
            indent_level: lists.len().checked_sub(1),
            ..Default::default()
        };

        for event in Parser::new_ext(md, options) {
            match event {
                Event::Start(Tag::Heading { level, .. }) => self.open(Paragraph {
                    style: Some(heading_style(level, heading_offset)),
                    ..Default::default()
                }),
                Event::End(TagEnd::Heading(_)) => self.flush(),
                Event::Start(Tag::Paragraph) => {
                    let paragraph = body_paragraph(&lists, quote_depth);
                    self.ensure_open(|| paragraph);
                }
                Event::End(TagEnd::Paragraph) => self.flush(),
                Event::Start(Tag::BlockQuote(_)) => {
                    self.flush();
                    quote_depth += 1;
                }
                Event::End(TagEnd::BlockQuote(_)) => {
                    self.flush();
                    quote_depth = quote_depth.saturating_sub(1);
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    in_code_block = true;
                    self.open(Paragraph {
                        style: Some("Code"),
                        ..Default::default()
                    });
                }
                Event::End(TagEnd::CodeBlock) => {
                    in_code_block = false;
                    // Fenced code ends with a newline that would become an
                    // empty trailing line.
                    if let Some(paragraph) = self.paragraph.as_mut()
                        && let Some(stripped) = paragraph.runs.strip_suffix("<w:r><w:br/></w:r>")
                    {
                        paragraph.runs = stripped.to_string();
                    }
                    self.flush();
                }
                Event::Start(Tag::List(start)) => {
                    self.flush();
                    let num_id = self.new_list(start);
                    lists.push(ListState { num_id });
                }
                Event::End(TagEnd::List(_)) => {
                    self.flush();
                    lists.pop();
                }
                Event::Start(Tag::Item) => {
                    let level = lists.len().saturating_sub(1);
                    let num_id = lists.last().map_or(0, |list| list.num_id);
                    self.open(Paragraph {
                        style: Some("ListParagraph"),
                        numbering: Some((num_id, level.min(8))),
                        ..Default::default()
                    });
                }
                Event::End(TagEnd::Item) => self.flush(),
                Event::TaskListMarker(checked) => {
                    self.text(if checked { "☑ " } else { "☐ " }, style);
                }
                Event::Start(Tag::Strong) => style.bold = true,
                Event::End(TagEnd::Strong) => style.bold = false,
                Event::Start(Tag::Emphasis) => style.italic = true,
                Event::End(TagEnd::Emphasis) => style.italic = false,
                Event::Start(Tag::Strikethrough) => style.strike = true,
                Event::End(TagEnd::Strikethrough) => style.strike = false,
                Event::Start(Tag::Link { dest_url, .. }) => {
                    let id = self.link_id(&dest_url);
                    let paragraph = body_paragraph(&lists, quote_depth);
                    self.ensure_open(|| paragraph);
                    self.raw_runs(&format!(r#"<w:hyperlink r:id="{id}">"#));
                    link_open = true;
                }
                Event::End(TagEnd::Link) => {
                    if link_open {
                        self.raw_runs("</w:hyperlink>");
                        link_open = false;
                    }
                }
                Event::Text(text) => {
                    let run_style = if in_code_block {
                        RunStyle {
                            code: true,
                            ..style
                        }
                    } else {
                        style
                    };
                    if !in_code_block {
                        let paragraph = body_paragraph(&lists, quote_depth);
                        self.ensure_open(|| paragraph);
                    }
                    if link_open {
                        self.raw_runs(&hyperlink_run_xml(&text, run_style));
                    } else {
                        self.text(&text, run_style);
                    }
                }
                Event::Code(text) => self.text(
                    &text,
                    RunStyle {
                        code: true,
                        ..style
                    },
                ),
                Event::SoftBreak => self.text(" ", style),
                Event::HardBreak => self.raw_runs("<w:r><w:br/></w:r>"),
                Event::Rule => {
                    self.open(Paragraph {
                        style: Some("Rule"),
                        ..Default::default()
                    });
                    self.flush();
                }
                Event::Start(Tag::Table(_)) => {
                    self.flush();
                    self.body.push_str(
                        r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/></w:tblPr>"#,
                    );
                }
                Event::End(TagEnd::Table) => self.body.push_str("</w:tbl>"),
                Event::Start(Tag::TableHead) => {
                    in_table_head = true;
                    self.body.push_str("<w:tr>");
                }
                Event::End(TagEnd::TableHead) => {
                    in_table_head = false;
                    self.body.push_str("</w:tr>");
                }
                Event::Start(Tag::TableRow) => self.body.push_str("<w:tr>"),
                Event::End(TagEnd::TableRow) => self.body.push_str("</w:tr>"),
                Event::Start(Tag::TableCell) => {
                    self.body.push_str("<w:tc>");
                    // A cell must hold a paragraph even when it is empty.
                    self.paragraph = Some(Paragraph::default());
                    style.bold = in_table_head;
                }
                Event::End(TagEnd::TableCell) => {
                    self.flush();
                    style.bold = false;
                    self.body.push_str("</w:tc>");
                }
                // Notes are not HTML, so tags typed in them are kept as the
                // words they were.
                Event::InlineHtml(html) | Event::Html(html) => self.text(&html, style),
                // Images and footnotes have no Word counterpart worth the
                // weight; an image's alt text still comes through as Text.
                _ => {}
            }
        }
        self.flush();
    }

    fn document_xml(&mut self) -> String {
        self.flush();
        format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
                r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
                "<w:body>{}",
                r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>"#,
                r#"<w:pgMar w:top="1361" w:right="1247" w:bottom="1361" w:left="1247" w:header="708" w:footer="708" w:gutter="0"/>"#,
                "</w:sectPr></w:body></w:document>"
            ),
            self.body
        )
    }

    fn numbering_xml(&self) -> String {
        let mut xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        );
        xml.push_str(&abstract_numbering(0, false));
        xml.push_str(&abstract_numbering(1, true));
        for (index, (ordered, start)) in self.lists.iter().enumerate() {
            let num_id = index + 1;
            xml.push_str(&format!(
                r#"<w:num w:numId="{num_id}"><w:abstractNumId w:val="{}"/>"#,
                u8::from(*ordered)
            ));
            if *ordered {
                xml.push_str(&format!(
                    r#"<w:lvlOverride w:ilvl="0"><w:startOverride w:val="{start}"/></w:lvlOverride>"#
                ));
            }
            xml.push_str("</w:num>");
        }
        xml.push_str("</w:numbering>");
        xml
    }

    fn relationships_xml(&self) -> String {
        let mut xml = String::from(concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
            r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>"#,
        ));
        for (index, url) in self.links.iter().enumerate() {
            xml.push_str(&format!(
                r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{}" TargetMode="External"/>"#,
                index + 3,
                escape_xml(url)
            ));
        }
        xml.push_str("</Relationships>");
        xml
    }
}

fn heading_style(level: HeadingLevel, offset: usize) -> &'static str {
    let level = match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    };
    match (level + offset).min(6) {
        1 => "Heading1",
        2 => "Heading2",
        3 => "Heading3",
        4 => "Heading4",
        5 => "Heading5",
        _ => "Heading6",
    }
}

fn run_properties(style: RunStyle) -> String {
    let mut properties = String::new();
    if style.code {
        properties.push_str(r#"<w:rStyle w:val="CodeChar"/>"#);
    }
    if style.bold {
        properties.push_str("<w:b/>");
    }
    if style.italic {
        properties.push_str("<w:i/>");
    }
    if style.strike {
        properties.push_str("<w:strike/>");
    }
    properties
}

fn run_xml(text: &str, style: RunStyle) -> String {
    let properties = run_properties(style);
    let properties = if properties.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{properties}</w:rPr>")
    };
    format!(
        r#"<w:r>{properties}<w:t xml:space="preserve">{}</w:t></w:r>"#,
        escape_xml(text)
    )
}

fn hyperlink_run_xml(text: &str, style: RunStyle) -> String {
    let properties = run_properties(style);
    format!(
        r#"<w:r><w:rPr><w:rStyle w:val="Hyperlink"/>{properties}</w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#,
        escape_xml(text)
    )
}

fn abstract_numbering(id: u8, ordered: bool) -> String {
    let mut xml = format!(
        r#"<w:abstractNum w:abstractNumId="{id}"><w:multiLevelType w:val="hybridMultilevel"/>"#
    );
    for level in 0..9 {
        let (format, text) = if ordered {
            ("decimal", format!("%{}.", level + 1))
        } else {
            ("bullet", ["•", "◦", "▪"][level % 3].to_string())
        };
        xml.push_str(&format!(
            r#"<w:lvl w:ilvl="{level}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#,
            720 * (level + 1)
        ));
    }
    xml.push_str("</w:abstractNum>");
    xml
}

/// Escapes text for XML and drops the control characters XML 1.0 forbids,
/// which would otherwise make Word refuse the whole file.
fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t' | '\n' | '\r' => escaped.push(character),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => escaped.push(c),
        }
    }
    escaped
}

const CONTENT_TYPES: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
    r#"<Default Extension="xml" ContentType="application/xml"/>"#,
    r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
    r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#,
    "</Types>"
);

const ROOT_RELS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
    "</Relationships>"
);

const STYLES: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault>"#,
    r#"<w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="80"/></w:pPr><w:rPr><w:b/><w:sz w:val="48"/><w:szCs w:val="48"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Subtitle"><w:name w:val="Subtitle"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:color w:val="57534E"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="360" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="34"/><w:szCs w:val="34"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="80"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="200" w:after="60"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading4"><w:name w:val="heading 4"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="3"/></w:pPr><w:rPr><w:b/><w:i/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading5"><w:name w:val="heading 5"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="4"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading6"><w:name w:val="heading 6"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="5"/></w:pPr><w:rPr><w:i/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="40"/><w:contextualSpacing/></w:pPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:pBdr><w:left w:val="single" w:sz="12" w:space="8" w:color="8A7D69"/></w:pBdr><w:ind w:left="360"/></w:pPr><w:rPr><w:i/><w:color w:val="57534E"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="F2F0ED"/><w:spacing w:after="120" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/><w:sz w:val="18"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Rule"><w:name w:val="Horizontal Rule"/><w:basedOn w:val="Normal"/><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="6" w:space="1" w:color="E5E5E3"/></w:pBdr></w:pPr></w:style>"#,
    r#"<w:style w:type="character" w:styleId="CodeChar"><w:name w:val="Code Char"/><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/><w:sz w:val="19"/><w:shd w:val="clear" w:color="auto" w:fill="F2F0ED"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>"#,
    r#"<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:tblPr><w:tblBorders>"#,
    r#"<w:top w:val="single" w:sz="4" w:space="0" w:color="C4C4C4"/><w:left w:val="single" w:sz="4" w:space="0" w:color="C4C4C4"/>"#,
    r#"<w:bottom w:val="single" w:sz="4" w:space="0" w:color="C4C4C4"/><w:right w:val="single" w:sz="4" w:space="0" w:color="C4C4C4"/>"#,
    r#"<w:insideH w:val="single" w:sz="4" w:space="0" w:color="C4C4C4"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="C4C4C4"/>"#,
    r#"</w:tblBorders><w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#,
    "</w:styles>"
);

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;
    use crate::{ExportMetadata, Transcript, TranscriptItem};

    fn read_part(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut part = archive.by_name(name).unwrap();
        let mut content = String::new();
        part.read_to_string(&mut content).unwrap();
        content
    }

    fn sample_input() -> ExportInput {
        ExportInput {
            enhanced_md: concat!(
                "# Decisions\n\n",
                "We ship **on Friday** and keep _the beta_ open.\n\n",
                "- First & foremost\n  - Nested <point>\n- Second\n\n",
                "1. Draft\n2. Review\n\n",
                "See [the plan](https://example.com/plan?a=1&b=2).\n"
            )
            .into(),
            memo_md: Some("Bring the numbers.".into()),
            transcript: Some(Transcript {
                items: vec![
                    TranscriptItem {
                        speaker: Some("Ana".into()),
                        text: "Let's start.".into(),
                    },
                    TranscriptItem {
                        speaker: None,
                        text: "Sounds good\u{1}".into(),
                    },
                ],
            }),
            metadata: Some(ExportMetadata {
                title: "Weekly sync".into(),
                created_at: "December 21, 2026".into(),
                participants: vec!["Ana".into(), "Bruno".into()],
                event_title: None,
                duration: Some("32m".into()),
            }),
        }
    }

    #[test]
    fn writes_a_word_package_with_the_note_sections() {
        let bytes = build_docx(&sample_input()).unwrap();
        let archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let mut names: Vec<_> = archive.file_names().collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "[Content_Types].xml",
                "_rels/.rels",
                "word/_rels/document.xml.rels",
                "word/document.xml",
                "word/numbering.xml",
                "word/styles.xml",
            ]
        );

        let document = read_part(&bytes, "word/document.xml");
        assert!(document.contains(
            r#"<w:pStyle w:val="Title"/></w:pPr><w:r><w:t xml:space="preserve">Weekly sync</w:t>"#
        ));
        assert!(document.contains("December 21, 2026 · 32m"));
        assert!(document.contains("Ana, Bruno"));
        // Section headings, then the note's own heading one level down.
        assert!(document.contains(
            r#"<w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t xml:space="preserve">Memo</w:t>"#
        ));
        assert!(document.contains(
            r#"<w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t xml:space="preserve">Decisions</w:t>"#
        ));
        assert!(document.contains(
            r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">on Friday</w:t></w:r>"#
        ));
        assert!(document.contains(
            r#"<w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">the beta</w:t></w:r>"#
        ));
        assert!(document.contains("First &amp; foremost"));
        assert!(document.contains("&lt;point&gt;"));
        assert!(document.contains(r#"<w:ilvl w:val="1"/><w:numId w:val="2"/>"#));
        assert!(document.contains(r#"<w:hyperlink r:id="rId3">"#));
        assert!(document.contains(r#"<w:t xml:space="preserve">Ana: </w:t>"#));
        assert!(document.contains(r#"<w:t xml:space="preserve">Unknown: </w:t>"#));
        assert!(
            document.contains("Sounds good</w:t>"),
            "control characters are dropped"
        );

        let numbering = read_part(&bytes, "word/numbering.xml");
        assert!(numbering.contains(r#"<w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/>"#));

        let relationships = read_part(&bytes, "word/_rels/document.xml.rels");
        assert!(
            relationships
                .contains(r#"Target="https://example.com/plan?a=1&amp;b=2" TargetMode="External""#)
        );
    }

    #[test]
    fn every_part_is_well_formed_xml() {
        let bytes = build_docx(&sample_input()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        for index in 0..archive.len() {
            let mut part = archive.by_index(index).unwrap();
            let mut content = String::new();
            part.read_to_string(&mut content).unwrap();
            assert_balanced(&content, part.name());
        }
    }

    #[test]
    fn tables_and_code_blocks_become_word_structures() {
        let input = ExportInput {
            enhanced_md: "| Owner | Task |\n| --- | --- |\n| Ana | Ship |\n\n```\nlet a = 1;\nlet b = 2;\n```\n".into(),
            memo_md: None,
            transcript: None,
            metadata: None,
        };
        let document = read_part(&build_docx(&input).unwrap(), "word/document.xml");
        assert!(document.contains(r#"<w:tblStyle w:val="TableGrid"/>"#));
        assert!(document.contains(r#"<w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Owner</w:t></w:r></w:p></w:tc>"#));
        assert!(
            document.contains(
                r#"<w:tc><w:p><w:r><w:t xml:space="preserve">Ana</w:t></w:r></w:p></w:tc>"#
            )
        );
        assert!(document.contains(r#"let a = 1;</w:t></w:r><w:r><w:br/></w:r><w:r><w:rPr><w:rStyle w:val="CodeChar"/></w:rPr><w:t xml:space="preserve">let b = 2;</w:t></w:r></w:p>"#));
        assert_balanced(&document, "word/document.xml");
    }

    /// A minimal well-formedness check: every element that opens also closes
    /// in order, which is what a broken writer gets wrong first.
    fn assert_balanced(xml: &str, name: &str) {
        let mut stack: Vec<&str> = Vec::new();
        let mut rest = xml;
        while let Some(start) = rest.find('<') {
            let end = rest[start..].find('>').expect("unclosed tag") + start;
            let tag = &rest[start + 1..end];
            rest = &rest[end + 1..];
            if tag.starts_with('?') || tag.ends_with('/') {
                continue;
            }
            if let Some(closing) = tag.strip_prefix('/') {
                assert_eq!(
                    stack.pop(),
                    Some(closing),
                    "{name}: mismatched </{closing}>"
                );
            } else {
                stack.push(tag.split_whitespace().next().unwrap());
            }
        }
        assert!(stack.is_empty(), "{name}: unclosed {stack:?}");
    }
}
