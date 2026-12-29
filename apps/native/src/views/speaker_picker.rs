use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    ScrollHandle, SharedString, Subscription, Task, Window, div, prelude::*, px,
};

use crate::{
    i18n::{fill, tr},
    store::{self, Candidate, Reach, Spoke, Store},
    ui::{
        a11y::Accessible,
        avatar::avatar,
        components::{TEXT, TEXT_XS, checkbox, field, floating, icon, primary_button, small_label},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

type Pick = Rc<dyn Fn(Spoke, SharedString, Reach, &mut Window, &mut App)>;

/// A list of who may have spoken, the people of the note first, which makes a
/// contact of a name that is not there.
pub struct SpeakerPicker {
    query: Entity<TextInput>,
    people: Rc<Vec<Candidate>>,
    chosen: Option<Row>,
    active: usize,
    /// Asks whether the name goes to all that the voice says.
    asks_reach: bool,
    everywhere: bool,
    /// Drawn inside a dialog, where choosing is enough.
    inside: bool,
    scroll: ScrollHandle,
    pick: Pick,
    _load: Task<()>,
    _typed: Subscription,
}

#[derive(Clone, PartialEq)]
struct Row {
    who: Spoke,
    name: SharedString,
    candidate: Option<Candidate>,
}

impl EventEmitter<DismissEvent> for SpeakerPicker {}

impl Focusable for SpeakerPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

pub fn candidate_name(person: &Candidate) -> SharedString {
    if person.is_self {
        return tr("You");
    }
    match (person.name.as_str(), person.email.as_str()) {
        ("", "") => tr("Unknown"),
        ("", email) => email.to_owned().into(),
        (name, _) => name.to_owned().into(),
    }
}

impl SpeakerPicker {
    pub fn new(
        note: &str,
        asks_reach: bool,
        pick: impl Fn(Spoke, SharedString, Reach, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            let hint = tr("Select or type to add speaker");
            TextInput::new(hint.clone(), cx)
                .inline()
                .text_size(TEXT)
                .label(hint)
        });
        let typed = cx.subscribe(&query, |this, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                (this.active, this.chosen) = (0, None);
                this.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        let note = note.to_owned();
        let load = cx
            .global::<Store>()
            .spawn(|db| async move { store::load_candidates(&db, &note).await });
        let load = cx.spawn(async move |this, cx| match load.await {
            Ok(Ok(people)) => {
                let _ = this.update(cx, |this, cx| {
                    this.people = Rc::new(people);
                    cx.notify();
                });
            }
            Ok(Err(error)) => tracing::error!(%error, "could not load who may have spoken"),
            Err(_) => {}
        });
        Self {
            query,
            people: Rc::default(),
            chosen: None,
            active: 0,
            asks_reach,
            everywhere: true,
            inside: false,
            scroll: ScrollHandle::new(),
            pick: Rc::new(pick),
            _load: load,
            _typed: typed,
        }
    }

    pub fn inside(mut self) -> Self {
        self.inside = true;
        self
    }

    /// The ones that are like what was typed, and what was typed when nobody has
    /// that name.
    fn rows(&self, cx: &App) -> Vec<Row> {
        let typed = self.query.read(cx).buffer.text.trim().to_owned();
        let wanted = typed.to_lowercase();
        let words = |person: &Candidate| {
            let mut words = vec![candidate_name(person).to_lowercase()];
            words.extend(
                std::iter::once(&person.email)
                    .chain(&person.emails)
                    .map(|email| email.to_lowercase()),
            );
            words
        };
        let mut rows: Vec<Row> = self
            .people
            .iter()
            .filter(|person| words(person).iter().any(|word| word.contains(&wanted)))
            .map(|person| Row {
                who: Spoke::Known(person.id.clone()),
                name: candidate_name(person),
                candidate: Some(person.clone()),
            })
            .collect();
        let known = self
            .people
            .iter()
            .any(|person| words(person).contains(&wanted));
        if !typed.is_empty() && !known {
            rows.push(Row {
                who: Spoke::New(typed.clone()),
                name: typed.into(),
                candidate: None,
            });
        }
        rows
    }

    fn choose(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(row);
        if self.inside {
            self.confirm(window, cx);
        }
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.chosen.clone() else {
            return;
        };
        let reach = if self.asks_reach && self.everywhere {
            Reach::Voice
        } else {
            Reach::Words
        };
        let pick = self.pick.clone();
        cx.emit(DismissEvent);
        window.defer(cx, move |window, cx| {
            pick(row.who, row.name, reach, window, cx);
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let at = self.active.min(rows.len().saturating_sub(1));
        match event.keystroke.key.as_str() {
            "down" if !rows.is_empty() => self.active = (at + 1) % rows.len(),
            "up" if !rows.is_empty() => self.active = (at + rows.len() - 1) % rows.len(),
            "enter" => match rows.get(at) {
                Some(row) if self.chosen.as_ref() == Some(row) => self.confirm(window, cx),
                Some(row) => self.choose(row.clone(), window, cx),
                None => {}
            },
            _ => return,
        }
        self.scroll.scroll_to_item(self.active);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for SpeakerPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let rows = self.rows(cx);
        let active = self.active.min(rows.len().saturating_sub(1));
        let empty = rows.is_empty();
        let nothing = if self.query.read(cx).buffer.text.trim().is_empty() {
            tr("No people")
        } else {
            tr("No matching people")
        };
        let mut before = None;
        let mut items = Vec::new();
        for (index, row) in rows.into_iter().enumerate() {
            let here = row.candidate.as_ref().is_some_and(|one| one.is_here);
            let heading = (before != Some(here)).then(|| {
                if here {
                    tr("Participants")
                } else {
                    tr("People")
                }
            });
            before = Some(here);
            let chosen = self.chosen.as_ref() == Some(&row);
            let label = match &row.candidate {
                Some(_) => row.name.clone(),
                None => fill(tr("Add \"{0}\""), "0", &row.name),
            };
            let picture = match &row.candidate {
                Some(person) => avatar(&row.name, person.photo.clone(), px(24.)).into_any_element(),
                None => icon("PlusIcon", px(16.), colors.icon_muted).into_any_element(),
            };
            let email = row
                .candidate
                .as_ref()
                .map(|person| person.email.clone())
                .filter(|email| !email.is_empty() && **email != *row.name);
            items.push(
                div()
                    .children(heading.map(|heading| small_label(heading, window).px_2()))
                    .child(
                        div()
                            .id(("speaker", index))
                            .a11y_option(label.clone(), chosen)
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(radius::SM)
                            .cursor_pointer()
                            .when(index == active, |view| view.bg(colors.overlay_hover))
                            .when(chosen, |view| view.bg(colors.layer_2))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.active != index {
                                    this.active = index;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose(row.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .size_6()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(picture),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().font_weight(MEDIUM).child(label))
                                    .children(email.map(|email| {
                                        div()
                                            .truncate()
                                            .text_size(TEXT_XS)
                                            .text_color(colors.text_muted)
                                            .child(email)
                                    })),
                            )
                            .when(chosen, |view| {
                                view.child(icon("CheckIcon", px(14.), colors.icon_base))
                            }),
                    ),
            );
        }
        let surface = if self.inside {
            div().w_full()
        } else {
            floating(window).w(px(320.)).p(px(6.))
        };
        surface
            .debug_selector(|| "speaker-picker".into())
            .capture_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_1()
            .text_size(TEXT)
            .child(field(self.query.clone(), Some("Search01Icon"), window))
            .child(
                div()
                    .id("speakers")
                    .role(gpui::Role::ListBox)
                    .max_h(px(if self.inside { 180. } else { 280. }))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(items)
                    .when(empty, |view| {
                        view.child(
                            div()
                                .px_2()
                                .py_1()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(nothing),
                        )
                    }),
            )
            .when(!self.inside, |view| {
                view.child(
                    div()
                        .pt_1()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_3()
                        .when(self.asks_reach, |view| {
                            view.child(
                                div()
                                    .flex_1()
                                    .pl_2()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        checkbox(
                                            "everywhere",
                                            tr("Apply to all"),
                                            self.everywhere,
                                            window,
                                        )
                                        .debug_selector(|| "everywhere".into())
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.everywhere = !this.everywhere;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_color(colors.text_muted)
                                            .child(tr("Apply to all")),
                                    ),
                            )
                        })
                        .child(
                            primary_button("speaker-confirm", tr("Confirm"), window)
                                .debug_selector(|| "speaker-confirm".into())
                                .when(self.chosen.is_none(), |view| view.opacity(0.5))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm(window, cx);
                                })),
                        ),
                )
            })
    }
}
