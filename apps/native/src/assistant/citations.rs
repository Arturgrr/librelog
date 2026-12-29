use std::sync::LazyLock;

use regex::{Captures, Regex};

static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"```[\s\S]*?(?:```|$)|~~~[\s\S]*?(?:~~~|$)|`[^`\n]*`").expect("a pattern")
});
static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([ \t]*)\[m:([A-Za-z0-9][A-Za-z0-9_-]*)(?:@(?:(\d{1,2}):)?(\d{1,3}):([0-5]\d))?\]")
        .expect("a pattern")
});

/// A place in a meeting that an answer points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    pub note: String,
    pub ms: Option<i64>,
}

pub fn format_time(ms: i64) -> String {
    let seconds = ms.max(0) / 1_000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn outside_code(text: &str, mut map: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for code in CODE.find_iter(text) {
        out.push_str(&map(&text[at..code.start()]));
        out.push_str(code.as_str());
        at = code.end();
    }
    out.push_str(&map(&text[at..]));
    out
}

/// The text with each marker of a source as a link `[1](#cite-1)`, and the
/// sources in order. What is not a complete marker stays as text.
pub fn link(text: &str) -> (String, Vec<Citation>) {
    let mut sources: Vec<Citation> = Vec::new();
    let linked = outside_code(text, |prose| {
        MARKER
            .replace_all(prose, |found: &Captures| {
                let number = |at: usize| -> i64 {
                    found
                        .get(at)
                        .map_or(0, |it| it.as_str().parse().unwrap_or(0))
                };
                let source = Citation {
                    note: found[2].to_owned(),
                    ms: found
                        .get(5)
                        .map(|_| ((number(3) * 60 + number(4)) * 60 + number(5)) * 1_000),
                };
                let label = sources
                    .iter()
                    .position(|known| *known == source)
                    .unwrap_or_else(|| {
                        sources.push(source);
                        sources.len() - 1
                    })
                    + 1;
                format!("{}[{label}](#cite-{label})", &found[1])
            })
            .into_owned()
    });
    (linked, sources)
}

pub fn strip(text: &str) -> String {
    outside_code(text, |prose| MARKER.replace_all(prose, "").into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_become_numbered_links_outside_code() {
        let text = "Ana said so [m:n-1@01:05], twice [m:n-1@01:05][m:n2@1:02:03]. \
                    `[m:n1]` [m:n1] [m:broken@9]";
        let (linked, sources) = link(text);
        assert_eq!(
            linked,
            "Ana said so [1](#cite-1), twice [1](#cite-1)[2](#cite-2). `[m:n1]` [3](#cite-3) [m:broken@9]"
        );
        let source = |note: &str, ms| Citation {
            note: note.into(),
            ms,
        };
        assert_eq!(
            sources,
            [
                source("n-1", Some(65_000)),
                source("n2", Some(3_723_000)),
                source("n1", None),
            ]
        );
        assert_eq!(strip(text), "Ana said so, twice. `[m:n1]` [m:broken@9]");
        assert_eq!(format_time(3_725_000), "62:05");
    }
}
