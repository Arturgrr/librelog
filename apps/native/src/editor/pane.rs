use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use gpui::{
    AnyView, ClipboardItem, Context, DispatchPhase, ElementInputHandler, Entity, EventEmitter,
    ExternalPaths, FocusHandle, Focusable, ListAlignment, ListState, MouseButton, Pixels, Point,
    Render, SharedString, Subscription, Window, canvas, div, list, prelude::*, px,
};

use super::{
    changes::Changes,
    clipboard,
    document::{Document, EditResult, NodeRef, utf8},
    files::{self, Pictures},
    find::Found,
    mention::{Mention, MentionMenu, Suggestions, Tags},
    menu::{BlockCommand, SlashMenu, slash_query},
    model::{EditorModel, Selection},
    sequence::Measured,
    surface::{self, ProjectedBlock, RowPlace, VisibleLayout},
};
use crate::{
    i18n::tr,
    store::{NewFile, NoteFiles},
    ui::{
        a11y::{Accessible, is_window_input_blocked},
        caret::Caret,
        input::{InputEvent, TextInput, TitleToEditorAction, register_editor_bridge},
        theme::{SANS, radius, theme},
    },
    views::NoteDrag,
};

/// Blocks up to this size are laid out while drawing, bigger ones beside it.
const SYNC_PROJECTION_UNITS: usize = 8 * 1024;
const PROJECTION_CACHE: usize = 256;
const COLUMN: Pixels = px(704.);
const MAX_PASTE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum EditorEvent {
    Changed,
    OpenLink(String),
    /// Files to keep with the note, which come back in `insert_files`.
    AddFiles(Vec<NewFile>),
    OpenMention(Mention),
    /// Where a sentence of a summary comes from: what the person wrote, or a time
    /// in the recording.
    OpenSource {
        note: bool,
        ms: Option<i64>,
    },
    /// The person wrote a `#tag`.
    Tagged(String),
    OpenTag(String),
}

enum DragMode {
    Character,
    Word(Range<usize>),
    Block(Range<usize>),
}

pub(super) struct LinkEditor {
    input: Entity<TextInput>,
    _subscriptions: [Subscription; 2],
}

pub struct EditorPane {
    pub(super) model: Option<EditorModel>,
    pub(super) read_only: bool,
    /// Fills the page instead of a column in its middle.
    wide: bool,
    pub(super) focus: FocusHandle,
    pub(super) caret: Entity<Caret>,
    pub(super) layouts: HashMap<u64, VisibleLayout>,
    pub(super) slash: Option<SlashMenu>,
    pub(super) slash_dismissed: Option<usize>,
    pub(super) mention: Option<MentionMenu>,
    pub(super) mention_dismissed: Option<usize>,
    pub(super) suggestions: Option<Suggestions>,
    pub(super) tags: Tags,
    pub(super) found: Found,
    pub(super) changes: Changes,
    pub(super) link_input: Option<LinkEditor>,
    pub(super) viewport: Option<gpui::Bounds<Pixels>>,
    pub(super) wrap_end: bool,
    pub(super) preferred_x: Option<Pixels>,
    message: Option<String>,
    emitted_revision: u64,
    list: ListState,
    list_count: usize,
    /// Scrolls with the text, after it.
    footer: Option<(AnyView, Subscription)>,
    projection: HashMap<u64, Arc<ProjectedBlock>>,
    projecting: HashSet<u64>,
    pending_reveal: Option<usize>,
    dragging: bool,
    drag_mode: DragMode,
    drag_position: Option<Point<Pixels>>,
    drag_scroll: Option<gpui::Task<()>>,
    ime_caret: Option<(gpui::Bounds<Pixels>, f32)>,
    clipboard_generation: u64,
    pub(super) files: Rc<NoteFiles>,
    pub(super) pictures: Pictures,
}

impl EventEmitter<EditorEvent> for EditorPane {}

impl Focusable for EditorPane {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EditorPane {
    pub fn set_wide(&mut self, wide: bool) {
        if self.wide != wide {
            self.wide = wide;
            self.list.remeasure();
        }
    }

    /// Edits `body`. A text this editor can't read is shown as an error and never
    /// written back.
    pub fn new(body: Arc<str>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        cx.on_blur(&focus, window, |this, _, cx| {
            this.ime_caret = None;
            this.stop_drag();
            cx.notify();
        })
        .detach();
        cx.on_release_in(window, |this, window, cx| this.pictures.forget(window, cx))
            .detach();
        let mut pane = Self {
            model: None,
            read_only: false,
            wide: false,
            caret: Caret::new(&focus, window, cx),
            focus,
            layouts: HashMap::new(),
            slash: None,
            slash_dismissed: None,
            mention: None,
            mention_dismissed: None,
            suggestions: None,
            tags: Tags::default(),
            found: Found::default(),
            changes: Changes::default(),
            link_input: None,
            viewport: None,
            wrap_end: false,
            preferred_x: None,
            message: None,
            emitted_revision: 0,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            list_count: 0,
            footer: None,
            projection: HashMap::new(),
            projecting: HashSet::new(),
            pending_reveal: None,
            dragging: false,
            drag_mode: DragMode::Character,
            drag_position: None,
            drag_scroll: None,
            ime_caret: None,
            clipboard_generation: 0,
            files: Rc::default(),
            pictures: Pictures::default(),
        };
        pane.set_body(body, cx);
        pane
    }

    /// Asks the web for the pictures that are only links to it. A text that a
    /// model wrote shows them as cards: the address could tell what it read.
    pub fn with_web_pictures(mut self) -> Self {
        self.pictures.asks_the_web = true;
        self
    }

    /// Only shows its text.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Shows a text that changed somewhere else, with the caret where it was.
    pub fn set_body(&mut self, body: Arc<str>, cx: &mut Context<Self>) {
        match Document::parse(body) {
            Ok(document) => {
                let caret = self.model.as_ref().map(|model| model.selection.head);
                let mut model = EditorModel::new(document);
                if let Some(caret) = caret {
                    let end = caret >= model.document.units();
                    let caret = model.normalize_endpoint(caret.min(model.document.units()), end);
                    model.select(Selection::caret(caret));
                }
                self.message = None;
                self.emitted_revision = model.revision;
                self.list_count = model.document.root.children.render_blocks();
                self.model = Some(model);
                self.projection.clear();
                self.reset_list();
            }
            Err(error) => {
                self.model = None;
                self.list_count = 0;
                self.reset_list();
                self.message = Some(error);
            }
        }
        self.slash = None;
        self.mention = None;
        self.link_input = None;
        self.learn_tags();
        self.changes
            .follow(self.model.as_ref().map(|model| &model.document));
        cx.notify();
    }

    pub fn body(&self) -> Option<Arc<str>> {
        self.model.as_ref()?.document.serialize().ok()
    }

    pub fn composing(&self) -> bool {
        self.model.as_ref().is_some_and(EditorModel::composing)
    }

    pub(super) fn emit_change(&mut self, cx: &mut Context<Self>) {
        if let Some(model) = &self.model
            && !model.composing()
            && model.revision != self.emitted_revision
        {
            self.emitted_revision = model.revision;
            cx.emit(EditorEvent::Changed);
        }
    }

    pub(super) fn edited(&mut self, before: u64, result: EditResult<()>, cx: &mut Context<Self>) {
        if self.changed(before, result, cx) {
            self.reveal_caret();
        }
    }

    /// Takes in an edit without moving the page to the caret.
    pub(super) fn changed(
        &mut self,
        before: u64,
        result: EditResult<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        Caret::reset_entity(&self.caret, cx);
        self.message = result.err();
        cx.notify();
        let Some(model) = &mut self.model else {
            return false;
        };
        let changed = model.revision != before;
        if changed {
            model.ensure_image_trailing_paragraphs();
            self.changes.follow(Some(&model.document));
            let count = model.document.root.children.render_blocks();
            let block = surface::block_index(&model.document, model.selection.head);
            if count != self.list_count {
                self.list_count = count;
                self.reset_list();
            } else if let Some(index) = block {
                self.list.splice(index..index + 1, 1);
            }
            self.notice_tags(true, cx);
            self.emit_change(cx);
        }
        changed
    }

    /// Sections show more or less than before.
    pub(super) fn sections_changed(&mut self) {
        if let Some(model) = &self.model {
            self.list_count = model.document.root.children.render_blocks();
            self.reset_list();
        }
    }

    fn reset_list(&mut self) {
        let top = self.list.logical_scroll_top();
        self.layouts.clear();
        self.list
            .reset(self.list_count + usize::from(self.footer.is_some()));
        self.list.scroll_to(top);
    }

    pub fn set_footer<V: Render>(&mut self, footer: Entity<V>, cx: &mut Context<Self>) {
        let changes = cx.observe(&footer, |this, _, cx| {
            this.list
                .remeasure_items(this.list_count..this.list_count + 1);
            cx.notify();
        });
        self.footer = Some((footer.into(), changes));
        self.reset_list();
        cx.notify();
    }

    fn apply_command(model: &mut EditorModel, command: BlockCommand) -> EditResult<()> {
        match command {
            BlockCommand::Paragraph => model.set_block("paragraph", None),
            BlockCommand::Heading(level) => model.set_block("heading", Some(level)),
            BlockCommand::BulletList => model.wrap_block("bulletList"),
            BlockCommand::OrderedList => model.wrap_block("orderedList"),
            BlockCommand::TaskList => model.wrap_block("taskList"),
            BlockCommand::Table => model.insert_table(),
            BlockCommand::Quote => model.wrap_block("blockquote"),
            BlockCommand::Code => model.set_block("codeBlock", None),
            BlockCommand::Callout => model.wrap_block("callout"),
            BlockCommand::Toggle => model.insert_toggle(),
            BlockCommand::TableOfContents => model.insert_table_of_contents(),
            BlockCommand::Formula => model.set_block("mathBlock", None),
            BlockCommand::Divider => {
                model.insert_block_atom("horizontalRule", serde_json::Map::new())
            }
        }
    }

    pub(super) fn slash_commit(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.slash.take() else {
            return;
        };
        let Some(command) = menu.items().get(menu.selected).copied() else {
            return;
        };
        let Some(model) = &mut self.model else {
            return;
        };
        let before = model.revision;
        let result = model.transaction(|model| {
            model.replace(menu.start..model.selection.head, "")?;
            Self::apply_command(model, command)
        });
        self.edited(before, result, cx);
    }

    /// Opens and closes the menus that follow what is typed.
    pub(super) fn update_menus(&mut self, cx: &mut Context<Self>) {
        self.update_mention(cx);
        self.update_slash();
    }

    fn update_slash(&mut self) {
        self.slash = self.find_slash();
        if self.slash.is_none() {
            self.slash_dismissed = None;
        } else if self.slash.as_ref().map(|menu| menu.start) == self.slash_dismissed {
            self.slash = None;
        }
    }

    fn find_slash(&self) -> Option<SlashMenu> {
        let (line, text) = self.text_before_caret()?;
        let (slash, query) = slash_query(&text)?;
        let start = line + text[..slash].encode_utf16().count();
        let selected = self
            .slash
            .as_ref()
            .filter(|menu| menu.query == query && menu.start == start)
            .map_or(0, |menu| menu.selected);
        Some(SlashMenu {
            start,
            query: query.into(),
            selected,
        })
    }

    pub(super) fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let Some(model) = &self.model else {
            return;
        };
        if model.selection.is_empty() {
            return;
        }
        match clipboard::copy(&model.document, model.selection, "") {
            Ok(payload) => {
                cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(
                    payload.text,
                    payload.metadata,
                ));
                if cut {
                    self.replace_text(None, "", cx);
                }
            }
            Err(error) => {
                self.message = Some(error);
                cx.notify();
            }
        }
    }

    pub(super) fn paste(
        &mut self,
        text: String,
        metadata: Option<String>,
        rich: bool,
        cx: &mut Context<Self>,
    ) {
        enum Prepared {
            Code(String),
            Slice(Document, bool),
        }
        let Some(model) = &self.model else {
            return;
        };
        let revision = model.revision;
        let selection = model.selection;
        self.clipboard_generation += 1;
        let generation = self.clipboard_generation;
        let code = model
            .document
            .resolve(selection.head)
            .is_ok_and(|resolved| resolved.node.is_code());
        let job = cx.background_executor().spawn(async move {
            if !code {
                if let Some(metadata) = metadata {
                    let (slice, open) = clipboard::parse_slice(&metadata, "")?;
                    return Ok(Prepared::Slice(slice, open));
                }
                if rich
                    && let Some(html) = clipboard_html(&text)
                    && let Ok((slice, open)) = super::html::parse(&html)
                {
                    return Ok(Prepared::Slice(slice, open));
                }
            }
            if text.len() > MAX_PASTE_BYTES {
                return Err("Paste exceeds the 1 MiB transaction limit".into());
            }
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            if code {
                return Ok(Prepared::Code(text));
            }
            let content: Vec<_> = text
                .split('\n')
                .map(|line| {
                    if line.is_empty() {
                        serde_json::json!({ "type": "paragraph" })
                    } else {
                        serde_json::json!({
                            "type": "paragraph",
                            "content": [{ "type": "text", "text": line }]
                        })
                    }
                })
                .collect();
            let document = serde_json::json!({ "type": "doc", "content": content });
            Document::parse(document.to_string().into())
                .map(|document| Prepared::Slice(document, true))
        });
        cx.spawn(async move |entity, cx| {
            let prepared: EditResult<Prepared> = job.await;
            let _ = entity.update(cx, |this, cx| {
                let Some(model) = &mut this.model else {
                    return;
                };
                if this.clipboard_generation != generation
                    || model.revision != revision
                    || model.selection != selection
                {
                    return;
                }
                let result = prepared.and_then(|prepared| match prepared {
                    Prepared::Code(text) => model.replace(selection.range(), &text),
                    Prepared::Slice(slice, open) => model.insert_slice(slice, open),
                });
                this.edited(revision, result, cx);
            });
        })
        .detach();
    }

    fn cached_projection(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Block> {
        let model = self.model.as_ref()?;
        let (node, start, style) = surface::block_layout(&model.document, index)?;
        let cached = self.projection.get(&node.id).cloned();
        if let Some(projected) = &cached
            && Arc::ptr_eq(&projected.source, &node)
            && projected.style == style
        {
            return Some(Block {
                start,
                projected: cached,
                current: true,
            });
        }
        let end = start + node.units();
        let edited = (start..end).contains(&model.selection.head)
            || (start..end).contains(&model.selection.anchor);
        if edited || node.units() <= SYNC_PROJECTION_UNITS {
            let projected = Arc::new(ProjectedBlock::with_layout(node.clone(), style));
            self.cache_projection(node.id, projected.clone());
            return Some(Block {
                start,
                projected: Some(projected),
                current: true,
            });
        }
        if self.projecting.insert(node.id) {
            let id = node.id;
            let job = cx
                .background_executor()
                .spawn(async move { Arc::new(ProjectedBlock::with_layout(node, style)) });
            cx.spawn(async move |entity, cx| {
                let projected = job.await;
                let _ = entity.update(cx, |this, cx| {
                    this.projecting.remove(&id);
                    this.cache_projection(id, projected);
                    if index < this.list_count {
                        this.list.remeasure_items(index..index + 1);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        Some(Block {
            start,
            projected: cached,
            current: false,
        })
    }

    fn cache_projection(&mut self, id: u64, projected: Arc<ProjectedBlock>) {
        if self.projection.len() >= PROJECTION_CACHE && !self.projection.contains_key(&id) {
            let layouts = &self.layouts;
            self.projection
                .retain(|_, block| block.rows.iter().any(|row| layouts.contains_key(&row.id)));
        }
        self.projection.insert(id, projected);
    }

    fn render_block(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let content = self.render_content(index, window, cx);
        let boxes = match self.cached_projection(index, cx) {
            Some(Block {
                projected: Some(block),
                ..
            }) => block.style.boxes.clone(),
            _ => Vec::new(),
        };
        surface::in_boxes(&boxes, RowPlace::Body, content, window, cx)
    }

    fn render_content(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(Block {
            start,
            projected: Some(block),
            current,
        }) = self.cached_projection(index, cx)
        else {
            return div().h(px(28.)).into_any_element();
        };
        let (empty, marked) = self.model.as_ref().map_or((false, None), |model| {
            (model.document.units() <= 2, model.marked_range())
        });
        let placeholder =
            |row: &surface::Row| (empty && row.text.is_empty()).then(|| tr("Start writing..."));
        let Some(grid) = &block.grid else {
            return div()
                .w_full()
                .min_w_0()
                .children(block.rows.iter().map(|row| {
                    if row.kind == "tableOfContents" {
                        return self.render_headings(row, window, cx);
                    }
                    if let Some(file) = self.render_file(row, start, RowPlace::Body, window, cx) {
                        return file;
                    }
                    surface::render_row(
                        row.clone(),
                        start,
                        current,
                        RowPlace::Body,
                        placeholder(row),
                        marked.clone(),
                        surface::Marks {
                            found: &self.found,
                            changes: &self.changes.places,
                        },
                        window,
                        cx,
                    )
                }))
                .into_any_element();
        };
        let colors = theme(window);
        let table = block.source.id;
        let last_row = grid
            .cells
            .iter()
            .map(|cell| cell.row + cell.rowspan as i16 - 1)
            .max()
            .unwrap_or(0);
        div()
            .id(("editor-table", table))
            .role(gpui::Role::Table)
            .aria_column_count(usize::from(grid.columns))
            .grid()
            .grid_cols(grid.columns)
            .ml(px(12. + block.style.indent() as f32))
            .mr_3()
            .my_4()
            .overflow_hidden()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border)
            .children(grid.cells.iter().enumerate().map(|(index, cell)| {
                let ends_row = cell.column + cell.colspan as i16 > grid.columns as i16;
                let ends_table = cell.row + cell.rowspan as i16 > last_row;
                div()
                    .id(("editor-cell", table.wrapping_mul(10007) + index as u64))
                    .role(if cell.header {
                        gpui::Role::ColumnHeader
                    } else {
                        gpui::Role::Cell
                    })
                    .col_span(cell.colspan)
                    .col_start(cell.column)
                    .row_span(cell.rowspan)
                    .row_start(cell.row)
                    .min_w_0()
                    .when(!ends_row, |view| view.border_r_1())
                    .when(!ends_table, |view| view.border_b_1())
                    .border_color(colors.border)
                    .py_2()
                    .px_3()
                    .when(cell.header, |view| {
                        view.bg(colors.muted)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .children(block.rows[cell.rows.clone()].iter().map(|row| {
                        let file = self.render_file(row, start, RowPlace::Cell, window, cx);
                        let content = file.unwrap_or_else(|| {
                            surface::render_row(
                                row.clone(),
                                start,
                                current,
                                RowPlace::Cell,
                                None,
                                marked.clone(),
                                surface::Marks {
                                    found: &self.found,
                                    changes: &self.changes.places,
                                },
                                window,
                                cx,
                            )
                        });
                        // The callouts around the table are drawn around it.
                        let boxes = &row.style.boxes[block.style.boxes.len()..];
                        surface::in_boxes(boxes, RowPlace::Cell, content, window, cx)
                    }))
            }))
            .into_any_element()
    }

    /// The headings of the text, which go to them.
    fn render_headings(
        &self,
        row: &surface::Row,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let colors = theme(window);
        let headings = self
            .model
            .as_ref()
            .map(|model| model.document.headings())
            .unwrap_or_default();
        let top = headings.iter().map(|(_, level, _)| *level).min();
        let empty = headings.is_empty().then(|| {
            div()
                .text_color(colors.text_faint)
                .child(tr("Add headings to build the table of contents."))
        });
        let id = row.id;
        div()
            .id(("editor-contents", id))
            .a11y_group(gpui::Role::Navigation, tr("Table of contents"))
            .my_1()
            .ml(px(12. + row.style.indent() as f32))
            .mr_3()
            .pl_3()
            .border_l_2()
            .border_color(colors.border)
            .text_size(px(15.))
            .line_height(px(22.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child(tr("Table of contents")),
            )
            .children(empty)
            .children(
                headings
                    .into_iter()
                    .enumerate()
                    .map(|(index, (start, level, text))| {
                        let depth = level - top.unwrap_or(level);
                        div()
                            .id((
                                "editor-contents-line",
                                id.wrapping_mul(10007) + index as u64,
                            ))
                            .debug_selector(move || format!("contents-{index}"))
                            .a11y_button(text.clone())
                            .pl(px(16. * depth as f32))
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .cursor_pointer()
                            .hover(|view| view.text_color(colors.foreground).underline())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.focus_at(Some((start, false)), window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .child(text)
                    }),
            )
            .into_any_element()
    }

    pub(super) fn record_row_layout(&mut self, layout: VisibleLayout) {
        self.layouts.insert(layout.row.id, layout);
    }

    pub(super) fn layout_for(&self, position: usize) -> Option<&VisibleLayout> {
        self.layouts.values().find(|layout| {
            let start = layout.block_start + layout.row.start;
            let end = layout.block_start + layout.row.position(layout.row.text.len());
            (start..=end).contains(&position)
        })
    }

    pub fn focus_at_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self
            .model
            .as_ref()
            .map(|model| (model.document.first_caret(), false));
        self.focus_at(start, window, cx);
    }

    fn focus_at_pixel_width(&mut self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.model.as_ref().map(|model| {
            let first = model.document.first_caret();
            self.layout_for(first).map_or((first, false), |layout| {
                let bounds = layout.layout.bounds();
                layout.position_with_affinity(gpui::point(
                    bounds.left() + width.max(px(0.)),
                    bounds.top() + layout.layout.line_height() / 2.,
                ))
            })
        });
        self.focus_at(target, window, cx);
    }

    fn focus_at(
        &mut self,
        target: Option<(usize, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(model), Some((position, wrap_end))) = (&mut self.model, target) {
            model.select(Selection::caret(position));
            self.wrap_end = wrap_end;
            self.preferred_x = None;
        }
        self.focus.focus(window, cx);
        Caret::reset_entity(&self.caret, cx);
        self.reveal_caret();
        cx.notify();
    }

    fn accept_title_transfer(&mut self, content: &str, cx: &mut Context<Self>) -> bool {
        let Some(model) = &mut self.model else {
            return false;
        };
        let before = model.revision;
        let result = model.insert_text_at_start(content);
        let accepted = result.is_ok();
        self.edited(before, result, cx);
        accepted
    }

    pub(super) fn hit_with_affinity(&self, position: Point<Pixels>) -> Option<(usize, bool)> {
        let distance = |value: Pixels, start: Pixels, end: Pixels| {
            f32::from((start - value).max(value - end).max(px(0.)))
        };
        self.layouts
            .values()
            .min_by(|left, right| {
                let place = |layout: &VisibleLayout| {
                    let bounds = layout.layout.bounds();
                    (
                        distance(position.y, bounds.top(), bounds.bottom()),
                        distance(position.x, bounds.left(), bounds.right()),
                    )
                };
                let (left, right) = (place(left), place(right));
                left.0
                    .total_cmp(&right.0)
                    .then_with(|| left.1.total_cmp(&right.1))
            })
            .map(|layout| layout.position_with_affinity(position))
    }

    pub(super) fn hit(&self, position: Point<Pixels>) -> Option<usize> {
        self.hit_with_affinity(position).map(|(hit, _)| hit)
    }

    fn mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_link_editor(window, cx);
        self.slash = None;
        self.mention = None;
        self.pictures.selected = None;
        self.preferred_x = None;
        self.focus.focus(window, cx);
        Caret::reset_entity(&self.caret, cx);
        let secondary = event.modifiers.secondary(cx);
        if event.click_count == 1
            && !event.modifiers.shift
            && self.open_pointed(event.position, secondary, cx)
        {
            return;
        }
        if secondary {
            if let Some(href) = self.link_at(event.position) {
                cx.emit(EditorEvent::OpenLink(href));
            }
            return;
        }
        let Some((position, wrap_end)) = self.hit_with_affinity(event.position) else {
            return;
        };
        let Some(model) = &mut self.model else {
            return;
        };
        let whole = match event.click_count {
            2 => model.word_range_at(position).ok(),
            3.. => model.block_range_at(position).ok(),
            _ => None,
        };
        if let Some(range) = whole {
            model.select(Selection {
                anchor: range.start,
                head: range.end,
            });
            self.wrap_end = false;
            self.drag_mode = if event.click_count == 2 {
                DragMode::Word(range)
            } else {
                DragMode::Block(range)
            };
        } else {
            model.select(Selection {
                anchor: if event.modifiers.shift {
                    model.selection.anchor
                } else {
                    position
                },
                head: position,
            });
            self.wrap_end = wrap_end;
            self.drag_mode = DragMode::Character;
        }
        self.dragging = true;
        self.drag_position = Some(event.position);
        self.notice_tags(false, cx);
        cx.notify();
    }

    /// What is drawn there, with its text and which letter of it.
    pub(super) fn span_at(&self, position: Point<Pixels>) -> Option<(NodeRef, String, usize)> {
        let layout = self
            .layouts
            .values()
            .find(|layout| layout.layout.bounds().contains(&position))?;
        let hit = layout.glyph_position_at(position)?;
        let row_start = layout.block_start + layout.row.start;
        let span = layout.row.spans.iter().find(|span| {
            let start = row_start + span.position;
            (start..start + span.units).contains(&hit)
        })?;
        let text = &layout.row.text[span.bytes.clone()];
        let byte = utf8(text, hit - row_start - span.position).unwrap_or(0);
        Some((span.node.clone(), text.to_owned(), byte))
    }

    fn link_at(&self, position: Point<Pixels>) -> Option<String> {
        let (node, ..) = self.span_at(position)?;
        let href = node
            .marks()
            .iter()
            .find(|mark| mark["type"] == "link")
            .and_then(|mark| mark["attrs"]["href"].as_str())
            .or_else(|| node.attr("url").and_then(serde_json::Value::as_str))?;
        clipboard::openable_link(href).then(|| href.to_owned())
    }

    fn drag_selection(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((hit, wrap_end)) = self.hit_with_affinity(position) else {
            return;
        };
        let Some(model) = &mut self.model else {
            return;
        };
        let (origin, target) = match &self.drag_mode {
            DragMode::Character => {
                model.select(Selection {
                    anchor: model.selection.anchor,
                    head: hit,
                });
                self.wrap_end = wrap_end;
                cx.notify();
                return;
            }
            DragMode::Word(origin) => (origin, model.word_range_at(hit)),
            DragMode::Block(origin) => (origin, model.block_range_at(hit)),
        };
        if let Ok(target) = target {
            let (anchor, head) = if target.start < origin.start {
                (origin.end, target.start)
            } else {
                (origin.start, target.end)
            };
            model.select(Selection { anchor, head });
            self.wrap_end = false;
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.stop_drag();
            return;
        }
        if self.pictures.resize(event.position.x) {
            cx.notify();
            return;
        }
        if !self.dragging {
            return;
        }
        self.drag_position = Some(event.position);
        self.drag_selection(event.position, cx);
        if self.drag_scroll.is_none() {
            self.drag_scroll = Some(cx.spawn(async move |entity, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(30))
                        .await;
                    let running = entity.update(cx, |this, cx| {
                        if let (Some(point), Some(bounds)) = (this.drag_position, this.viewport) {
                            let beyond = (point.y - bounds.bottom()).max(px(0.))
                                - (bounds.top() - point.y).max(px(0.));
                            if beyond != px(0.) {
                                this.list.scroll_by(beyond.clamp(px(-24.), px(24.)));
                                this.drag_selection(point, cx);
                            }
                        }
                        this.dragging
                    });
                    if !running.unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
    }

    pub(super) fn stop_drag(&mut self) {
        self.pictures.resizing = None;
        self.dragging = false;
        self.drag_position = None;
        self.drag_scroll = None;
    }

    pub(super) fn reveal_caret(&mut self) {
        if let Some(model) = &self.model {
            self.reveal(model.selection.head);
        }
    }

    pub(super) fn reveal(&mut self, position: usize) {
        if let Some(model) = &self.model
            && let Some(index) = surface::block_index(&model.document, position)
        {
            self.pending_reveal = Some(position);
            if self.layout_for(position).is_none() {
                self.list.scroll_to_reveal_item(index);
            }
        }
    }

    fn finish_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(head), Some(viewport)) = (self.pending_reveal, self.viewport) else {
            return;
        };
        let Some(caret) = self
            .layouts
            .values()
            .find_map(|layout| layout.caret_bounds(head, self.wrap_end))
        else {
            return;
        };
        self.pending_reveal = None;
        let distance = (caret.bottom() - viewport.bottom()).max(px(0.))
            - (viewport.top() - caret.top()).max(px(0.));
        if distance != px(0.) {
            let entity = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.list.scroll_by(distance);
                    cx.notify();
                });
            });
        }
    }

    pub(super) fn open_link_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self
            .model
            .as_ref()
            .and_then(EditorModel::active_link_href)
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut field = TextInput::new("https://", cx)
                .inline()
                .label(tr("Link"))
                .text_size(px(13.));
            field.set_text(existing, cx);
            field.select_all(cx);
            field
        });
        let focus = input.focus_handle(cx);
        let submitted = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::Submitted) {
                let href = input.read(cx).buffer.text.trim().to_owned();
                this.link_input = None;
                this.focus.focus(window, cx);
                this.edit(|model| model.set_link(&href), cx);
            }
        });
        let left = cx.on_blur(&focus, window, |this, _, cx| {
            this.link_input = None;
            cx.notify();
        });
        self.link_input = Some(LinkEditor {
            input,
            _subscriptions: [submitted, left],
        });
        focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_link_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link_input.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn edit(
        &mut self,
        edit: impl FnOnce(&mut EditorModel) -> EditResult<()>,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = &mut self.model {
            let before = model.revision;
            let result = edit(model);
            self.edited(before, result, cx);
        }
    }

    pub(super) fn popup_position(
        &self,
        anchor: Option<gpui::Bounds<Pixels>>,
        width: f32,
        height: f32,
        below: bool,
    ) -> Point<Pixels> {
        let (Some(anchor), Some(viewport)) = (anchor, self.viewport) else {
            return gpui::point(px(12.), px(40.));
        };
        let left = (anchor.left() - viewport.left())
            .min(viewport.size.width - px(width + 8.))
            .max(px(8.));
        let under = anchor.bottom() - viewport.top() + px(6.);
        let above = anchor.top() - viewport.top() - px(height + 6.);
        let fits_under = under + px(height) < viewport.size.height;
        let top = if (below && fits_under) || above < px(8.) {
            under
        } else {
            above
        };
        gpui::point(left, top)
    }

    fn slash_menu(
        &self,
        caret: Option<gpui::Bounds<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.slash.as_ref()?;
        let items = menu.items();
        if items.is_empty() {
            return None;
        }
        let colors = theme(window);
        let position = self.popup_position(caret, 224., 28. * items.len() as f32 + 8., true);
        Some(gpui::deferred(
            div()
                .id("slash-menu")
                .a11y_group(gpui::Role::ListBox, tr("Commands"))
                .absolute()
                .left(position.x)
                .top(position.y)
                .w(px(224.))
                .p_1()
                .rounded(radius::LG)
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .shadow_lg()
                .occlude()
                .children(items.into_iter().enumerate().map(|(index, command)| {
                    div()
                        .id(("slash-command", index))
                        .a11y_option(command.label(), index == menu.selected)
                        .h(px(28.))
                        .px_2()
                        .rounded(radius::SM)
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(13.))
                        .cursor_pointer()
                        .when(index == menu.selected, |view| view.bg(colors.overlay_hover))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if let Some(menu) = &mut this.slash
                                && menu.selected != index
                            {
                                menu.selected = index;
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(menu) = &mut this.slash {
                                    menu.selected = index;
                                }
                                this.slash_commit(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            gpui::svg()
                                .path(command.icon())
                                .size_4()
                                .flex_shrink_0()
                                .text_color(colors.icon_muted),
                        )
                        .child(command.label())
                })),
        ))
    }

    fn toolbar(
        &self,
        caret: Option<gpui::Bounds<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let model = self.model.as_ref()?;
        let editing_link = self.link_input.is_some();
        if self.read_only
            || self.dragging
            || model.composing()
            || !(editing_link || self.focus.is_focused(window))
            || (model.selection.is_empty() && !editing_link)
        {
            return None;
        }
        let colors = theme(window);
        let marks = [
            ("bold", "icons/TextBoldIcon.svg", tr("Bold")),
            ("italic", "icons/TextItalicIcon.svg", tr("Italic")),
            ("underline", "icons/TextUnderlineIcon.svg", tr("Underline")),
            (
                "strike",
                "icons/TextStrikethroughIcon.svg",
                tr("Strikethrough"),
            ),
            ("code", "icons/CodeIcon.svg", tr("Code")),
            ("highlight", "icons/HighlighterIcon.svg", tr("Highlight")),
            ("link", "icons/LinkIcon.svg", tr("Link")),
        ];
        let position = self.popup_position(caret, 28. * marks.len() as f32 + 8., 36., false);
        let bar = div()
            .id("format-toolbar")
            .a11y_group(gpui::Role::Toolbar, tr("Format"))
            .absolute()
            .left(position.x)
            .top(position.y)
            .p_1()
            .flex()
            .items_center()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border)
            .bg(colors.popover)
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some(link) = &self.link_input {
            return Some(gpui::deferred(
                bar.w(px(260.)).px_2().child(link.input.clone()),
            ));
        }
        Some(gpui::deferred(bar.children(marks.into_iter().map(
            |(mark, icon, label)| {
                let active = model.mark_active(mark);
                div()
                    .id(mark)
                    .a11y_button(label)
                    .aria_toggled(crate::ui::a11y::toggled(active))
                    .size_7()
                    .rounded(radius::SM)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(active, |view| view.bg(colors.overlay_pressed))
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if mark == "link" {
                                this.open_link_editor(window, cx);
                            } else {
                                this.edit(|model| model.toggle_mark(mark), cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(gpui::svg().path(icon).size_4().text_color(colors.icon_base))
            },
        ))))
    }
}

struct Block {
    start: usize,
    projected: Option<Arc<ProjectedBlock>>,
    current: bool,
}

/// The rich form of what is on the clipboard, when `text` is its plain form.
fn clipboard_html(text: &str) -> Option<String> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if clipboard.get_text().ok()? != text {
        return None;
    }
    clipboard.get().html().ok()
}

impl Render for EditorPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bridge = cx.weak_entity();
        let wide = self.wide;
        register_editor_bridge(
            window,
            cx.entity_id(),
            Rc::new(move |action, window, cx| {
                bridge
                    .update(cx, |this, cx| match action {
                        TitleToEditorAction::FocusStart => {
                            this.focus_at_start(window, cx);
                            true
                        }
                        TitleToEditorAction::FocusPixelWidth(width) => {
                            this.focus_at_pixel_width(width, window, cx);
                            true
                        }
                        TitleToEditorAction::TransferContent(content) => {
                            this.accept_title_transfer(&content, cx)
                        }
                    })
                    .unwrap_or(false)
            }),
            cx,
        );
        let read_only = self.read_only || is_window_input_blocked(window, cx);
        if let Some(model) = &mut self.model {
            model.read_only = read_only;
        }
        let shows_caret = !read_only
            && self.link_input.is_none()
            && self
                .model
                .as_ref()
                .is_some_and(|model| model.selection.is_empty());
        self.caret.update(cx, |caret, cx| {
            caret.set_enabled(shows_caret, window, cx);
        });
        let caret = self.model.as_ref().and_then(|model| {
            self.layouts
                .values()
                .find_map(|layout| layout.caret_bounds(model.selection.head, self.wrap_end))
        });
        let menu = self.slash_menu(caret, window, cx);
        let mentions = self.mention_menu(caret, window, cx);
        let toolbar = self.toolbar(caret, window, cx);
        self.layouts.clear();
        let colors = theme(window);
        let footer = self.footer.as_ref().map(|(view, _)| view.clone());
        let text = self.list_count;
        let blocks = cx.entity();
        let viewport = cx.entity();
        let handler = cx.entity();
        div()
            .id("note-editor")
            .debug_selector(|| "note-editor".into())
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(SANS)
            .text_color(colors.foreground)
            .track_focus(&self.focus)
            .role(gpui::Role::MultilineTextInput)
            .aria_placeholder(tr("Start writing..."))
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(cx)),
            )
            .drag_over::<ExternalPaths>(move |view, _, _, _| view.bg(colors.overlay_hover))
            .drag_over::<NoteDrag>(move |view, _, _, _| view.bg(colors.overlay_hover))
            .on_drop(cx.listener(Self::drop_files))
            .on_drop(cx.listener(Self::drop_note))
            .children(self.message.clone().map(|message| {
                div()
                    .id("editor-message")
                    .a11y_status(message.clone(), false)
                    .px_3()
                    .py_2()
                    .text_size(px(13.))
                    .text_color(colors.danger)
                    .child(message)
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        list(self.list.clone(), move |index, window, cx| {
                            if let Some(footer) = footer.clone().filter(|_| index == text) {
                                return footer.into_any_element();
                            }
                            let block =
                                blocks.update(cx, |this, cx| this.render_block(index, window, cx));
                            div()
                                .w_full()
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .w_full()
                                        .when(!wide, |view| view.max_w(COLUMN))
                                        .child(block),
                                )
                                .into_any_element()
                        })
                        .size_full()
                        .pb(px(96.)),
                    )
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                files::notice_dragged_files(window);
                                let dragging = viewport.update(cx, |this, cx| {
                                    this.viewport = Some(bounds);
                                    this.finish_reveal(window, cx);
                                    this.dragging || this.pictures.resizing.is_some()
                                });
                                if dragging {
                                    let moved = viewport.clone();
                                    window.on_mouse_event(
                                        move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                                            if phase == DispatchPhase::Bubble {
                                                moved.update(cx, |this, cx| {
                                                    this.mouse_move(event, cx)
                                                });
                                            }
                                        },
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .children(menu)
                    .children(mentions)
                    .children(toolbar),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let focus = handler.read(cx).focus.clone();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, handler.clone()),
                            cx,
                        );
                        let focused = focus.is_focused(window) && window.is_window_active();
                        let scale = window.scale_factor();
                        handler.update(cx, |this, _| {
                            let caret = this
                                .model
                                .as_ref()
                                .filter(|_| focused)
                                .and_then(|model| {
                                    let head = model.selection.head;
                                    this.layouts
                                        .values()
                                        .find_map(|layout| layout.caret_bounds(head, this.wrap_end))
                                })
                                .map(|bounds| (bounds, scale));
                            if this.ime_caret != caret {
                                this.ime_caret = caret;
                                if caret.is_some() {
                                    window.invalidate_character_coordinates();
                                }
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

/// The text of a block this editor shows and never changes.
pub(super) fn preserved_label(node: &super::document::NodeRef) -> SharedString {
    fn collect(node: &super::document::NodeRef, text: &mut String) {
        if let Some(content) = &node.text {
            text.push_str(&content.as_string());
        }
        node.children.visit(&mut |child| collect(child, text));
        if node.children.len() > 0 && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
    }
    let mut text = String::new();
    if let Some(title) = node.attr("title").and_then(serde_json::Value::as_str)
        && !title.is_empty()
    {
        text.push_str(title);
        text.push('\n');
    }
    collect(node, &mut text);
    let text = text.trim_end();
    if text.is_empty() {
        format!("[{}]", node.kind()).into()
    } else {
        text.to_owned().into()
    }
}
