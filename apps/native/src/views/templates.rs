use std::{path::PathBuf, rc::Rc};

use gpui::{
    AnyElement, App, Context, Entity, MouseButton, MouseDownEvent, PathPromptOptions, Render,
    SharedString, Subscription, Task, Window, div, prelude::*, px, uniform_list,
};

use super::{
    dialog::Dialog,
    format_page::FormatPage,
    list_column::{list_column, list_header},
    menu::MenuItem,
    note_types::NoteTypesPage,
    overlays::{Anchor, Overlays, succeeded},
    template_page::{TemplatePage, TemplatePageEvent},
};
use crate::{
    i18n::{fill, tr},
    library::{Library, Live},
    store::{self, ImportError, Store, Template, TemplateText, Templates},
    ui::{
        a11y::Accessible,
        components::{NavRow, TEXT, TEXT_XS, field, icon, icon_button, nav_row, title_or_untitled},
        input::TextInput,
        template_icon::template_icon,
        theme::{MEDIUM, radius, theme},
    },
};

const TABLES: &[&str] = &[
    "templates",
    "item_folders",
    "app_settings",
    "synced_preferences",
];

#[derive(Clone, Debug, Default, PartialEq)]
enum Shown {
    /// The format of the summaries without a template.
    #[default]
    Auto,
    Template(String),
    NoteTypes,
}

enum Page {
    Auto(Entity<FormatPage>),
    NoteTypes(Entity<NoteTypesPage>),
    Template {
        page: Entity<TemplatePage>,
        _events: Subscription,
    },
}

/// The templates of the summaries, and the page of the chosen one.
pub struct TemplatesView {
    templates: Entity<Live<Templates>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    query: Entity<TextInput>,
    backwards: bool,
    selected: Shown,
    page: Option<Page>,
    sort_anchor: Anchor,
    _subscriptions: [Subscription; 2],
}

impl TemplatesView {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let templates = Live::new(
            TABLES,
            |db| Box::pin(async move { store::load_templates(&db).await }),
            cx,
        );
        let query = cx.new(|cx| {
            TextInput::new(tr("Search templates..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search templates..."))
        });
        let subscriptions = [
            cx.observe(&templates, |_, _, cx| cx.notify()),
            cx.observe(&query, |_, _, cx| cx.notify()),
        ];
        Self {
            templates,
            library,
            overlays,
            query,
            backwards: false,
            selected: Shown::default(),
            page: None,
            sort_anchor: Anchor::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn save(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        match self.page.as_ref()? {
            Page::Template { page, .. } => page.update(cx, |page, cx| page.save(cx)),
            Page::Auto(_) | Page::NoteTypes(_) => None,
        }
    }

    fn select(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.selected = shown;
        cx.notify();
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The template just made is not in the list yet.
        let known = match &self.selected {
            Shown::Auto | Shown::NoteTypes => true,
            Shown::Template(id) => self
                .templates
                .read(cx)
                .value()
                .list
                .iter()
                .any(|template| &template.id == id),
        };
        if !known || !self.templates.read(cx).loaded() {
            return None;
        }
        match (&self.selected, &self.page) {
            (Shown::Auto, Some(Page::Auto(page))) => return Some(page.clone().into_any_element()),
            (Shown::NoteTypes, Some(Page::NoteTypes(page))) => {
                return Some(page.clone().into_any_element());
            }
            (Shown::Template(id), Some(Page::Template { page, .. }))
                if page.read(cx).id() == id =>
            {
                return Some(page.clone().into_any_element());
            }
            _ => {}
        }
        if let Some(save) = self.save(cx) {
            save.detach();
        }
        let (templates, overlays) = (self.templates.clone(), self.overlays.clone());
        let (page, view) = match self.selected.clone() {
            Shown::Auto => {
                let page = cx.new(|cx| FormatPage::new(templates, overlays, window, cx));
                (Page::Auto(page.clone()), page.into_any_element())
            }
            Shown::NoteTypes => {
                let page = cx.new(|cx| NoteTypesPage::new(overlays, cx));
                (Page::NoteTypes(page.clone()), page.into_any_element())
            }
            Shown::Template(id) => {
                let library = self.library.clone();
                let page =
                    cx.new(|cx| TemplatePage::new(id, templates, library, overlays, window, cx));
                let events = cx.subscribe_in(&page, window, |this, page, event, window, cx| {
                    let id = page.read(cx).id().to_owned();
                    match event {
                        TemplatePageEvent::Duplicate(text) => this.create(copy_of(text), cx),
                        TemplatePageEvent::Delete => this.ask_delete(&id, window, cx),
                    }
                });
                (
                    Page::Template {
                        page: page.clone(),
                        _events: events,
                    },
                    page.into_any_element(),
                )
            }
        };
        self.page = Some(page);
        Some(view)
    }

    fn create(&mut self, text: TemplateText, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::create_template(&db, &text).await });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Ok(id)) => this.select(Shown::Template(id), cx),
                failed => {
                    tracing::error!(?failed, "could not create a template");
                    this.say_failed(tr("Could not save the template."), cx);
                }
            });
        })
        .detach();
    }

    fn say_failed(&self, text: SharedString, cx: &mut Context<Self>) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say_failed(text, cx));
    }

    fn choose_file(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let file = match chosen.await {
                Ok(Ok(files)) => files.and_then(|files| files.into_iter().next()),
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask for a template");
                    None
                }
                Err(_) => None,
            };
            if let Some(file) = file {
                let _ = this.update(cx, |this, cx| this.import(file, cx));
            }
        })
        .detach();
    }

    fn import(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::import_template(&db, &file).await });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| {
                let failed = match made {
                    Ok(Ok(id)) => return this.select(Shown::Template(id), cx),
                    Ok(Err(ImportError::TooLarge)) => {
                        tr("That file is too large to be a template.")
                    }
                    Ok(Err(ImportError::Newer)) => tr(
                        "That template was exported by a newer version of Librelog. Update the app to import it.",
                    ),
                    Ok(Err(ImportError::NotTemplate)) => {
                        tr("That file isn't a Librelog summary template.")
                    }
                    other => {
                        tracing::error!(?other, "could not import a template");
                        tr("The template could not be imported.")
                    }
                };
                this.say_failed(failed, cx);
            });
        })
        .detach();
    }

    fn ask_delete(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let templates = self.templates.read(cx).value();
        let Some(template) = templates.list.iter().find(|template| template.id == id) else {
            return;
        };
        let (view, id) = (cx.weak_entity(), id.to_owned());
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            let (view, id) = (view.clone(), id.clone());
            let gone = id.clone();
            let work = cx
                .global::<Store>()
                .spawn(|db| async move { store::delete_template(&db, &gone).await });
            cx.spawn(async move |cx| {
                if !succeeded(work).await {
                    return Err(tr("Could not delete the template."));
                }
                let _ = view.update(cx, |view, cx| {
                    if view.selected == Shown::Template(id) {
                        view.page = None;
                        view.select(Shown::Auto, cx);
                    }
                });
                Ok(())
            })
        };
        let title = fill(
            tr("Delete “{0}”?"),
            "0",
            &title_or_untitled(&template.text.title),
        );
        let left = tr("The summaries made with it stay.");
        let dialog = cx.new(|cx| Dialog::new(title, left, tr("Delete"), Rc::new(run), cx).danger());
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_dialog(dialog, window, cx);
        });
    }

    fn open_sort_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let items = [(tr("A to Z"), false), (tr("Z to A"), true)].map(|(label, backwards)| {
            let view = view.clone();
            MenuItem::choice(label, self.backwards == backwards, move |_, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.backwards = backwards;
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
        template: &Template,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (view, copied, gone) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let (favorite, copy, id) = (
            template.id.clone(),
            copy_of(&template.text),
            template.id.clone(),
        );
        let label = if template.pin.is_some() {
            tr("Unfavorite")
        } else {
            tr("Favorite")
        };
        let items = vec![
            MenuItem::new("HeartIcon", label, move |_, cx| {
                let id = favorite.clone();
                let work = cx
                    .global::<Store>()
                    .spawn(|db| async move { store::toggle_favorite(&db, &id).await });
                let _ = view.update(cx, |view, cx| {
                    view.overlays.update(cx, |overlays, cx| {
                        overlays.watch(work, tr("Could not save the template."), cx);
                    });
                });
            }),
            MenuItem::new("CopyIcon", tr("Duplicate"), move |_, cx| {
                let _ = copied.update(cx, |view, cx| view.create(copy.clone(), cx));
            }),
            MenuItem::new("TrashIcon", tr("Delete"), move |window, cx| {
                let _ = gone.update(cx, |view, cx| view.ask_delete(&id, window, cx));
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
        templates: &Templates,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let (shown, label, detail, picture, favorite) = match line {
            None => (
                Shown::Auto,
                tr("Auto"),
                (!templates.format.is_empty()).then(|| tr("Customized")),
                icon("SparkleIcon", px(16.), colors.icon_muted).into_any_element(),
                false,
            ),
            Some(template) => (
                Shown::Template(template.id.clone()),
                title_or_untitled(&template.text.title),
                None,
                template_icon(&template.text.icon, px(16.), window),
                template.pin.is_some(),
            ),
        };
        let active = self.selected == shown;
        let id = match &shown {
            Shown::Auto => SharedString::from("template-auto"),
            Shown::Template(id) => format!("template-{id}").into(),
            Shown::NoteTypes => "template-types".into(),
        };
        let row = div()
            .id(id.clone())
            .debug_selector(|| id.to_string())
            .a11y_option(label.clone(), active)
            .h_8()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::MD)
            .text_size(TEXT)
            .cursor_pointer()
            .map(|view| {
                if active {
                    view.bg(colors.layer_2)
                } else {
                    view.hover(|view| view.bg(colors.overlay_hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select(shown.clone(), cx)))
            .child(picture)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(MEDIUM)
                    .child(label),
            )
            .children(detail.map(|detail| {
                div()
                    .flex_shrink_0()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(detail)
            }))
            .when(favorite, |view| {
                view.child(icon("HeartIcon", px(12.), colors.icon_muted))
            })
            .when_some(line.as_ref(), |view, template| {
                let template = template.clone();
                view.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.line_menu(&template, event, window, cx);
                    }),
                )
            });
        div().h(px(34.)).w_full().child(row).into_any_element()
    }

    fn render_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let templates = self.templates.read(cx).value();
        let query = self.query.read(cx).buffer.text.trim().to_lowercase();
        let lines = Rc::new(lines(&templates.list, &query, self.backwards));
        let header = list_header(tr("Note templates"))
            .child(
                icon_button(
                    "templates-sort",
                    tr("Sort options"),
                    "ArrowUpDownIcon",
                    window,
                )
                .relative()
                .child(self.sort_anchor.track())
                .on_click(cx.listener(|this, _, window, cx| this.open_sort_menu(window, cx))),
            )
            .child(
                icon_button(
                    "templates-import",
                    tr("Import template…"),
                    "Upload01Icon",
                    window,
                )
                .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
            )
            .child(
                icon_button("templates-add", tr("New Template"), "PlusIcon", window)
                    .debug_selector(|| "templates-add".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.create(TemplateText::default(), cx);
                    })),
            );
        let nothing = lines.is_empty();
        let list = uniform_list(
            "templates",
            lines.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|index| this.render_line(&lines[index], &templates, window, cx))
                    .collect()
            }),
        );
        list_column(cx)
            .child(header)
            .child(field(self.query.clone(), Some("Search01Icon"), window).flex_shrink_0())
            .child(if nothing {
                div()
                    .px_2()
                    .py_4()
                    .text_size(TEXT)
                    .text_color(colors.text_muted)
                    .child(tr("No templates found"))
                    .into_any_element()
            } else {
                list.mt_2().flex_1().min_h_0().into_any_element()
            })
            .child(
                div()
                    .mt_auto()
                    .flex_shrink_0()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.border_muted)
                    .child(nav_row(
                        NavRow {
                            id: "note-types-row".into(),
                            label: tr("Note types"),
                            icon: "LeftToRightListBulletIcon",
                            indent: 0,
                            active: self.selected == Shown::NoteTypes,
                            rail: false,
                        },
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.select(Shown::NoteTypes, cx)),
                    )),
            )
    }
}

impl Render for TemplatesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let page = self.page(window, cx);
        div()
            .size_full()
            .flex()
            .child(self.render_list(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(colors.bg_base)
                    .border_l_1()
                    .border_color(colors.border_muted)
                    .children(page),
            )
    }
}

/// A template, or the automatic format.
type Line = Option<Template>;

/// The automatic format, the favorites in their order, and the others by name.
fn lines(templates: &[Template], query: &str, backwards: bool) -> Vec<Line> {
    let found = |text: &str| text.to_lowercase().contains(query);
    let mut list: Vec<_> = templates
        .iter()
        .filter(|template| {
            let text = &template.text;
            [&text.title, &text.description]
                .into_iter()
                .chain(&text.category)
                .chain(&text.targets)
                .any(|text| found(text))
        })
        .collect();
    list.sort_by_cached_key(|template| title_or_untitled(&template.text.title).to_lowercase());
    if backwards {
        list.reverse();
    }
    list.sort_by_key(|template| (template.pin.is_none(), template.pin));
    let auto = found("auto") || found(&tr("Auto"));
    auto.then_some(None)
        .into_iter()
        .chain(list.into_iter().cloned().map(Some))
        .collect()
}

fn copy_of(text: &TemplateText) -> TemplateText {
    let title = match text.title.trim() {
        "" => "Untitled (Copy)".to_owned(),
        title if title.ends_with("(Copy)") => title.to_owned(),
        title => format!("{title} (Copy)"),
    };
    TemplateText {
        title,
        ..text.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_come_first_and_the_rest_by_name() {
        let template = |title: &str, pin| Template {
            id: title.into(),
            text: TemplateText {
                title: title.into(),
                targets: vec![format!("for {title}")],
                ..Default::default()
            },
            pin,
            ..Default::default()
        };
        let list = [
            template("b", None),
            template("C", Some(2)),
            template("A", None),
            template("d", Some(1)),
        ];
        let titles = |query, backwards| {
            lines(&list, query, backwards)
                .iter()
                .map(|line| {
                    line.as_ref()
                        .map_or("*", |template| &template.id)
                        .to_owned()
                })
                .collect::<String>()
        };
        assert_eq!(titles("", false), "*dCAb");
        assert_eq!(titles("", true), "*dCbA");
        assert_eq!(titles("for b", false), "b");
        assert_eq!(titles("aut", false), "*");
    }

    #[test]
    fn a_copy_says_so_once() {
        let copy = |title: &str| {
            copy_of(&TemplateText {
                title: title.into(),
                ..Default::default()
            })
            .title
        };
        assert_eq!(copy("Weekly"), "Weekly (Copy)");
        assert_eq!(copy("Weekly (Copy)"), "Weekly (Copy)");
        assert_eq!(copy(" "), "Untitled (Copy)");
    }
}
