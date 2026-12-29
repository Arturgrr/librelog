//! What the app writes about the person from their meetings, shown when no
//! automation is chosen.

use std::collections::HashSet;

use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, Render, SharedString, Subscription, Window,
    div, prelude::*, px,
};
use serde_json::json;

use super::{kit, put};
use crate::{
    automations::{
        Update, automations,
        knowledge::{Fact, Topic, topics},
        quotes::Check,
    },
    i18n::{date_text, fill, plural, time_text, tr},
    preferences::preferences,
    store::Settings,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon, icon_button, raise, text_button, title_or_untitled},
        controls::switch,
        input::{InputEvent, TextInput},
        theme::{MEDIUM, MONO, radius, theme},
        tooltip::tooltip,
    },
    views::saver::Saver,
};

const PROFILE: &str = "agent_profile_doc";
const TOPICS: &str = "knowledge_base_topics";

/// Opens the meeting that says something, at the moment when it was said.
pub struct OpenSource {
    pub note: String,
    pub ms: Option<i64>,
}

pub struct OverviewPage {
    profile: Entity<TextInput>,
    /// The profile that is stored, as far as this page knows.
    stored: String,
    unfolded: HashSet<String>,
    saver: Saver,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<OpenSource> for OverviewPage {}

impl OverviewPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let stored = preferences(cx).read(cx).settings().text(PROFILE);
        let profile = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("Not written yet. Use Update now to write it from your meetings."),
                cx,
            )
            .inline()
            .multiline()
            .wrap_placeholder()
            .rows(10, Some(24))
            .text_size(TEXT_XS)
            .label(tr("Profile for AI agents"));
            input.set_text(stored.clone(), cx);
            input
        });
        Self {
            _subscriptions: [
                cx.observe(&preferences(cx), |this, _, cx| this.follow(cx)),
                cx.observe(&automations(cx), |_, _, cx| cx.notify()),
                cx.subscribe(&profile, |this, _, event, cx| {
                    if matches!(event, InputEvent::Changed) {
                        this.saver.after_typing(cx, |this, cx| this.save(cx));
                    }
                }),
            ],
            profile,
            stored,
            unfolded: HashSet::new(),
            saver: Saver::default(),
        }
    }

    /// Shows a profile that was written again, unless this one is being typed.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let now = preferences(cx).read(cx).settings().text(PROFILE);
        if now != self.stored && self.profile.read(cx).buffer.text == self.stored {
            put(&self.profile, &now, cx);
            self.stored = now;
        }
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let text = self.profile.read(cx).buffer.text.clone();
        if text != self.stored {
            self.stored = text.clone();
            preferences(cx).update(cx, |it, cx| it.set([(PROFILE, text.into())], cx));
        }
    }

    fn delete(&mut self, topic: &str, cx: &mut Context<Self>) {
        let mut list = topics(&preferences(cx).read(cx).settings());
        list.retain(|it| it.title != topic);
        let list = json!(list).to_string();
        preferences(cx).update(cx, |it, cx| it.set([(TOPICS, list.into())], cx));
    }

    fn render_switch(
        &self,
        title: SharedString,
        description: SharedString,
        key: &'static str,
        settings: &Settings,
        window: &Window,
    ) -> Div {
        let on = settings.is_on(key);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .child(title.clone()),
                    )
                    .child(kit::quiet(description, window)),
            )
            .child(
                switch(key, title, on, true, window).on_click(move |_, _, cx| {
                    preferences(cx).update(cx, |it, cx| it.set([(key, (!on).into())], cx));
                }),
            )
    }

    fn render_update(
        &self,
        id: &'static str,
        what: Update,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let updating = automations(cx).read(cx).is_updating(what);
        let has_model = !settings.is_on("intelligence_disabled")
            && ["current_llm_provider", "current_llm_model"]
                .iter()
                .all(|key| !settings.text(key).is_empty());
        let label = if updating {
            tr("Updating…")
        } else {
            tr("Update now")
        };
        let view = text_button(id, label, window).flex_shrink_0();
        if updating {
            return view.opacity(0.5).cursor_default();
        }
        kit::ready_button(
            view,
            (!has_model).then(|| tr("Choose an AI model in Settings first.")),
            cx.listener(move |this, _, _, cx| {
                // It starts from what the person wrote.
                this.save(cx);
                let stored = preferences(cx).update(cx, |it, cx| it.stored(cx));
                cx.spawn(async move |_, cx| {
                    stored.await;
                    cx.update(|cx| {
                        automations(cx).update(cx, |it, cx| it.update_now(what, cx));
                    });
                })
                .detach();
            }),
        )
    }

    fn render_profile(&self, settings: &Settings, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let at = settings.text("agent_profile_updated_at");
        let written = match chrono::DateTime::parse_from_rfc3339(&at) {
            Ok(at) => {
                let at = at.with_timezone(&chrono::Local);
                let at = format!("{} {}", date_text(at.date_naive()), time_text(at.time()));
                fill(tr("Updated {0}"), "0", &at)
            }
            Err(_) => tr("Not written yet."),
        };
        section(
            tr("Profile for AI agents"),
            tr("Your AI model writes a short profile of your work from the last month of meetings: priorities, people, projects and a glossary. Agents connected to Librelog's MCP server read it with get_agent_profile. Sensitive and locked notes are left out, and you can edit it."),
            window,
        )
        .child(self.render_switch(
            tr("Update every week"),
            tr("Rewrites the profile weekly while Librelog is open."),
            "agent_profile_auto_update",
            settings,
            window,
        ))
        .child(
            raise(div(), window)
                .debug_selector(|| "agent-profile".into())
                .px_3()
                .py_2()
                .rounded(radius::MD)
                .bg(colors.bg_base)
                .font_family(MONO)
                .child(self.profile.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(kit::quiet(written, window))
                .child(self.render_update(
                    "update-profile",
                    Update::Profile,
                    settings,
                    window,
                    cx,
                )),
        )
    }

    fn render_fact(&self, id: String, fact: &Fact, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let says = match &fact.quote {
            Some(quote) if !quote.is_empty() => format!("“{quote}”").into(),
            _ => tr("Open the meeting"),
        };
        let (note, ms) = (fact.session_id.clone(), fact.quote_ms.map(|ms| ms as i64));
        let source = div()
            .debug_selector(|| id.clone())
            .id(SharedString::from(id))
            .a11y_button(title_or_untitled(&fact.meeting_title))
            .underline()
            .cursor_pointer()
            .hover(|view| view.text_color(colors.text_base))
            .tooltip(tooltip(says, None))
            .on_click(cx.listener(move |_, _, _, cx| {
                let note = note.clone();
                cx.emit(OpenSource { note, ms });
            }))
            .child(title_or_untitled(&fact.meeting_title));
        let doubt = fact.is_unconfirmed().then(|| {
            let text = if fact.check == Some(Check::NotFound) {
                tr("Quote not found in the meeting")
            } else {
                tr("Only the summary says this")
            };
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(colors.danger)
                .child(icon("TriangleAlertIcon", px(12.), colors.danger))
                .child(text)
        });
        div().pl_5().child(format!("• {}", fact.text)).child(
            div()
                .pl_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_2()
                .child(source)
                .children(doubt),
        )
    }

    fn render_topic(
        &self,
        at: usize,
        topic: &Topic,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let is_open = self.unfolded.contains(&topic.title);
        let doubts = topic.facts.iter().filter(|it| it.is_unconfirmed()).count();
        let mut about = format!("({})", topic.facts.len());
        if doubts > 0 {
            let text = tr("{unconfirmed, plural, one {# to confirm} other {# to confirm}}");
            about = format!("{about} · {}", plural(text, doubts));
        }
        let (title, gone) = (topic.title.clone(), topic.title.clone());
        let facts = topic.facts.iter().enumerate();
        div()
            .flex()
            .items_start()
            .gap_2()
            .text_size(TEXT_XS)
            .line_height(px(18.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .id(("topic", at))
                            .debug_selector(|| format!("topic-{at}"))
                            .a11y_button(topic.title.clone())
                            .min_h_6()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.unfolded.remove(&title) {
                                    this.unfolded.insert(title.clone());
                                }
                                cx.notify();
                            }))
                            .child(icon(
                                if is_open {
                                    "ArrowDown01Icon"
                                } else {
                                    "ArrowRight01Icon"
                                },
                                px(12.),
                                colors.icon_muted,
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(MEDIUM)
                                    .child(topic.title.clone()),
                            )
                            .child(div().text_color(colors.text_muted).child(about)),
                    )
                    .when(is_open, |view| {
                        let facts: Vec<_> = facts
                            .map(|(index, fact)| {
                                self.render_fact(format!("fact-{at}-{index}"), fact, window, cx)
                            })
                            .collect();
                        view.child(
                            div()
                                .mt_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_color(colors.text_muted)
                                .children(facts),
                        )
                    }),
            )
            .child(
                icon_button(
                    SharedString::from(format!("delete-topic-{at}")),
                    fill(tr("Delete {0}"), "0", &topic.title),
                    "TrashIcon",
                    window,
                )
                .size_6()
                .on_click(cx.listener(move |this, _, _, cx| this.delete(&gone, cx))),
            )
    }

    fn render_knowledge(
        &self,
        settings: &Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let topics = topics(settings);
        let list = if topics.is_empty() {
            kit::quiet(tr("No topics yet."), window).into_any_element()
        } else {
            let rows: Vec<_> = topics
                .iter()
                .enumerate()
                .map(|(at, topic)| self.render_topic(at, topic, window, cx))
                .collect();
            div()
                .id("knowledge")
                .max_h_96()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .children(rows)
                .into_any_element()
        };
        section(
            tr("Knowledge base"),
            tr("Your AI model reads new meetings and keeps what is worth remembering on topic pages, such as a project, a client or a process, each fact with the meeting it came from. The chat and agents connected to Librelog's MCP server look things up in it. Librelog checks each fact against the transcript and your notes, without AI, and marks the ones it can't find. Sensitive and locked notes are left out."),
            window,
        )
        .child(self.render_switch(
            tr("Update every day"),
            tr("Reads the meetings since the last update while Librelog is open. The first update reads the last month."),
            "knowledge_base_enabled",
            settings,
            window,
        ))
        .child(list)
        .child(div().flex().justify_end().child(self.render_update(
            "update-knowledge",
            Update::Knowledge,
            settings,
            window,
            cx,
        )))
    }
}

fn section(title: SharedString, description: SharedString, window: &Window) -> Div {
    div()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .rounded(radius::LG)
        .border_1()
        .border_color(theme(window).border_muted)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(px(14.)).font_weight(MEDIUM).child(title))
                .child(kit::quiet(description, window)),
        )
}

fn nothing_chosen(window: &Window) -> Div {
    let colors = theme(window);
    div()
        .min_h(px(224.))
        .px_6()
        .py_10()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .rounded(radius::LG)
        .border_1()
        .border_dashed()
        .border_color(colors.border_strong)
        .text_center()
        .child(
            raise(div(), window)
                .size(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::LG)
                .bg(colors.card)
                .child(icon("ZapIcon", px(20.), colors.text_muted)),
        )
        .child(
            div()
                .mt_4()
                .text_size(px(14.))
                .font_weight(MEDIUM)
                .child(tr("No automation draft yet")),
        )
        .child(
            kit::quiet(
                tr("Choose a starter from the sidebar, or create a workflow and add steps like Zapier."),
                window,
            )
            .mt_1()
            .w_full()
            .max_w(px(384.)),
        )
}

impl Render for OverviewPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = preferences(cx).read(cx).settings();
        let title = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("automations-title")
                    .a11y_heading(tr("Automations"), 1)
                    .text_size(px(20.))
                    .font_weight(MEDIUM)
                    .child(tr("Automations")),
            )
            .child(
                kit::quiet(
                    tr("Automate what happens before, during, or after meetings based on the conditions you choose."),
                    window,
                )
                .text_size(px(14.))
                .line_height(px(22.)),
            );
        let children: Vec<AnyElement> = vec![
            title.into_any_element(),
            nothing_chosen(window).into_any_element(),
            self.render_profile(&settings, window, cx)
                .into_any_element(),
            self.render_knowledge(&settings, window, cx)
                .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(kit::body("automations-overview", children))
    }
}
