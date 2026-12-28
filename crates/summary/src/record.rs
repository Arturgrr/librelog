use serde_json::Value;

use crate::sections::{children, is_heading};
use crate::{collapse_js_whitespace, trim_js, utf16_len};

/// A hash of the summary's words. The leading title heading is left out, as
/// renaming the note rewrites it, and so are formatting and spacing, which
/// the editor may normalize without anyone editing the text. It is stored, so
/// it must stay equal to the desktop app's `summaryTextHash`.
pub fn text_hash(document: &Value, session_title: &str) -> String {
    let blocks = children(document);
    let body = match blocks.split_first() {
        Some((first, rest)) if is_title(first, session_title) => rest,
        _ => blocks,
    };
    let text = body.iter().map(node_text).collect::<Vec<_>>().join("\n");
    fnv1a(trim_js(&collapse_js_whitespace(&text)))
}

fn is_title(node: &Value, session_title: &str) -> bool {
    if !is_heading(node, 1) {
        return false;
    }
    let text = node_text(node);
    let text = trim_js(&text);
    text.is_empty() || text == trim_js(session_title)
}

fn node_text(node: &Value) -> String {
    if node["type"] == "text" {
        return node["text"].as_str().unwrap_or_default().to_owned();
    }
    children(node)
        .iter()
        .map(node_text)
        .collect::<Vec<_>>()
        .join(" ")
}

fn fnv1a(text: &str) -> String {
    let hash = text.encode_utf16().fold(0x811c_9dc5_u32, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    });
    format!("{}:{hash:x}", utf16_len(text))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn heading(text: &str) -> Value {
        json!({ "type": "heading", "attrs": { "level": 1 }, "content": [{ "type": "text", "text": text }] })
    }

    fn document(title: &str, body: Value) -> Value {
        json!({ "type": "doc", "content": [heading(title), heading("Decisions"), body] })
    }

    fn paragraph(content: Value) -> Value {
        json!({ "type": "paragraph", "content": content })
    }

    #[test]
    fn matches_the_hashes_the_desktop_app_stored() {
        let body = paragraph(json!([
            { "type": "text", "text": "Ship 🚀 on " },
            { "type": "text", "text": "sexta-feira", "marks": [{ "type": "bold" }] }
        ]));
        assert_eq!(
            text_hash(&document("Planning", body), "Planning"),
            "32:dcf68ad3"
        );
        assert_eq!(text_hash(&json!({ "type": "doc" }), ""), "0:811c9dc5");
    }

    #[test]
    fn tells_edited_text_from_renames_and_formatting() {
        let generated = document(
            "Planning",
            paragraph(json!([
                { "type": "text", "text": "Ship on" },
                { "type": "text", "text": "Friday", "marks": [{ "type": "bold" }] }
            ])),
        );
        let restyled = document(
            "Q3 planning",
            paragraph(json!([{ "type": "text", "text": "Ship  on Friday " }])),
        );
        let edited = document(
            "Planning",
            paragraph(json!([{ "type": "text", "text": "Ship on Monday" }])),
        );

        let hash = text_hash(&generated, " Planning ");
        assert_eq!(text_hash(&restyled, "Q3 planning"), hash);
        assert_ne!(text_hash(&edited, "Planning"), hash);
        assert_ne!(text_hash(&generated, "Another title"), hash);
    }
}
