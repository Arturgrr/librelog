use gpui::{Context, Entity, Render, Subscription, Window, div, prelude::*, px};

use super::{
    examples::{ExamplesDialog, Learned},
    menu::MenuItem,
    overlays::{Anchor, Overlays},
    template_page::{default_button, page_header, set_default},
};
use crate::{
    i18n::tr,
    library::Live,
    store::{self, Store, Templates, default_format},
    ui::{
        a11y::Accessible,
        components::{TEXT, button, icon, icon_button, primary_button},
        input::TextInput,
        theme::{radius, theme},
    },
};

const MAX_FORMAT: usize = 16_000;

/// How the summaries without a template are written.
pub struct FormatPage {
    templates: Entity<Live<Templates>>,
    overlays: Entity<Overlays>,
    input: Entity<TextInput>,
    /// What the database has.
    stored: String,
    saving: bool,
    menu_anchor: Anchor,
    _subscriptions: [Subscription; 2],
}

impl FormatPage {
    pub fn new(
        templates: Entity<Live<Templates>>,
        overlays: Entity<Overlays>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextInput::new("", cx)
                .inline()
                .multiline()
                .rows(12, None)
                .text_size(TEXT)
                .label(tr("Auto summary format"))
        });
        let subscriptions = [
            cx.observe(&templates, |this, _, cx| {
                this.follow(cx);
                cx.notify();
            }),
            cx.observe(&input, |_, _, cx| cx.notify()),
        ];
        let mut page = Self {
            templates,
            overlays,
            input,
            stored: String::new(),
            saving: false,
            menu_anchor: Anchor::default(),
            _subscriptions: subscriptions,
        };
        page.follow(cx);
        page
    }

    fn written(&self, cx: &gpui::App) -> String {
        self.input.read(cx).buffer.text.clone()
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let templates = self.templates.read(cx).value();
        let format = match templates.format.as_str() {
            "" => default_format(),
            format => format,
        };
        if format != self.stored && self.written(cx) == self.stored {
            self.show(format.to_owned(), cx);
        }
    }

    fn show(&mut self, format: String, cx: &mut Context<Self>) {
        self.stored = format.clone();
        self.input
            .update(cx, |input, cx| input.set_text(format, cx));
    }

    fn save(&mut self, format: String, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let refused = if format.trim().is_empty() {
            Some(tr("Summary format cannot be empty."))
        } else if format.chars().count() > MAX_FORMAT {
            Some(tr("The summary format is too long."))
        } else {
            None
        };
        if let Some(refused) = refused {
            self.overlays
                .update(cx, |overlays, cx| overlays.say_failed(refused, cx));
            return;
        }
        self.saving = true;
        cx.notify();
        let text = format.clone();
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::save_format(&db, &text).await });
        cx.spawn(async move |this, cx| {
            let saved = work.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                let failed = match saved {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error.to_string()),
                    Err(error) => Some(error.to_string()),
                };
                match failed {
                    None => {
                        // Not what was typed while it was being stored.
                        if this.written(cx) == format {
                            this.show(format.trim().to_owned(), cx);
                        } else {
                            this.stored = format.trim().to_owned();
                        }
                    }
                    Some(error) => this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(error.into(), cx);
                    }),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_examples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(ExamplesDialog::new);
        // It is only written in the page, to read before it is saved.
        cx.subscribe(&dialog, |this, _, Learned(format), cx| {
            let format = format.clone();
            this.input
                .update(cx, |input, cx| input.set_text(format, cx));
            cx.notify();
        })
        .detach();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_dialog(dialog, window, cx);
        });
    }

    fn open_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let reset = MenuItem::new(
            "RotateCcwIcon",
            tr("Reset to default format"),
            move |_, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.show(default_format().to_owned(), cx);
                    page.save(default_format().to_owned(), cx);
                });
            },
        );
        let position = self.menu_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(vec![reset], position, window, cx);
        });
    }
}

impl Render for FormatPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let templates = self.templates.read(cx).value();
        let changed = self.written(cx).trim() != self.stored.trim();
        let is_default = templates.default.is_empty();
        let customized = !templates.format.is_empty();
        let header = page_header(tr("Auto"), window)
            .child(
                default_button(is_default, window)
                    // There is no other to fall back to.
                    .when(!is_default, |view| {
                        view.on_click(cx.listener(|this, _, _, cx| {
                            set_default("", &this.overlays, cx);
                        }))
                    }),
            )
            .when(customized, |view| {
                view.child(
                    icon_button(
                        "format-actions",
                        tr("Template actions"),
                        "MoreHorizontalIcon",
                        window,
                    )
                    .relative()
                    .child(self.menu_anchor.track())
                    .on_click(cx.listener(|this, _, window, cx| this.open_menu(window, cx))),
                )
            });
        let save = primary_button("format-save", tr("Save"), window)
            .debug_selector(|| "format-save".into())
            .map(|view| {
                if changed && !self.saving {
                    view.on_click(cx.listener(|this, _, _, cx| {
                        this.save(this.written(cx), cx);
                    }))
                } else {
                    view.opacity(0.5).cursor_default()
                }
            });
        let title = tr("Summary format");
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(TEXT)
            .line_height(px(20.))
            .child(header)
            .child(
                div()
                    .flex_shrink_0()
                    .px_6()
                    .pt_4()
                    .pb_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(icon("SparkleIcon", px(20.), colors.icon_muted))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .id("format-title")
                                    .a11y_heading(title.clone(), 1)
                                    .text_size(px(16.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(div().text_color(colors.text_muted).child(tr(
                                "Choose how Auto structures and styles your summaries.",
                            ))),
                    )
                    .child(
                        button(
                            "format-examples",
                            tr("Improve with examples"),
                            "SparkleIcon",
                            window,
                        )
                        .debug_selector(|| "format-examples".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_examples(window, cx);
                        })),
                    )
                    .child(save),
            )
            .child(
                div()
                    .id("format-text")
                    .flex_1()
                    .min_h_0()
                    .mx_6()
                    .mb_6()
                    .p_3()
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(colors.border_muted)
                    .overflow_y_scroll()
                    .child(self.input.clone()),
            )
    }
}
