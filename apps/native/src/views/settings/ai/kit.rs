//! What the pages of the models are made of, as `settings/ai/shared` has it.

use std::{ops::Range, rc::Rc};

use gpui::{
    AnyElement, App, Div, ElementId, Entity, FontStyle, FontWeight, HighlightStyle, Hsla,
    InteractiveText, Pixels, SharedString, Stateful, StyledText, TextStyle, UnderlineStyle, Window,
    div, img, prelude::*, px, svg,
};

use crate::{
    i18n::{fill, language, plural, tr},
    providers::{Art, Provider},
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT, TEXT_SMALL, TEXT_XS, icon, raise, text_button},
        input::TextInput,
        theme::{MEDIUM, MONO, SANS, is_dark, radius, theme},
        tooltip::tooltip,
    },
    views::page::page_title,
};

/// The least that the two columns of a page need.
const LIST: f32 = 264.;
const DETAIL: f32 = 420.;

pub fn small(text: impl Into<SharedString>, window: &Window) -> Div {
    let text = text.into();
    div()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(window).text_muted)
        .when(!text.is_empty(), |view| view.child(text))
}

pub fn faint(text: impl Into<SharedString>, window: &Window) -> Div {
    small(text, window).text_color(theme(window).text_faint)
}

/// What went wrong, with the sign of it.
pub fn trouble(id: impl Into<ElementId>, text: SharedString, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id(id)
        .a11y_status(text.clone(), true)
        .flex()
        .items_start()
        .gap(px(6.))
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(colors.danger)
        .child(icon("AlertCircleIcon", px(14.), colors.danger).mt(px(1.)))
        .child(div().min_w_0().child(text))
}

pub fn status(id: impl Into<ElementId>, text: SharedString, window: &Window) -> Stateful<Div> {
    small(text.clone(), window).id(id).a11y_status(text, false)
}

/// The button of an action that is not the one of the page.
pub fn quiet_button(
    id: impl Into<ElementId>,
    label: SharedString,
    icon_name: Option<&'static str>,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(label.clone())
        .h_6()
        .px_2()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .rounded(radius::SM)
        .text_size(TEXT_XS)
        .font_weight(MEDIUM)
        .text_color(colors.text_muted)
        .cursor_pointer()
        .hover(|view| view.bg(colors.overlay_hover).text_color(colors.text_base))
        .children(icon_name.map(|name| icon(name, px(14.), colors.icon_muted)))
        .child(label)
}

pub fn small_button(
    id: impl Into<ElementId>,
    label: SharedString,
    window: &Window,
) -> Stateful<Div> {
    text_button(id, label, window)
        .h_6()
        .px_2()
        .flex_shrink_0()
        .rounded(radius::SM)
        .text_size(TEXT_XS)
}

pub fn off(view: Stateful<Div>) -> Stateful<Div> {
    view.opacity(0.5).cursor_default().a11y_disabled(true)
}

pub fn art(art: Art, size: Pixels, window: &Window) -> AnyElement {
    let colors = theme(window);
    let path = |file: &str| SharedString::from(format!("providers/{file}"));
    let picture = |file: &str| {
        img(path(file))
            .size(size)
            .flex_shrink_0()
            .object_fit(gpui::ObjectFit::Contain)
            .into_any_element()
    };
    match art {
        Art::Icon(name) => icon(name, size, colors.text_base).into_any_element(),
        Art::Mark(file) => svg()
            .path(path(file))
            .size(size)
            .flex_shrink_0()
            .text_color(colors.text_base)
            .into_any_element(),
        Art::Picture(file) => picture(file),
        Art::Black(name) if is_dark(window) => picture(&format!("{name}-dark.png")),
        Art::Black(name) => picture(&format!("{name}-light.png")),
    }
}

pub fn tile(of: Option<Art>, large: bool, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.layer_2)
        .border(px(0.5))
        .border_color(colors.border_base)
        .map(|view| {
            if large {
                view.size_10().rounded(radius::LG)
            } else {
                view.size_7().rounded(radius::MD)
            }
        })
        .child(match of {
            Some(of) => art(of, px(12.), window),
            None => icon("PlusIcon", px(14.), colors.icon_muted).into_any_element(),
        })
}

pub fn tag(text: SharedString, strong: bool, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .h(px(18.))
        .px(px(6.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(radius::XS)
        .border(px(0.5))
        .bg(colors.layer_2)
        .text_size(TEXT_SMALL)
        .font_weight(MEDIUM)
        .map(|view| {
            if strong {
                view.border_color(colors.border_strong)
                    .text_color(colors.text_base)
            } else {
                view.border_color(colors.border_base)
                    .text_color(colors.text_muted)
            }
        })
        .child(text)
}

pub fn hinted(view: Div, id: impl Into<ElementId>, hint: SharedString) -> Stateful<Div> {
    view.id(id).tooltip(tooltip(hint, None))
}

/// Whether a speech model writes during the meeting or only after it.
pub fn mode_tag(id: impl Into<ElementId>, live: bool, window: &Window) -> Stateful<Div> {
    let (text, hint) = if live {
        (
            tr("Live"),
            tr("Can transcribe while the meeting is happening."),
        )
    } else {
        (
            tr("After recording"),
            tr("Runs after the recording finishes, not during the meeting."),
        )
    };
    hinted(tag(text, false, window), id, hint)
}

/// A part of what is beside the list, with what can be done to it.
pub fn section(title: SharedString, actions: Option<AnyElement>, window: &Window) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .min_h_6()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id(title.clone())
                    .a11y_heading(title.clone(), 4)
                    .flex_1()
                    .text_size(TEXT_SMALL)
                    .font_weight(MEDIUM)
                    .text_color(theme(window).text_faint)
                    .child(title),
            )
            .children(actions),
    )
}

pub struct ShellParts {
    pub title: SharedString,
    pub subtitle: SharedString,
    pub search: AnyElement,
    pub in_use: AnyElement,
    pub filters: AnyElement,
    pub list: AnyElement,
    pub detail: AnyElement,
}

/// The page of the models: what is in use above, the providers on the left and
/// one of them on the right, or below when there is no room.
pub fn shell(id: &'static str, parts: ShellParts, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .text_size(TEXT)
        .line_height(px(20.))
        .text_color(colors.text_base)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_end()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(page_title(parts.title))
                        .child(div().text_color(colors.text_muted).child(parts.subtitle)),
                )
                .child(div().w(px(256.)).child(parts.search)),
        )
        .child(parts.in_use)
        .child(parts.filters)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_x_6()
                .gap_y_5()
                .child(
                    div()
                        .min_w_0()
                        .flex_basis(px(LIST))
                        .flex_grow(1.)
                        .child(parts.list),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_basis(px(DETAIL))
                        .flex_grow(999.)
                        .child(parts.detail),
                ),
        )
}

/// The same inside another screen: only the list and what is chosen in it.
pub fn embedded(id: &'static str, parts: ShellParts, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    // Leaves room for the title above and the buttons below.
    let height = (window.viewport_size().height - px(460.)).max(px(280.));
    raise(div(), window)
        .id(id)
        .w_full()
        .p_3()
        .flex()
        .flex_col()
        .gap(px(10.))
        .rounded(radius::XL)
        .bg(colors.surface_raised_base)
        .text_size(TEXT)
        .line_height(px(20.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().min_w_0().flex_1().child(parts.filters))
                .child(div().w(px(224.)).child(parts.search)),
        )
        .child(
            div()
                .h(height)
                .flex()
                .gap_4()
                .child(
                    div()
                        .id("embedded-list")
                        .w(px(256.))
                        .h_full()
                        .flex_shrink_0()
                        .pr(px(10.))
                        .border_r_1()
                        .border_color(colors.border_muted)
                        .overflow_y_scroll()
                        .child(parts.list),
                )
                .child(
                    div()
                        .id("embedded-detail")
                        .min_w_0()
                        .h_full()
                        .flex_1()
                        .overflow_y_scroll()
                        .child(parts.detail),
                ),
        )
}

pub fn search_input(cx: &mut App) -> Entity<TextInput> {
    let label = tr("Search providers or models");
    cx.new(|cx| {
        TextInput::new(label.clone(), cx)
            .inline()
            .text_size(TEXT)
            .label(label)
    })
}

pub fn nothing_found(
    window: &Window,
    clear: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let colors = theme(window);
    div()
        .px_6()
        .py_10()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .rounded(radius::LG)
        .border_1()
        .border_dashed()
        .border_color(colors.border_base)
        .text_center()
        .child(
            div()
                .text_color(colors.text_muted)
                .child(tr("No providers or models match your search and filters.")),
        )
        .child(text_button("clear-filters", tr("Clear filters"), window).on_click(clear))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Light {
    InUse,
    Connected,
    Checking,
    Failed,
    Off,
}

fn light(light: Light, label: Option<SharedString>, window: &Window) -> Div {
    let colors = theme(window);
    let label = label.or_else(|| match light {
        Light::InUse => Some(tr("In use")),
        Light::Failed => Some(tr("Error")),
        _ => None,
    });
    let color = match light {
        Light::InUse => colors.text_base,
        Light::Connected => colors.text_muted,
        Light::Checking | Light::Off => colors.text_faint,
        Light::Failed => colors.danger,
    };
    let dot = div().size_2().flex_shrink_0().rounded(radius::FULL);
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(TEXT_SMALL)
        .text_color(color)
        .children(label)
        .child(match light {
            Light::InUse | Light::Failed => dot.bg(color),
            Light::Connected | Light::Checking => dot.border(px(1.5)).border_color(color),
            Light::Off => dot.border_1().border_dashed().border_color(color),
        })
}

pub struct ProviderRow {
    pub provider: &'static Provider,
    pub about: SharedString,
    pub light: Light,
    pub label: Option<SharedString>,
    pub focused: bool,
}

fn provider_row(row: ProviderRow, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    let id = SharedString::from(format!("provider-{}", row.provider.id));
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(format!("{}, {}", row.provider.name, row.about))
        .aria_selected(row.focused)
        .w_full()
        .px_2()
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(radius::MD)
        .cursor_pointer()
        .when(row.focused, |view| view.bg(colors.overlay_hover))
        .hover(|view| view.bg(colors.overlay_hover))
        .child(tile(Some(row.provider.art), false, window))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .truncate()
                        .font_weight(MEDIUM)
                        .child(row.provider.name),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(TEXT_SMALL)
                        .line_height(px(16.))
                        .text_color(colors.text_faint)
                        .child(row.about),
                ),
        )
        .child(light(row.light, row.label, window))
}

fn group_title(title: SharedString, count: usize, window: &Window) -> Div {
    div()
        .px_2()
        .pt_3()
        .pb_1()
        .flex()
        .justify_between()
        .text_size(TEXT_SMALL)
        .font_weight(MEDIUM)
        .text_color(theme(window).text_faint)
        .child(title)
        .child(div().font_family(MONO).child(count.to_string()))
}

pub struct Group {
    pub title: SharedString,
    pub rows: Vec<ProviderRow>,
    /// Only the first ones show until the person asks for all.
    pub long: bool,
}

type Focus = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;
type Toggle = Rc<dyn Fn(&mut Window, &mut App)>;

/// The providers by where they run. `all` is whether the person asked for the
/// ones that a long group hides, or nothing when none is to be hidden.
pub fn provider_list(
    label: SharedString,
    groups: Vec<Group>,
    all: Option<bool>,
    focus: Focus,
    toggle: Toggle,
    window: &Window,
) -> Stateful<Div> {
    const SHOWN: usize = 5;
    let colors = theme(window);
    let groups = groups.into_iter().map(|mut group| {
        let count = group.rows.len();
        let can_hide = group.long && all.is_some() && count > SHOWN + 1;
        let expanded = all == Some(true);
        if can_hide && !expanded {
            // Never the one that someone is working with.
            let mut at = 0;
            group.rows.retain(|row| {
                at += 1;
                at <= SHOWN || row.light != Light::Off || row.focused
            });
        }
        let hidden = count - group.rows.len();
        let rows = group.rows.into_iter().map(|row| {
            let (id, focus) = (row.provider.id, focus.clone());
            provider_row(row, window).on_click(move |_, window, cx| focus(id, window, cx))
        });
        let toggle = toggle.clone();
        div()
            .flex()
            .flex_col()
            .child(group_title(group.title, count, window))
            .children(rows)
            .when(can_hide && (hidden > 0 || expanded), |view| {
                view.child(
                    div()
                        .debug_selector(|| "all-providers".into())
                        .id("all-providers")
                        .map(crate::ui::focus::stop).role(gpui::Role::Button)
                        .aria_expanded(expanded)
                        .w_full()
                        .py(px(6.))
                        .pl(px(46.))
                        .pr_2()
                        .rounded(radius::MD)
                        .text_color(colors.text_muted)
                        .cursor_pointer()
                        .hover(|view| {
                            view.bg(colors.overlay_hover).text_color(colors.text_base)
                        })
                        .on_click(move |_, window, cx| toggle(window, cx))
                        .child(if expanded {
                            tr("Show fewer")
                        } else {
                            plural(
                                tr("{hiddenCount, plural, one {Show # more provider} other {Show # more providers}}"),
                                hidden,
                            )
                        }),
                )
            })
    });
    div()
        .id("providers")
        .a11y_group(gpui::Role::Navigation, label)
        .flex()
        .flex_col()
        .children(groups)
}

pub struct Card {
    pub id: &'static str,
    pub label: SharedString,
    pub art: Option<Art>,
    pub model: Option<SharedString>,
    /// Of whom the model is, or whose it is when it has none of its own.
    pub of: Option<SharedString>,
    pub on: bool,
}

/// One of the things that use a model.
pub fn card(card: Card, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    let model = card.model.unwrap_or_else(|| tr("Choose"));
    div()
        .debug_selector(|| card.id.into())
        .id(card.id)
        .a11y_button(format!("{}, {model}", card.label))
        .aria_toggled(toggled(card.on))
        .min_w(px(192.))
        .flex_1()
        .px_3()
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(radius::LG)
        .border_1()
        .cursor_pointer()
        .map(|view| {
            if card.on {
                view.border_color(colors.border_strong)
                    .bg(colors.overlay_hover)
            } else {
                view.border_color(colors.border_base)
                    .bg(colors.layer_1)
                    .hover(|view| view.bg(colors.overlay_hover))
            }
        })
        .child(tile(card.art, false, window))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .truncate()
                        .text_size(TEXT_SMALL)
                        .line_height(px(16.))
                        .map(|view| {
                            if card.on {
                                view.font_weight(MEDIUM)
                            } else {
                                view.text_color(colors.text_faint)
                            }
                        })
                        .child(card.label),
                )
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .child(div().truncate().font_weight(MEDIUM).child(model))
                        .children(card.of.map(|of| {
                            div()
                                .truncate()
                                .text_color(colors.text_faint)
                                .child(format!("\u{a0}· {of}"))
                        })),
                ),
        )
        .when(card.on, |view| {
            view.child(icon("CheckIcon", px(14.), colors.icon_base))
        })
}

pub enum Health {
    Good(SharedString),
    Asking(SharedString),
    Info(SharedString),
    Bad(SharedString),
}

pub fn health(health: Health, window: &Window) -> AnyElement {
    let colors = theme(window);
    let line = |text: SharedString| {
        div()
            .id("health")
            .a11y_status(text.clone(), false)
            .flex()
            .items_center()
            .gap(px(6.))
            .child(text)
    };
    match health {
        Health::Good(text) => div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(icon("CheckIcon", px(14.), colors.icon_base))
            .child(line(text))
            .into_any_element(),
        Health::Asking(text) | Health::Info(text) => {
            line(text).text_color(colors.text_muted).into_any_element()
        }
        Health::Bad(text) => trouble("health", text, window)
            .text_size(TEXT)
            .line_height(px(20.))
            .into_any_element(),
    }
}

/// The state of the model in use, below the ones that use a model.
pub fn in_use_bar(window: &Window) -> Div {
    let colors = theme(window);
    div()
        .px(px(14.))
        .py_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(radius::LG)
        .border(px(0.5))
        .border_color(colors.border_base)
        .bg(colors.layer_1)
}

pub fn notice(text: SharedString, action: Option<AnyElement>, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .child(icon("AlertCircleIcon", px(14.), colors.icon_muted).mt(px(1.)))
        .child(small(text, window).min_w_0().flex_1())
        .children(action)
}

pub fn divider(window: &Window) -> Div {
    div().w(px(1.)).h(px(18.)).bg(theme(window).border_base)
}

pub struct ModelCard {
    pub id: SharedString,
    pub name: SharedString,
    pub chosen: bool,
    pub enabled: bool,
    pub compact: bool,
    pub tags: Vec<AnyElement>,
    pub about: Option<SharedString>,
    pub details: Vec<AnyElement>,
}

/// A model to choose. `choose` goes on the left side, so what is on the right
/// has buttons of its own.
pub fn model_card(
    card: ModelCard,
    aside: Option<AnyElement>,
    footer: Option<AnyElement>,
    choose: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    window: &Window,
) -> Div {
    let colors = theme(window);
    let id = card.id.clone();
    let radio = div()
        .size_4()
        .mt(px(2.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::FULL)
        .border(px(1.5))
        .border_color(if card.chosen {
            colors.text_base
        } else {
            colors.border_std
        })
        .when(!card.enabled, |view| view.opacity(0.5))
        .when(card.chosen, |view| {
            view.child(div().size_2().rounded(radius::FULL).bg(colors.text_base))
        });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(radius::LG)
        .border_1()
        .map(|view| {
            if card.compact {
                view.px_3().py_2()
            } else {
                view.px(px(14.)).py_3()
            }
        })
        .map(|view| {
            if card.chosen {
                view.border_color(colors.border_strong)
                    .bg(colors.overlay_hover)
            } else {
                view.border_color(colors.border_base)
            }
        })
        .child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .debug_selector(|| id.to_string())
                        .id(id)
                        .a11y_radio(card.name.clone(), card.chosen)
                        .a11y_disabled(!card.enabled)
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_start()
                        .gap_3()
                        .when(card.enabled, |view| view.cursor_pointer().on_click(choose))
                        .child(radio)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_x_2()
                                        .gap_y_1()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .font_weight(MEDIUM)
                                                .when(!card.enabled, |view| {
                                                    view.text_color(colors.text_muted)
                                                })
                                                .child(card.name),
                                        )
                                        .children(card.tags),
                                )
                                .children(
                                    card.about.map(|text| {
                                        div().text_color(colors.text_muted).child(text)
                                    }),
                                )
                                .children(card.details),
                        ),
                )
                .children(aside.map(|view| {
                    div()
                        .ml_auto()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap_2()
                        .child(view)
                })),
        )
        .children(footer.map(|view| div().w_full().pl_7().child(view)))
}

pub fn figures(text: SharedString, window: &Window) -> Div {
    faint(text, window).font_family(MONO)
}

/// How much of a model is here, with a way to stop.
pub struct Fetching {
    pub label: SharedString,
    pub done: u8,
}

pub fn fetching(id: SharedString, of: Fetching, window: &Window) -> Div {
    let colors = theme(window);
    let done = of.done.min(100);
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_2()
        .child(figures(
            if done == 0 {
                tr("Starting download…")
            } else {
                fill(
                    tr("Downloading · {progressLabel}"),
                    "progressLabel",
                    &format!("{done}%"),
                )
            },
            window,
        ))
        .child(
            div()
                .id(id)
                .role(gpui::Role::ProgressIndicator)
                .aria_label(of.label)
                .aria_numeric_value(f64::from(done))
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .w(px(160.))
                .h(px(4.))
                .rounded(radius::FULL)
                .bg(colors.layer_2)
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(f32::from(done) / 100.))
                        .rounded(radius::FULL)
                        .bg(colors.text_base),
                ),
        )
}

pub fn link(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    address: String,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let text = text.into();
    div()
        .id(id)
        .a11y_link(text.clone())
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .hover(|view| view.text_color(colors.text_base).underline())
        .on_click(move |_, _, cx| cx.open_url(&address))
        .child(text)
        .child(icon("ExternalLinkIcon", px(12.), colors.icon_muted))
}

/// Under which terms a model is given, and where it comes from.
pub fn license(
    id: &str,
    name: &str,
    address: &str,
    source: Option<&str>,
    attribution: Option<&str>,
    window: &Window,
) -> Div {
    let id = |part: &str| SharedString::from(format!("{id}-{part}"));
    let before = tr("License: <0>{0}<1/></0>");
    let before = before.split('<').next().unwrap_or_default().trim();
    faint("", window)
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(6.))
                .child(before.to_owned())
                .child(link(id("license"), name.to_owned(), address.into(), window))
                .children(source.map(|source| {
                    div().flex().gap_x(px(6.)).child("·").child(link(
                        id("source"),
                        tr("Source"),
                        source.into(),
                        window,
                    ))
                })),
        )
        .children(attribution.map(|text| div().child(text.to_owned())))
}

pub fn switch(
    id: impl Into<ElementId>,
    label: SharedString,
    on: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    let knob = div()
        .absolute()
        .top(px(1.))
        .w(px(21.))
        .h(px(14.))
        .rounded(radius::FULL);
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_switch(label, on)
        .relative()
        .flex_shrink_0()
        .w(px(36.))
        .h(px(16.))
        .rounded(radius::FULL)
        .cursor_pointer()
        .map(|view| {
            if on {
                view.bg(colors.bg_contrast)
                    .child(knob.right(px(1.)).bg(colors.switch_knob_on))
            } else {
                view.bg(colors.layer_4).child(
                    knob.left(px(1.))
                        .border(px(0.5))
                        .border_color(gpui::white())
                        .bg(gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(gpui::white(), 0.),
                            gpui::linear_color_stop(colors.switch_knob, 1.),
                        )),
                )
            }
        })
}

/// The closed list of a choice, with what is chosen.
pub fn select_button(
    id: impl Into<ElementId>,
    label: SharedString,
    value: SharedString,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .map(crate::ui::focus::stop)
        .role(gpui::Role::ComboBox)
        .aria_label(label)
        .aria_value(value.clone())
        .relative()
        .h_7()
        .w_full()
        .min_w_0()
        .pl_2()
        .pr(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .rounded(radius::MD)
        .bg(colors.bg_base)
        .map(|view| raise(view, window))
        .text_size(TEXT)
        .cursor_pointer()
        .child(div().min_w_0().truncate().child(value))
        .child(icon("ArrowDown01Icon", px(16.), colors.icon_muted))
}

/// A setting with its control at the end.
pub fn setting_row(
    title: SharedString,
    about: Option<SharedString>,
    wide: bool,
    control: impl IntoElement,
    window: &Window,
) -> Div {
    div()
        .w_full()
        .min_w_0()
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
                .children(about.map(|text| small(text, window))),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .justify_end()
                .when(wide, |view| view.w(px(192.)))
                .child(control),
        )
}

/// A size as `~1.6 GB`.
pub fn size(bytes: u64) -> String {
    const MEGA: f64 = 1024. * 1024.;
    let (value, unit) = match bytes as f64 / MEGA {
        value if value >= 1024. => (value / 1024., "GB"),
        value => (value, "MB"),
    };
    let digits = usize::from(value < 9.95);
    let mut number = format!("{value:.digits$}");
    if let Some(whole) = number.strip_suffix(".0") {
        number = whole.into();
    }
    if language() == "pt" {
        number = number.replace('.', ",");
    }
    format!("~{number} {unit}")
}

/// The names of the languages, a few of them.
pub fn language_list(codes: &[String]) -> String {
    const MOST: usize = 3;
    let mut names: Vec<_> = codes
        .iter()
        .take(MOST)
        .map(|code| crate::i18n::language_name(code).to_string())
        .collect();
    if codes.len() > MOST {
        let more = (codes.len() - MOST).to_string();
        names.push(fill(tr("{remainingCount} more"), "remainingCount", &more).into());
    }
    names.join(", ")
}

/// A text with its marks taken out, and where each one was.
#[derive(Debug, Default, PartialEq)]
struct Rich {
    text: String,
    strong: Vec<Range<usize>>,
    code: Vec<Range<usize>>,
    links: Vec<(Range<usize>, String)>,
}

impl Rich {
    /// Reads `**bold**`, `` `code` `` and `[links](address)`.
    fn read(mut source: &str) -> Self {
        let mut rich = Self::default();
        while let Some(at) = source.find(['*', '`', '[']) {
            rich.text.push_str(&source[..at]);
            let rest = &source[at..];
            let begin = rich.text.len();
            if let Some((inner, after)) = rest.strip_prefix("**").and_then(|it| it.split_once("**"))
            {
                rich.text.push_str(inner);
                rich.strong.push(begin..rich.text.len());
                source = after;
            } else if let Some((inner, after)) =
                rest.strip_prefix('`').and_then(|it| it.split_once('`'))
            {
                rich.text.push_str(inner);
                rich.code.push(begin..rich.text.len());
                source = after;
            } else if let Some((label, after)) =
                rest.strip_prefix('[').and_then(|it| it.split_once("]("))
                && let Some((address, after)) = after.split_once(')')
            {
                rich.text.push_str(label);
                rich.links
                    .push((begin..rich.text.len(), address.to_owned()));
                source = after;
            } else {
                rich.text.push_str(&rest[..1]);
                source = &rest[1..];
            }
        }
        rich.text.push_str(source);
        rich
    }

    fn draw(self, id: ElementId, color: Hsla, window: &Window) -> InteractiveText {
        let colors = theme(window);
        let strong = HighlightStyle {
            color: Some(colors.text_base),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let code = HighlightStyle {
            color: Some(colors.text_base),
            background_color: Some(colors.layer_2),
            ..Default::default()
        };
        let linked = HighlightStyle {
            color: Some(colors.text_base),
            font_weight: Some(MEDIUM),
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(colors.text_faint),
                wavy: false,
            }),
            ..Default::default()
        };
        let base = TextStyle {
            color,
            font_family: SANS.into(),
            font_size: px(14.).into(),
            line_height: px(20.).into(),
            font_style: FontStyle::Normal,
            ..window.text_style()
        };
        let mut marks: Vec<_> = self.strong.into_iter().map(|it| (it, strong)).collect();
        marks.extend(self.code.into_iter().map(|it| (it, code)));
        let (ranges, addresses): (Vec<_>, Vec<_>) = self.links.into_iter().unzip();
        marks.extend(ranges.iter().cloned().map(|it| (it, linked)));
        marks.sort_by_key(|(range, _)| range.start);
        InteractiveText::new(
            id,
            StyledText::new(self.text).with_default_highlights(&base, marks),
        )
        .on_click(ranges, move |at, _, cx| cx.open_url(&addresses[at]))
    }
}

/// One paragraph of a text of the current app.
pub fn rich_line(id: &str, source: &str, color: Hsla, window: &Window) -> InteractiveText {
    let id = ElementId::from(SharedString::from(id.to_owned()));
    Rich::read(source).draw(id, color, window)
}

/// A short text of the current app, that can be a list.
pub fn rich(id: &str, source: &str, window: &Window) -> Div {
    let colors = theme(window);
    let lines = source.lines().filter(|line| !line.trim().is_empty());
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(colors.text_muted)
        .children(lines.enumerate().map(|(at, line)| {
            let id = ElementId::from(SharedString::from(format!("{id}-{at}")));
            match line.strip_prefix("- ") {
                Some(item) => div().flex().gap_2().pl_2().child("•").child(
                    div().min_w_0().flex_1().child(Rich::read(item).draw(
                        id,
                        colors.text_muted,
                        window,
                    )),
                ),
                None => div().child(Rich::read(line).draw(id, colors.text_muted, window)),
            }
        }))
}

/// Who the provider is, above what can be done with it.
pub fn detail_header(provider: &Provider, window: &Window) -> Div {
    let about = provider.about.map(|about| {
        let about = fill(
            about(),
            "ISSUES_URL",
            "https://github.com/Arturgrr/librelog/issues",
        );
        fill(
            about,
            "workersAiBaseUrl",
            "`https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/v1`",
        )
    });
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(tile(Some(provider.art), true, window))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("provider-name")
                                .a11y_heading(provider.name, 3)
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .font_weight(MEDIUM)
                                .child(provider.name),
                        )
                        .children(provider.badge.map(|badge| tag(badge(), false, window))),
                )
                .children(about.map(|about| rich("provider-about", &about, window))),
        )
}

pub fn matches(query: &str, texts: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    texts
        .iter()
        .any(|text| text.to_lowercase().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks_of_a_text_are_read() {
        let rich = Rich::read("Use **a** in [b](https://c.d) or `e` * f");
        assert_eq!(rich.text, "Use a in b or e * f");
        assert_eq!(rich.strong.first(), Some(&(4..5)));
        assert_eq!(rich.links, [(9..10, "https://c.d".to_owned())]);
        assert_eq!(rich.code.first(), Some(&(14..15)));
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size(77_691_713), "~74 MB");
        assert_eq!(size(1_700_000_000), "~1.6 GB");
        assert_eq!(size(5 << 30), "~5 GB");
    }
}
