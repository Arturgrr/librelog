//! When a meeting was, its type and who was in it.

use std::{rc::Rc, time::Duration};

use anlg_system_contacts::SystemContact;
use chrono::{DateTime, NaiveDateTime, NaiveTime, TimeZone as _, Utc};
use gpui::{
    AnyElement, App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, Render, SharedString, Subscription, Task, Window, anchored, deferred, div,
    prelude::*, px,
};
use tokio::task::JoinHandle;

use super::{
    calendar::Calendar,
    note_filing::NoteTypeView,
    overlays::{Anchor, Overlays, succeeded},
};
use crate::{
    clock::Zone,
    i18n::{fill, medium_date, time_text, tr},
    library::Live,
    preferences::preferences,
    store::{self, Contact, ContactKind, Joining, MeetingInfo, Origin, Participant, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, icon, icon_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

/// Whether people of the Mac's Contacts are offered.
pub const FROM_CONTACTS: &str = "participants_from_macos_contacts";
const DATE: &str = "%Y-%m-%d %H:%M";
/// How long the address book waits for the person to go on typing.
const TYPING: Duration = Duration::from_millis(200);

pub struct NoteInfo {
    note: String,
    info: Entity<Live<MeetingInfo>>,
    kind: Entity<NoteTypeView>,
    date: Option<(Entity<TextInput>, Subscription)>,
    /// Shown from the moment a date is chosen until it is stored.
    chosen: Option<DateTime<Utc>>,
    query: Entity<TextInput>,
    active: usize,
    /// Who is on the way to the list.
    adding: Vec<(usize, SharedString)>,
    added: usize,
    /// Who is on the way out of it.
    leaving: Vec<String>,
    /// What the address book of the system knows about what is typed.
    system: Rc<Vec<SystemContact>>,
    search: Task<()>,
    /// Of the window, for what fails.
    outer: Entity<Overlays>,
    overlays: Entity<Overlays>,
    calendar: Anchor,
    input: Anchor,
    scroll: gpui::ScrollHandle,
    _subscriptions: [Subscription; 2],
}

pub enum NoteInfoEvent {
    OpenContact(Contact),
}

impl EventEmitter<DismissEvent> for NoteInfo {}
impl EventEmitter<NoteInfoEvent> for NoteInfo {}

impl Focusable for NoteInfo {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

#[derive(Clone)]
struct Offer {
    who: Joining,
    name: SharedString,
    job: SharedString,
}

fn offers(info: &MeetingInfo, system: &[SystemContact], typed: &str) -> Vec<Offer> {
    let typed = typed.trim();
    let wanted = typed.to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let here = |id: &str| info.people.iter().any(|one| one.human == id);
    let is_like = |text: &str| text.to_lowercase().contains(&wanted);
    let people = &info.contacts.people;
    let known = people
        .iter()
        .filter(|it| !here(&it.id) && !it.label().is_empty())
        .filter(|it| is_like(&it.name) || is_like(&it.email) || is_like(&it.phone))
        .map(|it| Offer {
            who: Joining::Known(it.id.clone()),
            name: it.label().to_owned().into(),
            job: it.job_title.clone().into(),
        });
    let system = store::only_new(system.to_vec(), people);
    let system = system.into_iter().map(|it| Offer {
        name: it.name.clone().into(),
        job: it.job_title.clone().into(),
        who: Joining::System(it),
    });
    let mut offers: Vec<_> = known.chain(system).collect();
    if !offers.iter().any(|it| it.name.to_lowercase() == wanted) {
        let new = Offer {
            who: Joining::New(typed.to_owned()),
            name: typed.to_owned().into(),
            job: SharedString::default(),
        };
        offers.insert(0, new);
    }
    offers
}

fn read_date(text: &str) -> Result<DateTime<Utc>, SharedString> {
    let text = text.trim().replace('T', " ");
    if text.is_empty() {
        return Err(tr("Date and time are required"));
    }
    NaiveDateTime::parse_from_str(&text, DATE)
        .ok()
        .and_then(|at| Zone.from_local_datetime(&at).earliest())
        .map(|at| at.with_timezone(&Utc))
        .ok_or_else(|| tr("Enter a valid date and time"))
}

impl NoteInfo {
    pub fn new(note: String, outer: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let of = note.clone();
        let info = Live::new(
            &[
                "sessions",
                "session_participants",
                "humans",
                "organizations",
                "transcripts",
            ],
            move |db| {
                let note = of.clone();
                Box::pin(async move { store::load_meeting_info(&db, &note).await })
            },
            cx,
        );
        let query = cx.new(|cx| {
            let hint = tr("Add participants");
            TextInput::new(hint.clone(), cx)
                .inline()
                .text_size(TEXT)
                .label(hint)
        });
        let subscriptions = [
            cx.observe(&info, |this, info, cx| {
                if this.chosen.is_some() && info.read(cx).value().at == this.chosen {
                    this.chosen = None;
                }
                let info = info.read(cx).value();
                (this.leaving).retain(|id| info.people.iter().any(|one| one.id == *id));
                cx.notify();
            }),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.active = 0;
                    this.search_system(cx);
                    cx.notify();
                }
            }),
        ];
        let overlays = cx.new(|_| Overlays::default());
        let kind = cx.new(|cx| NoteTypeView::new(note.clone(), overlays.clone(), cx));
        Self {
            note,
            info,
            kind,
            date: None,
            chosen: None,
            query,
            active: 0,
            adding: Vec::new(),
            added: 0,
            leaving: Vec::new(),
            system: Rc::default(),
            search: Task::ready(()),
            outer,
            overlays,
            calendar: Anchor::default(),
            input: Anchor::default(),
            scroll: gpui::ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Asks the Mac's Contacts, when the person lets it.
    fn search_system(&mut self, cx: &mut Context<Self>) {
        let typed = self.query.read(cx).buffer.text.trim().to_owned();
        let on = cfg!(target_os = "macos")
            && preferences(cx).read(cx).settings().is_on(FROM_CONTACTS)
            && typed.chars().count() >= 2;
        if !on {
            self.system = Rc::default();
            self.search = Task::ready(());
            return;
        }
        let store = cx.global::<Store>().clone();
        self.search = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let found = store.spawn(|_| async move {
                tokio::task::spawn_blocking(move || anlg_system_contacts::search(&typed))
                    .await?
                    .map_err(anyhow::Error::msg)
            });
            let found = match found.await {
                Ok(Ok(found)) => found,
                failed => {
                    tracing::warn!(error = ?failed.map(|it| it.err()), "could not search the contacts");
                    Vec::new()
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.system = Rc::new(found);
                cx.notify();
            });
        });
    }

    fn after(
        &self,
        work: JoinHandle<anyhow::Result<()>>,
        cx: &mut Context<Self>,
        end: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let ok = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                end(this, ok, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.at(cx).unwrap_or_else(Utc::now).with_timezone(&Zone);
        let input = cx.new(|cx| {
            let mut input = TextInput::new("2026-12-31 09:30", cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Edit date"));
            input.set_text(at.format(DATE).to_string(), cx);
            input
        });
        window.focus(&input.focus_handle(cx), cx);
        let typed = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Submitted => this.save_date(window, cx),
            InputEvent::Changed => cx.notify(),
            InputEvent::Rejected => {}
        });
        self.date = Some((input, typed));
        cx.notify();
    }

    fn leave_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.date = None;
        window.focus(&self.query.focus_handle(cx), cx);
        cx.notify();
    }

    fn save_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = &self.date else {
            return;
        };
        let Ok(at) = read_date(&input.read(cx).buffer.text) else {
            return;
        };
        self.leave_date(window, cx);
        if self.at(cx) == Some(at) {
            return;
        }
        self.chosen = Some(at);
        let note = self.note.clone();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::set_note_date(&db, &note, at).await });
        self.after(work, cx, |this, ok, cx| {
            if !ok {
                this.chosen = None;
                this.outer.update(cx, |outer, cx| {
                    outer.say_failed(tr("Could not update the note date."), cx);
                });
            }
        });
    }

    fn choose_day(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = &self.date else {
            return;
        };
        let now = read_date(&input.read(cx).buffer.text).ok();
        let now = now.map(|at| at.with_timezone(&Zone).naive_local());
        let time = now.map_or(NaiveTime::MIN, |at| at.time());
        let input = input.clone();
        let calendar = cx.new(|cx| {
            let pick = move |day: Option<chrono::NaiveDate>, _: &mut Window, cx: &mut App| {
                if let Some(day) = day {
                    let text = day.and_time(time).format(DATE).to_string();
                    input.update(cx, |input, cx| input.set_text(text, cx));
                }
            };
            Calendar::new(now.map(|at| at.date()), pick, cx).always(tr("Edit date"))
        });
        let position = self.calendar.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, calendar, window, cx);
        });
    }

    fn at(&self, cx: &App) -> Option<DateTime<Utc>> {
        self.chosen.or(self.info.read(cx).value().at)
    }

    fn add(&mut self, offer: Offer, window: &mut Window, cx: &mut Context<Self>) {
        self.added += 1;
        self.active = 0;
        let (key, note) = (self.added, self.note.clone());
        self.adding.push((key, offer.name));
        self.leaving.clear();
        self.query
            .update(cx, |query, cx| query.set_text(String::new(), cx));
        window.focus(&self.query.focus_handle(cx), cx);
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::add_person(&db, &note, offer.who).await });
        self.after(work, cx, move |this, _, _| {
            this.adding.retain(|(one, _)| *one != key);
        });
    }

    fn remove(&mut self, person: Participant, cx: &mut Context<Self>) {
        let (id, note) = (person.id.clone(), self.note.clone());
        self.leaving.push(id.clone());
        cx.notify();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::remove_participant(&db, &note, &person).await });
        self.after(work, cx, move |this, ok, _| {
            if !ok {
                this.leaving.retain(|one| *one != id);
            }
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.focus_handle(cx).is_focused(window) {
            return;
        }
        let info = self.info.read(cx).value();
        let typed = self.query.read(cx).buffer.text.clone();
        let offers = offers(&info, &self.system, &typed);
        let at = self.active.min(offers.len().saturating_sub(1));
        match event.keystroke.key.as_str() {
            "down" if at + 1 < offers.len() => self.active = at + 1,
            "up" => self.active = at.saturating_sub(1),
            "enter" | "tab" if !offers.is_empty() => {
                self.add(offers[at].clone(), window, cx);
            }
            "backspace" if typed.is_empty() => {
                let last = (info.people.iter()).rfind(|one| !self.leaving.contains(&one.id));
                match last {
                    Some(last) => self.remove(last.clone(), cx),
                    None => return,
                }
            }
            _ => return,
        }
        self.scroll.scroll_to_item(self.active);
        cx.stop_propagation();
        cx.notify();
    }

    fn render_date(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let Some((input, _)) = &self.date else {
            let text = self.at(cx).map_or_else(
                || tr("Unknown date"),
                |at| {
                    let at = at.with_timezone(&Zone);
                    format!("{} {}", medium_date(at.date_naive()), time_text(at.time())).into()
                },
            );
            return div()
                .h_7()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.text_muted)
                        .child(text),
                )
                .child(
                    icon_button(
                        "note-date-edit",
                        tr("Edit date"),
                        "PencilEdit01Icon",
                        window,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.edit_date(window, cx))),
                )
                .into_any_element();
        };
        let wrong = read_date(&input.read(cx).buffer.text).err();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .h_7()
                    .flex()
                    .items_center()
                    .child(div().min_w_0().flex_1().child(input.clone()))
                    .child(
                        icon_button(
                            "note-date-day",
                            tr("Choose a day"),
                            "Calendar03Icon",
                            window,
                        )
                        .relative()
                        .child(self.calendar.track())
                        .on_click(cx.listener(|this, _, window, cx| this.choose_day(window, cx))),
                    )
                    .child(
                        icon_button(
                            "note-date-cancel",
                            tr("Cancel date edit"),
                            "Cancel01Icon",
                            window,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.leave_date(window, cx))),
                    )
                    .child(
                        icon_button("note-date-save", tr("Save date"), "CheckIcon", window)
                            .when(wrong.is_some(), |view| view.opacity(0.5))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_date(window, cx)),
                            ),
                    ),
            )
            .children(wrong.map(|wrong| {
                div()
                    .id("note-date-error")
                    .a11y_status(wrong.clone(), false)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(wrong)
            }))
            .into_any_element()
    }

    fn render_person(
        &self,
        person: &Participant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let name = if person.is_self {
            tr("You")
        } else {
            person.name.clone().into()
        };
        let origin = person.origin.map(|origin| match origin {
            Origin::Spoke => ("Mic01Icon", tr("Spoke in this meeting")),
            Origin::Mentioned => ("QuotesIcon", tr("Mentioned, but didn't speak")),
            Origin::Invited => (
                "Mail01Icon",
                tr("Invited, but didn't speak and wasn't mentioned"),
            ),
        });
        let label = match &origin {
            Some((_, how)) => format!("{name}: {how}").into(),
            None => name.clone(),
        };
        let contact = (!person.is_self && !person.human.is_empty()).then(|| Contact {
            kind: ContactKind::Human,
            id: person.human.clone(),
        });
        let gone = person.clone();
        let remove = SharedString::from(format!("person-remove-{name}"));
        chip(window)
            .id(SharedString::from(format!("person-{}", person.id)))
            .child(
                div()
                    .id("open")
                    .debug_selector(|| format!("person-{name}"))
                    .a11y_button(label)
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(contact.is_some(), Styled::cursor_pointer)
                    .children(origin.map(|(picture, _)| icon(picture, px(12.), colors.icon_muted)))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(contact) = contact.clone() {
                            cx.emit(DismissEvent);
                            cx.emit(NoteInfoEvent::OpenContact(contact));
                        }
                    })),
            )
            .child(
                div()
                    .id("remove")
                    .debug_selector(|| remove.to_string())
                    .a11y_button(fill(tr("Remove {0}"), "0", &name))
                    .size_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::SM)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .child(icon("Cancel01Icon", px(10.), colors.icon_muted))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(gone.clone(), cx))),
            )
    }

    fn render_offers(
        &self,
        offers: Vec<Offer>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let active = self.active.min(offers.len().saturating_sub(1));
        let rows: Vec<_> = offers
            .into_iter()
            .enumerate()
            .map(|(index, offer)| {
                let new = matches!(offer.who, Joining::New(_));
                let label = if new {
                    fill(tr("Add \"{0}\""), "0", &offer.name)
                } else {
                    offer.name.clone()
                };
                let small = |text: SharedString| {
                    div()
                        .flex_shrink_0()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(text)
                };
                let system = matches!(offer.who, Joining::System(_));
                div()
                    .id(("offer", index))
                    .debug_selector(|| format!("offer-{}", offer.name))
                    .a11y_option(label.clone(), index == active)
                    .px_3()
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(index == active, |view| view.bg(colors.overlay_hover))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.active != index {
                            this.active = index;
                            cx.notify();
                        }
                    }))
                    .child(div().min_w_0().truncate().font_weight(MEDIUM).child(label))
                    .when(!offer.job.is_empty(), |view| {
                        view.child(small(offer.job.clone()))
                    })
                    .when(system, |view| view.child(small(tr("from Contacts"))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.add(offer.clone(), window, cx);
                    }))
            })
            .collect();
        let list = floating(window)
            .id("offers")
            .role(gpui::Role::ListBox)
            .aria_label(tr("People"))
            .occlude()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .w(px(256.))
            .max_h(px(200.))
            .py_1()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .text_size(TEXT)
            .children(rows);
        deferred(
            anchored()
                .position(self.input.below())
                .snap_to_window_with_margin(px(8.))
                .child(list),
        )
        .with_priority(3)
    }
}

fn chip(window: &Window) -> gpui::Div {
    div()
        .max_w_full()
        .h(px(22.))
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .rounded(radius::SM)
        .bg(theme(window).overlay_hover)
        .text_size(TEXT_XS)
        .font_weight(MEDIUM)
}

impl Render for NoteInfo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let info = self.info.read(cx).value();
        let line = || div().h_px().bg(colors.border_muted);
        let people: Vec<_> = info
            .people
            .iter()
            .filter(|person| !self.leaving.contains(&person.id))
            .map(|person| self.render_person(person, window, cx).into_any_element())
            .collect();
        let listed = |name: &str| info.people.iter().any(|person| person.name == name);
        let adding: Vec<_> = self
            .adding
            .iter()
            .filter(|(_, name)| !listed(name))
            .map(|(_, name)| chip(window).opacity(0.6).child(name.clone()))
            .collect();
        let offers = offers(&info, &self.system, &self.query.read(cx).buffer.text);
        let offers = (!offers.is_empty()).then(|| self.render_offers(offers, window, cx));
        floating(window)
            .id("note-info")
            .debug_selector(|| "note-info".into())
            .a11y_dialog(tr("Meeting info"))
            .capture_key_down(cx.listener(Self::key))
            .w(px(288.))
            .max_h(window.viewport_size().height * 0.8)
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .line_height(px(18.))
            .child(self.render_date(window, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(line())
                    .child(self.kind.clone()),
            )
            .child(
                div().flex().flex_col().gap_2().child(line()).child(
                    div()
                        .relative()
                        .min_h(px(38.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .children(people)
                        .children(adding)
                        .child(
                            div()
                                .debug_selector(|| "note-people".into())
                                .min_w(px(120.))
                                .flex_1()
                                .child(self.query.clone()),
                        )
                        .child(self.input.track()),
                ),
            )
            .children(offers)
            .child(self.overlays.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_offered_by_what_is_typed() {
        let person = |id: &str, name: &str, phone: &str| store::Person {
            id: id.into(),
            name: name.into(),
            phone: phone.into(),
            ..store::Person::default()
        };
        let mut info = MeetingInfo::default();
        info.contacts.people = vec![
            person("lia", "Lia", "555"),
            person("rui", "Rui", "777"),
            person("here", "Lina", ""),
        ];
        info.people.push(Participant {
            id: "p".into(),
            human: "here".into(),
            name: "Lina".into(),
            is_self: false,
            origin: None,
        });
        let system = [SystemContact {
            name: "Liam".into(),
            email: "liam@example.com".into(),
            organization: String::new(),
            job_title: String::new(),
        }];
        let names = |typed: &str| -> Vec<String> {
            let offers = offers(&info, &system, typed);
            offers.iter().map(|it| it.name.to_string()).collect()
        };
        assert_eq!(names("li"), ["li", "Lia", "Liam"]);
        assert_eq!(names("LIA"), ["Lia", "Liam"]);
        assert_eq!(names("777"), ["777", "Rui", "Liam"]);
        assert!(names("  ").is_empty());
    }

    #[test]
    fn a_date_is_read_as_it_is_written() {
        assert!(read_date("2026-07-02 03:53").is_ok());
        assert_eq!(read_date("2026-07-02T03:53"), read_date("2026-07-02 03:53"));
        assert!(read_date("2026-13-02 03:53").is_err());
        assert!(read_date(" ").is_err());
    }
}
