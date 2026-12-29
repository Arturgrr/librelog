use std::{rc::Rc, sync::LazyLock};

use emojis::{Emoji, Group};
use gpui::{
    AnyElement, App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render,
    SharedString, Subscription, Window, div, prelude::*, px, uniform_list,
};

use crate::{
    i18n::{fill, tr},
    store::TemplateIcon,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, floating, icon, segment, segments},
        input::TextInput,
        template_icon::{TEMPLATE_ICONS, color_of},
        theme::{radius, theme},
    },
    view_state,
};

const COLORS: [&str; 5] = ["#aeaeae", "#959595", "#808080", "#6b6b6b", "#5c5c5c"];
const COLUMNS: usize = 9;
const CELL: gpui::Pixels = px(32.);
const FREQUENT: [&str; 22] = [
    "👌", "❤️", "✅", "👍", "🙏", "😂", "👀", "🙂", "😀", "😄", "🤔", "😅", "⚠️", "😕", "❌", "🙌",
    "🎉", "😉", "😊", "🤷", "👋", "❓",
];

/// The emojis of each heading of the list, which joins what Unicode has as
/// faces and people.
static GROUPS: LazyLock<Vec<(&str, Vec<&Emoji>)>> = LazyLock::new(|| {
    let titles: [(&str, &[Group]); 8] = [
        (
            "Smileys & People",
            &[Group::SmileysAndEmotion, Group::PeopleAndBody],
        ),
        ("Animals & Nature", &[Group::AnimalsAndNature]),
        ("Food & Drink", &[Group::FoodAndDrink]),
        ("Activity", &[Group::Activities]),
        ("Travel & Places", &[Group::TravelAndPlaces]),
        ("Objects", &[Group::Objects]),
        ("Symbols", &[Group::Symbols]),
        ("Flags", &[Group::Flags]),
    ];
    titles
        .into_iter()
        .map(|(title, groups)| {
            let list = groups.iter().flat_map(|group| group.emojis()).collect();
            (title, list)
        })
        .collect()
});

fn group_title(title: &str) -> SharedString {
    match title {
        "Smileys & People" => tr("Smileys & People"),
        "Animals & Nature" => tr("Animals & Nature"),
        "Food & Drink" => tr("Food & Drink"),
        "Activity" => tr("Activity"),
        "Travel & Places" => tr("Travel & Places"),
        "Objects" => tr("Objects"),
        "Symbols" => tr("Symbols"),
        _ => tr("Flags"),
    }
}

#[derive(Clone)]
enum Row {
    Title(SharedString),
    Emojis(Vec<&'static Emoji>),
    Icons(Vec<(&'static str, &'static str)>),
}

type Pick = Rc<dyn Fn(TemplateIcon, &mut App)>;

/// The icons and emojis a template can have.
pub struct IconPicker {
    chosen: TemplateIcon,
    emojis: bool,
    color: String,
    query: Entity<TextInput>,
    custom: Entity<TextInput>,
    pick: Pick,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for IconPicker {}

impl Focusable for IconPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl IconPicker {
    pub fn new(
        chosen: TemplateIcon,
        pick: impl Fn(TemplateIcon, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| TextInput::new("", cx).inline().text_size(TEXT));
        let color = match &chosen {
            TemplateIcon::Icon { color, .. } => color.as_str(),
            TemplateIcon::Emoji { .. } => COLORS[2],
        }
        .to_owned();
        let custom = cx.new(|cx| {
            TextInput::new("#808080", cx)
                .inline()
                .text_size(TEXT_XS)
                .label(tr("Choose custom color"))
        });
        let subscriptions = [
            cx.observe(&query, |_, _, cx| cx.notify()),
            cx.observe(&custom, |this, custom, cx| {
                let typed = custom.read(cx).buffer.text.trim().to_lowercase();
                if color_of(&typed).is_some() && typed != this.color {
                    this.use_color(typed, cx);
                }
            }),
        ];
        let mut picker = Self {
            emojis: matches!(chosen, TemplateIcon::Emoji { .. }),
            chosen,
            color,
            query,
            custom,
            pick: Rc::new(pick),
            _subscriptions: subscriptions,
        };
        picker.name_search(cx);
        picker
    }

    fn name_search(&mut self, cx: &mut Context<Self>) {
        let name = if self.emojis {
            tr("Search emoji...")
        } else {
            tr("Search icons...")
        };
        self.query.update(cx, |query, cx| {
            query.set_placeholder(name.clone());
            query.set_label(name);
            query.set_text(String::new(), cx);
        });
    }

    fn show(&mut self, emojis: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.emojis = emojis;
        self.name_search(cx);
        self.query.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Colors the icon there is, and the next ones.
    fn use_color(&mut self, color: String, cx: &mut Context<Self>) {
        self.color.clone_from(&color);
        if let TemplateIcon::Icon { value, .. } = &self.chosen {
            let value = value.clone();
            self.chosen = TemplateIcon::Icon { value, color };
            (self.pick)(self.chosen.clone(), cx);
        }
        cx.notify();
    }

    fn choose(&mut self, icon: TemplateIcon, cx: &mut Context<Self>) {
        if let TemplateIcon::Emoji { value } = &icon
            && let Some(code) = emojis::get(value).and_then(|emoji| emoji.shortcode())
        {
            view_state::picked_emoji(code, cx);
        }
        (self.pick)(icon, cx);
        cx.emit(DismissEvent);
    }

    fn cell(
        &self,
        name: &'static str,
        value: TemplateIcon,
        content: impl IntoElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        div()
            .id(name)
            .debug_selector(|| format!("icon-{name}"))
            .a11y_button(name)
            .size(CELL)
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::MD)
            .cursor_pointer()
            .when(self.chosen == value, |view| view.bg(colors.layer_2))
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(value.clone(), cx)))
            .child(content)
            .into_any_element()
    }

    fn render_row(&self, row: &Row, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let view = div().h(CELL).w_full().flex().items_center();
        match row {
            Row::Title(title) => view
                .px_1()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(title.clone()),
            Row::Emojis(list) => view.children(list.iter().map(|emoji| {
                let value = TemplateIcon::Emoji {
                    value: emoji.as_str().to_owned(),
                };
                let content = div().text_size(px(18.)).child(emoji.as_str());
                self.cell(emoji.name(), value, content, window, cx)
            })),
            Row::Icons(list) => view.children(list.iter().map(|(name, asset)| {
                let value = TemplateIcon::Icon {
                    value: (*name).to_owned(),
                    color: self.color.clone(),
                };
                let color = color_of(&self.color).unwrap_or(colors.icon_muted);
                self.cell(name, value, icon(asset, px(18.), color), window, cx)
            })),
        }
        .into_any_element()
    }

    fn render_colors(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let swatches = COLORS.map(|color| {
            let on = self.color == color;
            div()
                .id(color)
                .a11y_button(fill(tr("Use {color}"), "color", color))
                .size_5()
                .flex_shrink_0()
                .rounded_full()
                .border_2()
                .border_color(if on { colors.text_base } else { colors.popover })
                .bg(color_of(color).unwrap_or_default())
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.use_color(color.into(), cx)))
        });
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(swatches)
            .child(field(self.custom.clone(), None, window).w(px(84.)).h_6())
    }
}

impl Render for IconPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let query = self.query.read(cx).buffer.text.trim().to_lowercase();
        let rows = Rc::new(if self.emojis {
            emoji_rows(&query, &view_state::recent_emojis(cx))
        } else {
            icon_rows(&query)
        });
        let nothing = rows.is_empty().then(|| {
            let text = if self.emojis {
                tr("No emoji found")
            } else {
                tr("No icons found")
            };
            div()
                .p_2()
                .text_size(TEXT)
                .text_color(colors.text_muted)
                .child(text)
        });
        let count = rows.len();
        let list = uniform_list(
            if self.emojis { "emojis" } else { "icons" },
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|index| this.render_row(&rows[index], window, cx))
                    .collect()
            }),
        );
        let kinds = [
            ("icon-tab-icons", tr("Icons"), false),
            ("icon-tab-emojis", tr("Emojis"), true),
        ];
        floating(window)
            .w(CELL * COLUMNS as f32 + px(18.))
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                segments(tr("Choose template icon"), window).children(kinds.map(
                    |(id, label, emojis)| {
                        segment(id, label, self.emojis == emojis, window)
                            .debug_selector(|| id.into())
                            .flex_1()
                            .text_center()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show(emojis, window, cx);
                            }))
                    },
                )),
            )
            .when(!self.emojis, |view| {
                view.child(self.render_colors(window, cx))
            })
            .child(field(self.query.clone(), Some("Search01Icon"), window))
            .child(
                div()
                    .h(CELL * 8.)
                    .children(nothing)
                    .when(count > 0, |view| view.child(list.size_full())),
            )
    }
}

fn in_rows<T: Clone>(list: &[T], row: fn(Vec<T>) -> Row) -> impl Iterator<Item = Row> {
    list.chunks(COLUMNS).map(move |part| row(part.to_vec()))
}

fn icon_rows(query: &str) -> Vec<Row> {
    let found: Vec<_> = TEMPLATE_ICONS
        .iter()
        .copied()
        .filter(|(name, _)| name.replace('-', " ").contains(&query.replace('-', " ")))
        .collect();
    in_rows(&found, Row::Icons).collect()
}

/// Everything under its headings, or what a search finds.
fn emoji_rows(query: &str, recent: &[String]) -> Vec<Row> {
    if query.is_empty() {
        let mut frequent: Vec<_> = recent
            .iter()
            .filter_map(|code| emojis::get_by_shortcode(code))
            .collect();
        for emoji in FREQUENT.iter().filter_map(|emoji| emojis::get(emoji)) {
            if !frequent.contains(&emoji) {
                frequent.push(emoji);
            }
        }
        let mut rows = vec![Row::Title(tr("Frequently used"))];
        rows.extend(in_rows(&frequent, Row::Emojis));
        for (title, list) in GROUPS.iter() {
            rows.push(Row::Title(group_title(title)));
            rows.extend(in_rows(list, Row::Emojis));
        }
        return rows;
    }
    let found: Vec<_> = emojis::iter()
        .filter(|emoji| {
            emoji.name().to_lowercase().contains(query)
                || emoji
                    .shortcodes()
                    .any(|code| code.replace('_', " ").contains(&query.replace('_', " ")))
        })
        .collect();
    in_rows(&found, Row::Emojis).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_by_name() {
        let emojis = |query| {
            emoji_rows(query, &[])
                .into_iter()
                .flat_map(|row| match row {
                    Row::Emojis(list) => list,
                    Row::Title(_) | Row::Icons(_) => Vec::new(),
                })
                .map(Emoji::as_str)
                .collect::<Vec<_>>()
        };
        assert!(emojis("rocket").contains(&"🚀"));
        assert!(emojis("nothing like this").is_empty());
        assert_eq!(emojis("")[..FREQUENT.len()], FREQUENT);
        assert_eq!(icon_rows("rocket").len(), 1);
        assert!(icon_rows("nothing").is_empty());
    }
}
