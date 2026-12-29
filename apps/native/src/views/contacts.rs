use std::rc::Rc;

use gpui::{
    AnyElement, Context, Entity, EventEmitter, Focusable as _, KeyDownEvent, MouseButton,
    MouseDownEvent, Render, SharedString, Subscription, Task, Window, div, prelude::*, px,
    uniform_list,
};

use super::{
    contact_page::{
        ContactPage, ContactPageEvent, ask_delete, organization_avatar, organization_label,
        person_avatar, person_label,
    },
    folders::Dragged,
    list_column::{list_column, list_header},
    menu::MenuItem,
    overlays::{Anchor, Overlays},
};
use crate::{
    i18n::tr,
    library::{Library, Live},
    store::{self, Contact, ContactKind, Contacts, Organization, Person, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, empty_state, field, icon_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

const TABLES: &[&str] = &["humans", "organizations", "session_participants"];

pub enum ContactsEvent {
    OpenNote(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Name,
    NameBackwards,
    Oldest,
    Newest,
}

#[derive(Clone)]
struct PinDrag(Contact);

#[derive(Clone)]
struct Line {
    contact: Contact,
    label: SharedString,
    detail: SharedString,
    pinned: bool,
    read_only: bool,
    /// The first one after the pinned ones.
    apart: bool,
}

/// The people and organizations, and the page of the chosen one.
pub struct ContactsView {
    contacts: Entity<Live<Contacts>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    query: Entity<TextInput>,
    order: Order,
    new_person: Option<(Entity<TextInput>, Subscription)>,
    selected: Option<Contact>,
    page: Option<(Entity<ContactPage>, Subscription)>,
    sort_anchor: Anchor,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ContactsEvent> for ContactsView {}

impl ContactsView {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let contacts = Live::new(
            TABLES,
            |db| Box::pin(async move { store::load_contacts(&db).await }),
            cx,
        );
        let query = cx.new(|cx| {
            TextInput::new(tr("Search contacts..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search contacts..."))
        });
        let subscriptions = [
            cx.observe(&contacts, |_, _, cx| cx.notify()),
            cx.observe(&query, |_, _, cx| cx.notify()),
        ];
        Self {
            contacts,
            library,
            overlays,
            query,
            order: Order::Name,
            new_person: None,
            selected: None,
            page: None,
            sort_anchor: Anchor::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn save(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let (page, _) = self.page.as_ref()?;
        page.update(cx, |page, cx| page.save(cx))
    }

    pub(super) fn select(&mut self, contact: Contact, cx: &mut Context<Self>) {
        self.selected = Some(contact);
        cx.notify();
    }

    /// The chosen one, or the first when nothing is chosen or it is gone.
    pub fn contacts(&self) -> &Entity<Live<Contacts>> {
        &self.contacts
    }

    fn shown(&self, contacts: &Contacts) -> Option<Contact> {
        let first = || {
            let person = contacts
                .people
                .first()
                .map(|person| (ContactKind::Human, &person.id));
            let organization = contacts
                .organizations
                .first()
                .map(|organization| (ContactKind::Organization, &organization.id));
            person.or(organization).map(|(kind, id)| Contact {
                kind,
                id: id.clone(),
            })
        };
        self.selected
            .clone()
            .filter(|contact| contacts.has(contact))
            .or_else(first)
    }

    fn page(
        &mut self,
        contact: Contact,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ContactPage> {
        if let Some((page, _)) = &self.page
            && *page.read(cx).contact() == contact
        {
            return page.clone();
        }
        if let Some(save) = self.save(cx) {
            save.detach();
        }
        let (contacts, library, overlays) = (
            self.contacts.clone(),
            self.library.clone(),
            self.overlays.clone(),
        );
        let page = cx.new(|cx| ContactPage::new(contact, contacts, library, overlays, window, cx));
        let events = cx.subscribe(&page, |this, _, event, cx| match event {
            ContactPageEvent::OpenNote(id) => cx.emit(ContactsEvent::OpenNote(id.clone())),
            ContactPageEvent::OpenContact(contact) => this.select(contact.clone(), cx),
        });
        self.page = Some((page.clone(), events));
        page
    }

    fn start_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            TextInput::new(tr("Add person"), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Add person"))
        });
        input.focus_handle(cx).focus(window, cx);
        let typed = cx.subscribe(&input, |this, input, event, cx| {
            let name = input.read(cx).buffer.text.trim().to_owned();
            if matches!(event, InputEvent::Submitted) && !name.is_empty() {
                this.new_person = None;
                this.create_person(name, cx);
                cx.notify();
            }
        });
        self.new_person = Some((input, typed));
        cx.notify();
    }

    fn create_person(&mut self, name: String, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::create_contact(&db, ContactKind::Human, &name).await });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Ok(contact)) => this.select(contact, cx),
                failed => {
                    tracing::error!(?failed, "could not create a contact");
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not save the contact."), cx);
                    });
                }
            });
        })
        .detach();
    }

    fn write<F>(
        &self,
        work: impl FnOnce(std::sync::Arc<anlg_db_core::Db>) -> F,
        cx: &mut Context<Self>,
    ) where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let work = cx.global::<Store>().spawn(work);
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not save the contact."), cx);
        });
    }

    fn toggle_pin(&self, contact: Contact, cx: &mut Context<Self>) {
        self.write(
            |db| async move { store::toggle_pin(&db, contact).await },
            cx,
        );
    }

    /// Puts a pinned contact in the place of another.
    fn drop_pin(&self, dragged: &Contact, over: &Contact, cx: &mut Context<Self>) {
        let contacts = self.contacts.read(cx).value();
        let pinned: Vec<_> = lines(&contacts, "", Order::Name)
            .into_iter()
            .filter(|line| line.pinned)
            .map(|line| line.contact)
            .collect();
        if let Some(order) = reordered(pinned, dragged, over) {
            self.write(|db| async move { store::order_pins(&db, order).await }, cx);
        }
    }

    fn open_sort_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let items = [
            (tr("A to Z"), Order::Name),
            (tr("Z to A"), Order::NameBackwards),
            (tr("Oldest"), Order::Oldest),
            (tr("Newest"), Order::Newest),
        ]
        .map(|(label, order)| {
            let view = view.clone();
            MenuItem::choice(label, self.order == order, move |_, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.order = order;
                    cx.notify();
                });
            })
        });
        let position = self.sort_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items.into(), position, window, cx);
        });
    }

    fn line_menu(
        &self,
        line: &Line,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (view, pin) = (cx.weak_entity(), line.contact.clone());
        let label = if line.pinned {
            tr("Unpin Contact")
        } else {
            tr("Pin Contact")
        };
        let (contacts, overlays, gone) = (
            self.contacts.clone(),
            self.overlays.clone(),
            line.contact.clone(),
        );
        let items = vec![
            MenuItem::new("PinIcon", label, move |_, cx| {
                let _ = view.update(cx, |view, cx| view.toggle_pin(pin.clone(), cx));
            }),
            MenuItem::new("TrashIcon", tr("Delete…"), move |window, cx| {
                ask_delete(gone.clone(), &contacts, &overlays, window, cx);
            })
            .danger()
            .apart(),
        ];
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, event.position, window, cx);
        });
    }

    fn render_line(
        &self,
        line: &Line,
        active: bool,
        contacts: &Contacts,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let id = &line.contact.id;
        let picture = match line.contact.kind {
            ContactKind::Human => contacts
                .person(id)
                .map(|person| person_avatar(person, px(32.)).into_any_element()),
            ContactKind::Organization => contacts
                .organization(id)
                .map(|organization| organization_avatar(organization, px(32.), window)),
        };
        let group = SharedString::from(format!("contact-{id}"));
        let (opened, pinned) = (line.contact.clone(), line.contact.clone());
        let pin_label = if line.pinned {
            tr("Unpin contact")
        } else {
            tr("Pin contact")
        };
        let pin = icon_button(
            SharedString::from(format!("pin-{id}")),
            pin_label,
            "PinIcon",
            window,
        )
        .size_6()
        .when(!line.pinned, |view| {
            view.invisible()
                .group_hover(group.clone(), |view| view.visible())
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_pin(pinned.clone(), cx);
        }));
        let row = div()
            .id(group.clone())
            .debug_selector(|| group.to_string())
            .group(group.clone())
            .a11y_option(line.label.clone(), active)
            .h(px(44.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::MD)
            .cursor_pointer()
            .map(|view| {
                if active {
                    view.bg(colors.layer_2)
                } else {
                    view.hover(|view| view.bg(colors.overlay_hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select(opened.clone(), cx)))
            .children(picture)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .line_height(px(17.))
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .child(line.label.clone()),
                    )
                    .when(!line.detail.is_empty(), |view| {
                        view.child(
                            div()
                                .truncate()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(line.detail.clone()),
                        )
                    }),
            )
            .when(!line.read_only, |view| {
                let menu = line.clone();
                view.child(pin).on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.line_menu(&menu, event, window, cx);
                    }),
                )
            })
            .when(line.pinned, |view| {
                let (over, label) = (line.contact.clone(), line.label.clone());
                let highlight = colors.overlay_pressed;
                view.on_drag(PinDrag(line.contact.clone()), move |_, _, _, cx| {
                    let label = label.clone();
                    cx.new(|_| Dragged {
                        icon: "PinIcon",
                        label,
                    })
                })
                .drag_over::<PinDrag>(move |style, _, _, _| style.bg(highlight))
                .on_drop(cx.listener(move |this, drag: &PinDrag, _, cx| {
                    this.drop_pin(&drag.0, &over, cx);
                }))
            });
        div()
            .h(px(46.))
            .w_full()
            .when(line.apart, |view| {
                view.border_t_1().border_color(colors.border_muted)
            })
            .child(row)
            .into_any_element()
    }

    fn render_list(
        &self,
        contacts: &Rc<Contacts>,
        shown: Option<&Contact>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let query = self.query.read(cx).buffer.text.trim().to_lowercase();
        let lines = Rc::new(lines(contacts, &query, self.order));
        let header = list_header(tr("Contacts"))
            .child(
                icon_button(
                    "contacts-sort",
                    tr("Sort options"),
                    "ArrowUpDownIcon",
                    window,
                )
                .relative()
                .child(self.sort_anchor.track())
                .on_click(cx.listener(|this, _, window, cx| this.open_sort_menu(window, cx))),
            )
            .child(
                icon_button("contacts-add", tr("Add person"), "PlusIcon", window)
                    .on_click(cx.listener(|this, _, window, cx| this.start_person(window, cx))),
            );
        let new_person = self.new_person.as_ref().map(|(input, _)| {
            field(input.clone(), Some("UserIcon"), window).on_key_down(cx.listener(
                |this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.new_person = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                },
            ))
        });
        let nothing = lines.is_empty() && self.contacts.read(cx).loaded();
        let (rows, selected) = (contacts.clone(), shown.cloned());
        let count = lines.len();
        let list = uniform_list(
            "contacts",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|index| {
                        let line = &lines[index];
                        let active = selected.as_ref() == Some(&line.contact);
                        this.render_line(line, active, &rows, window, cx)
                    })
                    .collect()
            }),
        );
        list_column(cx)
            .child(header)
            .child(field(self.query.clone(), Some("Search01Icon"), window).flex_shrink_0())
            .children(new_person.map(|input| input.mt_2().flex_shrink_0()))
            .child(if nothing {
                div()
                    .px_2()
                    .py_4()
                    .text_size(TEXT)
                    .text_color(colors.text_muted)
                    .child(if query.is_empty() {
                        tr("No contacts yet.")
                    } else {
                        tr("No results found.")
                    })
                    .into_any_element()
            } else {
                list.mt_2().flex_1().min_h_0().into_any_element()
            })
    }
}

impl Render for ContactsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let contacts = self.contacts.read(cx).value();
        let shown = self.shown(&contacts);
        let page = shown
            .clone()
            .map(|contact| self.page(contact, window, cx).into_any_element());
        let empty = page.is_none() && self.contacts.read(cx).loaded();
        div()
            .size_full()
            .flex()
            .child(self.render_list(&contacts, shown.as_ref(), window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(colors.bg_base)
                    .border_l_1()
                    .border_color(colors.border_muted)
                    .children(page)
                    .when(empty, |view| {
                        view.flex()
                            .items_center()
                            .justify_center()
                            .child(empty_state(
                                "UsersIcon",
                                tr("Select a person to view details"),
                                None,
                                window,
                            ))
                    }),
            )
    }
}

/// `pinned` with `dragged` where `over` was.
fn reordered(mut pinned: Vec<Contact>, dragged: &Contact, over: &Contact) -> Option<Vec<Contact>> {
    let at = |list: &[Contact], contact: &Contact| list.iter().position(|other| other == contact);
    let (from, to) = (at(&pinned, dragged)?, at(&pinned, over)?);
    if from == to {
        return None;
    }
    let moved = pinned.remove(from);
    pinned.insert(to, moved);
    Some(pinned)
}

/// The shared organizations, the pinned contacts, and then the organizations
/// and the people.
fn lines(contacts: &Contacts, query: &str, order: Order) -> Vec<Line> {
    let mut people: Vec<&Person> = contacts
        .people
        .iter()
        .filter(|person| {
            [&person.name, &person.phone]
                .into_iter()
                .map(String::as_str)
                .chain(person.emails())
                .any(|text| text.to_lowercase().contains(query))
        })
        .collect();
    let mut organizations: Vec<&Organization> = contacts
        .organizations
        .iter()
        .filter(|organization| organization.name.to_lowercase().contains(query))
        .collect();
    match order {
        Order::Name | Order::NameBackwards => {
            people.sort_by_cached_key(|person| person.label().to_lowercase());
            organizations.sort_by_cached_key(|organization| organization.name.to_lowercase());
        }
        Order::Oldest | Order::Newest => {
            people.sort_by_key(|person| &person.created_at);
            organizations.sort_by_key(|organization| &organization.created_at);
        }
    }
    if matches!(order, Order::NameBackwards | Order::Newest) {
        people.reverse();
        organizations.reverse();
    }

    let of_person = |person: &Person| Line {
        contact: Contact {
            kind: ContactKind::Human,
            id: person.id.clone(),
        },
        label: person_label(person),
        detail: if person.name.trim().is_empty() {
            SharedString::default()
        } else {
            person.email.clone().into()
        },
        pinned: person.pin.is_some(),
        read_only: false,
        apart: false,
    };
    let of_organization = |organization: &Organization| Line {
        contact: Contact {
            kind: ContactKind::Organization,
            id: organization.id.clone(),
        },
        label: organization_label(organization),
        detail: SharedString::default(),
        pinned: organization.pin.is_some() && !organization.read_only,
        read_only: organization.read_only,
        apart: false,
    };
    let mut pinned: Vec<(i64, Line)> = people
        .iter()
        .filter_map(|person| Some((person.pin?, of_person(person))))
        .chain(
            organizations
                .iter()
                .filter(|organization| !organization.read_only)
                .filter_map(|organization| {
                    Some((organization.pin?, of_organization(organization)))
                }),
        )
        .collect();
    pinned.sort_by_key(|(order, _)| *order);
    let mut rest: Vec<Line> = organizations
        .iter()
        .map(|organization| of_organization(organization))
        .filter(|line| !line.pinned && !line.read_only)
        .chain(
            people
                .iter()
                .filter(|person| person.pin.is_none())
                .map(|person| of_person(person)),
        )
        .collect();
    if let (false, Some(first)) = (pinned.is_empty(), rest.first_mut()) {
        first.apart = true;
    }
    organizations
        .iter()
        .filter(|organization| organization.read_only)
        .map(|organization| of_organization(organization))
        .chain(pinned.into_iter().map(|(_, line)| line))
        .chain(rest)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, name: &str, pin: Option<i64>) -> Person {
        Person {
            id: id.into(),
            name: name.into(),
            created_at: id.into(),
            email: format!("{id}@example.com"),
            pin,
            ..Default::default()
        }
    }

    #[test]
    fn pinned_contacts_come_first_and_the_rest_in_order() {
        let contacts = Contacts {
            people: vec![
                person("1", "Zoe", None),
                person("2", "ana", None),
                person("3", "Leo", Some(2)),
            ],
            organizations: vec![
                Organization {
                    id: "4".into(),
                    name: "Aurora".into(),
                    pin: Some(1),
                    ..Default::default()
                },
                Organization {
                    id: "5".into(),
                    name: "Team".into(),
                    read_only: true,
                    ..Default::default()
                },
            ],
        };
        let ids = |query, order| {
            lines(&contacts, query, order)
                .iter()
                .map(|line| line.contact.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("", Order::Name), ["5", "4", "3", "2", "1"]);
        assert_eq!(ids("", Order::Oldest), ["5", "4", "3", "1", "2"]);
        assert_eq!(ids("2@example", Order::Name), ["2"]);
        assert!(lines(&contacts, "", Order::Name)[3].apart);
    }

    #[test]
    fn a_pin_takes_the_place_of_another() {
        let contact = |id: &str| Contact {
            kind: ContactKind::Human,
            id: id.into(),
        };
        let pins = || ["a", "b", "c"].map(contact).to_vec();
        let order = |from, to| {
            reordered(pins(), &contact(from), &contact(to)).map(|list| {
                list.into_iter()
                    .map(|contact| contact.id)
                    .collect::<String>()
            })
        };
        assert_eq!(order("a", "c").as_deref(), Some("bca"));
        assert_eq!(order("c", "a").as_deref(), Some("cab"));
        assert_eq!(order("a", "a"), None);
        assert_eq!(order("x", "a"), None);
    }
}
