use gpui::SharedString;

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockCommand {
    Paragraph,
    Heading(u8),
    BulletList,
    OrderedList,
    Quote,
    Code,
    Divider,
    TaskList,
    Table,
    Callout,
    Toggle,
    TableOfContents,
    Formula,
}

impl BlockCommand {
    pub const ALL: [Self; 15] = [
        Self::Paragraph,
        Self::Heading(1),
        Self::Heading(2),
        Self::Heading(3),
        Self::BulletList,
        Self::OrderedList,
        Self::TaskList,
        Self::Quote,
        Self::Code,
        Self::Divider,
        Self::Table,
        Self::Callout,
        Self::Toggle,
        Self::TableOfContents,
        Self::Formula,
    ];

    pub fn label(self) -> SharedString {
        match self {
            Self::Paragraph => tr("Text"),
            Self::Heading(1) => tr("Heading 1"),
            Self::Heading(2) => tr("Heading 2"),
            Self::Heading(_) => tr("Heading 3"),
            Self::BulletList => tr("Bullet List"),
            Self::OrderedList => tr("Numbered List"),
            Self::TaskList => tr("Task List"),
            Self::Quote => tr("Quote"),
            Self::Code => tr("Code Block"),
            Self::Divider => tr("Divider"),
            Self::Table => tr("Table"),
            Self::Callout => tr("Callout"),
            Self::Toggle => tr("Toggle"),
            Self::TableOfContents => tr("Table of Contents"),
            Self::Formula => tr("Formula"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Paragraph => "icons/TextIcon.svg",
            Self::Heading(1) => "icons/Heading01Icon.svg",
            Self::Heading(2) => "icons/Heading02Icon.svg",
            Self::Heading(_) => "icons/Heading03Icon.svg",
            Self::BulletList => "icons/LeftToRightListBulletIcon.svg",
            Self::OrderedList => "icons/LeftToRightListNumberIcon.svg",
            Self::TaskList => "icons/ListChecksIcon.svg",
            Self::Quote => "icons/QuotesIcon.svg",
            Self::Code => "icons/CodeIcon.svg",
            Self::Divider => "icons/MinusIcon.svg",
            Self::Table => "icons/TableIcon.svg",
            Self::Callout => "icons/InfoIcon.svg",
            Self::Toggle => "icons/ArrowRight01Icon.svg",
            Self::TableOfContents => "icons/TextAlignLeftIcon.svg",
            Self::Formula => "icons/TextSquareIcon.svg",
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Paragraph => &["text", "paragraph", "plain"],
            Self::Heading(1) => &["heading", "h1", "title", "large"],
            Self::Heading(2) => &["heading", "h2", "subtitle", "medium"],
            Self::Heading(_) => &["heading", "h3", "small"],
            Self::BulletList => &["bullet", "list", "unordered", "ul"],
            Self::OrderedList => &["numbered", "list", "ordered", "ol"],
            Self::TaskList => &["task", "todo", "checkbox", "check"],
            Self::Quote => &["quote", "blockquote", "callout"],
            Self::Code => &["code", "pre", "block", "snippet"],
            Self::Divider => &["divider", "horizontal", "rule", "line", "hr"],
            Self::Table => &["table", "grid"],
            Self::Callout => &["callout", "note", "info", "tip", "warning", "admonition"],
            Self::Toggle => &["toggle", "collapse", "details", "fold", "accordion"],
            Self::TableOfContents => &["toc", "table", "contents", "outline", "summary"],
            Self::Formula => &["math", "formula", "equation", "latex", "tex"],
        }
    }
}

pub fn slash_query(text: &str) -> Option<(usize, &str)> {
    let slash = text.rfind('/')?;
    let query = &text[slash + 1..];
    let after_space = text[..slash]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    (after_space && !query.chars().any(char::is_whitespace)).then_some((slash, query))
}

pub struct SlashMenu {
    pub query: String,
    pub selected: usize,
    pub start: usize,
}

impl SlashMenu {
    pub fn items(&self) -> Vec<BlockCommand> {
        let query = self.query.to_lowercase();
        BlockCommand::ALL
            .into_iter()
            .filter(|command| {
                command.label().to_lowercase().contains(&query)
                    || command
                        .keywords()
                        .iter()
                        .any(|keyword| keyword.contains(&query))
            })
            .collect()
    }

    pub fn step(&mut self, forward: bool) {
        let len = self.items().len();
        if len > 0 {
            self.selected = (self.selected + if forward { 1 } else { len - 1 }) % len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_opens_after_whitespace_like_shipping() {
        assert_eq!(slash_query("/"), Some((0, "")));
        assert_eq!(slash_query("wiki. /hea"), Some((6, "hea")));
        assert_eq!(slash_query("and/or"), None);
        assert_eq!(slash_query("/heading two"), None);
        assert_eq!(slash_query("plain text"), None);
        let menu = SlashMenu {
            query: "list".into(),
            selected: 0,
            start: 0,
        };
        assert_eq!(
            menu.items(),
            [
                BlockCommand::BulletList,
                BlockCommand::OrderedList,
                BlockCommand::TaskList
            ]
        );
    }
}
