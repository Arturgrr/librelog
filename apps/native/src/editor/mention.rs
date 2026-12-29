use std::{collections::HashSet, ops::Range, rc::Rc, sync::LazyLock};

use gpui::{
    App, Bounds, Context, MouseButton, Pixels, SharedString, Task, Window, div, prelude::*, px,
};
use regex::Regex;
use serde_json::{Map, json};

use super::{
    clipboard,
    document::{Document, NodeId, NodeRef},
    model::Selection,
    pane::{EditorEvent, EditorPane},
    sequence::Measured,
};
use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        avatar::avatar,
        components::icon,
        template_icon::folder_icon,
        theme::{radius, theme},
    },
    views::NoteDrag,
};

const MOST: usize = 5;

/// Something a note can point to.
#[derive(Clone, Debug, PartialEq)]
pub struct Mention {
    pub id: String,
    /// `session`, `human`, `organization` or `folder`; `tag` for a folder that is
    /// written as `#tag`.
    pub kind: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Suggest {
    Mentions(String),
    Tags(String),
}

pub type Suggestions = Rc<dyn Fn(Suggest, &mut App) -> Task<Vec<Mention>>>;

pub(super) struct MentionMenu {
    start: usize,
    asked: Suggest,
    items: Vec<Mention>,
    selected: usize,
    _search: Task<()>,
}

/// What the person is writing after `@`, `[[` or `#`, and where that starts.
fn asked(text: &str) -> Option<(usize, Suggest)> {
    let after = |trigger: &str| {
        let start = text.rfind(trigger)?;
        let begins = text[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let query = &text[start + trigger.len()..];
        Some((start, query, begins && !query.contains(char::is_whitespace)))
    };
    // The one typed last counts, so `[[` inside an `@` query starts anew.
    let (start, query, open) = (after("@").into_iter().chain(after("[[")))
        .max_by_key(|it| it.0)
        .filter(|it| it.2)
        .map_or_else(|| after("#").map(|it| (it, true)), |it| Some((it, false)))
        .map(|((start, query, open), tag)| {
            let query = query.to_owned();
            let query = if tag {
                Suggest::Tags(query)
            } else {
                Suggest::Mentions(query)
            };
            (start, query, open)
        })?;
    open.then_some((start, query))
}

static HASHTAG: LazyLock<Regex> = LazyLock::new(|| {
    // `/` nests a tag under another, like `#project/checkout`.
    Regex::new(
        r"#([\p{L}\p{N}_\p{Emoji}\p{Emoji_Component}]+(?:[-/][\p{L}\p{N}_\p{Emoji}\p{Emoji_Component}]+)*)",
    )
    .expect("a valid pattern")
});

/// The `#tags` of a text, without the ones that are part of an address.
pub(super) fn hashtags(text: &str) -> Vec<Range<usize>> {
    HASHTAG
        .find_iter(text)
        .map(|found| found.range())
        .filter(|tag| {
            let word = text[..tag.start]
                .rsplit(char::is_whitespace)
                .next()
                .unwrap_or_default()
                .trim_start_matches(['(', '[', '{', '<', '"', '\'', '`'])
                .to_lowercase();
            !["http://", "https://", "www."]
                .iter()
                .any(|start| word.starts_with(start))
        })
        .collect()
}

/// The tags of a block that aren't being written.
fn finished_tags(block: &NodeRef, caret: Option<usize>, tags: &mut HashSet<String>) {
    let mut at = 0;
    block.children.visit(&mut |child| {
        if let Some(text) = &child.text
            && !child.marks().iter().any(|mark| mark["type"] == "code")
        {
            let text = text.as_string();
            for tag in hashtags(&text) {
                let start = at + text[..tag.start].encode_utf16().count();
                // `#project/` is not over yet.
                let goes_on = text[tag.end..].starts_with(['/', '-']);
                let end = start + text[tag.clone()].encode_utf16().count() + usize::from(goes_on);
                if caret.is_none_or(|caret| caret <= start || caret > end) {
                    tags.insert(text[tag.start + 1..tag.end].to_owned());
                }
            }
        }
        at += child.units();
    });
}

fn all_tags(document: &Document) -> HashSet<String> {
    fn visit(node: &NodeRef, tags: &mut HashSet<String>) {
        if node.is_textblock() {
            finished_tags(node, None, tags);
        } else {
            node.children.visit(&mut |child| visit(child, tags));
        }
    }
    let mut tags = HashSet::new();
    visit(&document.root, &mut tags);
    tags
}

/// Which tags the text has, to say so when the person writes one more.
#[derive(Default)]
pub(super) struct Tags {
    known: HashSet<String>,
    /// The block written in last.
    written: Option<NodeId>,
}

impl EditorPane {
    /// Who finds the notes, people and folders to point to.
    pub fn set_suggestions(&mut self, suggestions: Suggestions) {
        self.suggestions = Some(suggestions);
    }

    pub(super) fn learn_tags(&mut self) {
        self.tags = Tags {
            known: (self.model.as_ref()).map_or_else(HashSet::new, |it| all_tags(&it.document)),
            written: None,
        };
    }

    /// Says which tags the person has just finished writing: when the caret leaves
    /// one, not at every letter.
    pub(super) fn notice_tags(&mut self, edited: bool, cx: &mut Context<Self>) {
        let Some(model) = &self.model else {
            return;
        };
        let Ok(caret) = model.document.resolve(model.selection.head) else {
            return;
        };
        let left = self.tags.written.filter(|id| *id != caret.node.id);
        let left = left
            .and_then(|id| model.document.path_of(id))
            .and_then(|path| model.document.node(&path));
        let mut tags = HashSet::new();
        if let Some(block) = left {
            finished_tags(&block, None, &mut tags);
        }
        if edited || self.tags.written == Some(caret.node.id) {
            let at = model.selection.is_empty().then_some(caret.offset);
            finished_tags(&caret.node, at, &mut tags);
            self.tags.written = Some(caret.node.id);
        } else {
            self.tags.written = None;
        }
        for tag in tags {
            if self.tags.known.insert(tag.clone()) {
                cx.emit(EditorEvent::Tagged(tag));
            }
        }
    }

    pub(super) fn update_mention(&mut self, cx: &mut Context<Self>) {
        let asked = self.text_before_caret().and_then(|(start, text)| {
            let (at, asked) = asked(&text)?;
            Some((start + text[..at].encode_utf16().count(), asked))
        });
        let (Some((start, asked)), Some(suggestions)) = (asked, self.suggestions.clone()) else {
            (self.mention, self.mention_dismissed) = (None, None);
            return;
        };
        if self.mention_dismissed == Some(start) {
            self.mention = None;
            return;
        }
        if (self.mention.as_ref()).is_some_and(|it| it.start == start && it.asked == asked) {
            return;
        }
        let find = suggestions(asked.clone(), cx);
        let search = cx.spawn(async move |this, cx| {
            let mut items = find.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(menu) = &mut this.mention {
                    items.truncate(MOST);
                    (menu.items, menu.selected) = (items, 0);
                    cx.notify();
                }
            });
        });
        // What was found for the letters before stays until then.
        let items = self.mention.take().map(|it| it.items).unwrap_or_default();
        self.mention = Some(MentionMenu {
            start,
            asked,
            items,
            selected: 0,
            _search: search,
        });
    }

    /// Whether the key was for the menu.
    pub(super) fn mention_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.mention.as_mut().filter(|menu| !menu.items.is_empty()) else {
            return false;
        };
        let count = menu.items.len();
        match key {
            "up" => menu.selected = (menu.selected + count - 1) % count,
            "down" => menu.selected = (menu.selected + 1) % count,
            "escape" => {
                self.mention_dismissed = Some(menu.start);
                self.mention = None;
            }
            "enter" => self.commit_mention(cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn commit_mention(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.mention.take() else {
            return;
        };
        let (Some(item), Some(model)) = (menu.items.get(menu.selected), &mut self.model) else {
            return;
        };
        let before = model.revision;
        let result = model.transaction(|model| {
            let written = menu.start..model.selection.head;
            if item.kind == "tag" {
                return model.replace(written, &format!("#{} ", item.label));
            }
            model.replace(written, "")?;
            let attrs = json!({ "id": item.id, "type": item.kind, "label": item.label });
            let attrs = attrs.as_object().cloned().unwrap_or_else(Map::new);
            model.insert_inline_atom("mention-@", attrs)?;
            let caret = model.selection.head;
            model.replace(caret..caret, " ")
        });
        self.mention_dismissed = Some(menu.start);
        self.edited(before, result, cx);
    }

    /// A note dragged from the list becomes a mention where it is dropped.
    pub(super) fn drop_note(
        &mut self,
        dropped: &NoteDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.hit_with_affinity(window.mouse_position());
        let Some(model) = self.model.as_mut().filter(|model| !model.read_only) else {
            return;
        };
        let before = model.revision;
        let result = model.transaction(|model| {
            if let Some((position, _)) = place {
                model.select(Selection::caret(position));
            }
            let attrs = json!({
                "id": dropped.id, "type": "session", "label": dropped.title.as_ref(),
            });
            let attrs = attrs.as_object().cloned().unwrap_or_default();
            model.insert_inline_atom("mention-@", attrs)?;
            let caret = model.selection.head;
            model.replace(caret..caret, " ")
        });
        self.focus.focus(window, cx);
        self.edited(before, result, cx);
    }

    /// Opens what the text points to there.
    pub(super) fn open_pointed(
        &mut self,
        position: gpui::Point<Pixels>,
        secondary: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((node, text, byte)) = self.span_at(position) else {
            return false;
        };
        let attr = |key| {
            let value = node.attr(key).and_then(serde_json::Value::as_str);
            value.unwrap_or_default().to_owned()
        };
        let event = match node.kind() {
            "mention-@" => EditorEvent::OpenMention(Mention {
                id: attr("id"),
                kind: attr("type"),
                label: attr("label"),
            }),
            "sourceRef" => EditorEvent::OpenSource {
                note: attr("source") == "note",
                ms: node.attr("startMs").and_then(serde_json::Value::as_i64),
            },
            "text" if secondary => {
                let Some(tag) = (hashtags(&text).into_iter()).find(|tag| tag.contains(&byte))
                else {
                    return false;
                };
                EditorEvent::OpenTag(text[tag.start + 1..tag.end].to_owned())
            }
            _ => return false,
        };
        cx.emit(event);
        true
    }

    /// Where the line the caret is in starts, and what it has before the caret.
    pub(super) fn text_before_caret(&self) -> Option<(usize, String)> {
        let model = self.model.as_ref()?;
        if model.composing() || !model.selection.is_empty() {
            return None;
        }
        let head = model.selection.head;
        let resolved = model.document.resolve(head).ok()?;
        if resolved.node.is_code() {
            return None;
        }
        let text = clipboard::text_for_range(&model.document, resolved.start..head).ok()?;
        Some((resolved.start, text))
    }

    pub(super) fn mention_menu(
        &self,
        caret: Option<Bounds<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self
            .mention
            .as_ref()
            .filter(|menu| !menu.items.is_empty())?;
        let colors = theme(window);
        let tags = matches!(menu.asked, Suggest::Tags(_));
        let height = 28. * menu.items.len() as f32 + 8. + if tags { 42. } else { 0. };
        let position = self.popup_position(caret, 280., height, true);
        let row = |(index, item): (usize, &Mention)| {
            let label = SharedString::from(item.label.clone());
            let mark = match item.kind.as_str() {
                "session" => icon("NoteIcon", px(16.), colors.icon_muted).into_any_element(),
                "organization" => {
                    icon("Building03Icon", px(16.), colors.icon_muted).into_any_element()
                }
                "folder" => folder_icon(&item.id, px(16.), colors.icon_muted).into_any_element(),
                "tag" => div()
                    .w_4()
                    .text_center()
                    .text_color(colors.icon_muted)
                    .child("#")
                    .into_any_element(),
                _ => avatar(&item.label, None, px(16.)).into_any_element(),
            };
            div()
                .id(("mention", index))
                .debug_selector(move || format!("mention-{index}"))
                .a11y_option(label.clone(), index == menu.selected)
                .h(px(28.))
                .px_2()
                .rounded(radius::SM)
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(13.))
                .cursor_pointer()
                .when(index == menu.selected, |view| view.bg(colors.overlay_hover))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some(menu) = &mut this.mention
                        && menu.selected != index
                    {
                        menu.selected = index;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = &mut this.mention {
                            menu.selected = index;
                        }
                        this.commit_mention(cx);
                        cx.stop_propagation();
                    }),
                )
                .child(mark)
                .child(div().min_w_0().truncate().child(label))
        };
        let hint = tr("Puts the note in the folder. Use / for a subfolder, like project/checkout.");
        Some(gpui::deferred(
            div()
                .id("mention-menu")
                .a11y_group(gpui::Role::ListBox, tr("Suggestions"))
                .absolute()
                .left(position.x)
                .top(position.y)
                .w(px(280.))
                .p_1()
                .rounded(radius::LG)
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .shadow_lg()
                .occlude()
                .children(menu.items.iter().enumerate().map(row))
                .when(tags, |view| {
                    view.child(
                        div()
                            .mt_1()
                            .px_2()
                            .py(px(6.))
                            .border_t_1()
                            .border_color(colors.border)
                            .text_size(px(12.))
                            .text_color(colors.muted_foreground)
                            .child(hint),
                    )
                }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_last_after_a_space_asks_for_suggestions() {
        let mentions = |query: &str| Suggest::Mentions(query.into());
        assert_eq!(asked("hi @an"), Some((3, mentions("an"))));
        assert_eq!(asked("[[plan"), Some((0, mentions("plan"))));
        assert_eq!(asked("@an [[pl"), Some((4, mentions("pl"))));
        assert_eq!(asked("in #wo"), Some((3, Suggest::Tags("wo".into()))));
        assert_eq!(asked("me@example"), None);
        assert_eq!(asked("@an a"), None);
        assert_eq!(asked("plain"), None);
    }

    #[test]
    fn tags_in_addresses_are_not_tags() {
        let tags = |text: &'static str| -> Vec<&str> {
            hashtags(text).into_iter().map(|tag| &text[tag]).collect()
        };
        assert_eq!(
            tags("see #work/client-a, #ação"),
            ["#work/client-a", "#ação"]
        );
        assert_eq!(tags("(https://example.com/#part) # not"), [""; 0]);
    }
}
