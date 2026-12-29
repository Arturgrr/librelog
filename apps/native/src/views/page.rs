use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Stateful, Window, div,
    prelude::*, px,
};

use crate::ui::a11y::Accessible;

/// A screen that scrolls, with its content in the middle.
#[derive(IntoElement)]
pub struct Page {
    id: &'static str,
    wide: bool,
    children: Vec<AnyElement>,
}

impl Page {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            wide: false,
            children: Vec::new(),
        }
    }

    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }
}

impl ParentElement for Page {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Page {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .id(self.id)
            .size_full()
            .overflow_y_scroll()
            .flex()
            .items_start()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .min_h_full()
                    .max_w(px(if self.wide { 1024. } else { 768. }))
                    .h_auto()
                    .px_8()
                    .py_10()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .children(self.children),
            )
    }
}

pub fn page_title(title: SharedString) -> Stateful<gpui::Div> {
    div()
        .id("page-title")
        .a11y_heading(title.clone(), 1)
        .min_w_0()
        .truncate()
        .text_size(px(20.))
        .line_height(px(28.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(title)
}
