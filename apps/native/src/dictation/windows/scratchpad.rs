//! Quick notes in tabs, in a window that stays over the others. What is dictated
//! goes in it as in any field.

use std::time::Duration;

use gpui::{Context, Entity, KeyDownEvent, SharedString, Task, Window, div, prelude::*, px};
use serde::{Deserialize, Serialize};

use super::page;
use crate::{
    i18n::tr,
    preferences::preferences,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon_button},
        input::{InputEvent, TextInput},
        theme::{radius, theme},
    },
};

const MOST_TABS: usize = 12;
const LONGEST_TITLE: usize = 40;
const SAVES_AFTER: Duration = Duration::from_millis(400);
const KEY: &str = "scratchpad_tabs";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct Tab {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    text: String,
}

impl Tab {
    fn new() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            ..Default::default()
        }
    }

    /// Its own title, or its first line.
    fn label(&self) -> SharedString {
        let label = std::iter::once(self.title.trim())
            .chain(self.text.lines().map(str::trim))
            .find(|line| !line.is_empty());
        match label {
            None => tr("Untitled"),
            Some(label) if label.chars().count() > LONGEST_TITLE => {
                let start: String = label.chars().take(LONGEST_TITLE - 1).collect();
                format!("{start}…").into()
            }
            Some(label) => label.to_owned().into(),
        }
    }
}

/// There is always one to write in.
fn tabs(stored: &str) -> Vec<Tab> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(stored).unwrap_or_default();
    let mut tabs: Vec<Tab> = entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .filter(|tab: &Tab| !tab.id.is_empty())
        .take(MOST_TABS)
        .collect();
    if tabs.is_empty() {
        tabs.push(Tab::new());
    }
    tabs
}

/// Takes a tab away, and says which one is shown next.
fn close(tabs: &mut Vec<Tab>, at: usize, shown: usize) -> usize {
    tabs.remove(at);
    if tabs.is_empty() {
        tabs.push(Tab::new());
    }
    let next = if at < shown { shown - 1 } else { shown };
    next.min(tabs.len() - 1)
}

pub struct Scratchpad {
    tabs: Vec<Tab>,
    shown: usize,
    input: Entity<TextInput>,
    saving: Option<Task<()>>,
}

impl Scratchpad {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tabs = tabs(&preferences(cx).read(cx).settings().text(KEY));
        let text = tabs[0].text.clone();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(tr("Type or dictate a note…"), cx)
                .inline()
                .multiline()
                .fill()
                .text_size(TEXT)
                .label(tr("Scratchpad"));
            input.set_text(text, cx);
            input
        });
        cx.subscribe(&input, |this: &mut Self, input, event, cx| {
            if matches!(event, InputEvent::Changed) {
                let text = input.read(cx).buffer.text.to_owned();
                if this.tabs[this.shown].text != text {
                    this.tabs[this.shown].text = text;
                    this.save(cx);
                }
            }
        })
        .detach();
        input.update(cx, |input, cx| input.focus_at_end(window, cx));
        cx.on_release(|this, cx| {
            if this.saving.take().is_some() {
                this.store(cx);
            }
        })
        .detach();
        Self {
            tabs,
            shown: 0,
            input,
            saving: None,
        }
    }

    fn store(&self, cx: &mut gpui::App) {
        let value = serde_json::to_string(&self.tabs).unwrap_or_default();
        preferences(cx).update(cx, |it, cx| it.set([(KEY, value.into())], cx));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVES_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                this.saving = None;
                this.store(cx);
            });
        }));
        cx.notify();
    }

    fn show(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = at;
        let text = self.tabs[at].text.clone();
        self.input.update(cx, |input, cx| {
            input.set_text(text, cx);
            input.focus_at_end(window, cx);
        });
        cx.notify();
    }
}

impl Render for Scratchpad {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(at, tab)| {
                let shown = at == self.shown;
                let label = tab.label();
                let close = icon_button(
                    SharedString::from(format!("close-tab-{at}")),
                    tr("Close tab"),
                    "Cancel01Icon",
                    window,
                )
                .size(px(20.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let next = close(&mut this.tabs, at, this.shown);
                    this.show(next, window, cx);
                    this.save(cx);
                }));
                div()
                    .id(SharedString::from(format!("tab-{at}")))
                    .role(gpui::Role::Tab)
                    .aria_label(label.clone())
                    .aria_selected(shown)
                    .max_w(px(160.))
                    .flex_none()
                    .pl_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(radius::MD)
                    .text_size(TEXT_XS)
                    .cursor_pointer()
                    .when(shown, |view| view.bg(colors.layer_2))
                    .when(!shown, |view| {
                        view.text_color(colors.text_muted)
                            .hover(|view| view.bg(colors.overlay_hover))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| this.show(at, window, cx)))
                    .child(div().min_w_0().truncate().child(label))
                    .child(close)
            })
            .collect();
        let new = (self.tabs.len() < MOST_TABS).then(|| {
            icon_button("new-tab", tr("New tab"), "PlusIcon", window).on_click(cx.listener(
                |this, _, window, cx| {
                    this.tabs.push(Tab::new());
                    this.show(this.tabs.len() - 1, window, cx);
                    this.save(cx);
                },
            ))
        });
        page(window)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .child(
                div()
                    .id("scratchpad-tabs")
                    .a11y_group(gpui::Role::TabList, tr("Scratchpad tabs"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_x_scroll()
                    .children(tabs)
                    .children(new),
            )
            .child(
                div()
                    .id("scratchpad-text")
                    .min_h(px(0.))
                    .flex_1()
                    .overflow_y_scroll()
                    .child(self.input.clone()),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(colors.text_muted)
                    .child(tr("Saved as you type.")),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: &str, text: &str) -> Tab {
        Tab {
            id: id.into(),
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn there_is_always_a_tab() {
        assert_eq!(tabs("").len(), 1);
        assert_eq!(tabs("[]").len(), 1);
        let kept = tabs(r#"[{"id":"a","text":"one"},{"title":"no id"},{"id":"b"}]"#);
        assert_eq!(kept, [tab("a", "one"), tab("b", "")]);
        let mut one = vec![tab("a", "one")];
        assert_eq!(close(&mut one, 0, 0), 0);
        assert_eq!(one[0].text, "");
    }

    #[test]
    fn closing_shows_a_neighbour() {
        let all = || vec![tab("a", ""), tab("b", ""), tab("c", "")];
        assert_eq!(close(&mut all(), 0, 2), 1);
        assert_eq!(close(&mut all(), 1, 1), 1);
        assert_eq!(close(&mut all(), 2, 2), 1);
        assert_eq!(close(&mut all(), 2, 0), 0);
    }

    #[test]
    fn a_tab_is_called_by_its_first_line() {
        assert_eq!(tab("a", "\n  buy milk \nand").label(), "buy milk");
        assert_eq!(tab("a", &"x".repeat(50)).label().chars().count(), 40);
    }
}
