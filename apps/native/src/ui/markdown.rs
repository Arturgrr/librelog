//! Shows a text in Markdown, as the answers of the assistant are.

use std::{ops::Range, rc::Rc};

use gpui::{
    App, Div, FontStyle, FontWeight, HighlightStyle, InteractiveText, SharedString,
    StrikethroughStyle, StyledText, UnderlineStyle, Window, div, prelude::*, px,
};
use markdown::{ParseOptions, mdast::Node, to_mdast};

use super::{
    components::{TEXT_XS, mono, mono_style},
    selection::Selection,
    theme::{MEDIUM, radius, theme},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Marks {
    strong: bool,
    italic: bool,
    code: bool,
    gone: bool,
    linked: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Rich {
    text: String,
    marks: Vec<(Range<usize>, Marks)>,
    links: Vec<(Range<usize>, String)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Text(Rich),
    Heading(u8, Rich),
    /// The number of the first item, when they have one.
    List(Option<u32>, Vec<Item>),
    Code(SharedString),
    Quote(Vec<Block>),
    Table(Vec<Vec<Rich>>),
    Rule,
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    done: Option<bool>,
    blocks: Vec<Block>,
}

/// A text that was read once and can be drawn many times.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Markdown(Vec<Block>);

pub type OpenLink = Rc<dyn Fn(&str, &mut Window, &mut App)>;
/// What is shown while the pointer is over a link, if anything is.
pub type LinkHint = Rc<dyn Fn(&str, &mut Window, &mut App) -> Option<gpui::AnyView>>;

#[derive(Clone)]
pub struct Links {
    pub open: OpenLink,
    pub hint: LinkHint,
    /// Where a part of the text can be selected.
    pub selection: Option<Selection>,
}

impl Rich {
    fn read(nodes: &[Node]) -> Self {
        let mut rich = Self::default();
        rich.add(nodes, Marks::default());
        rich
    }

    fn push(&mut self, text: &str, marks: Marks) {
        let start = self.text.len();
        self.text.push_str(text);
        if marks != Marks::default() && !text.is_empty() {
            self.marks.push((start..self.text.len(), marks));
        }
    }

    fn add(&mut self, nodes: &[Node], marks: Marks) {
        for node in nodes {
            match node {
                Node::Text(text) => self.push(&text.value.replace('\n', " "), marks),
                Node::InlineCode(code) => self.push(
                    &code.value,
                    Marks {
                        code: true,
                        ..marks
                    },
                ),
                Node::Strong(it) => self.add(
                    &it.children,
                    Marks {
                        strong: true,
                        ..marks
                    },
                ),
                Node::Emphasis(it) => self.add(
                    &it.children,
                    Marks {
                        italic: true,
                        ..marks
                    },
                ),
                Node::Delete(it) => self.add(
                    &it.children,
                    Marks {
                        gone: true,
                        ..marks
                    },
                ),
                Node::Link(link) => {
                    let start = self.text.len();
                    let marks = Marks {
                        linked: true,
                        ..marks
                    };
                    self.add(&link.children, marks);
                    if start < self.text.len() {
                        self.links.push((start..self.text.len(), link.url.clone()));
                    }
                }
                Node::Image(image) => self.push(&image.alt, marks),
                Node::Break(_) => self.push("\n", marks),
                Node::Html(html) => self.push(&html.value, marks),
                other => {
                    if let Some(children) = other.children() {
                        self.add(children, marks);
                    }
                }
            }
        }
    }

    fn draw(
        &self,
        id: SharedString,
        beside: bool,
        links: &Links,
        window: &Window,
    ) -> InteractiveText {
        let colors = theme(window);
        let marks = self.marks.iter().map(|(range, marks)| {
            let is_source = marks.linked
                && self
                    .links
                    .iter()
                    .any(|(link, url)| link.contains(&range.start) && url.starts_with('#'));
            let style = HighlightStyle {
                color: is_source.then_some(colors.text_muted),
                background_color: (marks.code || is_source).then_some(colors.layer_2),
                font_weight: match marks {
                    _ if marks.strong => Some(FontWeight::SEMIBOLD),
                    _ if marks.linked => Some(MEDIUM),
                    _ => None,
                },
                font_style: marks.italic.then_some(FontStyle::Italic),
                strikethrough: marks.gone.then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                underline: (marks.linked && !is_source).then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                }),
                ..HighlightStyle::default()
            };
            (range.clone(), style)
        });
        let text = match &links.selection {
            Some(selection) => {
                selection.draw(id.clone(), self.text.clone().into(), beside, marks, window)
            }
            None => StyledText::new(self.text.clone()).with_highlights(marks),
        };
        let (ranges, urls): (Vec<_>, Vec<_>) = self.links.iter().cloned().unzip();
        let (over, addresses) = (ranges.clone(), urls.clone());
        let (open, hint) = (links.open.clone(), links.hint.clone());
        InteractiveText::new(id, text)
            .on_click(ranges, move |at, window, cx| open(&urls[at], window, cx))
            .tooltip(move |at, window, cx| {
                let link = over.iter().position(|range| range.contains(&at))?;
                hint(&addresses[link], window, cx)
            })
    }
}

fn blocks(nodes: &[Node]) -> Vec<Block> {
    nodes
        .iter()
        .filter_map(|node| {
            Some(match node {
                Node::Paragraph(it) => Block::Text(Rich::read(&it.children)),
                Node::Heading(it) => Block::Heading(it.depth, Rich::read(&it.children)),
                Node::List(list) => Block::List(
                    list.ordered.then_some(list.start.unwrap_or(1)),
                    list.children
                        .iter()
                        .filter_map(|item| match item {
                            Node::ListItem(item) => Some(Item {
                                done: item.checked,
                                blocks: blocks(&item.children),
                            }),
                            _ => None,
                        })
                        .collect(),
                ),
                Node::Code(code) => Block::Code(code.value.clone().into()),
                Node::Blockquote(quote) => Block::Quote(blocks(&quote.children)),
                Node::ThematicBreak(_) => Block::Rule,
                Node::Table(table) => Block::Table(
                    table
                        .children
                        .iter()
                        .map(|row| {
                            let cells = row.children().map(Vec::as_slice).unwrap_or_default();
                            cells
                                .iter()
                                .map(|cell| {
                                    Rich::read(
                                        cell.children().map(Vec::as_slice).unwrap_or_default(),
                                    )
                                })
                                .collect()
                        })
                        .collect(),
                ),
                Node::Html(html) => Block::Text(Rich {
                    text: html.value.clone(),
                    ..Rich::default()
                }),
                _ => return None,
            })
        })
        .collect()
}

impl Markdown {
    pub fn read(text: &str) -> Self {
        match to_mdast(text, &ParseOptions::gfm()) {
            Ok(Node::Root(root)) => Self(blocks(&root.children)),
            _ => Self(vec![Block::Text(Rich {
                text: text.to_owned(),
                ..Rich::default()
            })]),
        }
    }

    /// The text takes its size and its color from what it is drawn in.
    pub fn draw(&self, id: &str, links: &Links, window: &Window) -> Div {
        draw_blocks(&self.0, id, links, window)
    }
}

fn draw_blocks(blocks: &[Block], id: &str, links: &Links, window: &Window) -> Div {
    let last = blocks.len().saturating_sub(1);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .children(blocks.iter().enumerate().map(|(at, block)| {
            let id = format!("{id}-{at}");
            let view = draw_block(block, &id, links, window);
            match block {
                Block::Heading(..) => view.when(at > 0, |view| view.mt_3()).mb_1(),
                _ => view.when(at < last, |view| view.mb(px(6.))),
            }
        }))
}

fn draw_block(block: &Block, id: &str, links: &Links, window: &Window) -> Div {
    let colors = theme(window);
    let rich = |rich: &Rich, id: &str| rich.draw(id.to_owned().into(), false, links, window);
    match block {
        Block::Text(text) => div().w_full().child(rich(text, id)),
        Block::Heading(level, text) => div()
            .w_full()
            .font_weight(FontWeight::SEMIBOLD)
            .when(*level < 3, |view| {
                view.text_size(px(16.)).line_height(px(24.))
            })
            .child(rich(text, id)),
        Block::List(first, items) => {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(items.iter().enumerate().map(|(at, item)| {
                    let mark: SharedString = match (item.done, first) {
                        (Some(true), _) => "☑".into(),
                        (Some(false), _) => "☐".into(),
                        (None, Some(first)) => format!("{}.", *first as usize + at).into(),
                        (None, None) => "•".into(),
                    };
                    div()
                        .flex()
                        .child(
                            div()
                                .w(px(20.))
                                .flex_shrink_0()
                                .text_color(colors.text_muted)
                                .child(mark),
                        )
                        .child(
                            draw_blocks(&item.blocks, &format!("{id}-{at}"), links, window)
                                .flex_1(),
                        )
                }))
        }
        Block::Code(code) => div()
            .w_full()
            .px_3()
            .py_2()
            .rounded(radius::MD)
            .bg(colors.layer_2)
            .child(match &links.selection {
                Some(selection) => mono_style().child(selection.draw(
                    id.to_owned().into(),
                    code.clone(),
                    false,
                    [],
                    window,
                )),
                None => mono(code.clone()),
            }),
        Block::Quote(inside) => div()
            .pl_3()
            .border_l_2()
            .border_color(colors.border_base)
            .text_color(colors.text_muted)
            .child(draw_blocks(inside, id, links, window)),
        Block::Table(rows) => div()
            .w_full()
            .rounded(radius::MD)
            .border_1()
            .border_color(colors.border_muted)
            .text_size(TEXT_XS)
            .children(rows.iter().enumerate().map(|(row, cells)| {
                div()
                    .flex()
                    .when(row > 0, |view| {
                        view.border_t_1().border_color(colors.border_muted)
                    })
                    .when(row == 0, |view| view.font_weight(FontWeight::SEMIBOLD))
                    .children(cells.iter().enumerate().map(|(column, cell)| {
                        div().flex_1().min_w_0().px_2().py_1().child(cell.draw(
                            format!("{id}-{row}-{column}").into(),
                            column > 0,
                            links,
                            window,
                        ))
                    }))
            })),
        Block::Rule => div().w_full().h(px(1.)).my_1().bg(colors.border_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_read_with_its_marks_links_and_lists() {
        let Markdown(blocks) = Markdown::read(
            "# Plan\n\nSay **it** in `May` [1](#cite-1)\n\n1. One\n2. Two\n   - [x] Done\n\n| A | B |\n|---|---|\n| 1 | 2 |",
        );
        let Block::Text(text) = &blocks[1] else {
            panic!("{blocks:?}")
        };
        assert_eq!(text.text, "Say it in May 1");
        assert_eq!(text.links, [(14..15, "#cite-1".to_owned())]);
        assert!(text.marks[0].1.strong && text.marks[1].1.code);
        let Block::List(Some(1), items) = &blocks[2] else {
            panic!("{blocks:?}")
        };
        let Block::List(None, inner) = &items[1].blocks[1] else {
            panic!("{items:?}")
        };
        assert_eq!(inner[0].done, Some(true));
        assert!(matches!(&blocks[3], Block::Table(rows) if rows.len() == 2));
    }

    #[test]
    fn an_answer_that_is_not_complete_is_still_read() {
        let Markdown(blocks) = Markdown::read("- **Bo");
        assert_eq!(blocks.len(), 1);
    }
}
