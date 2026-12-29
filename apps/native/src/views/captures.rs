use std::{collections::HashMap, path::Path, rc::Rc};

use chrono::{DateTime, Local, TimeZone as _};
use gpui::{
    AnyElement, App, Context, Entity, ObjectFit, Render, SharedString, Subscription, Task, Window,
    div, img, list, prelude::*, px,
};

use super::{
    capture_page::CapturePage,
    list_column::{list_column, list_header},
    overlays::Overlays,
    page::Page,
};
use crate::{
    annotate::annotate,
    capture::{CaptureKind, CaptureNews, Item, captures, kind_name, kind_of},
    i18n::{day, tr},
    library::{Library, Live},
    store,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, empty_state, field, icon, mono, small_label},
        input::{InputEvent, TextInput},
        pictures::Pictures,
        theme::{MEDIUM, radius, theme},
    },
};

/// Twice the size of the pictures in the list, for the denser screens.
const THUMBNAIL: u32 = 96;
/// The largest a picture is drawn on its page, on the denser screens.
const LARGEST: u32 = 2048;
/// How much of a narration the list draws.
const SHOWN: usize = 160;

pub type Folders = HashMap<String, Vec<String>>;

pub fn item_id(item: &Item) -> &str {
    match item {
        Item::Capture(capture) => &capture.id,
        Item::Annotation(annotation) => &annotation.id,
    }
}

pub fn date_of(item: &Item) -> DateTime<Local> {
    let ms = match item {
        Item::Capture(capture) => capture.created_ms,
        Item::Annotation(annotation) => annotation.created_at_ms as i64,
    };
    Local.timestamp_millis_opt(ms).single().unwrap_or_default()
}

/// The name of its file, or what was said in it.
pub fn title_of(item: &Item) -> SharedString {
    match item {
        Item::Capture(capture) => {
            let name = Path::new(&capture.path).file_stem();
            name.map_or(capture.id.clone(), |name| {
                name.to_string_lossy().into_owned()
            })
            .into()
        }
        Item::Annotation(annotation) if annotation.narration.is_empty() => tr("Annotation"),
        Item::Annotation(annotation) => annotation.narration.clone().into(),
    }
}

pub fn type_of(item: &Item) -> SharedString {
    match item {
        Item::Capture(capture) if capture.kind == CaptureKind::Screenshot => tr("Picture"),
        Item::Capture(capture) => kind_name(kind_of(capture.kind)),
        Item::Annotation(_) => tr("Annotation"),
    }
}

fn icon_of(item: &Item) -> &'static str {
    match item {
        Item::Capture(capture) if capture.kind == CaptureKind::Screenshot => "Camera01Icon",
        Item::Capture(_) => "Video01Icon",
        Item::Annotation(_) => "HighlighterIcon",
    }
}

#[derive(Clone)]
enum Line {
    Group(SharedString),
    /// Its place among all of them.
    Item(usize),
}

/// The screenshots, the recordings and the annotations, and the chosen one.
pub struct CapturesView {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    query: Entity<TextInput>,
    folders: Entity<Live<Folders>>,
    items: Rc<Vec<Item>>,
    /// Why they could not be listed.
    failed: Option<SharedString>,
    loaded: bool,
    loading: Task<()>,
    opened: Option<String>,
    page: Option<Entity<CapturePage>>,
    thumbnails: Entity<Pictures>,
    pictures: Entity<Pictures>,
    lines: Rc<Vec<Line>>,
    list: gpui::ListState,
    _subscriptions: [Subscription; 7],
}

impl CapturesView {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folders = Live::new(
            &["item_folders"],
            |db| Box::pin(async move { store::capture_folders(&db).await }),
            cx,
        );
        let query = cx.new(|cx| {
            TextInput::new(tr("Search captures..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search captures..."))
        });
        let thumbnails = cx.new(|_| Pictures::new(THUMBNAIL));
        let pictures = cx.new(|_| Pictures::new(LARGEST));
        let subscriptions = [
            cx.observe(&folders, |this, _, cx| this.arrange(cx)),
            cx.observe(&captures(cx), |this, _, cx| this.arrange(cx)),
            cx.subscribe(&captures(cx), |this, _, event, cx| {
                if let CaptureNews::Changed { edited } = event {
                    if edited.is_some() {
                        for pictures in [&this.thumbnails, &this.pictures] {
                            pictures.update(cx, |pictures, cx| pictures.renew(cx));
                        }
                    }
                    this.load(cx);
                }
            }),
            cx.observe(&annotate(cx), |_, _, cx| cx.notify()),
            cx.observe(&thumbnails, |_, _, cx| cx.notify()),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.arrange(cx);
                    this.list.scroll_to(gpui::ListOffset::default());
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.load(cx);
                }
            }),
        ];
        let mut this = Self {
            library,
            overlays,
            query,
            folders,
            items: Rc::default(),
            failed: None,
            loaded: false,
            loading: Task::ready(()),
            opened: None,
            page: None,
            thumbnails,
            pictures,
            lines: Rc::default(),
            list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(300.)),
            _subscriptions: subscriptions,
        };
        this.load(cx);
        this
    }

    /// Reads the files again: they may be changed by others.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let listed = captures(cx).read(cx).list(cx);
        self.loading = cx.spawn(async move |this, cx| {
            let listed = listed.await;
            let _ = this.update(cx, |this, cx| {
                this.loaded = true;
                match listed {
                    Ok(items) => {
                        this.items = Rc::new(items);
                        this.failed = None;
                    }
                    Err(why) => this.failed = Some(why),
                }
                this.arrange(cx);
            });
        });
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let folders = self.folders.read(cx).value();
        let wanted = self.query.read(cx).buffer.text.trim().to_lowercase();
        let lines = lines(&self.items, &folders, &wanted, Local::now());
        let top = self.list.logical_scroll_top();
        self.list.reset(lines.len());
        self.list.scroll_to(top);
        self.lines = Rc::new(lines);
        let items = self.items.clone();
        self.thumbnails.update(cx, |pictures, cx| {
            let used = |path: &Path| {
                items.iter().any(
                    |item| matches!(item, Item::Capture(it) if Path::new(&it.thumbnail_path) == path),
                )
            };
            pictures.keep(used, cx);
        });
        self.follow(cx);
        cx.notify();
    }

    pub(super) fn open(&mut self, id: String, cx: &mut Context<Self>) {
        self.opened = Some(id);
        self.follow(cx);
        cx.notify();
    }

    /// Keeps the page on the chosen one, as it is now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let opened = self.opened.as_deref();
        let Some(item) = self
            .items
            .iter()
            .find(|item| Some(item_id(item)) == opened)
            .cloned()
        else {
            self.page = None;
            return;
        };
        if let Some(page) = &self.page
            && Some(page.read(cx).id()) == opened
        {
            page.update(cx, |page, cx| page.show(item, cx));
            return;
        }
        let page = CapturePage::new(
            item,
            self.folders.clone(),
            self.library.clone(),
            self.overlays.clone(),
            self.pictures.clone(),
            cx,
        );
        self.page = Some(page);
    }

    #[cfg(test)]
    pub(super) fn shown(&self) -> Vec<String> {
        let titles = self.lines.iter().filter_map(|line| match line {
            Line::Group(_) => None,
            Line::Item(at) => Some(title_of(&self.items[*at]).to_string()),
        });
        titles.collect()
    }

    fn render_line(&self, line: &Line, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let at = match line {
            Line::Group(group) => return small_label(group.clone(), window).into_any_element(),
            Line::Item(at) => *at,
        };
        let Some(item) = self.items.get(at) else {
            return div().into_any_element();
        };
        let opened = self.opened.as_deref() == Some(item_id(item));
        let title = title_of(item);
        let start: String = title.chars().take(SHOWN).collect();
        let media = match item {
            Item::Capture(capture) if !capture.thumbnail_path.is_empty() => {
                let path = Path::new(&capture.thumbnail_path);
                let shown = self
                    .thumbnails
                    .update(cx, |pictures, cx| pictures.get(path, cx));
                div()
                    .w_10()
                    .h_7()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .rounded(radius::SM)
                    .bg(colors.layer_2)
                    .when_some(shown.picture(), |view, picture| {
                        view.child(
                            img(picture)
                                .size_full()
                                .rounded(radius::SM)
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .into_any_element()
            }
            item => icon(icon_of(item), px(15.), colors.icon_muted).into_any_element(),
        };
        let all = self.folders.read(cx).value();
        let folder = all
            .get(item_id(item))
            .filter(|_| captures(cx).read(cx).has_folders())
            .and_then(|folders| {
                let more = match folders.len() - 1 {
                    0 => String::new(),
                    more => format!(" +{more}"),
                };
                Some(format!("{}{more}", folders.first()?.replace('/', " / ")))
            });
        let id = item_id(item).to_owned();
        div()
            .pb(px(2.))
            .child(
                div()
                    .id(SharedString::from(format!("capture-{at}")))
                    .debug_selector(|| format!("capture-{at}"))
                    .a11y_row(title, opened)
                    .w_full()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(radius::MD)
                    .cursor_pointer()
                    .map(|view| {
                        if opened {
                            view.bg(colors.layer_2)
                        } else {
                            view.hover(|view| view.bg(colors.overlay_hover))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
                    .child(media)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(TEXT)
                                    .line_height(px(20.))
                                    .font_weight(MEDIUM)
                                    .child(start.replace('\n', " ")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .text_size(TEXT_XS)
                                    .line_height(px(17.))
                                    .text_color(colors.text_muted)
                                    .child(div().flex_shrink_0().child(type_of(item)))
                                    .child(
                                        mono(date_of(item).format("%H:%M").to_string())
                                            .flex_shrink_0(),
                                    )
                                    .children(folder.map(|folder| {
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(icon("Folder01Icon", px(12.), colors.icon_muted))
                                            .child(div().min_w_0().truncate().child(folder))
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let lines = self.lines.clone();
        list_column(cx)
            .child(list_header(tr("Captures")))
            .child(
                field(self.query.clone(), Some("Search01Icon"), window)
                    .debug_selector(|| "captures-search".into())
                    .flex_shrink_0(),
            )
            .child(if lines.is_empty() {
                let nothing = if self.query.read(cx).buffer.text.trim().is_empty() {
                    tr(
                        "Nothing captured yet. Your screenshots, recordings and annotations appear here.",
                    )
                } else {
                    tr("No captures match your search.")
                };
                div()
                    .px_3()
                    .py_6()
                    .text_center()
                    .text_size(TEXT)
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .when(self.loaded, |view| view.child(nothing))
                    .into_any_element()
            } else {
                list(
                    self.list.clone(),
                    cx.processor(move |this, index: usize, window, cx| match lines.get(index) {
                        Some(line) => this.render_line(line, window, cx),
                        None => div().into_any_element(),
                    }),
                )
                .mt_2()
                .flex_1()
                .min_h_0()
                .into_any_element()
            })
    }
}

/// The ones that have the text, under the day each is from.
fn lines(items: &[Item], folders: &Folders, wanted: &str, now: DateTime<Local>) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut last = None;
    for (at, item) in items.iter().enumerate() {
        let has = |text: &str| text.to_lowercase().contains(wanted);
        let inside = folders.get(item_id(item)).into_iter().flatten();
        if !has(&title_of(item)) && !has(&type_of(item)) && !inside.into_iter().any(|it| has(it)) {
            continue;
        }
        let date = date_of(item).date_naive();
        let group = match (now.date_naive() - date).num_days() {
            0 => tr("Today"),
            1 => tr("Yesterday"),
            _ => day(date, false).into(),
        };
        if last.as_ref() != Some(&group) {
            lines.push(Line::Group(group.clone()));
            last = Some(group);
        }
        lines.push(Line::Item(at));
    }
    lines
}

impl Render for CapturesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let page = match &self.page {
            Some(page) => page.clone().into_any_element(),
            None => Page::new("no-capture")
                .child(empty_state(
                    "Camera01Icon",
                    tr("Choose a capture"),
                    Some(self.failed.clone().unwrap_or_else(|| {
                        tr("Your screenshots, recordings and annotations stay on this computer.")
                    })),
                    window,
                ))
                .into_any_element(),
        };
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
                    .child(page),
            )
    }
}

/// Says why something failed.
pub fn say_if_failed(
    done: Task<Result<(), SharedString>>,
    overlays: &Entity<Overlays>,
    cx: &mut App,
) {
    let overlays = overlays.downgrade();
    cx.spawn(async move |cx| {
        if let Err(why) = done.await {
            let _ = overlays.update(cx, |overlays, cx| overlays.say_failed(why, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{CaptureEntry, Listed};

    fn screenshot(id: &str, path: &str, date: DateTime<Local>) -> Item {
        Item::Capture(CaptureEntry {
            id: id.into(),
            kind: CaptureKind::Screenshot,
            path: path.into(),
            thumbnail_path: String::new(),
            created_ms: date.timestamp_millis(),
            width: 1,
            height: 1,
            scale: 1.,
            duration_ms: 0,
            bytes: 1,
            in_library: true,
        })
    }

    #[test]
    fn captures_are_grouped_by_day_and_found_by_name_type_and_folder() {
        let now = Local.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
        let ago = |days| now - chrono::Duration::days(days);
        let said = Item::Annotation(Listed {
            id: "c".into(),
            dir: String::new(),
            created_at_ms: ago(1).timestamp_millis() as f64,
            duration_ms: 1.,
            narration: "Move the button".into(),
            summary: String::new(),
            contact_sheet: String::new(),
            video: None,
            frames: Vec::new(),
        });
        let items = [
            screenshot("a", "/x/Budget 1.png", ago(0)),
            screenshot("b", "/x/Home.png", ago(0)),
            said,
            screenshot("d", "/x/Old.v2.png", ago(9)),
        ];
        let folders = Folders::from([("b".into(), vec!["Work/Clients".into()])]);
        let shown = |wanted| -> String {
            lines(&items, &folders, wanted, now)
                .into_iter()
                .map(|line| match line {
                    Line::Group(group) => format!("[{group}]"),
                    Line::Item(at) => format!("{};", title_of(&items[at])),
                })
                .collect()
        };
        assert_eq!(
            shown(""),
            "[Today]Budget 1;Home;[Yesterday]Move the button;[12/19/2026]Old.v2;"
        );
        assert_eq!(shown("clients"), "[Today]Home;");
        assert_eq!(shown("annot"), "[Yesterday]Move the button;");
        assert_eq!(shown("nothing"), "");
    }
}
