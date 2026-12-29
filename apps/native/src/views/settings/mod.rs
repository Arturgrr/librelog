//! The settings: their own list of pages, a search over every setting, and the
//! page that is open. See `form.rs` for what a page is made of.

pub mod ai;
mod computer;
mod form;
mod index;
mod keys;
mod level;
mod pages;
mod recorder;
mod restore;
mod shortcut_row;
#[cfg(test)]
mod tests;

pub(super) use pages::storage::{left_out, progress};
pub(super) use restore::{counts, deleted_here, failures};

use std::{collections::HashMap, time::Duration};

use gpui::{
    AnyElement, App, Bounds, Context, Entity, EventEmitter, Global, Pixels, Render, ScrollHandle,
    SharedString, Subscription, Task, Window, div, point, prelude::*, px,
};

pub(super) use self::form::{Form, select};
pub use self::{
    computer::{Computer, Desktop, Found, ThisComputer},
    index::settings_link,
    pages::dictionary::{add_to_dictionary, learn_spelling, with_more_terms, with_replacement},
    pages::general::{choose_main_language, languages},
    pages::integrations::describe as describe_agent_change,
};
use self::{
    form::Field,
    recorder::{Recording, Slot, take_the_keys_back},
};
pub(super) use self::{keys::opens_palette, pages::setup};
use super::{
    list_column::{list_column, list_header},
    overlays::{Anchor, Overlays},
};
use crate::{
    dictation::{dictation, is_installed},
    i18n::tr,
    main_window,
    notices::notices,
    preferences::preferences,
    ui::{
        a11y::Accessible,
        components::{NavRow, TEXT, TEXT_SMALL, TEXT_XS, field, icon, nav_row, small_label},
        controls::SliderState,
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

const LIT_FOR: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Page {
    General,
    Appearance,
    Notifications,
    Shortcuts,
    Transcription,
    Intelligence,
    OtherModels,
    Notes,
    Dictation,
    Captures,
    Annotate,
    Assistant,
    Dictionary,
    Integrations,
    Privacy,
    Diagnostics,
}

type Name = fn() -> SharedString;
type Pages = &'static [(Page, Name, &'static str)];

/// The list of pages. A group without pages isn't shown.
const NAV: &[(Name, Pages)] = &[
    (
        || tr("App"),
        &[
            (Page::General, || tr("General"), "Settings02Icon"),
            (Page::Appearance, || tr("Appearance"), "Sun01Icon"),
            (Page::Notifications, || tr("Notifications"), "BellIcon"),
            (Page::Shortcuts, || tr("Shortcuts"), "KeyboardIcon"),
        ],
    ),
    (
        || tr("Models"),
        &[
            (
                Page::Transcription,
                || tr("Transcription"),
                "AudioWaveformIcon",
            ),
            (Page::Intelligence, || tr("Intelligence"), "SparkleIcon"),
            (Page::OtherModels, || tr("Other models"), "CpuIcon"),
        ],
    ),
    (
        || tr("Features"),
        &[
            (Page::Notes, || tr("AI notes"), "NoteIcon"),
            (Page::Dictation, || tr("Dictation"), "Mic01Icon"),
            (Page::Captures, || tr("Captures"), "Camera01Icon"),
            (Page::Annotate, || tr("Show"), "HighlighterIcon"),
            (Page::Assistant, || tr("Assistant"), "MessageCircleIcon"),
            (Page::Dictionary, || tr("Dictionary"), "BookOpen01Icon"),
        ],
    ),
    (
        || tr("Integrations"),
        &[(
            Page::Integrations,
            || tr("Agents and integrations"),
            "Plug01Icon",
        )],
    ),
    (
        || tr("System"),
        &[
            (
                Page::Privacy,
                || tr("Privacy and permissions"),
                "ShieldCheckIcon",
            ),
            (
                Page::Diagnostics,
                || tr("Diagnostics and recovery"),
                "StethoscopeIcon",
            ),
        ],
    ),
];

/// What a page shows.
fn content(page: Page, form: &mut Form) -> Content {
    match page {
        Page::General => pages::general::page(form),
        Page::Appearance => pages::appearance::page(form),
        Page::Notifications => pages::notifications::page(form),
        Page::Shortcuts => pages::shortcuts::page(form),
        Page::Transcription | Page::Intelligence | Page::OtherModels => {
            let models = form.models(page);
            Content {
                titled: false,
                ..Content::new(page.name(), vec![models])
            }
        }
        Page::Notes => pages::notes::page(form),
        Page::Dictation => pages::dictation::page(form),
        Page::Captures => pages::captures::page(form),
        Page::Annotate => pages::annotate::page(form),
        Page::Assistant => pages::assistant::page(form),
        Page::Dictionary => pages::dictionary::page(form),
        Page::Integrations => pages::integrations::page(form),
        Page::Privacy => pages::privacy::page(form),
        Page::Diagnostics => pages::diagnostics::page(form),
    }
}

/// A row of the settings, for the search from anywhere.
pub(super) struct Listed {
    pub id: &'static str,
    pub title: SharedString,
    pub words: SharedString,
    pub page: SharedString,
}

fn listed(entry: &'static index::Entry) -> Listed {
    Listed {
        id: entry.id,
        title: (entry.title)(),
        words: (entry.keywords)(),
        page: entry.page.name(),
    }
}

pub(super) fn listed_rows() -> impl Iterator<Item = Listed> {
    index::ENTRIES.iter().map(listed)
}

pub(super) fn listed_row(id: &str) -> Option<Listed> {
    index::find(id).map(listed)
}

/// The rows of the shortcuts that can be changed.
pub(super) fn listed_shortcuts() -> impl Iterator<Item = Listed> {
    keys::SHORTCUTS
        .iter()
        .filter_map(|shortcut| listed_row(shortcut.id))
}

/// Every page with the name of its group, its own and its icon.
pub(super) fn listed_pages()
-> impl Iterator<Item = (Page, SharedString, SharedString, &'static str)> {
    NAV.iter().flat_map(|(group, pages)| {
        pages
            .iter()
            .map(move |(page, name, icon)| (*page, group(), name(), *icon))
    })
}

impl Page {
    fn name(self) -> SharedString {
        NAV.iter()
            .flat_map(|(_, pages)| pages.iter())
            .find(|(page, _, _)| *page == self)
            .map_or_else(SharedString::default, |(_, name, _)| name())
    }
}

/// The title of a page, what it says under it, its parts when they are shown
/// one at a time, and the open one.
struct Content {
    title: SharedString,
    /// Its title is drawn here, and not by what is in it.
    titled: bool,
    lead: Option<SharedString>,
    parts: Vec<(&'static str, SharedString)>,
    body: Vec<AnyElement>,
}

impl Content {
    fn new(title: SharedString, body: Vec<AnyElement>) -> Self {
        Self {
            title,
            titled: true,
            lead: None,
            parts: Vec::new(),
            body,
        }
    }

    fn lead(self, lead: SharedString) -> Self {
        Self {
            lead: Some(lead),
            ..self
        }
    }
}

/// A place of the settings that something asked to open.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub page: Page,
    /// Its part, when no row says it.
    pub part: Option<&'static str>,
    pub row: Option<String>,
    /// Starts reading the keys of the shortcut that is the row.
    pub record: bool,
}

impl Place {
    pub fn page(page: Page) -> Self {
        Self {
            page,
            part: None,
            row: None,
            record: false,
        }
    }
}

#[derive(Default)]
pub struct AskedPlace(Option<Place>);

impl Global for AskedPlace {}

impl AskedPlace {
    pub(super) fn take(cx: &mut App) -> Option<Place> {
        // Asking for it to change would tell who waits for it again.
        cx.try_global::<Self>()?.0.as_ref()?;
        cx.global_mut::<Self>().0.take()
    }
}

/// Opens the settings from any screen or window, at the row with this id when
/// one is given. A row that is in another page wins over `page`.
pub fn open_settings(page: Page, row: Option<&str>, cx: &mut App) {
    ask_for(page, row, false, cx);
}

/// Opens one of the parts of a page.
pub fn open_part(page: Page, part: &'static str, cx: &mut App) {
    ask(
        Place {
            page,
            part: Some(part),
            row: None,
            record: false,
        },
        cx,
    );
}

/// Opens the row of a shortcut, already reading its new keys.
pub fn record_shortcut(row: &str, cx: &mut App) {
    ask_for(Page::Shortcuts, Some(row), true, cx);
}

fn ask_for(page: Page, row: Option<&str>, record: bool, cx: &mut App) {
    let place = Place {
        page: row.and_then(index::find).map_or(page, |entry| entry.page),
        part: None,
        row: row.map(str::to_owned),
        record,
    };
    ask(place, cx);
}

fn ask(place: Place, cx: &mut App) {
    if main_window::is_closed(cx) {
        main_window::show(move |_, _, cx| cx.set_global(AskedPlace(Some(place))), cx);
    } else {
        cx.set_global(AskedPlace(Some(place)));
    }
}

#[derive(Clone, Debug)]
pub enum SettingsEvent {
    OpenTemplates,
    OpenScreenMemory,
    EditFolder(String),
}

struct Reveal {
    row: SharedString,
    record: bool,
}

pub struct SettingsView {
    overlays: Entity<Overlays>,
    query: Entity<TextInput>,
    page: Page,
    part: Option<&'static str>,
    scroll: ScrollHandle,
    /// The row to scroll to once it is drawn.
    reveal: Option<Reveal>,
    /// The row that was just found.
    lit: Option<(SharedString, Task<()>)>,
    fields: HashMap<SharedString, Field>,
    sliders: HashMap<&'static str, SliderState>,
    anchors: HashMap<SharedString, Anchor>,
    recording: Option<Recording>,
    /// Why the last keys pressed can't be the shortcut.
    refused: Option<(Slot, SharedString)>,
    /// The keys whose shortcuts are looked for.
    keys_sought: Option<String>,
    /// What the pages keep while they are open.
    pub(in crate::views) kept: pages::Kept,
    /// Only these rows, without the list of pages.
    alone: Option<Rows>,
    #[cfg(test)]
    drawn: std::collections::HashSet<String>,
    _subscriptions: Vec<Subscription>,
}

type Rows = fn(&mut Form) -> Vec<AnyElement>;

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    pub fn new(overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            TextInput::new(tr("Search settings..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search settings..."))
        });
        let mut subscriptions = vec![
            cx.observe(&preferences(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&query, |_, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    cx.notify();
                }
            }),
            cx.on_release(|view, cx| {
                if view.recording.is_some() {
                    take_the_keys_back(cx);
                }
            }),
        ];
        if is_installed(cx) {
            subscriptions.push(cx.observe(&dictation(cx), |_, _, cx| cx.notify()));
        }
        Self {
            overlays,
            query,
            page: Page::General,
            part: None,
            scroll: ScrollHandle::new(),
            reveal: None,
            lit: None,
            fields: HashMap::new(),
            sliders: HashMap::new(),
            anchors: HashMap::new(),
            recording: None,
            refused: None,
            keys_sought: None,
            kept: pages::Kept::default(),
            alone: None,
            #[cfg(test)]
            drawn: std::collections::HashSet::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The rows that `make` gives, for a screen that is not the settings.
    pub(super) fn alone(make: Rows, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let mut view = Self::new(overlays, cx);
        view.alone = Some(make);
        view
    }

    pub fn open(&mut self, place: Place, cx: &mut Context<Self>) {
        let entry = place.row.as_deref().and_then(index::find);
        let part = entry.map_or(place.part, |entry| entry.part);
        self.turn_to(place.page, part, cx);
        self.reveal = place.row.map(|row| Reveal {
            row: row.into(),
            record: place.record,
        });
    }

    fn turn_to(&mut self, page: Page, part: Option<&'static str>, cx: &mut Context<Self>) {
        if (self.page, self.part) != (page, part) {
            self.leave(cx);
            if [self.page, page].contains(&Page::Notifications) {
                notices(cx).update(cx, |notices, cx| notices.clear(cx));
            }
            self.page = page;
            self.part = part;
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.reveal = None;
        cx.notify();
    }

    /// What was typed is stored and the keys are taken again before the page
    /// goes.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.store_fields(cx);
        self.stop_recording(cx);
        self.fields.clear();
        self.sliders.clear();
        self.anchors.clear();
        self.kept = pages::Kept::default();
        self.refused = None;
        self.keys_sought = None;
        self.reveal = None;
        self.lit = None;
    }

    /// The row that was looked for is on the screen, at `bounds`.
    fn arrive(
        &mut self,
        row: &SharedString,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reveal) = self.reveal.take_if(|reveal| reveal.row == *row) else {
            return;
        };
        let away = bounds.center().y - self.scroll.bounds().center().y;
        let lowest = -self.scroll.max_offset().y;
        let y = (self.scroll.offset().y - away).max(lowest).min(px(0.));
        self.scroll.set_offset(point(px(0.), y));
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIT_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.lit = None;
                cx.notify();
            });
        });
        self.lit = Some((reveal.row, timer));
        if reveal.record
            && let Some(shortcut) = keys::SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.id == &**row)
        {
            self.record_keys(Slot::Of(shortcut.key, 0), window, cx);
        }
        cx.notify();
    }

    fn render_nav(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let query = index::fold(self.query.read(cx).buffer.text.trim());
        let mut found = index::search(&query);
        let (brings, updates) = (super::bring::is_offered(cx), super::updates::rows_shown(cx));
        found.retain(|entry| match entry.id {
            "bring-library" => brings,
            "updates" | "auto-update" | "restart-to-update" => updates.contains(&entry.id),
            _ => true,
        });
        let mut groups: Vec<AnyElement> = Vec::new();
        if !found.is_empty() {
            let rows = found
                .into_iter()
                .map(|entry| self.render_found(entry, window, cx));
            groups.push(
                nav_group(tr("Settings"), window)
                    .children(rows)
                    .into_any_element(),
            );
        }
        for (name, pages) in NAV {
            let label = name();
            let whole = index::fold(&label).contains(&query);
            let rows: Vec<_> = pages
                .iter()
                .filter(|(_, name, _)| whole || index::fold(&name()).contains(&query))
                .map(|&(page, name, icon)| {
                    nav_row(
                        NavRow {
                            id: SharedString::from(format!("settings-{page:?}")).into(),
                            label: name(),
                            icon,
                            indent: 0,
                            active: self.page == page,
                            rail: false,
                        },
                        None,
                        window,
                        cx.listener(move |view, _, _, cx| view.turn_to(page, None, cx)),
                    )
                })
                .collect();
            if !rows.is_empty() {
                groups.push(nav_group(label, window).children(rows).into_any_element());
            }
        }
        let colors = theme(window);
        let nothing = groups.is_empty().then(|| {
            div()
                .px_3()
                .py_8()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .text_color(colors.text_muted)
                .child(icon("Search01Icon", px(32.), colors.icon_muted))
                .child(tr("No results found."))
        });
        list_column(cx)
            .child(list_header(tr("Settings")))
            .child(
                div()
                    .pb_2()
                    .child(field(self.query.clone(), Some("Search01Icon"), window)),
            )
            .child(
                div()
                    .id("settings-pages")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .pb_6()
                    .children(nothing)
                    .children(groups),
            )
    }

    fn render_found(
        &self,
        entry: &'static index::Entry,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let title = (entry.title)();
        div()
            .id(SharedString::from(format!("found-{}", entry.id)))
            .debug_selector(|| format!("found-{}", entry.id))
            .a11y_button(title.clone())
            .px(px(6.))
            .py_1()
            .rounded(radius::SM)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .text_size(TEXT)
            .child(div().truncate().child(title))
            .child(
                div()
                    .truncate()
                    .text_size(TEXT_SMALL)
                    .text_color(colors.text_faint)
                    .child(entry.page.name()),
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.open(
                    Place {
                        page: entry.page,
                        part: None,
                        row: Some(entry.id.to_owned()),
                        record: false,
                    },
                    cx,
                );
            }))
    }

    fn render_parts(
        &self,
        parts: Vec<(&'static str, SharedString)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let colors = theme(window);
        let open = self.part.or(parts.first().map(|(id, _)| *id))?;
        let tabs: Vec<_> = parts
            .into_iter()
            .map(|(id, label)| {
                let is_open = id == open;
                div()
                    .id(id)
                    .debug_selector(|| format!("part-{id}"))
                    .a11y_tab(label.clone(), is_open)
                    .pb_2()
                    .text_size(TEXT)
                    .font_weight(MEDIUM)
                    .border_b_2()
                    .cursor_pointer()
                    .map(|view| {
                        if is_open {
                            view.border_color(colors.text_base)
                        } else {
                            view.border_color(gpui::transparent_black())
                                .text_color(colors.text_muted)
                                .hover(|view| view.text_color(colors.text_base))
                        }
                    })
                    .child(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.turn_to(view.page, Some(id), cx);
                    }))
            })
            .collect();
        Some(
            div()
                .id("parts")
                .a11y_group(gpui::Role::TabList, tr("Parts of this page"))
                .mt(px(-12.))
                .flex()
                .flex_wrap()
                .gap_x_4()
                .border_b_1()
                .border_color(colors.border_muted)
                .children(tabs),
        )
    }
}

fn nav_group(label: SharedString, window: &Window) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(small_label(label, window))
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        self.drawn.clear();
        let settings = preferences(cx).read(cx).settings();
        if let Some(make) = self.alone {
            let mut form = Form {
                view: self,
                window,
                cx,
                settings,
            };
            let rows = make(&mut form);
            return div().flex().flex_col().gap_5().children(rows);
        }
        let page = self.page;
        let Content {
            title,
            titled,
            lead,
            parts,
            body,
        } = content(
            page,
            &mut Form {
                view: self,
                window,
                cx,
                settings,
            },
        );
        let colors = theme(window);
        let parts = self.render_parts(parts, window, cx);
        div()
            .size_full()
            .flex()
            .child(self.render_nav(window, cx))
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(colors.bg_base)
                    .border_l_1()
                    .border_color(colors.border_muted)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .justify_center()
                    // As tall as what is in it, or there is nothing to scroll.
                    .items_start()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(816.))
                            .px_6()
                            .pt_6()
                            .pb_10()
                            .flex()
                            .flex_col()
                            .gap_6()
                            .children(titled.then(|| {
                                div()
                                    .child(
                                        div()
                                            .id("page-title")
                                            .a11y_heading(title.clone(), 1)
                                            .text_size(px(30.))
                                            .line_height(px(36.))
                                            .font_weight(MEDIUM)
                                            .child(title),
                                    )
                                    .children(lead.map(|lead| {
                                        div()
                                            .mt_1()
                                            .text_size(px(14.))
                                            .line_height(px(20.))
                                            .text_color(colors.text_muted)
                                            .child(lead)
                                    }))
                            }))
                            .children(parts)
                            .child(
                                div()
                                    .text_size(TEXT_XS)
                                    .flex()
                                    .flex_col()
                                    .gap_10()
                                    .children(body),
                            ),
                    ),
            )
    }
}
