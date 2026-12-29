//! What the pages of the settings are made of. A row reads its setting, stores
//! what is chosen, and says so when the organization decided it.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Div, Entity, SharedString, Stateful, Subscription, Task, Window,
    canvas, div, prelude::*, px,
};
use serde_json::Value;

use super::{
    Page, SettingsView,
    ai::{IntelligencePage, ModelChoice, OtherModelsPage, Picks, TranscriptionPage},
    index,
};
use crate::{
    i18n::tr,
    preferences::preferences,
    store::{Settings, is_managed_row},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, icon, icon_button, raise},
        controls::{Scale, SliderState, select_button, slider, switch},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
    views::{
        menu::MenuItem,
        overlays::{Anchor, Overlays},
        picker::{Choice, Mark, Picker},
    },
};

/// More than this and the list has a search.
const SHORT_LIST: usize = 12;
const CONTROL: f32 = 192.;
const PAUSE: std::time::Duration = std::time::Duration::from_millis(400);

/// Stores what was typed, or says why it can't be.
type Pick = Rc<dyn Fn(&str, &mut App)>;
type Save = Rc<dyn Fn(&str, &mut App) -> Result<(), SharedString>>;

pub fn set(key: &'static str, value: impl Into<Value>, cx: &mut App) {
    set_all([(key, value.into())], cx);
}

pub fn set_all(values: impl IntoIterator<Item = (impl Into<String>, Value)>, cx: &mut App) {
    preferences(cx).update(cx, |preferences, cx| preferences.set(values, cx));
}

pub fn chosen(cx: &App) -> Rc<Settings> {
    preferences(cx).read(cx).settings()
}

/// What happens to what is typed.
#[derive(Clone)]
enum Typed {
    /// Stored a moment after the typing stops.
    Stored(Save),
    /// Kept in the field until something reads it, which Enter may do.
    Kept(fn(&mut SettingsView, &mut Context<SettingsView>)),
}

/// Something typed in a page.
pub struct Field {
    pub input: Entity<TextInput>,
    typed: Typed,
    /// What the settings had when it was last drawn.
    seen: String,
    /// It has something that was not stored.
    changed: bool,
    /// The next thing the settings have is what was typed.
    stored: bool,
    problem: Option<SharedString>,
    pause: Option<Task<()>>,
    _typed: Subscription,
}

pub struct FieldLook {
    pub label: SharedString,
    pub placeholder: SharedString,
    pub rows: usize,
    pub longest: usize,
}

impl FieldLook {
    pub fn new(label: SharedString, placeholder: impl Into<SharedString>) -> Self {
        Self {
            label,
            placeholder: placeholder.into(),
            rows: 1,
            longest: usize::MAX,
        }
    }

    pub fn rows(self, rows: usize) -> Self {
        Self { rows, ..self }
    }

    pub fn at_most(self, longest: usize) -> Self {
        Self { longest, ..self }
    }
}

impl SettingsView {
    /// Stores what is in a field, unless it is only kept.
    fn store_field(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(id) else {
            return;
        };
        field.pause = None;
        let Typed::Stored(save) = &field.typed else {
            return;
        };
        if !field.changed {
            return;
        }
        let (save, text) = (save.clone(), field.input.read(cx).buffer.text.clone());
        field.problem = save(&text, cx).err();
        if field.problem.is_none() {
            field.changed = false;
            field.stored = true;
        }
        cx.notify();
    }

    /// What is typed is stored before its page goes.
    pub fn store_fields(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<_> = self.fields.keys().cloned().collect();
        for id in ids {
            self.store_field(&id, cx);
        }
    }

    /// What is in a field, or nothing when it isn't there.
    pub fn typed_in(&self, id: &str, cx: &App) -> String {
        self.fields
            .get(id)
            .map(|field| field.input.read(cx).buffer.text.trim().to_owned())
            .unwrap_or_default()
    }

    /// Whether something was typed in a field since it is there.
    pub fn was_changed(&self, id: &str) -> bool {
        self.fields.get(id).is_some_and(|field| field.changed)
    }

    pub fn empty_field(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(field) = self.fields.get(id) {
            field
                .input
                .update(cx, |input, cx| input.set_text(String::new(), cx));
        }
        cx.notify();
    }

    /// Puts `text` in a field, for the person to go on from it.
    pub fn type_in(&mut self, id: &str, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.fields.get(id) {
            field.input.update(cx, |input, cx| {
                input.set_text(text, cx);
                input.focus_at_end(window, cx);
            });
        }
    }

    fn typed(&mut self, id: &SharedString, event: &InputEvent, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(id) else {
            return;
        };
        match (event, field.typed.clone()) {
            (InputEvent::Changed, typed) => {
                field.changed = true;
                field.problem = None;
                if matches!(typed, Typed::Stored(_)) {
                    let id = id.clone();
                    field.pause = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PAUSE).await;
                        let _ = this.update(cx, |this, cx| this.store_field(&id, cx));
                    }));
                }
                cx.notify();
            }
            (InputEvent::Submitted, Typed::Kept(submit)) => submit(self, cx),
            (InputEvent::Submitted, Typed::Stored(_)) => self.store_field(id, cx),
            (InputEvent::Rejected, _) => {}
        }
    }
}

/// A page while it is drawn.
pub struct Form<'a, 'b> {
    pub view: &'a mut SettingsView,
    pub window: &'a mut Window,
    pub cx: &'a mut Context<'b, SettingsView>,
    pub settings: Rc<Settings>,
}

impl Form<'_, '_> {
    /// A control beside what it is for.
    pub fn row(
        &mut self,
        id: &'static str,
        description: Option<SharedString>,
        control: impl IntoElement,
    ) -> AnyElement {
        self.named_row(id, index::title(id), description, control)
    }

    /// For a setting that the search doesn't have.
    pub fn named_row(
        &mut self,
        id: impl Into<SharedString>,
        title: SharedString,
        description: Option<SharedString>,
        control: impl IntoElement,
    ) -> AnyElement {
        self.labelled(
            id.into(),
            title,
            description,
            control.into_any_element(),
            Some(CONTROL),
        )
    }

    fn labelled(
        &mut self,
        id: SharedString,
        title: SharedString,
        description: Option<SharedString>,
        control: AnyElement,
        width: Option<f32>,
    ) -> AnyElement {
        let colors = theme(self.window);
        let control = if is_managed_row(&id) {
            self.managed_note()
        } else {
            div()
                .flex_shrink_0()
                .flex()
                .justify_end()
                .when_some(width, |view, width| view.w(px(width)))
                .child(control)
                .into_any_element()
        };
        let view = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .mb_1()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(MEDIUM)
                            .child(title),
                    )
                    .children(description.map(|text| {
                        div()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted)
                            .child(text)
                    })),
            )
            .child(control);
        self.found(id, view)
    }

    fn managed_note(&self) -> AnyElement {
        let colors = theme(self.window);
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .child(icon("Building03Icon", px(14.), colors.icon_muted))
            .child(tr("Managed by your organization"))
            .into_any_element()
    }

    /// Where the search and the links find a row.
    pub fn found(&mut self, id: impl Into<SharedString>, view: Div) -> AnyElement {
        let id = id.into();
        #[cfg(test)]
        self.view.drawn.insert(id.to_string());
        let lit = self.view.lit.as_ref().is_some_and(|(lit, _)| *lit == id);
        let looked_for = self
            .view
            .reveal
            .as_ref()
            .is_some_and(|reveal| reveal.row == id);
        let here = looked_for.then(|| {
            let view = self.cx.weak_entity();
            let id = id.clone();
            canvas(
                move |bounds, window, cx| {
                    window.defer(cx, move |window, cx| {
                        let _ = view.update(cx, |view, cx| view.arrive(&id, bounds, window, cx));
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        });
        let ring = lit.then(|| {
            div()
                .absolute()
                .inset(px(-6.))
                .rounded(radius::MD)
                .border_2()
                .border_color(theme(self.window).ring)
        });
        let name = format!("row-{id}");
        view.debug_selector(|| name)
            .relative()
            .children(here)
            .children(ring)
            .into_any_element()
    }

    /// A row that turns `key` on or off.
    pub fn toggle(
        &mut self,
        id: &'static str,
        key: &'static str,
        description: Option<SharedString>,
    ) -> AnyElement {
        self.switch(id, index::title(id), key, description)
    }

    pub fn switch(
        &mut self,
        id: &'static str,
        title: SharedString,
        key: &'static str,
        description: Option<SharedString>,
    ) -> AnyElement {
        let on = self.settings.is_on(key);
        self.switch_row(id, title, description, on, true, move |on, cx| {
            set(key, on, cx)
        })
    }

    pub fn switch_row(
        &mut self,
        id: impl Into<SharedString>,
        title: SharedString,
        description: Option<SharedString>,
        on: bool,
        enabled: bool,
        change: impl Fn(bool, &mut App) + 'static,
    ) -> AnyElement {
        let id = id.into();
        let control = switch(
            SharedString::from(format!("switch-{id}")),
            title.clone(),
            on,
            enabled,
            self.window,
        )
        .when(enabled, |view| {
            view.on_click(move |_, _, cx| change(!on, cx))
        });
        self.labelled(id, title, description, control.into_any_element(), None)
    }

    /// The closed list of a choice. A value that is not in it is shown as it is.
    pub fn select(
        &mut self,
        id: impl Into<SharedString>,
        label: SharedString,
        value: &str,
        options: Vec<(String, SharedString)>,
        pick: impl Fn(&str, &mut App) + 'static,
    ) -> AnyElement {
        let id = id.into();
        let shown = options
            .iter()
            .find(|(option, _)| option == value)
            .map_or_else(|| value.to_owned().into(), |(_, name)| name.clone());
        self.select_shown(id, label, shown, value, options, pick)
    }

    pub fn select_shown(
        &mut self,
        id: impl Into<SharedString>,
        label: SharedString,
        shown: SharedString,
        value: &str,
        options: Vec<(String, SharedString)>,
        pick: impl Fn(&str, &mut App) + 'static,
    ) -> AnyElement {
        let id = id.into();
        let anchor = self.view.anchors.entry(id.clone()).or_default().clone();
        let overlays = self.view.overlays.clone();
        let pick = Rc::new(pick);
        select(
            id,
            label,
            shown,
            value,
            options,
            pick,
            &anchor,
            &overlays,
            self.window,
        )
        .into_any_element()
    }

    /// A row that chooses one of a few texts for `key`.
    pub fn choice(
        &mut self,
        id: &'static str,
        key: &'static str,
        description: Option<SharedString>,
        options: Vec<(&str, SharedString)>,
    ) -> AnyElement {
        let title = index::title(id);
        let value = self.settings.text(key);
        let options = options
            .into_iter()
            .map(|(value, name)| (value.to_owned(), name))
            .collect();
        let control = self.select(id, title, &value, options, move |value, cx| {
            set(key, value, cx)
        });
        self.row(id, description, control)
    }

    /// The same for a number.
    pub fn number_choice(
        &mut self,
        id: &'static str,
        key: &'static str,
        description: Option<SharedString>,
        options: Vec<(f64, SharedString)>,
    ) -> AnyElement {
        let title = index::title(id);
        let value = self.settings.number(key).to_string();
        let options = options
            .into_iter()
            .map(|(value, name)| (value.to_string(), name))
            .collect();
        let control = self.select(id, title, &value, options, move |value, cx| {
            if let Ok(value) = value.parse::<f64>() {
                set(key, number(value), cx);
            }
        });
        self.row(id, description, control)
    }

    /// A row that slides `key`, with its value written by `write`.
    pub fn slide(
        &mut self,
        id: &'static str,
        key: &'static str,
        description: Option<SharedString>,
        scale: Scale,
        write: impl Fn(f64) -> SharedString,
    ) -> AnyElement {
        let value = self.settings.number(key);
        let control = self.slider(
            id,
            index::title(id),
            value,
            scale,
            write(value),
            move |to, cx| {
                set(key, number(to), cx);
            },
        );
        self.row(id, description, control)
    }

    pub fn slider(
        &mut self,
        id: &'static str,
        label: SharedString,
        value: f64,
        scale: Scale,
        written: SharedString,
        change: impl Fn(f64, &mut App) + 'static,
    ) -> Div {
        let state: SliderState = self.view.sliders.entry(id).or_default().clone();
        let held = std::cell::Cell::new(value);
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .child(slider(
                SharedString::from(format!("slider-{id}")),
                label,
                value,
                scale,
                state,
                move |to, _, cx| {
                    if held.replace(to) != to {
                        change(to, cx);
                    }
                },
                self.window,
            ))
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(36.))
                    .text_right()
                    .text_size(TEXT_XS)
                    .text_color(theme(self.window).text_muted)
                    .child(written),
            )
    }

    /// A text of the settings to type in, stored a moment after the typing
    /// stops.
    pub fn text(
        &mut self,
        id: impl Into<SharedString>,
        value: &str,
        look: FieldLook,
        save: impl Fn(&str, &mut App) -> Result<(), SharedString> + 'static,
    ) -> Div {
        let longest = look.longest;
        let save: Save = Rc::new(move |text, cx| save(cut(text, longest), cx));
        self.field(id.into(), value, look, Typed::Stored(save))
    }

    /// Something to type for a button or Enter to read with `typed_in`.
    pub fn entry(
        &mut self,
        id: impl Into<SharedString>,
        value: &str,
        look: FieldLook,
        submit: fn(&mut SettingsView, &mut Context<SettingsView>),
    ) -> Div {
        self.field(id.into(), value, look, Typed::Kept(submit))
    }

    /// A field with its name over it, and what to type in it.
    pub fn labelled_field(
        &mut self,
        label: SharedString,
        hint: Option<SharedString>,
        field: impl IntoElement,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(theme(self.window).text_muted)
            .child(
                div()
                    .text_color(theme(self.window).text_base)
                    .font_weight(MEDIUM)
                    .child(label),
            )
            .children(hint)
            .child(field)
            .into_any_element()
    }

    /// The apps, words or websites of a list, one on each line.
    pub fn lines(
        &mut self,
        id: &'static str,
        items: &[String],
        look: FieldLook,
        most: usize,
        save: impl Fn(Vec<String>, &mut App) + 'static,
    ) -> Div {
        self.text(id, &items.join("\n"), look.rows(4), move |text, cx| {
            save(lines_of(text, most), cx);
            Ok(())
        })
    }

    fn field(&mut self, id: SharedString, value: &str, look: FieldLook, typed: Typed) -> Div {
        let (view, cx) = (&mut *self.view, &mut *self.cx);
        if !view.fields.contains_key(&id) {
            let many = look.rows > 1;
            let input = cx.new(|cx| {
                let mut input = TextInput::new(look.placeholder.to_string(), cx)
                    .text_size(TEXT)
                    .label(look.label.clone());
                input = if many {
                    input.multiline().rows(look.rows, Some(look.rows * 2))
                } else {
                    input
                };
                input = input.inline();
                input.set_text(value.to_owned(), cx);
                input
            });
            let heard = cx.subscribe(&input, {
                let id = id.clone();
                move |view, _, event, cx| view.typed(&id, event, cx)
            });
            view.fields.insert(
                id.clone(),
                Field {
                    input,
                    typed: typed.clone(),
                    seen: value.to_owned(),
                    changed: false,
                    stored: false,
                    problem: None,
                    pause: None,
                    _typed: heard,
                },
            );
        }
        let known = view.fields.get_mut(&id).expect("the field was just made");
        known.typed = typed;
        if known.seen != value {
            known.seen = value.to_owned();
            if !std::mem::take(&mut known.stored) && !known.changed {
                let value = value.to_owned();
                known
                    .input
                    .update(cx, |input, cx| input.set_text(value, cx));
            }
        }
        let (input, problem) = (known.input.clone(), known.problem.clone());
        let colors = theme(self.window);
        let name = format!("field-{id}");
        div()
            .debug_selector(|| name)
            .w_full()
            .min_w_0()
            .child(if look.rows > 1 {
                div()
                    .w_full()
                    .px_2()
                    .py(px(6.))
                    .rounded(radius::MD)
                    .bg(colors.bg_base)
                    .map(|view| raise(view, self.window))
                    .child(input)
            } else {
                field(input, None, self.window)
            })
            .children(problem.map(|text| {
                div()
                    .id(SharedString::from(format!("problem-{id}")))
                    .a11y_status(text.clone(), true)
                    .mt_1()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .text_color(colors.danger)
                    .child(text)
            }))
    }

    /// The values of a list, each with a way to take it out.
    pub fn chips(
        &mut self,
        id: &'static str,
        items: &[(String, SharedString)],
        remove: impl Fn(&str, &mut App) + 'static,
    ) -> Option<Div> {
        let colors = theme(self.window);
        let remove = Rc::new(remove);
        let mut view = div().flex().flex_wrap().gap_2();
        for (item, name) in items {
            let (remove, value) = (remove.clone(), item.clone());
            let label = crate::i18n::fill(tr("Remove {name}"), "name", name);
            view = view.child(
                raise(div(), self.window)
                    .h_7()
                    .max_w_full()
                    .pl_2()
                    .pr_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(radius::MD)
                    .bg(colors.bg_button_neutral)
                    .text_size(TEXT)
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .child(
                        icon_button(
                            SharedString::from(format!("remove-{id}-{item}")),
                            label,
                            "XIcon",
                            self.window,
                        )
                        .size_5()
                        .on_click(move |_, _, cx| remove(&value, cx)),
                    ),
            );
        }
        (!items.is_empty()).then_some(view)
    }

    /// Something under a row that is its own.
    pub fn under(&self, content: impl IntoElement) -> AnyElement {
        div()
            .ml(px(1.))
            .pl_4()
            .border_l_1()
            .border_color(theme(self.window).border_muted)
            .child(content)
            .into_any_element()
    }

    pub fn note(&self, text: SharedString) -> AnyElement {
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(theme(self.window).text_muted)
            .child(text)
            .into_any_element()
    }

    /// The page of the models that transcribe, that write, or the others.
    pub fn models(&mut self, page: Page) -> AnyElement {
        let cx = &mut *self.cx;
        let view = self.view.kept.models.get_or_insert_with(|| match page {
            Page::Transcription => cx.new(TranscriptionPage::new).into(),
            Page::Intelligence => cx.new(IntelligencePage::new).into(),
            _ => cx.new(OtherModelsPage::new).into(),
        });
        view.clone().into_any_element()
    }

    /// The row that chooses one model, and the way to the others.
    pub fn model(&mut self, id: &'static str, picks: Picks) -> AnyElement {
        let cx = &mut *self.cx;
        let choices = &mut self.view.kept.choices;
        let choice = choices
            .entry(id)
            .or_insert_with(|| cx.new(|cx| ModelChoice::new(picks, cx)));
        choice.clone().into_any_element()
    }

    pub fn section(
        &self,
        title: SharedString,
        description: Option<SharedString>,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        self.section_with(title, description, None, rows)
    }

    pub fn section_with(
        &self,
        title: SharedString,
        description: Option<SharedString>,
        action: Option<AnyElement>,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        div()
            .child(
                div()
                    .mb_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .id(title.clone())
                                    .a11y_heading(title.clone(), 2)
                                    .text_size(px(18.))
                                    .line_height(px(28.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .children(description.map(|text| self.note(text))),
                    )
                    .children(action),
            )
            .child(self.rows(rows))
            .into_any_element()
    }

    pub fn rows(&self, rows: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_6()
            .children(rows)
            .into_any_element()
    }
}

/// What each line has, once.
pub fn lines_of(text: &str, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        if !line.is_empty() && lines.len() < most && !lines.iter().any(|other| other == line) {
            lines.push(line.to_owned());
        }
    }
    lines
}

/// Whole numbers are stored as such.
pub fn number(value: f64) -> Value {
    if value.fract() == 0. {
        (value as i64).into()
    } else {
        value.into()
    }
}

/// `text` without what goes past its `longest` characters.
fn cut(text: &str, longest: usize) -> &str {
    text.char_indices()
        .nth(longest)
        .map_or(text, |(end, _)| &text[..end])
}

/// A closed list: a menu when it is short, and one with a search otherwise.
#[allow(clippy::too_many_arguments)]
pub fn select(
    id: SharedString,
    label: SharedString,
    shown: SharedString,
    value: &str,
    options: Vec<(String, SharedString)>,
    pick: Pick,
    anchor: &Anchor,
    overlays: &Entity<Overlays>,
    window: &Window,
) -> Stateful<Div> {
    let (value, anchor, overlays) = (value.to_owned(), anchor.clone(), overlays.clone());
    let name = SharedString::from(format!("select-{id}"));
    select_button(name, label.clone(), shown, false, window)
        .child(anchor.track())
        .on_click(move |_, window, cx| {
            let (options, value, pick) = (options.clone(), value.clone(), pick.clone());
            let at = anchor.below();
            let label = label.clone();
            overlays.update(cx, |overlays, cx| {
                if options.len() <= SHORT_LIST {
                    let items = options
                        .into_iter()
                        .map(|(option, name)| {
                            let pick = pick.clone();
                            let is_chosen = option == value;
                            MenuItem::choice(name, is_chosen, move |_, cx| pick(&option, cx))
                        })
                        .collect();
                    overlays.open_menu(items, at, window, cx);
                    return;
                }
                let picker = cx.new(|cx| {
                    Picker::new(
                        label,
                        tr("No results found."),
                        move |query, _| matching(&options, &value, query),
                        move |key, _, cx| pick(key, cx),
                        cx,
                    )
                });
                overlays.open_at(at, picker, window, cx);
            });
        })
}

fn matching(options: &[(String, SharedString)], value: &str, query: &str) -> Vec<Choice> {
    let words = index::fold(query);
    options
        .iter()
        .filter(|(_, name)| {
            words
                .split_whitespace()
                .all(|word| index::fold(name).contains(word))
        })
        .map(|(option, name)| Choice {
            key: option.clone(),
            label: name.clone(),
            mark: if option == value {
                Mark::Chosen
            } else {
                Mark::None
            },
            ..Choice::default()
        })
        .collect()
}
