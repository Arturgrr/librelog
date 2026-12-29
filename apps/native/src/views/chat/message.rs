use std::{rc::Rc, time::Duration};

use gpui::{
    Animation, AnimationExt as _, AnyElement, ClipboardItem, Context, Div, Pixels, SharedString,
    Stateful, Transformation, Window, div, percentage, prelude::*, px, svg,
};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization as _;

use super::{ChatEvent, ChatView, day_and_time};
use crate::{
    assistant::{
        Citation, Message, Role, ToolPart, Use, assistant,
        citations::{format_time, link, strip},
        servers::is_of_a_server,
    },
    i18n::{fill, time_text, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, icon_button, title_or_untitled},
        markdown::{Links, Markdown},
        theme::{radius, theme},
        tooltip::tooltip,
    },
};

const COPIED_TIME: Duration = Duration::from_secs(2);
const LONGEST_FILE_NAME: usize = 60;
const DOCS: &str =
    "https://github.com/Arturgrr/librelog/blob/main/docs/models-and-providers.mdx#on-device-models";

/// What a line of an answer opens.
pub(super) struct Fold {
    pub selector: &'static str,
    pub id: String,
    pub label: SharedString,
    pub image: AnyElement,
    pub opens: bool,
    pub inside: Vec<AnyElement>,
}

/// A text of an answer as it was read, with what it cites.
#[derive(Clone)]
pub(super) struct Read {
    text: String,
    markdown: Rc<Markdown>,
    sources: Rc<Vec<Citation>>,
}

pub(in crate::views) fn spinner(
    id: impl Into<gpui::ElementId>,
    size: Pixels,
    window: &Window,
) -> AnyElement {
    svg()
        .path("icons/LoaderCircleIcon.svg")
        .size(size)
        .flex_shrink_0()
        .text_color(theme(window).text_muted)
        .with_animation(
            id,
            Animation::new(Duration::from_secs(1)).repeat(),
            |view, part| view.with_transformation(Transformation::rotate(percentage(part))),
        )
        .into_any_element()
}

pub(super) fn thinking(window: &Window) -> AnyElement {
    div()
        .id("chat-thinking")
        .debug_selector(|| "chat-thinking".into())
        .a11y_status(tr("Thinking..."), false)
        .py_2()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(14.))
        .line_height(px(20.))
        .child(spinner("chat-thinking-icon", px(16.), window))
        .child(tr("Thinking..."))
        .into_any_element()
}

/// Whether there is nothing of the next step of the answer yet.
pub(super) fn waits_for_more(message: &Message) -> bool {
    if message.role != Role::Assistant || !message.says_something() {
        return true;
    }
    message.parts.last().is_some_and(|part| {
        part["type"] == "step-start"
            || ToolPart::read(part).is_some_and(|tool| tool.state != Use::Running)
    })
}

/// What is folded away: the thoughts, and the tools that ask for nothing.
fn is_activity(part: &Value) -> bool {
    if part["type"] == "reasoning" {
        return part["text"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty());
    }
    ToolPart::read(part).is_some_and(|tool| !tools_in_sight(tool.name))
}

fn tools_in_sight(name: &str) -> bool {
    matches!(
        name,
        "edit_memo" | "edit_summary" | "change_setting" | "draft_email" | "draft_calendar_event"
    ) || is_of_a_server(name)
}

fn is_running(part: &Value) -> bool {
    part["state"] == "streaming"
        || ToolPart::read(part).is_some_and(|tool| tool.state == Use::Running)
}

/// The text of a message as it goes to other apps.
fn plain(message: &Message) -> String {
    let texts = message
        .parts
        .iter()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str());
    let texts: Vec<String> = match message.role {
        Role::User => texts.map(str::to_owned).collect(),
        Role::Assistant => texts.map(strip).collect(),
    };
    texts.join("\n")
}

/// The name of a file for an answer, from its first line.
fn file_name(text: &str) -> String {
    let line = text
        .lines()
        .map(|line| {
            line.trim_start_matches(|it: char| "#>*-".contains(it) || it.is_whitespace())
                .trim()
        })
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let mut name = String::new();
    for letter in line.nfkd().filter(char::is_ascii) {
        if letter.is_ascii_alphanumeric() {
            name.push(letter.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(LONGEST_FILE_NAME);
    let name = name.trim_end_matches('-');
    format!("{}.md", if name.is_empty() { "answer" } else { name })
}

impl ChatView {
    fn read(&self, key: String, text: &str) -> Read {
        let mut known = self.read.borrow_mut();
        if let Some(read) = known.get(&key).filter(|read| read.text == text) {
            return read.clone();
        }
        let (linked, sources) = link(text);
        let read = Read {
            text: text.to_owned(),
            markdown: Rc::new(Markdown::read(&linked)),
            sources: Rc::new(sources),
        };
        known.insert(key, read.clone());
        read
    }

    /// What the links of a text do, where the numbered ones are its sources.
    pub(super) fn links(&self, sources: Rc<Vec<Citation>>, cx: &mut Context<Self>) -> Links {
        let find = |sources: &[Citation], url: &str| {
            let number: usize = url.strip_prefix("#cite-")?.parse().ok()?;
            sources.get(number.checked_sub(1)?).cloned()
        };
        let (view, library) = (cx.weak_entity(), self.library.clone());
        let known = sources.clone();
        Links {
            open: Rc::new(move |url, _, cx| match find(&known, url) {
                Some(source) => {
                    let _ = view.update(cx, |_, cx| {
                        cx.emit(ChatEvent::OpenNote {
                            note: source.note,
                            ms: source.ms,
                        });
                    });
                }
                None if url.starts_with("http") || url.starts_with("mailto:") => cx.open_url(url),
                None => {}
            }),
            hint: Rc::new(move |url, window, cx| {
                let source = find(&sources, url)?;
                let contents = library.read(cx).contents();
                let note = contents.notes.iter().find(|note| note.id == source.note);
                let title = title_or_untitled(note.map_or("", |note| &note.title));
                let time = source.ms.map(|ms| format_time(ms).into());
                Some(tooltip(title, time)(window, cx))
            }),
            selection: Some(self.selection.clone()),
        }
    }

    fn render_text(
        &self,
        id: String,
        text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let read = self.read(id.clone(), text);
        let links = self.links(read.sources, cx);
        read.markdown
            .draw(&id, &links, window)
            .debug_selector(|| "chat-text".into())
            .px(px(2.))
            .py_1()
            .into_any_element()
    }

    pub(super) fn fold(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&id) {
            self.unfolded.insert(id);
        }
        self.follows = false;
        cx.notify();
    }

    fn render_activity(
        &self,
        message: &Message,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let parts: Vec<_> = message
            .parts
            .iter()
            .filter(|part| is_activity(part))
            .collect();
        if parts.is_empty() {
            return None;
        }
        let colors = theme(window);
        let id = format!("activity-{}", message.id);
        let open = self.unfolded.contains(&id);
        let image = if parts.iter().any(|part| is_running(part)) {
            spinner("activity-spinner", px(12.), window)
        } else {
            icon("BrainIcon", px(12.), colors.text_muted).into_any_element()
        };
        let inside: Vec<_> = if open {
            parts
                .into_iter()
                .enumerate()
                .map(|(at, part)| self.render_step(&format!("{id}-{at}"), part, window, cx))
                .collect()
        } else {
            Vec::new()
        };
        Some(self.render_fold(
            Fold {
                selector: "chat-activity",
                id,
                label: tr("Activity"),
                image,
                opens: true,
                inside,
            },
            window,
            cx,
        ))
    }

    /// A line that opens what is under it.
    pub(super) fn render_fold(&self, fold: Fold, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let open = self.unfolded.contains(&fold.id) && fold.opens;
        let toggled = fold.id.clone();
        div()
            .my_2()
            .px_2()
            .py_1()
            .rounded(radius::MD)
            .border_1()
            .border_color(colors.border_base)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(colors.text_muted)
            .child(
                div()
                    .debug_selector(|| fold.selector.into())
                    .id(SharedString::from(fold.id))
                    .a11y_button(fold.label.clone())
                    .aria_expanded(open)
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(fold.opens, |view| {
                        view.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.fold(toggled.clone(), cx);
                            }))
                    })
                    .child(fold.image)
                    .child(div().min_w_0().flex_1().truncate().child(fold.label))
                    .child(icon(
                        if open {
                            "ArrowDown01Icon"
                        } else {
                            "ArrowRight01Icon"
                        },
                        px(12.),
                        colors.text_muted,
                    )),
            )
            .when(open, |view| {
                view.child(
                    div()
                        .mt_1()
                        .pt_2()
                        .px_1()
                        .border_t_1()
                        .border_color(colors.border_base)
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .children(fold.inside),
                )
            })
    }

    fn render_step(
        &self,
        id: &str,
        part: &Value,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let Some(tool) = ToolPart::read(part) else {
            let image = if is_running(part) {
                spinner(SharedString::from(format!("{id}-spinner")), px(12.), window)
            } else {
                icon("BrainIcon", px(12.), colors.text_muted).into_any_element()
            };
            let text = part["text"].as_str().unwrap_or_default().trim().to_owned();
            return div()
                .flex()
                .items_start()
                .gap_2()
                .child(div().pt(px(2.)).child(image))
                .child(div().min_w_0().flex_1().child(SharedString::from(text)))
                .into_any_element();
        };
        self.render_quiet_tool(id, &tool, window, cx)
    }

    pub(super) fn render_message(
        &self,
        message: &Message,
        is_last_answer: bool,
        can_branch: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let time = time_text(message.time().with_timezone(&chrono::Local).time());
        let time = div()
            .id(SharedString::from(format!("time-{}", message.id)))
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .tooltip(tooltip(day_and_time(message.time()), None))
            .child(time);
        let row = div()
            .group("chat-message")
            .py_2()
            .flex()
            .flex_col()
            .min_w_0()
            .text_size(px(14.))
            .line_height(px(20.));
        let under = div()
            .mt_1()
            .min_h_6()
            .flex()
            .items_center()
            .gap_1()
            .opacity(0.)
            .group_hover("chat-message", |view| view.opacity(1.));
        if message.role == Role::User {
            return row
                .items_end()
                .child(
                    div()
                        .max_w(gpui::relative(0.85))
                        .px_3()
                        .py_1()
                        .rounded(radius::LG)
                        .bg(colors.layer_2)
                        .child(self.selection.draw(
                            message.id.clone().into(),
                            plain(message).into(),
                            false,
                            [],
                            window,
                        )),
                )
                .child(under.child(time))
                .into_any_element();
        }
        let mut said = Vec::new();
        for (at, part) in message.parts.iter().enumerate() {
            let id = format!("{}-{at}", message.id);
            if part["type"] == "text" {
                let text = part["text"].as_str().unwrap_or_default();
                if !text.trim().is_empty() {
                    said.push(self.render_text(id, text, window, cx));
                }
            } else if let Some(tool) = ToolPart::read(part)
                && tools_in_sight(tool.name)
            {
                said.push(self.render_tool(&id, &tool, window, cx));
            }
        }
        row.w_full()
            .children(self.render_activity(message, window, cx))
            .children(said)
            .child(
                self.render_actions(message, is_last_answer, can_branch, under, window, cx)
                    .child(time),
            )
            .into_any_element()
    }

    fn render_actions(
        &self,
        message: &Message,
        is_last_answer: bool,
        can_branch: bool,
        row: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let topic = self.topic();
        let action = |name: &str, label: SharedString, image| {
            let id = SharedString::from(format!("{name}-{}", message.id));
            icon_button(id, label.clone(), image, window)
                .size_6()
                .tooltip(tooltip(label, None))
        };
        let copied = self
            .copied
            .as_ref()
            .is_some_and(|(copied, _)| *copied == message.id);
        let (id, text) = (message.id.clone(), plain(message));
        let (saved, from) = (text.clone(), message.id.clone());
        row.child(
            action(
                "copy",
                tr("Copy message"),
                if copied { "CheckIcon" } else { "CopyIcon" },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                let forget = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(COPIED_TIME).await;
                    let _ = this.update(cx, |this: &mut Self, cx| {
                        this.copied = None;
                        cx.notify();
                    });
                });
                this.copied = Some((id.clone(), forget));
                cx.notify();
            })),
        )
        .child(
            action("save", tr("Save answer as Markdown"), "Download01Icon").on_click(cx.listener(
                move |this, _, _, cx| {
                    let text = format!("{}\n", saved.trim());
                    this.save_file(&file_name(&saved), text, tr("Something went wrong"), cx);
                },
            )),
        )
        .when(can_branch, |view| {
            view.child(
                action("branch", tr("Branch from here"), "GitBranchIcon").on_click(cx.listener(
                    move |_, _, _, cx| {
                        assistant(cx).update(cx, |it, cx| it.branch(topic, &from, cx));
                    },
                )),
            )
        })
        .when(is_last_answer, |view| {
            view.child(
                action("regenerate", tr("Regenerate message"), "RotateCcwIcon")
                    .debug_selector(|| "chat-regenerate".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.follows = true;
                        assistant(cx).update(cx, |it, cx| it.regenerate(topic, cx));
                    })),
            )
        })
    }

    /// Writes a text where the person says.
    pub(super) fn save_file(
        &self,
        name: &str,
        text: String,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) {
        let folder = std::env::home_dir().unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some(name));
        let overlays = self.overlays.clone();
        cx.spawn(async move |_, cx| {
            let written = match chosen.await {
                Ok(Ok(Some(file))) => {
                    let write = async move { std::fs::write(file, text) };
                    cx.background_executor()
                        .spawn(write)
                        .await
                        .map_err(anyhow::Error::from)
                }
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => Err(error),
            };
            if let Err(error) = written {
                tracing::error!(%error, "could not write a file of the chat");
                overlays.update(cx, |overlays, cx| overlays.say_failed(failed, cx));
            }
        })
        .detach();
    }

    pub(super) fn render_error(
        &self,
        error: SharedString,
        too_long: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let topic = self.topic();
        let help: Option<Stateful<Div>> = too_long.then(|| {
            div()
                .id("chat-error-help")
                .map(crate::ui::focus::stop)
                .role(gpui::Role::Link)
                .aria_label(tr("Learn how to fix this"))
                .mt_2()
                .flex()
                .items_center()
                .gap_1()
                .text_size(TEXT_XS)
                .underline()
                .cursor_pointer()
                .on_click(|_, _, cx| cx.open_url(DOCS))
                .child(icon("ExternalLinkIcon", px(12.), colors.danger))
                .child(tr("Learn how to fix this"))
        });
        div()
            .py_2()
            .flex()
            .child(
                div()
                    .id("chat-error")
                    .debug_selector(|| "chat-error".into())
                    .a11y_status(error.clone(), true)
                    .max_w_full()
                    .px_3()
                    .py_1()
                    .flex()
                    .items_start()
                    .gap_2()
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(colors.danger_border)
                    .bg(colors.danger_bg)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(colors.danger)
                    .child(div().min_w_0().flex_1().child(error).children(help))
                    .child(
                        div()
                            .id("chat-retry")
                            .debug_selector(|| "chat-retry".into())
                            .a11y_button(tr("Retry"))
                            .p_1()
                            .rounded(radius::SM)
                            .cursor_pointer()
                            .hover(|view| view.bg(colors.overlay_hover))
                            .tooltip(tooltip(tr("Retry"), None))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.follows = true;
                                assistant(cx).update(cx, |it, cx| it.regenerate(topic, cx));
                            }))
                            .child(icon("RotateCcwIcon", px(12.), colors.danger)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn failed_text(reason: &str) -> SharedString {
        if reason.trim().is_empty() {
            tr("Unknown error")
        } else {
            reason.trim().to_owned().into()
        }
    }

    pub(super) fn tool_label(tool: &ToolPart) -> SharedString {
        let name = tool.name.replace('_', " ");
        let mut letters = name.chars();
        let name = letters.next().map_or(String::new(), |first| {
            first.to_uppercase().chain(letters).collect()
        });
        match tool.state {
            Use::Running => fill(tr("Running {0}…"), "0", &name),
            Use::Failed(_) => fill(tr("{0} failed"), "0", &name),
            Use::Done(_) => name.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_file_is_named_after_the_first_line() {
        assert_eq!(
            file_name("\n## Decisões: até amanhã!\nMore"),
            "decisoes-ate-amanha.md"
        );
        assert_eq!(file_name("---"), "answer.md");
        assert!(file_name(&"word ".repeat(40)).len() <= LONGEST_FILE_NAME + 3);
    }

    #[test]
    fn what_asks_the_person_something_is_never_folded() {
        let tool = |name: &str| json!({"type": format!("tool-{name}"), "state": "input-available"});
        for name in ["edit_memo", "edit_summary", "change_setting"] {
            assert!(!is_activity(&tool(name)), "{name}");
        }
        assert!(is_activity(&tool("search_meetings")));
        assert!(!is_activity(&json!({"type": "reasoning", "text": " "})));
    }
}
