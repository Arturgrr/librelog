use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use anlg_template_app::Transcript;
use regex::Regex;
use serde_json::{Value, json};

use crate::{trim_end_js, trim_js, utf16_len};

const NOTE_ID: &str = "note";
const EXCERPT_MAX_LENGTH: usize = 280;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Transcript {
        start_ms: Option<i64>,
        excerpt: String,
    },
    Note,
}

/// What each source id in the summary prompt stands for.
pub type Sources = HashMap<String, Source>;

pub fn collect_sources(transcripts: &[Transcript], has_note: bool) -> Sources {
    let mut sources = Sources::new();
    for segment in transcripts.iter().flat_map(|t| &t.segments) {
        let Some(id) = segment.id.as_ref().filter(|id| !id.is_empty()) else {
            continue;
        };
        let line = format!("{}: {}", segment.speaker, segment.text);
        let source = Source::Transcript {
            start_ms: segment.start_ms,
            excerpt: shorten(trim_js(&line)),
        };
        sources.insert(id.clone(), source);
    }
    if has_note {
        sources.insert(NOTE_ID.to_owned(), Source::Note);
    }
    sources
}

/// Turns the model's `[s4]` and `[note]` markers into `sourceRef` nodes.
/// Markers naming an id the prompt did not contain are dropped.
pub fn attach_sources(mut document: Value, sources: &Sources) -> Value {
    attach_to_children(&mut document, sources);
    document
}

pub fn strip_markers(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut end = 0;
    for code in code_regex().find_iter(text) {
        stripped.push_str(&marker_regex().replace_all(&text[end..code.start()], ""));
        stripped.push_str(code.as_str());
        end = code.end();
    }
    stripped.push_str(&marker_regex().replace_all(&text[end..], ""));
    stripped
}

fn attach_to_children(node: &mut Value, sources: &Sources) {
    if node["type"] == "codeBlock" {
        return;
    }
    let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) else {
        return;
    };
    for mut child in std::mem::take(content) {
        if child["type"] == "text" {
            content.extend(split_markers(child, sources));
        } else {
            attach_to_children(&mut child, sources);
            content.push(child);
        }
    }
}

fn split_markers(node: Value, sources: &Sources) -> Vec<Value> {
    let text = node["text"].as_str().unwrap_or_default();
    if is_code(&node) || !marker_regex().is_match(text) {
        return vec![node];
    }

    let mut nodes = Vec::new();
    let mut end = 0;
    for marker in marker_regex().captures_iter(text) {
        let (whole, [ids]) = marker.extract();
        let start = marker.get_match().start();
        nodes.extend(text_node(&node, &text[end..start]));
        end = start + whole.len();
        let mut seen = HashSet::new();
        nodes.extend(
            ids.split(',')
                .map(trim_js)
                .filter(|id| seen.insert(*id))
                .filter_map(|id| sources.get(id))
                .map(source_node),
        );
    }
    nodes.extend(text_node(&node, &text[end..]));
    nodes
}

fn is_code(node: &Value) -> bool {
    node["marks"]
        .as_array()
        .is_some_and(|marks| marks.iter().any(|mark| mark["type"] == "code"))
}

fn text_node(original: &Value, text: &str) -> Option<Value> {
    if text.is_empty() {
        return None;
    }
    let mut node = original.clone();
    node["text"] = text.into();
    Some(node)
}

fn source_node(source: &Source) -> Value {
    let attrs = match source {
        Source::Transcript { start_ms, excerpt } => {
            json!({ "source": "transcript", "startMs": start_ms, "excerpt": excerpt })
        }
        Source::Note => json!({ "source": "note", "startMs": null, "excerpt": null }),
    };
    json!({ "type": "sourceRef", "attrs": attrs })
}

fn shorten(excerpt: &str) -> String {
    if utf16_len(excerpt) <= EXCERPT_MAX_LENGTH {
        return excerpt.to_owned();
    }
    let mut length = 0;
    let kept = excerpt
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length < EXCERPT_MAX_LENGTH
        })
        .collect::<String>();
    format!("{}…", trim_end_js(&kept))
}

fn marker_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"[ \t]*\[((?:s[0-9]+|note)(?:[ \t]*,[ \t]*(?:s[0-9]+|note))*)\]")
            .expect("source marker regex is valid")
    })
}

fn code_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?s)```.*?(?:```|$)|~~~.*?(?:~~~|$)|`[^`\n]*`").expect("code regex is valid")
    })
}

#[cfg(test)]
mod tests {
    use anlg_template_app::Segment;

    use super::*;

    fn sources_of(text: &str) -> Sources {
        let segment = |id: Option<&str>| Segment {
            text: text.to_owned(),
            speaker: "Alice".to_owned(),
            start_ms: Some(754_000),
            id: id.map(str::to_owned),
        };
        let transcript = Transcript {
            segments: vec![segment(Some("s1")), segment(None)],
            started_at: None,
            ended_at: None,
            now_ms: None,
        };
        collect_sources(&[transcript], true)
    }

    fn excerpt_of(text: &str) -> String {
        match &sources_of(text)["s1"] {
            Source::Transcript { excerpt, .. } => excerpt.clone(),
            Source::Note => panic!("s1 is a transcript line"),
        }
    }

    #[test]
    fn hides_markers_outside_code() {
        assert_eq!(
            strip_markers("- Ship Friday [s1][s2, note]\n- Plain [x1]"),
            "- Ship Friday\n- Plain [x1]"
        );
        let code = "`a [s1]`\n~~~\nb [s1]\n~~~\n```\nc [s1]";
        assert_eq!(strip_markers(code), code);
    }

    #[test]
    fn collects_the_lines_with_an_id_and_the_note() {
        let sources = sources_of("Friday works");
        assert_eq!(sources.len(), 2);
        assert_eq!(sources["note"], Source::Note);
        assert_eq!(
            sources["s1"],
            Source::Transcript {
                start_ms: Some(754_000),
                excerpt: "Alice: Friday works".to_owned(),
            }
        );
    }

    #[test]
    fn shortens_a_long_excerpt_by_its_utf16_length() {
        assert_eq!(utf16_len(&excerpt_of(&"x".repeat(273))), 280);
        assert!(!excerpt_of(&"x".repeat(273)).ends_with('…'));
        assert_eq!(
            excerpt_of(&"x".repeat(274)),
            format!("Alice: {}…", "x".repeat(272))
        );
        assert_eq!(
            excerpt_of(&"😀".repeat(200)),
            format!("Alice: {}…", "😀".repeat(136))
        );
    }

    #[test]
    fn turns_known_ids_into_references_and_drops_unknown_ones() {
        let document = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [
                { "type": "text", "text": "Ship", "marks": [{ "type": "bold" }] },
                { "type": "text", "text": " Friday [s1, note, s1][s9]." }
            ] },
            { "type": "paragraph", "content": [
                { "type": "text", "text": "[s1]", "marks": [{ "type": "code" }] }
            ] },
            { "type": "codeBlock", "content": [{ "type": "text", "text": "[s1]" }] }
        ] });

        let attached = attach_sources(document.clone(), &sources_of("Friday works"));

        assert_eq!(
            attached["content"][0]["content"],
            json!([
                { "type": "text", "text": "Ship", "marks": [{ "type": "bold" }] },
                { "type": "text", "text": " Friday" },
                { "type": "sourceRef", "attrs": {
                    "source": "transcript", "startMs": 754_000, "excerpt": "Alice: Friday works"
                } },
                { "type": "sourceRef", "attrs": {
                    "source": "note", "startMs": null, "excerpt": null
                } },
                { "type": "text", "text": "." }
            ])
        );
        assert_eq!(attached["content"][1], document["content"][1]);
        assert_eq!(attached["content"][2], document["content"][2]);
    }

    #[test]
    fn leaves_a_summary_without_markers_unchanged() {
        let document = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": "Ship Friday" }] },
            { "type": "paragraph" }
        ] });
        assert_eq!(
            attach_sources(document.clone(), &sources_of("Friday works")),
            document
        );
    }
}
