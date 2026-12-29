//! The pictures and files inside a note.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    AnyElement, App, Bounds, ClipboardEntry, ClipboardItem, Context, DispatchPhase, ExternalPaths,
    ImageFormat, ImageSource, ImgResourceLoader, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, PlatformInput, RenderImage, Resource, SharedString, Task, Window, canvas, div,
    prelude::*, px,
};
use serde_json::{Map, Value, json};

use super::{
    document::{MAX_IMAGE_WIDTH, MIN_IMAGE_WIDTH, NodeRef, parse_image_title_metadata},
    model::Selection,
    pane::{EditorEvent, EditorPane},
    surface::{Row, RowPlace},
};
use crate::{
    i18n::tr,
    store::{AddedFile, NewFile, NoteFiles},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon, icon_button},
        pictures::read_bytes,
        theme::{MEDIUM, radius, theme},
    },
    web_pictures::{self, WebPictures},
};

/// The longest side of a picture of the web, in pixels.
const LARGEST_OF_THE_WEB: u32 = 2400;
const DEFAULT_WIDTH: f64 = 80.;
const MIN_WIDTH: Pixels = px(120.);

/// What the current app shows as a picture; other files get a card.
fn is_picture(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

#[derive(Clone, Copy)]
pub(super) struct Resizing {
    position: usize,
    id: u64,
    from_left: bool,
    origin: Pixels,
    initial: Pixels,
    width: Pixels,
}

/// The pictures on screen.
#[derive(Default)]
pub(super) struct Pictures {
    /// Its position and its node.
    pub selected: Option<(usize, u64)>,
    pub resizing: Option<Resizing>,
    hovered: Option<u64>,
    /// How wide each one is, and the most it can be.
    widths: HashMap<u64, (Pixels, Pixels)>,
    drawn: HashMap<PathBuf, Arc<RenderImage>>,
    pub asks_the_web: bool,
    /// The ones of the web, by their address.
    web: HashMap<String, WebPicture>,
}

enum WebPicture {
    Asked(#[allow(dead_code, reason = "it stops when it is dropped")] Task<()>),
    Shown(Arc<RenderImage>),
    Missing,
}

/// Where a picture comes from.
enum Source {
    File(PathBuf),
    /// None while it is asked for.
    Web(Option<Arc<RenderImage>>),
}

impl Pictures {
    /// Says whether a picture is being resized.
    pub fn resize(&mut self, x: Pixels) -> bool {
        let Some(resizing) = &mut self.resizing else {
            return false;
        };
        let most = self
            .widths
            .get(&resizing.id)
            .map_or(resizing.initial, |(_, most)| *most);
        let moved = (x - resizing.origin) * if resizing.from_left { -1. } else { 1. };
        resizing.width = (resizing.initial + moved).clamp(MIN_WIDTH.min(most), most);
        true
    }

    /// The decoded pictures stay in memory until told otherwise.
    pub fn forget(&mut self, window: &mut Window, cx: &mut App) {
        for (path, picture) in self.drawn.drain() {
            ImageSource::from(path).remove_asset(cx);
            let _ = window.drop_image(picture);
        }
        for (_, picture) in self.web.drain() {
            if let WebPicture::Shown(picture) = picture {
                let _ = window.drop_image(picture);
            }
        }
    }

    fn draw(&mut self, path: &Path, window: &mut Window, cx: &mut App) -> Option<f32> {
        let resource = Resource::Path(path.into());
        let picture = window.use_asset::<ImgResourceLoader>(&resource, cx)?.ok()?;
        let size = picture.size(0);
        self.drawn.insert(path.to_owned(), picture);
        ratio(size)
    }
}

fn ratio(size: gpui::Size<gpui::DevicePixels>) -> Option<f32> {
    (size.height.0 > 0).then(|| size.width.0 as f32 / size.height.0 as f32)
}

/// Files copied from a folder, or a picture copied from somewhere. Text that
/// comes with a picture of itself is pasted as text.
pub(super) fn copied_files(item: &ClipboardItem) -> Option<Vec<NewFile>> {
    let mut files = Vec::new();
    let mut picture = None;
    for entry in item.entries() {
        match entry {
            ClipboardEntry::ExternalPaths(paths) => {
                files.extend(paths.paths().iter().cloned().map(NewFile::Stored));
            }
            ClipboardEntry::Image(image) => {
                let ending = match image.format {
                    ImageFormat::Png => "png",
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Svg => "svg",
                    ImageFormat::Bmp => "bmp",
                    ImageFormat::Tiff => "tiff",
                    ImageFormat::Ico => "ico",
                    ImageFormat::Pnm => "pnm",
                };
                picture = Some(NewFile::Picture(image.bytes.clone(), ending));
            }
            ClipboardEntry::String(_) => {}
        }
    }
    if files.is_empty() && item.text().is_none_or(|text| text.trim().is_empty()) {
        files.extend(picture);
    }
    (!files.is_empty()).then_some(files)
}

/// GPUI takes nothing as hovered from a key press until the mouse moves, and a
/// file dragged in from another app doesn't count as that: what follows typing
/// would be dropped nowhere.
pub(super) fn notice_dragged_files(window: &mut Window) {
    window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && window.last_input_was_keyboard() {
            let event = event.clone();
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::MouseMove(event), cx);
            });
        }
    });
}

fn text<'a>(node: &'a NodeRef, key: &str) -> Option<&'a str> {
    node.attr(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn file_size(bytes: f64) -> String {
    if bytes < 1024. {
        format!("{bytes} B")
    } else if bytes < 1024. * 1024. {
        format!("{:.1} KB", bytes / 1024.)
    } else {
        format!("{:.1} MB", bytes / (1024. * 1024.))
    }
}

fn file_icon(mime: &str) -> &'static str {
    match mime {
        _ if mime.starts_with("image/") => "Image01Icon",
        "application/pdf"
        | "text/plain"
        | "application/msword"
        | "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
            "FileTextIcon"
        }
        "text/csv"
        | "application/vnd.ms-excel"
        | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => {
            "FileSpreadsheetIcon"
        }
        _ => "File01Icon",
    }
}

impl EditorPane {
    pub fn set_files(&mut self, files: std::rc::Rc<NoteFiles>, cx: &mut Context<Self>) {
        if self.files != files {
            self.files = files;
            cx.notify();
        }
    }

    pub(super) fn add_files(&mut self, files: Vec<NewFile>, cx: &mut Context<Self>) {
        if !self.read_only && self.model.is_some() {
            cx.emit(EditorEvent::AddFiles(files));
        }
    }

    pub(super) fn drop_files(
        &mut self,
        dropped: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((position, wrap_end)) = self.hit_with_affinity(window.mouse_position())
            && let Some(model) = &mut self.model
        {
            model.select(Selection::caret(position));
            self.wrap_end = wrap_end;
        }
        self.focus.focus(window, cx);
        let files = dropped.paths().iter().cloned().map(NewFile::Stored);
        self.add_files(files.collect(), cx);
    }

    /// Puts files that the note has now at the caret.
    pub fn insert_files(&mut self, files: &[AddedFile], cx: &mut Context<Self>) {
        let Some(model) = &mut self.model else {
            return;
        };
        let before = model.revision;
        let mut result = Ok(());
        for file in files {
            let (kind, attrs) = if is_picture(&file.mime) {
                (
                    "image",
                    json!({ "attachmentId": file.id, "editorWidth": DEFAULT_WIDTH }),
                )
            } else {
                (
                    "fileAttachment",
                    json!({
                        "attachmentId": file.id,
                        "name": file.name,
                        "mimeType": file.mime,
                        "size": file.size,
                    }),
                )
            };
            let attrs: Map<String, Value> = attrs.as_object().cloned().unwrap_or_default();
            result = result.and_then(|()| model.insert_block_atom(kind, attrs));
        }
        self.edited(before, result, cx);
    }

    pub(super) fn remove_file(&mut self, position: usize, id: u64, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(model) = &mut self.model {
            let before = model.revision;
            let result = model.remove_block_atom(position, id);
            self.edited(before, result, cx);
        }
    }

    pub(super) fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(resizing) = self.pictures.resizing.take()
            && resizing.width != resizing.initial
            && let Some((_, most)) = self.pictures.widths.get(&resizing.id)
            && let Some(model) = &mut self.model
        {
            let percent = f64::from(resizing.width / *most) * 100.;
            let before = model.revision;
            let result = model.set_image_width(resizing.position, resizing.id, percent);
            self.changed(before, result, cx);
        }
        self.stop_drag();
    }

    /// A picture or the card of a file, for the rows that are one.
    pub(super) fn render_file(
        &mut self,
        row: &Row,
        block_start: usize,
        place: RowPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !matches!(row.kind.as_str(), "image" | "fileAttachment") {
            return None;
        }
        let node = &row.spans.first()?.node;
        let position = block_start + row.start;
        let path = text(node, "attachmentId")
            .and_then(|id| self.files.get(id))
            .cloned();
        let picture = match &path {
            _ if node.kind() != "image" => None,
            Some(path) => Some(Source::File(path.clone())),
            None => self.web_picture(node, cx),
        };
        let content = match picture {
            Some(source) => self.render_picture(node, position, source, window, cx),
            None => self.render_card(node, position, path, window, cx),
        };
        let inset = if place == RowPlace::Cell { 0. } else { 12. };
        Some(
            div()
                .w_full()
                .min_w_0()
                .pl(px(inset + row.style.indent() as f32))
                .pr(px(inset))
                .py_1()
                .child(content)
                .into_any_element(),
        )
    }

    /// None for one that isn't on the web, or doesn't come from it.
    fn web_picture(&mut self, node: &NodeRef, cx: &mut Context<Self>) -> Option<Source> {
        let src = text(node, "src").filter(|_| self.pictures.asks_the_web)?;
        match self.pictures.web.get(src) {
            Some(WebPicture::Asked(_)) => return Some(Source::Web(None)),
            Some(WebPicture::Shown(picture)) => return Some(Source::Web(Some(picture.clone()))),
            Some(WebPicture::Missing) => return None,
            None => {}
        }
        let address = web_pictures::address(src)?;
        let fetch = cx.try_global::<WebPictures>()?.0.clone();
        let fetched = fetch(address, cx);
        let src = src.to_owned();
        let kept = src.clone();
        let asked = cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move {
                let bytes = fetched.await?;
                read_bytes(&bytes, LARGEST_OF_THE_WEB)
            });
            let picture = match read.await {
                Ok(picture) => WebPicture::Shown(picture),
                Err(error) => {
                    tracing::debug!(%error, "a picture of the web can't be shown");
                    WebPicture::Missing
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.pictures.web.insert(kept, picture);
                cx.notify();
            });
        });
        self.pictures.web.insert(src, WebPicture::Asked(asked));
        Some(Source::Web(None))
    }

    fn render_picture(
        &mut self,
        node: &NodeRef,
        position: usize,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let id = node.id;
        let (shape, shown) = match source {
            Source::File(path) => {
                let shape = self.pictures.draw(&path, window, cx);
                (shape, Some(gpui::img(path)))
            }
            Source::Web(picture) => (
                picture.as_ref().and_then(|picture| ratio(picture.size(0))),
                picture.map(gpui::img),
            ),
        };
        let title = parse_image_title_metadata(text(node, "title"));
        let percent = node
            .attr("editorWidth")
            .and_then(Value::as_f64)
            .or(title.0)
            .unwrap_or(DEFAULT_WIDTH)
            .clamp(MIN_IMAGE_WIDTH, MAX_IMAGE_WIDTH);
        let draft = self
            .pictures
            .resizing
            .filter(|resizing| resizing.id == id)
            .map(|resizing| resizing.width);
        let within = self.model.as_ref().is_some_and(|model| {
            !model.selection.is_empty() && model.selection.range().contains(&position)
        });
        let selected = within
            || self
                .pictures
                .selected
                .is_some_and(|(_, selected)| selected == id);
        let hovered = self.pictures.hovered == Some(id);
        let label: SharedString = text(node, "alt")
            .map(str::to_owned)
            .or(title.1)
            .map_or_else(|| tr("Image"), Into::into);
        let measure = |measured: fn(&mut (Pixels, Pixels), Bounds<Pixels>)| {
            let entity = cx.entity();
            canvas(
                move |bounds, _, cx| {
                    entity.update(cx, |this, _| {
                        measured(this.pictures.widths.entry(id).or_default(), bounds);
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let drawn_width = measure(|widths, bounds| widths.0 = bounds.size.width);
        let most_width = measure(|widths, bounds| widths.1 = bounds.size.width);
        let handles = (!self.read_only && (hovered || selected || draft.is_some())).then(|| {
            [true, false].map(|from_left| {
                div()
                    .id(("image-resize", id * 2 + u64::from(from_left)))
                    .debug_selector(move || {
                        format!("image-resize-{}", if from_left { "left" } else { "right" })
                    })
                    .a11y_button(if from_left {
                        tr("Resize image from left")
                    } else {
                        tr("Resize image from right")
                    })
                    .absolute()
                    .top(gpui::relative(0.5))
                    .mt(px(-28.))
                    .h(px(56.))
                    .w_4()
                    .map(|view| {
                        if from_left {
                            view.left_1()
                        } else {
                            view.right_1()
                        }
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::FULL)
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.card.opacity(0.95))
                    .shadow_sm()
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .child(
                        div()
                            .h_8()
                            .w_1()
                            .rounded(radius::FULL)
                            .bg(colors.muted_foreground),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            let Some((width, _)) = this.pictures.widths.get(&id) else {
                                return;
                            };
                            this.pictures.resizing = Some(Resizing {
                                position,
                                id,
                                from_left,
                                origin: event.position.x,
                                initial: *width,
                                width: *width,
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
            })
        });
        div()
            .relative()
            .w_full()
            .child(most_width)
            .child(
                div()
                    .id(("image", id))
                    .debug_selector(|| "note-image".into())
                    .role(gpui::Role::Image)
                    .aria_label(label)
                    .aria_selected(selected)
                    .relative()
                    .cursor_default()
                    .map(|view| match draft {
                        Some(width) => view.w(width),
                        None => view.w(gpui::relative(percent as f32 / 100.)),
                    })
                    .map(|view| match shape {
                        Some(ratio) => view.aspect_ratio(ratio),
                        None => view.h(px(160.)),
                    })
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.pictures.hovered = Some(id);
                        } else if this.pictures.hovered == Some(id) {
                            this.pictures.hovered = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.pictures.selected = Some((position, id));
                            this.focus.focus(window, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .when(shown.is_none(), |view| {
                        view.rounded(radius::MD).bg(colors.card)
                    })
                    .children(shown.map(|picture| {
                        picture
                            .size_full()
                            .rounded(radius::MD)
                            .bg(colors.card)
                            .object_fit(gpui::ObjectFit::Contain)
                    }))
                    .when(hovered || selected, |view| {
                        view.child(
                            div()
                                .absolute()
                                .inset(px(-3.))
                                .rounded(radius::LG)
                                .border_1()
                                .border_color(if selected {
                                    colors.foreground.opacity(0.55)
                                } else {
                                    colors.border
                                }),
                        )
                    })
                    .children(handles.into_iter().flatten())
                    .child(drawn_width),
            )
            .into_any_element()
    }

    fn render_card(
        &mut self,
        node: &NodeRef,
        position: usize,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let id = node.id;
        let mime =
            text(node, "mimeType").unwrap_or(if node.kind() == "image" { "image/" } else { "" });
        let name: SharedString = text(node, "name")
            .or_else(|| text(node, "alt"))
            .map_or_else(
                || {
                    if node.kind() == "image" {
                        tr("Image")
                    } else {
                        tr("File")
                    }
                },
                |name| name.to_owned().into(),
            );
        let size = node.attr("size").and_then(Value::as_f64).map(file_size);
        let group = SharedString::from(format!("file-{id}"));
        let thumbnail = path.clone().filter(|_| is_picture(mime));
        div()
            .id(("file", id))
            .debug_selector(|| "note-file".into())
            .group(group.clone())
            .a11y_group(gpui::Role::Group, name.clone())
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py(px(10.))
            .rounded(radius::LG)
            .bg(colors.card)
            .border(px(0.5))
            .border_color(colors.border)
            .cursor_default()
            .hover(|view| view.bg(colors.layer_2))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(match thumbnail {
                Some(path) => {
                    self.pictures.draw(&path, window, cx);
                    gpui::img(path)
                        .size_10()
                        .flex_none()
                        .rounded(radius::SM)
                        .object_fit(gpui::ObjectFit::Cover)
                        .into_any_element()
                }
                None => div()
                    .size_10()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::MD)
                    .bg(colors.layer_2)
                    .child(icon(file_icon(mime), px(20.), colors.icon_muted))
                    .into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(colors.text_muted)
                    .child(
                        div()
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .truncate()
                            .child(name),
                    )
                    .children(size.map(|size| div().text_size(TEXT_XS).child(size))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_1()
                    .opacity(0.)
                    .group_hover(group, |view| view.opacity(1.))
                    .children(path.map(|path| {
                        icon_button("file-open", tr("Open file"), "ExternalLinkIcon", window)
                            .on_click(move |_, _, cx| cx.open_with_system(&path))
                    }))
                    .when(!self.read_only, |view| {
                        view.child(
                            icon_button(
                                "file-remove",
                                tr("Remove attachment"),
                                "Cancel01Icon",
                                window,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.remove_file(position, id, cx);
                                },
                            )),
                        )
                    }),
            )
            .into_any_element()
    }
}
