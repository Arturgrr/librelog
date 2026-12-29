use std::{path::PathBuf, sync::Arc, time::Duration};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Focusable as _, PathPromptOptions, Render,
    SharedString, Subscription, Task, Window, div, prelude::*, px,
};

use super::{
    chat::spinner,
    dialog::Dialog,
    menu::MenuItem,
    overlays::{Anchor, Overlays, succeeded},
    picker::{Choice, Mark, Picker},
    saver::Saver,
};
use crate::{
    helper::{Helper, contact},
    i18n::{day, fill, plural, tr},
    library::{Library, Live},
    store::{
        self, Contact, ContactEdit, ContactKind, Contacts, NoteItem, Organization, Person, Store,
    },
    ui::{
        a11y::Accessible,
        avatar::avatar,
        components::{
            TEXT, TEXT_XS, field, icon, icon_button, primary_button, text_button, title_or_untitled,
        },
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

const FIELD: gpui::Pixels = px(14.);
const NEW: &str = "new:";
/// How long the notes must be left alone before the summary follows them.
const SETTLE: Duration = Duration::from_secs(3);

pub enum ContactPageEvent {
    OpenNote(String),
    OpenContact(Contact),
}

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Name,
    JobTitle,
    Email,
    Phone,
    LinkedIn,
    Memo,
}

impl Column {
    const PERSON: [Self; 6] = [
        Self::Name,
        Self::JobTitle,
        Self::Email,
        Self::Phone,
        Self::LinkedIn,
        Self::Memo,
    ];

    fn label(self) -> SharedString {
        match self {
            Self::Name => tr("Name"),
            Self::JobTitle => tr("Job Title"),
            Self::Email => tr("Email"),
            Self::Phone => tr("Phone"),
            Self::LinkedIn => tr("LinkedIn"),
            Self::Memo => tr("Notes"),
        }
    }

    fn placeholder(self, kind: ContactKind) -> SharedString {
        match self {
            Self::Name if kind == ContactKind::Organization => tr("Organization name"),
            Self::Name => tr("Name"),
            Self::JobTitle => tr("Software Engineer"),
            Self::Email => "john@example.com".into(),
            Self::Phone => "+1 (555) 123-4567".into(),
            Self::LinkedIn => "https://www.linkedin.com/in/johntopia/".into(),
            Self::Memo => tr("Add notes about this contact..."),
        }
    }

    fn of(self, person: &Person) -> &str {
        match self {
            Self::Name => &person.name,
            Self::JobTitle => &person.job_title,
            Self::Email => &person.email,
            Self::Phone => &person.phone,
            Self::LinkedIn => &person.linkedin,
            Self::Memo => &person.memo,
        }
    }

    fn put(self, edit: &mut ContactEdit, text: String) {
        *match self {
            Self::Name => &mut edit.name,
            Self::JobTitle => &mut edit.job_title,
            Self::Email => &mut edit.email,
            Self::Phone => &mut edit.phone,
            Self::LinkedIn => &mut edit.linkedin,
            Self::Memo => &mut edit.memo,
        } = Some(text);
    }
}

/// A field, and what the database has for it.
struct Entry {
    column: Column,
    input: Entity<TextInput>,
    stored: String,
}

/// The summary of a person, which is written again when their notes change.
#[derive(Default)]
struct Brief {
    writing: bool,
    /// The notes changed while it was being written.
    again: bool,
    /// The notes that it could not be written from.
    failed: Option<String>,
    wait: Option<Task<()>>,
    work: Option<Task<()>>,
}

/// A person or an organization, whose fields are stored as they are written.
pub struct ContactPage {
    contact: Contact,
    contacts: Entity<Live<Contacts>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    entries: Vec<Entry>,
    emails: Vec<Entity<TextInput>>,
    stored_emails: Vec<String>,
    search: Entity<TextInput>,
    oldest_first: bool,
    menu_anchor: Anchor,
    company_anchor: Anchor,
    sort_anchor: Anchor,
    saver: Saver,
    brief: Brief,
    typed: Vec<Subscription>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<ContactPageEvent> for ContactPage {}

impl ContactPage {
    pub fn new(
        contact: Contact,
        contacts: Entity<Live<Contacts>>,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            TextInput::new(tr("Search..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search..."))
        });
        let subscriptions = [
            cx.observe_in(&contacts, window, |this, _, window, cx| {
                this.follow(window, cx);
                cx.notify();
            }),
            cx.observe(&library, |this, _, cx| {
                this.follow_notes(cx);
                cx.notify();
            }),
            cx.observe(&search, |_, _, cx| cx.notify()),
        ];
        let mut page = Self {
            contact,
            contacts,
            library,
            overlays,
            entries: Vec::new(),
            emails: Vec::new(),
            stored_emails: Vec::new(),
            search,
            oldest_first: false,
            menu_anchor: Anchor::default(),
            company_anchor: Anchor::default(),
            sort_anchor: Anchor::default(),
            saver: Saver::default(),
            brief: Brief::default(),
            typed: Vec::new(),
            _subscriptions: subscriptions,
        };
        let kind = page.contact.kind;
        let columns = match kind {
            ContactKind::Human => &Column::PERSON[..],
            ContactKind::Organization => &[Column::Name],
        };
        for column in columns.iter().copied() {
            let input = cx.new(|cx| {
                let input = TextInput::new(column.placeholder(kind), cx)
                    .inline()
                    .text_size(FIELD)
                    .label(column.label());
                if column == Column::Memo {
                    input.multiline().rows(3, None)
                } else {
                    input
                }
            });
            page.watch(&input, cx);
            page.entries.push(Entry {
                column,
                input,
                stored: String::new(),
            });
        }
        page.follow(window, cx);
        page.write_brief(cx);
        page
    }

    pub fn contact(&self) -> &Contact {
        &self.contact
    }

    fn watch(&mut self, input: &Entity<TextInput>, cx: &mut Context<Self>) {
        self.typed
            .push(cx.subscribe(input, |this, _, event, cx| match event {
                InputEvent::Changed => {
                    this.saver.after_typing(cx, |this, cx| {
                        if let Some(save) = this.save(cx) {
                            save.detach();
                        }
                    });
                    cx.notify();
                }
                InputEvent::Submitted => {
                    if let Some(save) = this.save(cx) {
                        save.detach();
                    }
                }
                InputEvent::Rejected => {}
            }));
    }

    fn follow_notes(&mut self, cx: &mut Context<Self>) {
        self.brief.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| this.write_brief(cx));
        }));
    }

    /// Writes the summary when it is not of the notes as they are.
    fn write_brief(&mut self, cx: &mut Context<Self>) {
        if self.contact.kind != ContactKind::Human {
            return;
        }
        if self.brief.work.is_some() {
            self.brief.again = true;
            return;
        }
        let (helper, id) = (Helper::of(cx), self.contact.id.clone());
        let of = id.clone();
        let store = cx.global::<Store>().clone();
        let due = store.spawn(|db| async move { contact::due(&db, &of).await });
        self.brief.work = Some(cx.spawn(async move |this, cx| {
            let due = match due.await {
                Ok(Ok(due)) => due,
                failed => {
                    tracing::error!(?failed, "could not read the notes of a contact");
                    None
                }
            };
            let begins = this.update(cx, |this, cx| {
                this.brief.writing = due.is_some() && due != this.brief.failed;
                cx.notify();
                this.brief.writing
            });
            if begins.unwrap_or_default() {
                let written = store.spawn(|_| async move { contact::write(&helper, &id).await });
                let failed = match written.await {
                    Ok(Ok(())) => None,
                    Ok(Err(failure)) => {
                        tracing::warn!(%failure, "the summary of a contact was not written");
                        due
                    }
                    Err(_) => due,
                };
                let _ = this.update(cx, |this, _| this.brief.failed = failed);
            }
            let _ = this.update(cx, |this, cx| {
                this.brief.writing = false;
                this.brief.work = None;
                if std::mem::take(&mut this.brief.again) {
                    this.follow_notes(cx);
                }
                cx.notify();
            });
        }));
    }

    /// Shows what changed elsewhere, except where the person is writing.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saver.is_ahead_of(self.contacts.read(cx).read_at()) {
            return;
        }
        let contacts = self.contacts.read(cx).value();
        let person = contacts.person(&self.contact.id);
        let organization = contacts.organization(&self.contact.id);
        for entry in &mut self.entries {
            let stored = match (person, organization) {
                (Some(person), _) => entry.column.of(person),
                (None, Some(organization)) => &organization.name,
                (None, None) => return,
            };
            let written = entry.input.read(cx).buffer.text.clone();
            let focused = entry.input.focus_handle(cx).is_focused(window);
            if entry.stored != stored
                && written == entry.stored
                && !(focused && !written.is_empty())
            {
                entry.stored = stored.to_owned();
                entry
                    .input
                    .update(cx, |input, cx| input.set_text(stored.to_owned(), cx));
            }
        }
        let Some(person) = person else {
            return;
        };
        let writing = self
            .emails
            .iter()
            .any(|input| input.focus_handle(cx).is_focused(window));
        if !writing
            && person.more_emails != self.stored_emails
            && self.written_emails(cx) == self.stored_emails
        {
            self.stored_emails = person.more_emails.clone();
            self.emails.clear();
            for email in self.stored_emails.clone() {
                self.add_email(&email, cx);
            }
        }
    }

    fn add_email(&mut self, email: &str, cx: &mut Context<Self>) -> Entity<TextInput> {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("jane@example.com", cx)
                .inline()
                .text_size(FIELD)
                .label(tr("Email"));
            input.set_text(email.to_owned(), cx);
            input
        });
        self.watch(&input, cx);
        self.emails.push(input.clone());
        input
    }

    fn written_emails(&self, cx: &App) -> Vec<String> {
        self.emails
            .iter()
            .map(|input| input.read(cx).buffer.text.trim().to_owned())
            .filter(|email| !email.is_empty())
            .collect()
    }

    /// Stores what was written since the last time. The page can be gone when
    /// it ends.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let mut edit = ContactEdit::default();
        let mut before = Vec::new();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            let text = entry.input.read(cx).buffer.text.clone();
            if text != entry.stored {
                before.push((index, std::mem::replace(&mut entry.stored, text.clone())));
                entry.column.put(&mut edit, text);
            }
        }
        let emails = self.written_emails(cx);
        let emails_before = (emails != self.stored_emails).then(|| {
            edit.more_emails = Some(emails.clone());
            std::mem::replace(&mut self.stored_emails, emails)
        });
        if edit == ContactEdit::default() {
            return None;
        }
        let contact = self.contact.clone();
        let work = self.saver.write(
            move |db| async move { store::edit_contact(&db, &contact, edit).await },
            cx,
        );
        let overlays = self.overlays.clone();
        Some(cx.spawn(async move |this, cx| {
            if succeeded(work).await {
                return;
            }
            let _ = this.update(cx, |this, _| {
                for (index, stored) in before {
                    this.entries[index].stored = stored;
                }
                if let Some(emails) = emails_before {
                    this.stored_emails = emails;
                }
            });
            overlays.update(cx, |overlays, cx| {
                overlays.say_failed(tr("Could not save the contact."), cx);
            });
        }))
    }

    /// A change of the contact that is not a field.
    fn change<F>(
        &mut self,
        work: impl FnOnce(Arc<anlg_db_core::Db>, Contact) -> F + Send + 'static,
        cx: &mut Context<Self>,
    ) where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let contact = self.contact.clone();
        let work = self.saver.write(|db| work(db, contact), cx);
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not save the contact."), cx);
        });
    }

    fn set_company(&mut self, id: String, cx: &mut Context<Self>) {
        self.change(
            |db, contact| async move {
                let edit = ContactEdit {
                    organization_id: Some(id),
                    ..Default::default()
                };
                store::edit_contact(&db, &contact, edit).await
            },
            cx,
        );
    }

    fn choose_company(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let contacts = self.contacts.clone();
        let id = self.contact.id.clone();
        let page = cx.weak_entity();
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search or add company"),
                tr("No results found."),
                move |query, cx| {
                    let contacts = contacts.read(cx).value();
                    let chosen = contacts.person(&id).map(|person| &person.organization_id);
                    company_choices(&contacts.organizations, query, chosen)
                },
                move |key, _, cx| {
                    let _ = page.update(cx, |page, cx| match key.strip_prefix(NEW) {
                        Some(name) => {
                            let name = name.to_owned();
                            page.change(
                                |db, contact| async move {
                                    let kind = ContactKind::Organization;
                                    let made = store::create_contact(&db, kind, &name).await?;
                                    let edit = ContactEdit {
                                        organization_id: Some(made.id),
                                        ..Default::default()
                                    };
                                    store::edit_contact(&db, &contact, edit).await
                                },
                                cx,
                            );
                        }
                        None => page.set_company(key.to_owned(), cx),
                    });
                },
                cx,
            )
        });
        let position = self.company_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn choose_photo(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let file = match chosen.await {
                Ok(Ok(Some(files))) => files.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask for a picture");
                    None
                }
            };
            if let Some(file) = file {
                let _ = this.update(cx, |this, cx| this.set_photo(Some(file), cx));
            }
        })
        .detach();
    }

    fn set_photo(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        self.change(
            |db, contact| async move { store::set_photo(&db, contact, file.as_deref()).await },
            cx,
        );
    }

    fn open_menu(
        &mut self,
        pinned: bool,
        pictured: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.weak_entity();
        let item = |icon, label, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let page = page.clone();
            MenuItem::new(icon, label, move |window, cx| {
                let _ = page.update(cx, |page, cx| run(page, window, cx));
            })
        };
        let pin = if pinned { tr("Unpin") } else { tr("Pin") };
        let mut items = vec![item("PinIcon", pin, |page, _, cx| {
            page.change(
                |db, contact| async move { store::toggle_pin(&db, contact).await },
                cx,
            );
        })];
        if pictured {
            items.push(item(
                "CircleMinusIcon",
                tr("Remove photo"),
                |page, _, cx| {
                    page.set_photo(None, cx);
                },
            ));
        }
        items.push(
            item("TrashIcon", tr("Delete…"), |page, window, cx| {
                let contact = page.contact.clone();
                ask_delete(contact, &page.contacts, &page.overlays, window, cx);
            })
            .danger()
            .apart(),
        );
        let position = self.menu_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn open_sort_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let items = [(tr("Newest"), false), (tr("Oldest"), true)].map(|(label, oldest_first)| {
            let page = page.clone();
            MenuItem::choice(label, self.oldest_first == oldest_first, move |_, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.oldest_first = oldest_first;
                    cx.notify();
                });
            })
        });
        let position = self.sort_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items.into(), position, window, cx);
        });
    }

    fn render_header(
        &self,
        title: SharedString,
        menu: Option<(bool, bool)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .h_12()
            .flex_shrink_0()
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("contact-title")
                    .a11y_heading(title.clone(), 1)
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(FIELD)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(menu.map(|(pinned, pictured)| {
                icon_button(
                    "contact-options",
                    tr("Contact options"),
                    "MoreHorizontalIcon",
                    window,
                )
                .relative()
                .child(self.menu_anchor.track())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_menu(pinned, pictured, window, cx);
                }))
            }))
    }

    fn render_photo(
        &self,
        picture: AnyElement,
        editable: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .py_6()
            .flex()
            .justify_center()
            .border_b_1()
            .border_color(theme(window).border_muted)
            .child(
                div()
                    .id("contact-photo")
                    .relative()
                    .size(px(64.))
                    .rounded_full()
                    .child(picture)
                    .when(editable, |view| {
                        view.group("photo")
                            .a11y_button(tr("Change photo"))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.choose_photo(cx)))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .rounded_full()
                                    .bg(gpui::rgba(0x00000066))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .invisible()
                                    .group_hover("photo", |view| view.visible())
                                    .child(icon("Camera01Icon", px(20.), gpui::white())),
                            )
                    }),
            )
    }

    fn render_entry(&self, column: Column, window: &Window) -> Option<gpui::Div> {
        let entry = self.entries.iter().find(|entry| entry.column == column)?;
        let label = Some(column.label());
        Some(
            row(label, entry.input.clone(), window)
                .when(column == Column::Memo, |view| view.items_start()),
        )
    }

    fn render_company(
        &self,
        company: Option<&Organization>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let colors = theme(window);
        let (label, icon_name) = match company {
            Some(company) => (company.name.clone().into(), "Building03Icon"),
            None => (tr("Add organization"), "PlusIcon"),
        };
        let choose = div()
            .id("contact-company")
            .debug_selector(|| "contact-company".into())
            .a11y_button(label.clone())
            .relative()
            .child(self.company_anchor.track())
            .ml(px(-8.))
            .px_2()
            .py(px(3.))
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::MD)
            .cursor_pointer()
            .when(company.is_none(), |view| view.text_color(colors.text_muted))
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(|this, _, window, cx| this.choose_company(window, cx)))
            .child(icon(icon_name, px(14.), colors.icon_muted))
            .child(div().min_w_0().truncate().child(label));
        let remove = company.map(|_| {
            icon_button(
                "contact-no-company",
                tr("Remove the company"),
                "CircleMinusIcon",
                window,
            )
            .size_6()
            .on_click(cx.listener(|this, _, _, cx| this.set_company(String::new(), cx)))
        });
        let content = div().flex().items_center().child(choose).children(remove);
        row(Some(tr("Company")), content, window)
    }

    fn render_emails(&self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let colors = theme(window);
        let mut rows: Vec<_> = self
            .emails
            .iter()
            .enumerate()
            .map(|(index, input)| {
                let content = div()
                    .flex()
                    .items_center()
                    .child(div().min_w_0().flex_1().child(input.clone()))
                    .child(
                        icon_button(
                            SharedString::from(format!("remove-email-{index}")),
                            tr("Remove email"),
                            "XIcon",
                            window,
                        )
                        .size_6()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if index < this.emails.len() {
                                this.emails.remove(index);
                            }
                            if let Some(save) = this.save(cx) {
                                save.detach();
                            }
                            cx.notify();
                        })),
                    );
                row(None, content, window)
            })
            .collect();
        let add = div()
            .id("add-email")
            .debug_selector(|| "add-email".into())
            .a11y_button(tr("Add email"))
            .ml(px(-8.))
            .px_2()
            .py(px(3.))
            .rounded(radius::MD)
            .text_size(TEXT)
            .text_color(colors.text_muted)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover).text_color(colors.text_base))
            .on_click(cx.listener(|this, _, window, cx| {
                let input = this.add_email("", cx);
                input.focus_handle(cx).focus(window, cx);
                cx.notify();
            }))
            .child(tr("Add email"));
        rows.push(row(None, div().flex().child(add), window));
        rows
    }

    fn render_duplicates(
        &self,
        person: &Person,
        contacts: &Contacts,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let colors = theme(window);
        let duplicates: Vec<_> = contacts
            .people
            .iter()
            .filter(|other| person.is_like(other))
            .collect();
        let count = duplicates.len();
        if count == 0 {
            return None;
        }
        let rows = duplicates.into_iter().map(|other| {
            let id = other.id.clone();
            div()
                .p_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::LG)
                .bg(colors.bg_base)
                .border_1()
                .border_color(colors.border_muted)
                .child(person_avatar(other, px(32.)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .line_height(px(18.))
                        .child(div().truncate().font_weight(MEDIUM).child(
                            if other.name.trim().is_empty() {
                                tr("Unnamed Contact")
                            } else {
                                other.name.clone().into()
                            },
                        ))
                        .child(
                            div()
                                .truncate()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(other.email.clone()),
                        ),
                )
                .child(
                    primary_button(
                        SharedString::from(format!("merge-{}", other.id)),
                        tr("Merge"),
                        window,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let duplicate = id.clone();
                        if let Some(save) = this.save(cx) {
                            save.detach();
                        }
                        this.change(
                            |db, contact| async move {
                                store::merge_people(&db, contact.id, duplicate).await
                            },
                            cx,
                        );
                    })),
                )
        });
        Some(
            div()
                .px_4()
                .py_4()
                .flex()
                .flex_col()
                .gap_2()
                .bg(colors.layer_2)
                .border_b_1()
                .border_color(colors.border_muted)
                .text_size(TEXT)
                .line_height(px(18.))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(plural(
                            tr("{0, plural, one {Duplicate Contact Found} other {Duplicate Contacts Found}}"),
                            count,
                        )),
                )
                .child(div().text_color(colors.text_muted).child(plural(
                    tr("{0, plural, one {Another contact with the same name or email exists. Merge to consolidate all related notes and information.} other {# contacts with the same name or email exist. Merge to consolidate all related notes and information.}}"),
                    count,
                )))
                .children(rows),
        )
    }

    fn render_facts(&self, person: &Person, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme(window);
        let card = div()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(radius::LG)
            .bg(colors.surface_raised_base);
        let writing = self.brief.writing;
        let card = if !person.facts.is_empty() {
            card.children(person.facts.iter().map(|fact| {
                div()
                    .flex()
                    .gap_2()
                    .child("•")
                    .child(div().min_w_0().flex_1().child(fact.clone()))
            }))
        } else if writing {
            card.children([0.8, 0.66, 0.6].map(|part| {
                div()
                    .my_1()
                    .h_3()
                    .w(gpui::relative(part))
                    .rounded(radius::SM)
                    .bg(colors.overlay_hover)
            }))
        } else if self.brief.failed.is_some() {
            card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_color(colors.text_muted)
                    .child(tr("Summary generation failed"))
                    .child(
                        text_button("facts-again", tr("Try again"), window)
                            .debug_selector(|| "facts-again".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.brief.failed = None;
                                this.write_brief(cx);
                            })),
                    ),
            )
        } else {
            card.child(div().text_color(colors.text_muted).child(tr("AI-generated summary of all interactions and notes with this contact will appear here. This will synthesize key discussion points, action items, and relationship context across all meetings and notes.")))
        };
        section(window)
            .border_b_1()
            .border_color(colors.border_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(section_title(tr("Summary"), window))
                    .when(writing, |view| {
                        view.child(spinner("facts-busy", px(14.), window))
                    }),
            )
            .child(card)
    }

    fn render_notes(
        &self,
        person: &Person,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let contents = self.library.read(cx).contents();
        let query = self.search.read(cx).buffer.text.trim().to_lowercase();
        let met: Vec<&NoteItem> = contents
            .notes
            .iter()
            .filter(|note| person.notes.contains(&note.id))
            .collect();
        let some = !met.is_empty();
        let sortable = met.len() > 1;
        let mut found: Vec<_> = met
            .into_iter()
            .filter(|note| note.title.to_lowercase().contains(&query))
            .collect();
        if self.oldest_first {
            found.reverse();
        }
        let none = found.is_empty().then(|| {
            div().text_color(colors.text_muted).child(if some {
                tr("No results found.")
            } else {
                tr("No related notes found")
            })
        });
        let rows = found.into_iter().map(|note| {
            let id = note.id.clone();
            let title = title_or_untitled(&note.title);
            div()
                .id(SharedString::from(format!("related-{}", note.id)))
                .a11y_button(title.clone())
                .mx(px(-8.))
                .px_2()
                .h_8()
                .flex()
                .items_center()
                .gap_3()
                .rounded(radius::MD)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ContactPageEvent::OpenNote(id.clone()));
                }))
                .child(div().min_w_0().flex_1().truncate().child(title))
                .child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(day(note.created_at.date_naive(), false)),
                )
        });
        section(window)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(section_title(tr("Related Notes"), window))
                    .when(sortable, |view| {
                        view.child(
                            icon_button(
                                "related-sort",
                                tr("Sort options"),
                                "ArrowUpDownIcon",
                                window,
                            )
                            .relative()
                            .child(self.sort_anchor.track())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_sort_menu(window, cx)),
                            ),
                        )
                    })
                    .child(div().flex_1())
                    .child(div().w(px(208.)).child(field(
                        self.search.clone(),
                        Some("Search01Icon"),
                        window,
                    ))),
            )
            .children(none)
            .child(div().flex().flex_col().children(rows))
    }

    fn render_member(
        &self,
        person: &Person,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let label = person_label(person);
        let contact = Contact {
            kind: ContactKind::Human,
            id: person.id.clone(),
        };
        let link = |id: &str, label, icon_name, url: String| {
            icon_button(
                SharedString::from(format!("{id}-{}", person.id)),
                label,
                icon_name,
                window,
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                cx.open_url(&url);
            })
        };
        div()
            .id(SharedString::from(format!("member-{}", person.id)))
            .a11y_button(label.clone())
            .w(px(200.))
            .p_4()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border_base)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ContactPageEvent::OpenContact(contact.clone()));
            }))
            .child(div().mb_2().child(person_avatar(person, px(48.))))
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .font_weight(MEDIUM)
                    .child(label),
            )
            .when(!person.job_title.is_empty(), |view| {
                view.child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(person.job_title.clone()),
                )
            })
            .child(
                div()
                    .h_7()
                    .flex()
                    .when(!person.email.is_empty(), |view| {
                        view.child(link(
                            "write-to",
                            tr("Send email"),
                            "Mail01Icon",
                            format!("mailto:{}", person.email),
                        ))
                    })
                    .when(!person.linkedin.is_empty(), |view| {
                        view.child(link(
                            "linkedin-of",
                            tr("View LinkedIn profile"),
                            "Linkedin01Icon",
                            linkedin_url(&person.linkedin),
                        ))
                    }),
            )
    }

    fn render_person(
        &self,
        person: &Person,
        contacts: &Contacts,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let company = contacts.organization(&person.organization_id);
        let mut views = vec![
            self.render_photo(
                person_avatar(person, px(64.)).into_any_element(),
                true,
                window,
                cx,
            )
            .into_any_element(),
        ];
        let mut add = |view: Option<gpui::Div>| {
            views.extend(view.map(IntoElement::into_any_element));
        };
        add(self.render_duplicates(person, contacts, window, cx));
        add(self.render_entry(Column::Name, window));
        add(self.render_entry(Column::JobTitle, window));
        add(Some(self.render_company(company, window, cx)));
        add(self.render_entry(Column::Email, window));
        for email in self.render_emails(window, cx) {
            add(Some(email));
        }
        add(self.render_entry(Column::Phone, window));
        add(self.render_entry(Column::LinkedIn, window));
        add(self.render_entry(Column::Memo, window));
        add(Some(self.render_facts(person, window, cx)));
        views.push(self.render_notes(person, window, cx).into_any_element());
        views
    }

    fn render_organization(
        &self,
        organization: &Organization,
        contacts: &Contacts,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = theme(window);
        let members: Vec<_> = contacts
            .people
            .iter()
            .filter(|person| person.organization_id == organization.id)
            .map(|person| self.render_member(person, window, cx).into_any_element())
            .collect();
        let count = match members.len() {
            1 => tr("member"),
            _ => tr("members"),
        };
        let title = format!("{} · {} {count}", tr("People"), members.len());
        let people = section(window)
            .child(section_title(title.into(), window))
            .map(|view| {
                if members.is_empty() {
                    view.child(
                        div()
                            .text_color(colors.text_muted)
                            .child(tr("No people in this organization")),
                    )
                } else {
                    view.child(div().flex().flex_wrap().gap_3().children(members))
                }
            });
        let name = if organization.read_only {
            row(Some(tr("Name")), organization.name.clone(), window)
        } else {
            self.render_entry(Column::Name, window).unwrap_or_else(div)
        };
        vec![
            self.render_photo(
                organization_avatar(organization, px(64.), window),
                !organization.read_only,
                window,
                cx,
            )
            .into_any_element(),
            name.into_any_element(),
            people.into_any_element(),
        ]
    }
}

impl Render for ContactPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contacts = self.contacts.read(cx).value();
        let (header, body) = if let Some(person) = contacts.person(&self.contact.id) {
            let menu = Some((person.pin.is_some(), person.photo.is_some()));
            (
                Some(self.render_header(person_label(person), menu, window, cx)),
                self.render_person(person, &contacts, window, cx),
            )
        } else if let Some(organization) = contacts.organization(&self.contact.id) {
            let menu = (!organization.read_only)
                .then_some((organization.pin.is_some(), organization.photo.is_some()));
            let title = organization_label(organization);
            (
                Some(self.render_header(title, menu, window, cx)),
                self.render_organization(organization, &contacts, window, cx),
            )
        } else {
            (None, Vec::new())
        };
        div().size_full().flex().flex_col().children(header).child(
            div()
                .id("contact-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb_10()
                .flex()
                .flex_col()
                .children(body),
        )
    }
}

fn row(label: Option<SharedString>, content: impl IntoElement, window: &Window) -> gpui::Div {
    let colors = theme(window);
    div()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .min_h(px(44.))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(colors.border_muted)
        .text_size(FIELD)
        .child(
            div()
                .w(px(112.))
                .flex_shrink_0()
                .text_size(TEXT)
                .text_color(colors.text_muted)
                .children(label),
        )
        .child(div().min_w_0().flex_1().child(content))
}

fn section(window: &Window) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px_4()
        .py_6()
        .flex()
        .flex_col()
        .gap_3()
        .text_size(TEXT)
        .line_height(px(20.))
        .text_color(theme(window).text_base)
}

fn section_title(title: SharedString, window: &Window) -> gpui::Div {
    div()
        .font_weight(MEDIUM)
        .text_color(theme(window).text_muted)
        .child(title)
}

pub fn person_label(person: &Person) -> SharedString {
    match person.label() {
        "" => tr("Unnamed"),
        label => label.to_owned().into(),
    }
}

pub fn organization_label(organization: &Organization) -> SharedString {
    if organization.name.trim().is_empty() {
        tr("Unnamed")
    } else {
        organization.name.clone().into()
    }
}

pub fn person_avatar(person: &Person, size: gpui::Pixels) -> impl IntoElement + use<> {
    let name = [&person.name, &person.email, &person.id]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or(&person.id);
    avatar(name, person.photo.clone(), size)
}

pub fn organization_avatar(
    organization: &Organization,
    size: gpui::Pixels,
    window: &Window,
) -> AnyElement {
    if organization.photo.is_some() {
        return avatar(&organization.name, organization.photo.clone(), size).into_any_element();
    }
    let colors = theme(window);
    div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(colors.layer_2)
        .child(icon("Building03Icon", size * 0.5, colors.icon_muted))
        .into_any_element()
}

fn linkedin_url(profile: &str) -> String {
    let lower = profile.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        profile.to_owned()
    } else {
        format!(
            "https://www.linkedin.com/in/{}",
            profile.trim_start_matches('@')
        )
    }
}

fn company_choices(
    organizations: &[Organization],
    query: &str,
    chosen: Option<&String>,
) -> Vec<Choice> {
    let wanted = query.to_lowercase();
    let mut choices: Vec<_> = organizations
        .iter()
        .filter(|organization| organization.name.to_lowercase().contains(&wanted))
        .map(|organization| Choice {
            key: organization.id.clone(),
            label: organization_label(organization),
            icon: Some("Building03Icon"),
            depth: 0,
            folder: None,
            mark: if chosen == Some(&organization.id) {
                Mark::Chosen
            } else {
                Mark::None
            },
        })
        .collect();
    if choices.is_empty() && !query.is_empty() {
        choices.push(Choice {
            key: format!("{NEW}{query}"),
            label: fill(tr("Create “{typed}”"), "typed", query),
            icon: Some("PlusIcon"),
            ..Default::default()
        });
    }
    choices
}

pub fn ask_delete(
    contact: Contact,
    contacts: &Entity<Live<Contacts>>,
    overlays: &Entity<Overlays>,
    window: &mut Window,
    cx: &mut App,
) {
    let known = contacts.read(cx).value();
    let (name, left) = match contact.kind {
        ContactKind::Human => (
            known.person(&contact.id).map(person_label),
            tr("The notes they are in stay."),
        ),
        ContactKind::Organization => (
            known.organization(&contact.id).map(organization_label),
            tr("Its people stay."),
        ),
    };
    let Some(name) = name else {
        return;
    };
    let run = move |_: String, _: &mut Window, cx: &mut App| {
        let contact = contact.clone();
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::delete_contact(&db, contact).await });
        cx.spawn(async move |_| {
            if succeeded(work).await {
                Ok(())
            } else {
                Err(tr("Could not delete the contact."))
            }
        })
    };
    let title = fill(tr("Delete “{0}”?"), "0", &name);
    let dialog =
        cx.new(|cx| Dialog::new(title, left, tr("Delete"), std::rc::Rc::new(run), cx).danger());
    overlays.update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
}
