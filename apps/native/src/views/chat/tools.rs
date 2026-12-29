use std::{ops::Range, rc::Rc};

use chrono::{DateTime, Local, Utc};
use gpui::{
    AnyElement, ClipboardItem, Context, Div, HighlightStyle, SharedString, Stateful, StyledText,
    Window, div, prelude::*, px,
};
use serde_json::Value;
use uuid::Uuid;

use super::{
    ChatEvent, ChatView,
    message::{Fold, spinner},
};
use crate::{
    assistant::{
        Question, ToolPart, Use, assistant,
        drafts::{EmailDraft, EventDraft},
        editable,
        servers::{is_of_a_server, text_of},
    },
    i18n::{date_text, fill, plural, time_text, tr},
    store::{EditOf, Proposal},
    ui::{
        components::{
            TEXT, TEXT_SMALL, TEXT_XS, icon, mono, primary_button, raise, text_button,
            title_or_untitled,
        },
        markdown::Markdown,
        theme::{MEDIUM, radius, theme},
    },
    views::diff::{Diff, render_diff},
};

/// How a use of a tool that shows a card is going.
struct Card {
    id: String,
    icon: &'static str,
    label: SharedString,
    running: bool,
    failed: Option<SharedString>,
}

fn status<'a>(tool: &ToolPart<'a>) -> &'a str {
    match tool.state {
        Use::Done(output) => output["status"].as_str().unwrap_or_default(),
        _ => "",
    }
}

fn strings(value: &Value) -> Vec<String> {
    let list = value.as_array().into_iter().flatten();
    list.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Why nothing came of it.
fn refusal(tool: &ToolPart) -> Option<SharedString> {
    match tool.state {
        Use::Failed(reason) => Some(ChatView::failed_text(reason)),
        Use::Done(output) if output["status"] == "error" => Some(ChatView::failed_text(
            output["message"].as_str().unwrap_or_default(),
        )),
        _ => None,
    }
}

fn is_search(name: &str) -> bool {
    matches!(
        name,
        "list_meetings" | "search_meetings" | "search_sessions"
    )
}

fn moment(value: &Value) -> Option<DateTime<Local>> {
    let time = match value {
        Value::Number(ms) => DateTime::from_timestamp_millis(ms.as_i64()?)?,
        Value::String(text) => DateTime::parse_from_rfc3339(text).ok()?.to_utc(),
        _ => return None,
    };
    Some(time.with_timezone(&Local))
}

fn written(time: DateTime<Local>) -> String {
    format!(
        "{} {}",
        date_text(time.date_naive()),
        time_text(time.time())
    )
}

/// What a search looked for, one thing a line.
fn search_details(input: &Value) -> (SharedString, Vec<SharedString>) {
    let query = input["query"].as_str().unwrap_or_default().trim();
    let mut details = vec![if query.is_empty() {
        tr("Query: none")
    } else {
        fill(tr("Query: {rawQuery}"), "rawQuery", query)
    }];
    let created = &input["filters"]["created_at"];
    if created["kind"] == "relative" {
        let days = created["recent_days"].as_u64().unwrap_or(0) as usize;
        details.push(plural(
            tr(
                "{0, plural, one {Date: recent # day, including today} other {Date: recent # days, including today}}",
            ),
            days,
        ));
    } else if created["kind"] == "absolute" {
        let bounds: Vec<_> = ["gte", "lte", "gt", "lt", "eq"]
            .into_iter()
            .filter_map(|bound| Some(format!("{bound} {}", written(moment(&created[bound])?))))
            .collect();
        if !bounds.is_empty() {
            let text = tr("Date: {dateBounds}");
            details.push(fill(text, "dateBounds", &bounds.join(", ")));
        }
    }
    if let Some(limit) = input["limit"].as_u64() {
        details.push(fill(tr("Limit: {limit}"), "limit", &limit.to_string()));
    }
    let title = if query.is_empty() {
        tr("meetings")
    } else {
        query.to_owned().into()
    };
    (title, details)
}

/// What a tool was given, one thing a line.
fn given(input: &Value) -> Vec<SharedString> {
    let given = input.as_object().into_iter().flatten();
    let given = given.map(|(key, value)| {
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        SharedString::from(format!("{key}: {value}"))
    });
    given.collect()
}

/// A message with `<0>{0}</0>` where the first of `values` goes, and where the
/// values are in it. What is in a value is never read as part of the message.
fn in_bold(message: &str, values: &[&str]) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut places = Vec::new();
    let mut rest = message;
    while let Some((at, mark, value)) = values
        .iter()
        .enumerate()
        .filter_map(|(index, value)| {
            let mark = format!("<{index}>{{{index}}}</{index}>");
            Some((rest.find(&mark)?, mark, value))
        })
        .min_by_key(|(at, ..)| *at)
    {
        text.push_str(&rest[..at]);
        let start = text.len();
        text.push_str(value);
        places.push(start..text.len());
        rest = &rest[at + mark.len()..];
    }
    text.push_str(rest);
    (text, places)
}

impl ChatView {
    /// A use of a tool that asks for nothing, between the thoughts.
    pub(super) fn render_quiet_tool(
        &self,
        id: &str,
        tool: &ToolPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let running = tool.state == Use::Running;
        let search = is_search(tool.name);
        let (label, details) = if search {
            let (title, details) = search_details(tool.input);
            let label = match tool.state {
                Use::Running => tr("Searching for: {titleQuery}"),
                Use::Done(_) => tr("Searched for: {titleQuery}"),
                Use::Failed(_) => tr("Search failed: {titleQuery}"),
            };
            (fill(label, "titleQuery", &title), details)
        } else {
            (Self::tool_label(tool), given(tool.input))
        };
        let image = if running {
            spinner(SharedString::from(format!("{id}-spinner")), px(12.), window)
        } else {
            let name = if search {
                "Search01Icon"
            } else {
                "Wrench01Icon"
            };
            icon(name, px(12.), colors.text_muted).into_any_element()
        };
        let body = self.render_what_it_did(id, tool, details, window, cx);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(image)
                    .child(div().min_w_0().flex_1().truncate().child(label)),
            )
            .child(body.pl_5())
            .into_any_element()
    }

    fn render_what_it_did(
        &self,
        id: &str,
        tool: &ToolPart,
        details: Vec<SharedString>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_size(TEXT_SMALL)
            .children(details);
        match tool.state {
            Use::Failed(reason) => {
                body = body.child(
                    div()
                        .text_color(theme(window).danger)
                        .child(Self::failed_text(reason)),
                );
            }
            Use::Done(output) if is_search(tool.name) => {
                body = body.child(self.render_found(id, output, window, cx));
            }
            Use::Done(output) => {
                let text = text_of(output).unwrap_or_else(|| match output {
                    Value::String(text) => text.clone(),
                    output => {
                        let mut output = output.clone();
                        if let Some(output) = output.as_object_mut() {
                            output.remove("contextText");
                        }
                        serde_json::to_string_pretty(&output).unwrap_or_default()
                    }
                });
                body = body.child(
                    div()
                        .id(SharedString::from(format!("{id}-output")))
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .child(SharedString::from(text)),
                );
            }
            Use::Running => {}
        }
        body
    }

    /// A use of a tool of an MCP server, which can wait for the person.
    fn render_of_a_server(
        &self,
        id: &str,
        tool: &ToolPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let waiting = {
            let assistant = assistant(cx);
            let talk = assistant.read(cx).talk(self.topic());
            match talk.approval(tool.id).map(|it| &it.question) {
                Some(Question::Server { server, tool, .. }) => Some((server.clone(), tool.clone())),
                _ => None,
            }
        };
        let Some((server, name)) = waiting else {
            let running = tool.state == Use::Running;
            let image = if running {
                spinner(SharedString::from(format!("{id}-spinner")), px(12.), window)
            } else {
                icon("Wrench01Icon", px(12.), theme(window).text_muted).into_any_element()
            };
            let did = self.render_what_it_did(id, tool, given(tool.input), window, cx);
            let fold = Fold {
                selector: "chat-server-tool",
                id: id.to_owned(),
                label: Self::tool_label(tool),
                image,
                opens: !running,
                inside: vec![did.into_any_element()],
            };
            return self.render_fold(fold, window, cx).into_any_element();
        };
        let colors = theme(window);
        let (text, strong) = in_bold(
            &tr("Allow <0>{0}</0> on the MCP server <1>{1}</1>?"),
            &[&name, &server],
        );
        let bold = HighlightStyle {
            font_weight: Some(MEDIUM),
            ..HighlightStyle::default()
        };
        let text =
            StyledText::new(text).with_highlights(strong.into_iter().map(|range| (range, bold)));
        let input = serde_json::to_string_pretty(tool.input).unwrap_or_default();
        div()
            .my_2()
            .px(px(14.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(radius::MD)
            .border_1()
            .border_color(colors.border_base)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .child(div().child(text))
            .child(
                mono(input)
                    .id(SharedString::from(format!("{id}-input")))
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted),
            )
            .child(
                self.render_answer(tool.id, tr("Decline"), tr("Allow"), window, cx)
                    .flex()
                    .gap_2(),
            )
            .into_any_element()
    }

    fn render_found(
        &self,
        id: &str,
        output: &Value,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let list = output["results"]
            .as_array()
            .or(output["meetings"].as_array());
        let found = list.into_iter().flatten().filter_map(|item| {
            let note = item["id"].as_str()?.to_owned();
            let title = title_or_untitled(item["title"].as_str().unwrap_or_default());
            let time = ["started_at", "date", "created_at"]
                .iter()
                .find_map(|key| moment(&item[key]))
                .map(written);
            let excerpt = match item["excerpt"].as_str() {
                Some(text) if !text.is_empty() => text.to_owned().into(),
                _ => tr("No excerpt available"),
            };
            Some(
                div()
                    .id(SharedString::from(format!("{id}-{note}")))
                    .debug_selector(|| "chat-found".into())
                    .map(crate::ui::focus::stop)
                    .role(gpui::Role::Link)
                    .aria_label(title.clone())
                    .w(px(190.))
                    .flex_shrink_0()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded(radius::MD)
                    .border_1()
                    .border_color(colors.border_muted)
                    .bg(colors.layer_2)
                    .cursor_pointer()
                    .hover(|view| view.border_color(colors.border_strong))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ChatEvent::OpenNote {
                            note: note.clone(),
                            ms: None,
                        });
                    }))
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT_XS)
                            .font_weight(MEDIUM)
                            .text_color(colors.text_base)
                            .child(title),
                    )
                    .children(time)
                    .child(div().line_clamp(3).text_size(TEXT_XS).child(excerpt)),
            )
        });
        let found: Vec<_> = found.collect();
        if found.is_empty() {
            return div()
                .py_2()
                .text_center()
                .text_size(TEXT_XS)
                .child(tr("No results found"))
                .into_any_element();
        }
        div()
            .id(SharedString::from(format!("{id}-found")))
            .py_1()
            .flex()
            .gap_1()
            .overflow_x_scroll()
            .children(found)
            .into_any_element()
    }

    /// A use of a tool with a card, which can ask the person something.
    pub(super) fn render_tool(
        &self,
        id: &str,
        tool: &ToolPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match tool.name {
            name if is_of_a_server(name) => self.render_of_a_server(id, tool, window, cx),
            "edit_memo" => self.render_edit(id, tool, EditOf::Memo, window, cx),
            "edit_summary" => self.render_edit(id, tool, EditOf::Summary, window, cx),
            "change_setting" => self.render_setting(id, tool, window, cx),
            "draft_email" => self.render_email(id, tool, window, cx),
            _ => self.render_event(id, tool, window, cx),
        }
    }

    fn render_card(
        &self,
        card: Card,
        body: Option<Div>,
        foot: Option<Div>,
        window: &Window,
    ) -> AnyElement {
        let colors = theme(window);
        let failed = card.failed.is_some();
        let ink = if failed {
            colors.danger
        } else {
            colors.text_muted
        };
        raise(div(), window)
            .my(px(10.))
            .rounded(radius::LG)
            .overflow_hidden()
            .bg(colors.card)
            .when(failed, |view| view.border_color(colors.danger_border))
            .text_size(TEXT)
            .line_height(px(20.))
            .child(
                div()
                    .px(px(14.))
                    .py_2()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .bg(if failed {
                        colors.danger_bg
                    } else {
                        colors.layer_2
                    })
                    .text_color(ink)
                    .child(if card.running {
                        spinner(
                            SharedString::from(format!("{}-spinner", card.id)),
                            px(16.),
                            window,
                        )
                    } else {
                        icon(card.icon, px(16.), ink).into_any_element()
                    })
                    .child(div().font_weight(MEDIUM).child(card.label)),
            )
            .children(body.map(|body| body.px(px(14.)).py(px(10.)).flex().flex_col().gap(px(10.))))
            .children(card.failed.map(|text| {
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(colors.danger_border)
                    .bg(colors.danger_bg)
                    .text_color(colors.danger)
                    .child(icon("CancelCircleIcon", px(16.), colors.danger))
                    .child(div().min_w_0().flex_1().child(text))
            }))
            .children(foot.map(|foot| {
                foot.px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(colors.border_muted)
            }))
            .into_any_element()
    }

    /// The two buttons of what waits for the person.
    fn render_answer(
        &self,
        call: &str,
        no: SharedString,
        yes: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let settle = |agreed: bool| {
            let call = call.to_owned();
            cx.listener(move |_: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.emit(ChatEvent::Settle {
                    call: call.clone(),
                    agreed,
                });
            })
        };
        div()
            .justify_end()
            .child(text_button("chat-decline", no, window).on_click(settle(false)))
            .child(primary_button("chat-agree", yes, window).on_click(settle(true)))
    }

    fn render_edit(
        &self,
        id: &str,
        tool: &ToolPart,
        of: EditOf,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let waiting: Option<Proposal> = {
            let assistant = assistant(cx);
            let assistant = assistant.read(cx);
            match assistant
                .talk(self.topic())
                .approval(tool.id)
                .map(|it| &it.question)
            {
                Some(Question::Edit(proposal)) => Some(proposal.clone()),
                _ => None,
            }
        };
        let failed = matches!(tool.state, Use::Failed(_));
        let label = match (of, status(tool)) {
            (EditOf::Memo, _) if tool.state == Use::Running => tr("Edit memo"),
            (EditOf::Summary, _) if tool.state == Use::Running => tr("Editing summary"),
            (EditOf::Memo, _) if failed => tr("Memo edit failed"),
            (EditOf::Summary, _) if failed => tr("Summary edit failed"),
            (EditOf::Memo, "applied") => tr("Memo updated"),
            (EditOf::Summary, "applied") => tr("Summary updated"),
            (EditOf::Memo, "declined") => tr("Memo edit declined"),
            (EditOf::Summary, "declined") => tr("Summary edit declined"),
            (EditOf::Memo, _) => tr("Edit memo"),
            (EditOf::Summary, _) => tr("Edit summary"),
        };
        let card = Card {
            id: id.to_owned(),
            icon: "PencilIcon",
            label,
            running: tool.state == Use::Running && waiting.is_none(),
            failed: refusal(tool),
        };
        let frame = |inside: AnyElement| {
            div().child(
                div()
                    .id(SharedString::from(format!("{id}-text")))
                    .max_h(px(256.))
                    .overflow_y_scroll()
                    .px_3()
                    .py(px(10.))
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(colors.border_muted)
                    .text_color(colors.text_muted)
                    .child(inside),
            )
        };
        let content = tool.input["content"].as_str().unwrap_or_default();
        let body = match &waiting {
            Some(proposal) => {
                let diff = Diff::new(&proposal.current, &proposal.proposed);
                Some(frame(render_diff(&diff, window).into_any_element()))
            }
            None if content.is_empty() => None,
            None => {
                let links = self.links(Rc::default(), cx);
                let text = Markdown::read(content).draw(id, &links, window);
                Some(frame(text.into_any_element()))
            }
        };
        let edit = match tool.state {
            Use::Done(output) if output["status"] == "applied" => output["editId"].as_str(),
            _ => None,
        };
        let foot = if waiting.is_some() {
            let yes = match of {
                EditOf::Memo => tr("Apply to memo"),
                EditOf::Summary => tr("Apply to summary"),
            };
            Some(self.render_answer(tool.id, tr("Decline"), yes, window, cx))
        } else {
            edit.filter(|edit| self.undoable.contains(*edit))
                .map(|edit| {
                    let edit = edit.to_owned();
                    div().justify_end().child(
                        text_button("chat-undo-edit", tr("Undo"), window).on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Undo(edit.clone()))),
                        ),
                    )
                })
        };
        self.render_card(card, body, foot, window)
    }

    fn render_setting(
        &self,
        id: &str,
        tool: &ToolPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let waiting = {
            let assistant = assistant(cx);
            let assistant = assistant.read(cx);
            assistant.talk(self.topic()).approval(tool.id).is_some()
        };
        let failed = refusal(tool);
        let label = match status(tool) {
            _ if tool.state == Use::Running => tr("Change a setting?"),
            _ if failed.is_some() => tr("Setting not changed"),
            "applied" => tr("Setting changed"),
            "unchanged" => tr("Setting already set"),
            "declined" => tr("Setting change canceled"),
            _ => tr("Change a setting"),
        };
        let card = Card {
            id: id.to_owned(),
            icon: "Settings02Icon",
            label,
            running: tool.state == Use::Running && !waiting,
            failed,
        };
        let body = tool.input["key"].as_str().map(|key| {
            let name = editable(key).map_or(key, |setting| &setting.description);
            let value = &tool.input["value"];
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            div().child(SharedString::from(format!("{name}: {value}")))
        });
        let foot = waiting
            .then(|| self.render_answer(tool.id, tr("Cancel"), tr("Change setting"), window, cx));
        self.render_card(card, body, foot, window)
    }

    fn render_email(
        &self,
        id: &str,
        tool: &ToolPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let running = tool.state == Use::Running;
        let failed = refusal(tool);
        let text = |key: &str| tool.input[key].as_str().unwrap_or_default().to_owned();
        let draft = EmailDraft {
            to: strings(&tool.input["to"]),
            cc: strings(&tool.input["cc"]),
            subject: text("subject"),
            body: text("body"),
        };
        let body = (!running && failed.is_none()).then(|| {
            let line = |label, text: String| {
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .w(px(56.))
                            .flex_shrink_0()
                            .text_color(colors.text_muted)
                            .child(label),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(SharedString::from(text)))
            };
            let (copied, opened) = (draft.clone(), draft.clone());
            div()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(
                            (!draft.to.is_empty()).then(|| line(tr("To"), draft.to.join(", "))),
                        )
                        .children(
                            (!draft.cc.is_empty()).then(|| line(tr("Cc"), draft.cc.join(", "))),
                        )
                        .child(line(tr("Subject"), draft.subject.clone()).font_weight(MEDIUM)),
                )
                .child(self.render_draft_text(id, &draft.body))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            text_button("chat-email-copy", tr("Copy"), window).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copied.text()));
                                    this.overlays.update(cx, |overlays, cx| {
                                        overlays.say(tr("Email copied"), None, cx);
                                    });
                                }),
                            ),
                        )
                        .child(
                            primary_button("chat-email-open", tr("Open in Mail"), window).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let (link, is_cut) = opened.link();
                                    if is_cut {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            opened.body.clone(),
                                        ));
                                        let text = format!(
                                            "{}. {}",
                                            tr("The email is too long to open whole"),
                                            tr(
                                                "Its full text is on the clipboard. Paste it over the shortened body."
                                            ),
                                        );
                                        this.overlays.update(cx, |overlays, cx| {
                                            overlays.say(text.into(), None, cx);
                                        });
                                    }
                                    cx.open_url(&link);
                                }),
                            ),
                        ),
                )
        });
        let card = Card {
            id: id.to_owned(),
            icon: "Mail01Icon",
            label: if running {
                tr("Drafting email…")
            } else {
                tr("Email draft")
            },
            running,
            failed,
        };
        self.render_card(card, body, None, window)
    }

    fn render_draft_text(&self, id: &str, text: &str) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!("{id}-body")))
            .max_h(px(256.))
            .overflow_y_scroll()
            .child(SharedString::from(text.to_owned()))
    }

    fn render_event(
        &self,
        id: &str,
        tool: &ToolPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let running = tool.state == Use::Running;
        let event = EventDraft::read(tool.input);
        let failed = refusal(tool).or_else(|| {
            let reason = event.as_ref().err()?;
            (!running).then(|| reason.clone().into())
        });
        let shown = event.ok().filter(|_| !running && failed.is_none());
        let body = shown.map(|event| {
            let (start, end) = (
                event.start.with_timezone(&Local),
                event.end.with_timezone(&Local),
            );
            let when = format!("{} – {}", written(start), time_text(end.time()));
            let muted = |text: String| {
                div()
                    .truncate()
                    .text_color(colors.text_muted)
                    .child(SharedString::from(text))
            };
            let description = event.description.clone();
            let (saved, opened) = (event.clone(), event.clone());
            div()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .font_weight(MEDIUM)
                                .child(SharedString::from(event.title.clone())),
                        )
                        .child(muted(when))
                        .children((!event.location.is_empty()).then(|| muted(event.location)))
                        .children(
                            (!event.attendees.is_empty())
                                .then(|| muted(event.attendees.join(", "))),
                        ),
                )
                .children(
                    (!description.is_empty()).then(|| self.render_draft_text(id, &description)),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            text_button("chat-event-save", tr("Save .ics…"), window).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let failed = tr("Could not save the event");
                                    let text = event_file(&saved);
                                    this.save_file(&event_name(&saved.title), text, failed, cx);
                                }),
                            ),
                        )
                        .child(
                            primary_button("chat-event-open", tr("Add to calendar"), window)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let file = std::env::temp_dir().join(event_name(&opened.title));
                                    match std::fs::write(&file, event_file(&opened)) {
                                        Ok(()) => cx.open_with_system(&file),
                                        Err(error) => {
                                            tracing::error!(%error, "could not write an event");
                                            this.overlays.update(cx, |overlays, cx| {
                                                let text = tr("Could not open your calendar app");
                                                overlays.say_failed(text, cx);
                                            });
                                        }
                                    }
                                })),
                        ),
                )
        });
        let card = Card {
            id: id.to_owned(),
            icon: "Calendar03Icon",
            label: if running {
                tr("Drafting event…")
            } else {
                tr("Event draft")
            },
            running,
            failed,
        };
        self.render_card(card, body, None, window)
    }
}

fn event_file(event: &EventDraft) -> String {
    event.file(Utc::now(), &Uuid::new_v4().to_string())
}

fn event_name(title: &str) -> String {
    let name = title.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], " ");
    let name = name.trim_matches(['.', ' ']);
    format!("{}.ics", if name.is_empty() { "event" } else { name })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_of_an_event_stays_in_its_folder() {
        assert_eq!(event_name("../a/b: c"), "a b  c.ics");
        assert_eq!(event_name(" "), "event.ics");
    }

    #[test]
    fn a_name_is_never_read_as_part_of_the_question() {
        let message = "No <1>{1}</1>, permitir <0>{0}</0>?";
        let (text, places) = in_bold(message, &["<1>{1}</1>", "Linear"]);
        assert_eq!(text, "No Linear, permitir <1>{1}</1>?");
        assert_eq!(places, [3..9, 20..30]);
    }
}
