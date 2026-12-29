//! What changed in each version, from the notes that come with the app.

use std::sync::LazyLock;

use gpui::{
    AnyElement, Context, DismissEvent, EventEmitter, FontWeight, Render, ScrollHandle,
    SharedString, Window, div, prelude::*, px,
};

use super::{page::page_title, settings::ai::kit::rich_line};
use crate::{
    flags,
    i18n::{fill, language, tr},
    store::Store,
    ui::{
        a11y::Accessible,
        components::icon_button,
        theme::{Theme, radius, theme},
    },
};

include!(concat!(env!("OUT_DIR"), "/changelogs.rs"));

/// The version that last opened, to tell what a new one brought.
const LAST_SEEN: &str = "LastSeenVersion";

/// Every version with notes, the newest first.
static VERSIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut versions: Vec<_> = CHANGELOGS.iter().map(|(version, _)| *version).collect();
    versions.sort_by(|a, b| order(b).cmp(&order(a)));
    versions
});

/// A release comes after its previews.
fn order(version: &str) -> (Vec<u64>, bool, Vec<(u64, &str)>) {
    let (release, preview) = version.split_once('-').unwrap_or((version, ""));
    let number = |part: &str| part.parse().unwrap_or(0);
    (
        release.split('.').map(number).collect(),
        preview.is_empty(),
        preview
            .split('.')
            .map(|part| (number(part), part))
            .collect(),
    )
}

pub fn versions() -> &'static [&'static str] {
    &VERSIONS
}

pub fn installed() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The notes in the language of the interface, or in English.
fn notes_of(version: &str) -> Option<&'static str> {
    let (_, texts) = CHANGELOGS.iter().find(|(known, _)| *known == version)?;
    let of = |wanted| texts.iter().find(|(locale, _)| *locale == wanted);
    of(language()).or_else(|| of("en")).map(|(_, text)| *text)
}

#[derive(Debug, PartialEq)]
enum Block {
    Heading(usize, String),
    Text(String),
    /// How deep in the list it is.
    Item(usize, String),
    Banner {
        title: String,
        warns: bool,
        text: String,
    },
}

/// The body after the date and the summary, without pictures, which are on the
/// web.
fn blocks(text: &str) -> Vec<Block> {
    let text = text.trim();
    let body = text
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map_or(text, |(_, body)| body);
    let mut blocks = Vec::new();
    let mut fresh = true;
    let mut lines = body.lines();
    while let Some(line) = lines.next() {
        let words = line.trim();
        if words.is_empty() || words.starts_with("![") {
            fresh = true;
            continue;
        }
        if let Some(tag) = words.strip_prefix("<banner") {
            let of = |name: &str| {
                let (_, rest) = tag.split_once(&format!("{name}=\""))?;
                Some(rest.split_once('"')?.0.to_owned())
            };
            let inside: Vec<_> = lines
                .by_ref()
                .map(str::trim)
                .take_while(|line| !line.starts_with("</banner"))
                .collect();
            blocks.push(Block::Banner {
                title: of("title").unwrap_or_default(),
                warns: of("variant").as_deref() == Some("warning"),
                text: inside.join("\n").trim().to_owned(),
            });
            fresh = true;
            continue;
        }
        let depth = words.chars().take_while(|letter| *letter == '#').count();
        if depth > 0 {
            blocks.push(Block::Heading(depth, words[depth..].trim().to_owned()));
            fresh = true;
        } else if let Some(item) = words.strip_prefix("- ") {
            let indent = line.len() - line.trim_start().len();
            blocks.push(Block::Item(indent.div_ceil(2), item.to_owned()));
            fresh = false;
        } else {
            match blocks.last_mut() {
                Some(Block::Text(text) | Block::Item(_, text)) if !fresh => {
                    text.push(' ');
                    text.push_str(words);
                }
                _ => blocks.push(Block::Text(words.to_owned())),
            }
            fresh = false;
        }
    }
    blocks
}

/// The notes of a version as they are read.
pub fn body(version: &str, window: &Window) -> AnyElement {
    let colors = theme(window);
    let text = |view: gpui::Div| view.text_size(px(14.)).line_height(px(20.));
    let Some(notes) = notes_of(version) else {
        return text(div())
            .text_color(colors.text_muted)
            .child(tr("No changelog available for this version."))
            .into_any_element();
    };
    let blocks = blocks(notes).into_iter().enumerate();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .children(blocks.map(|(at, block)| {
            let id = format!("changelog-{at}");
            let line = |source: &str| rich_line(&id, source, colors.text_base, window);
            match block {
                Block::Heading(depth, title) => {
                    heading(depth, title, colors).when(at > 0, |view| view.mt_3())
                }
                Block::Text(source) => div().child(line(&source)),
                Block::Item(depth, source) => div()
                    .pl(px(8. + 20. * depth as f32))
                    .flex()
                    .gap_2()
                    .child("•")
                    .child(div().min_w_0().flex_1().child(line(&source))),
                Block::Banner {
                    title,
                    warns,
                    text: source,
                } => div()
                    .mb_2()
                    .px_5()
                    .py_4()
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(if warns {
                        colors.border_strong
                    } else {
                        colors.border_base
                    })
                    .bg(if warns { colors.layer_2 } else { colors.muted })
                    .when(!title.is_empty(), |view| {
                        view.child(heading(3, title, colors))
                    })
                    .child(line(&source)),
            }
        }))
        .map(text)
        .text_color(colors.text_base)
        .into_any_element()
}

fn heading(depth: usize, title: String, colors: Theme) -> gpui::Div {
    let size = if depth == 1 { 16. } else { 14. };
    div()
        .mb_1()
        .min_h_6()
        .text_size(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.text_strong)
        .child(title)
}

/// The version that is new since the app last opened, when it says what it
/// brought.
pub fn new_version(cx: &gpui::App) -> Option<SharedString> {
    seen(installed(), cx)
}

fn seen(version: &'static str, cx: &gpui::App) -> Option<SharedString> {
    let profile = cx.global::<Store>().profile();
    let last: Option<String> = flags::get(profile, LAST_SEEN);
    if last.as_deref() == Some(version) {
        return None;
    }
    if let Err(error) = flags::set(profile, LAST_SEEN, version) {
        tracing::warn!(%error, "could not remember the version");
        return None;
    }
    // A new install has nothing to compare with.
    last.and(notes_of(version)).map(|_| version.into())
}

/// The page of one version, over what was open.
pub struct Changelog {
    version: SharedString,
    scroll: ScrollHandle,
}

impl EventEmitter<DismissEvent> for Changelog {}

impl Changelog {
    pub fn new(version: SharedString) -> Self {
        Self {
            version,
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for Changelog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = fill(tr("What's new in {version}?"), "version", &self.version);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h_12()
                    .flex_shrink_0()
                    .pl_3()
                    .pr_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(page_title(title))
                    .child(
                        icon_button("close-changelog", tr("Close changelog"), "XIcon", window)
                            .debug_selector(|| "close-changelog".into())
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(
                div()
                    .id("changelog")
                    .a11y_group(gpui::Role::Group, tr("What's new"))
                    .mt_2()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px_3()
                    .pb_4()
                    .child(body(&self.version, window)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_version_comes_first() {
        let mut versions = [
            "0.9.0",
            "0.10.0-beta.2",
            "0.10.0",
            "0.10.0-beta.10",
            "0.10.1-beta.1",
        ];
        versions.sort_by(|a, b| order(b).cmp(&order(a)));
        assert_eq!(
            versions,
            [
                "0.10.1-beta.1",
                "0.10.0",
                "0.10.0-beta.10",
                "0.10.0-beta.2",
                "0.9.0"
            ]
        );
        assert!(super::versions().len() > 30);
        assert!(!super::versions().contains(&"AGENTS"));
    }

    #[test]
    fn notes_are_read_into_blocks() {
        let text = "---\ndate: \"2026-01-01\"\n---\n\n<banner title=\"Beta\" variant=\"warning\">\nMind the edges.\n</banner>\n\n## App\n\n![shot](https://a.b/c.png)\n\n- One\n  goes on\n  - Under\n\nLast\nwords";
        let item = |depth, text: &str| Block::Item(depth, text.into());
        assert_eq!(
            blocks(text),
            [
                Block::Banner {
                    title: "Beta".into(),
                    warns: true,
                    text: "Mind the edges.".into()
                },
                Block::Heading(2, "App".into()),
                item(0, "One goes on"),
                item(1, "Under"),
                Block::Text("Last words".into()),
            ]
        );
    }

    #[test]
    fn every_note_has_only_what_is_drawn() {
        for (version, texts) in CHANGELOGS {
            assert!(texts.iter().any(|(locale, _)| *locale == "en"), "{version}");
            for (locale, text) in *texts {
                for block in blocks(text) {
                    let (Block::Heading(_, text)
                    | Block::Text(text)
                    | Block::Item(_, text)
                    | Block::Banner { text, .. }) = block;
                    let odd = ["|", "> ", "```", "1. ", "<", "* "]
                        .iter()
                        .any(|start| text.starts_with(start));
                    assert!(!odd && !text.is_empty(), "{version} {locale}: {text}");
                }
            }
        }
    }

    #[gpui::test]
    fn only_an_update_tells_what_is_new(cx: &mut gpui::TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        cx.update(|cx| {
            cx.set_global(store);
            let newest = versions()[0];
            assert_eq!(seen(versions()[1], cx), None);
            assert_eq!(seen(newest, cx).as_deref(), Some(newest));
            assert_eq!(seen(newest, cx), None);
            // One without notes has nothing to show.
            assert_eq!(seen("99.0.0", cx), None);
        });
    }
}
