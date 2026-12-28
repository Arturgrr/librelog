use std::sync::Arc;

use crate::view::{pan_by, zoom_around};
use crate::{
    Backdrop, BoxKind, Color, Doc, Fonts, HANDLE_PT, HIT_SLOP_PT, Handle, History, Layer, Mark,
    MarkId, Point, Rect, SegmentKind, Shape, Size, Stage, StrokeKind, Style, TOOLS, TextEdit, Tool,
    View, ViewState, ZOOM_IN, ZOOM_OUT, constrain_angle, constrain_square, crop_is_big_enough,
    handle_at, text_line_height, text_outline, text_px,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    /// Ctrl or Command.
    pub command: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Enter,
    Space,
    Delete,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    Char(char),
}

impl Key {
    /// From names such as `escape`, `left`, `ArrowLeft` or `a`.
    pub fn named(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        Some(match name.strip_prefix("arrow").unwrap_or(&name) {
            "escape" => Self::Escape,
            "enter" => Self::Enter,
            "space" | " " => Self::Space,
            "delete" => Self::Delete,
            "backspace" => Self::Backspace,
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            name => {
                let mut chars = name.chars();
                let char = chars.next()?;
                return chars.next().is_none().then_some(Self::Char(char));
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Save,
    SaveAs,
    /// Opens the flattened picture in the system's image app.
    Open,
}

/// What a key asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// To pass to [`Editor::run`].
    Run(Action),
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyOutcome {
    /// The key was used, so nothing else may act on it.
    pub handled: bool,
    pub changed: bool,
    pub request: Option<Request>,
}

/// A document to flatten and then hand to [`Editor::finish`].
#[derive(Clone, Debug)]
pub struct Job {
    pub action: Action,
    pub doc: Arc<Doc>,
    /// It holds changes no file has yet.
    pub edited: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Text,
    Crosshair,
    Move,
    Grab,
    Grabbing,
    ResizeNwSe,
    ResizeNeSw,
    ResizeNs,
    ResizeEw,
}

impl From<Handle> for Cursor {
    fn from(handle: Handle) -> Self {
        match handle {
            Handle::Nw | Handle::Se => Self::ResizeNwSe,
            Handle::Ne | Handle::Sw => Self::ResizeNeSw,
            Handle::N | Handle::S => Self::ResizeNs,
            Handle::E | Handle::W => Self::ResizeEw,
            Handle::From | Handle::To => Self::Crosshair,
        }
    }
}

#[derive(Clone, Debug)]
enum Interaction {
    Pan {
        last: Point,
    },
    Draw {
        mark: Mark,
    },
    Move {
        id: MarkId,
        origin: Point,
        base: Arc<Doc>,
    },
    Resize {
        id: MarkId,
        handle: Handle,
        base: Arc<Doc>,
    },
    CropNew {
        origin: Point,
        base: Option<Rect>,
    },
    CropResize {
        handle: Handle,
        base: Rect,
    },
    CropMove {
        origin: Point,
        base: Rect,
    },
}

/// What to draw over the selected mark, in the picture's coordinates; widths
/// are in [`Editor::unit`]s.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// A box to draw one unit wide, with dashes of 4 units and gaps of 3.
    pub outline: Option<Rect>,
    /// Centers of white squares [`HANDLE_PT`] units wide, with a border of
    /// 1.25 units in [`SELECTION`].
    pub handles: Vec<Point>,
}

pub const SELECTION: Color = Color(0x007aff);
/// The black over what a crop leaves out.
pub const CROP_DIM: f32 = 0.55;

/// How far around the stage layers go, so that moving the picture a little
/// doesn't show where they end.
const MARGIN: f64 = 96.0;

/// Where the text being typed goes on the stage, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    pub bounds: Rect,
    pub font_px: f64,
    pub line_height: f64,
    /// The width of the line around the letters, half of it outside them.
    pub outline: f64,
}

/// The editor of one picture. Points are from the canvas's top left corner, in
/// the window's pixels. What returns a `bool` says if there is something new
/// to draw.
pub struct Editor {
    fonts: Fonts,
    history: History<Doc>,
    saved: Arc<Doc>,
    /// Shown instead of the present document during a drag.
    draft: Option<Arc<Doc>>,
    /// The background a slider is changing.
    backdrop_draft: Option<Arc<Doc>>,
    interaction: Option<Interaction>,
    running: bool,
    space_held: bool,
    seen: Seen,
}

/// What can be seen of the editor's state, besides the document.
#[derive(Clone, PartialEq)]
struct Seen {
    tool: Tool,
    style: Style,
    selected: Option<MarkId>,
    text_edit: Option<TextEdit>,
    crop_draft: Option<Rect>,
    view_state: ViewState,
    stage: Stage,
    hover_cursor: Option<Cursor>,
    confirm_close: bool,
}

impl Editor {
    /// `scale` is the picture's pixels per point of the screen it is of.
    pub fn new(width: u32, height: u32, scale: f64, fonts: Fonts) -> Self {
        let history = History::new(Doc::new(width, height, scale));
        Self {
            fonts,
            saved: history.present().clone(),
            history,
            draft: None,
            backdrop_draft: None,
            interaction: None,
            running: false,
            space_held: false,
            seen: Seen {
                tool: Tool::default(),
                style: Style::default(),
                selected: None,
                text_edit: None,
                crop_draft: None,
                view_state: ViewState::default(),
                stage: Stage::default(),
                hover_cursor: None,
                confirm_close: false,
            },
        }
    }

    /// The document to show, with what is being drawn or dragged.
    pub fn doc(&self) -> &Arc<Doc> {
        self.draft.as_ref().unwrap_or(self.present())
    }

    fn present(&self) -> &Arc<Doc> {
        self.history.present()
    }

    pub fn tool(&self) -> Tool {
        self.seen.tool
    }

    pub fn style(&self) -> Style {
        self.seen.style
    }

    pub fn text_edit(&self) -> Option<&TextEdit> {
        self.seen.text_edit.as_ref()
    }

    pub fn crop_draft(&self) -> Option<Rect> {
        self.seen.crop_draft
    }

    pub fn is_cropping(&self) -> bool {
        self.seen.tool == Tool::Crop
    }

    /// There is a crop to reset.
    pub fn has_crop(&self) -> bool {
        self.present().crop.is_some()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Ask whether to discard the changes.
    pub fn confirms_close(&self) -> bool {
        self.seen.confirm_close
    }

    /// A button is held on the canvas.
    pub fn is_dragging(&self) -> bool {
        self.interaction.is_some()
    }

    /// Between [`Editor::run`] and [`Editor::finish`].
    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn is_edited(&self) -> bool {
        !Arc::ptr_eq(self.present(), &self.saved)
    }

    pub fn cursor(&self) -> Cursor {
        self.seen.hover_cursor.unwrap_or(match self.seen.tool {
            Tool::Select => Cursor::Default,
            Tool::Text => Cursor::Text,
            _ => Cursor::Crosshair,
        })
    }

    pub fn selected(&self) -> Option<&Arc<Mark>> {
        let id = self.seen.selected?;
        (self.seen.tool == Tool::Select)
            .then(|| self.doc().mark(id))
            .flatten()
    }

    pub fn selection(&self) -> Option<Selection> {
        if self.seen.text_edit.is_some() {
            return None;
        }
        let mark = self.selected()?;
        let handles: Vec<_> = mark.handles().into_iter().map(|(_, point)| point).collect();
        let measure = |text: &str, px| self.fonts.measure(text, px);
        let outline = (handles.is_empty() || mark.is_pixelate())
            .then(|| mark.bounds(self.doc().scale, &measure));
        Some(Selection { outline, handles })
    }

    /// The part of the document that fits in the stage: with its background,
    /// or the whole picture while cropping.
    pub fn region(&self) -> Rect {
        let doc = self.doc();
        if self.is_cropping() {
            doc.bounds()
        } else {
            doc.backdrop.outer(doc.kept(), &doc.aspect)
        }
    }

    pub fn view(&self) -> View {
        let scale = self.doc().scale;
        View::new(self.seen.stage, self.region(), scale, self.seen.view_state)
    }

    /// The picture's pixels in a point of the handles and outlines.
    pub fn unit(&self) -> f64 {
        let zoom = self.view().zoom;
        self.doc().scale.max(1.0 / zoom).min(2.0 / zoom)
    }

    /// The zoom to show, 1 for the size it had on its screen.
    pub fn shown_zoom(&self) -> f64 {
        self.view().zoom * self.doc().scale
    }

    pub fn text_box(&self) -> Option<TextBox> {
        let edit = self.seen.text_edit.as_ref()?;
        let (view, scale) = (self.view(), self.doc().scale);
        let px = text_px(edit.style.size, scale);
        let font_px = px * view.zoom;
        let line_height = text_line_height(font_px);
        let width = edit
            .text
            .split('\n')
            .map(|line| self.fonts.measure(line, font_px))
            .fold(0.0, f64::max);
        let at = view.to_stage(edit.at);
        let lines = edit.text.split('\n').count() as f64;
        Some(TextBox {
            bounds: Rect::new(at.x, at.y, width + font_px, lines * line_height),
            font_px,
            line_height,
            outline: text_outline(px, scale) * view.zoom,
        })
    }

    /// The marks to draw with [`crate::Renderer::render_marks`], for a window
    /// with `dpr` pixels per point; put the result at
    /// [`View::rect_to_stage`] of its region. `None` when they are out of view.
    /// The text being typed is one of them, so its input shows only the caret.
    pub fn marks_layer(&self, dpr: f64) -> Option<Layer> {
        let doc = self.doc();
        let shown = if self.is_cropping() {
            doc.bounds()
        } else {
            doc.kept()
        };
        self.layer(self.typed(), shown, dpr)
    }

    fn typed(&self) -> Arc<Doc> {
        let doc = self.doc();
        let Some(edit) = &self.seen.text_edit else {
            return doc.clone();
        };
        let mark = Mark {
            id: edit.id.unwrap_or_default(),
            style: edit.style,
            shape: Shape::Text {
                at: edit.at,
                text: edit.text.clone(),
            },
        };
        Arc::new(match edit.id {
            Some(_) => doc.with_replaced(mark),
            None => doc.with_mark(mark),
        })
    }

    /// The same for [`crate::render_backdrop`]; `None` too without a background.
    pub fn backdrop_layer(&self, dpr: f64) -> Option<Layer> {
        (!self.is_cropping() && self.doc().backdrop.is_shown())
            .then(|| self.layer(self.doc().clone(), self.region(), dpr))
            .flatten()
    }

    /// The part of `shown` on the stage and [`MARGIN`] around it, out to whole
    /// pixels of the window.
    fn layer(&self, doc: Arc<Doc>, shown: Rect, dpr: f64) -> Option<Layer> {
        let (view, stage) = (self.view(), self.seen.stage);
        let shown = view.rect_to_stage(shown);
        let out = |start: f64, end: f64, size: f64| {
            let (start, end) = (start.max(-MARGIN) * dpr, end.min(size + MARGIN) * dpr);
            (start.floor() / dpr, end.ceil() / dpr)
        };
        let (left, right) = out(shown.x, shown.right(), stage.width);
        let (top, bottom) = out(shown.y, shown.bottom(), stage.height);
        if left >= right || top >= bottom {
            return None;
        }
        let from = view.to_image(Point::new(left, top));
        let to = view.to_image(Point::new(right, bottom));
        Some(Layer {
            doc,
            region: Rect::between(from, to),
            pixels: view.zoom * dpr,
            cropping: self.is_cropping(),
        })
    }

    fn change(&mut self, change: impl FnOnce(&mut Self)) -> bool {
        let doc = self.doc().clone();
        let seen = self.seen.clone();
        let history = (self.can_undo(), self.can_redo());
        change(self);
        !Arc::ptr_eq(&doc, self.doc())
            || seen != self.seen
            || history != (self.can_undo(), self.can_redo())
    }

    fn apply(&mut self, change: impl FnOnce(&Doc) -> Option<Doc>) {
        if let Some(next) = change(self.present()) {
            self.history.commit(next);
        }
    }

    fn hit(&self, p: Point) -> Option<MarkId> {
        let measure = |text: &str, px| self.fonts.measure(text, px);
        self.present().hit(p, HIT_SLOP_PT * self.unit(), &measure)
    }

    fn handle(&self, handles: &[(Handle, Point)], p: Point) -> Option<Handle> {
        handle_at(handles, p, (HANDLE_PT / 2.0 + 2.0) * self.unit())
    }

    fn selected_handle(&self, p: Point) -> Option<(MarkId, Handle)> {
        let mark = self.present().mark(self.seen.selected?)?;
        Some((mark.id, self.handle(&mark.handles(), p)?))
    }

    fn crop_handle(&self, p: Point) -> Option<(Rect, Handle)> {
        let rect = self.seen.crop_draft?;
        Some((rect, self.handle(&rect.handles(), p)?))
    }

    pub fn set_stage(&mut self, stage: Stage) -> bool {
        self.change(|this| this.seen.stage = stage)
    }

    pub fn set_tool(&mut self, tool: Tool) -> bool {
        self.change(|this| {
            this.commit_edit();
            this.interaction = None;
            this.draft = None;
            this.seen.hover_cursor = None;
            if tool != Tool::Select {
                this.seen.selected = None;
            }
            this.seen.crop_draft = (tool == Tool::Crop).then(|| this.present().crop).flatten();
            if tool == Tool::Crop || this.is_cropping() {
                this.seen.view_state = ViewState::default();
            }
            this.seen.tool = tool;
        })
    }

    pub fn set_color(&mut self, color: Color) -> bool {
        self.change(|this| this.restyle(|style| style.color = color))
    }

    pub fn set_size(&mut self, size: Size) -> bool {
        self.change(|this| this.restyle(|style| style.size = size))
    }

    fn restyle(&mut self, set: impl Fn(&mut Style)) {
        set(&mut self.seen.style);
        if let Some(edit) = &mut self.seen.text_edit {
            set(&mut edit.style);
            return;
        }
        if self.seen.tool != Tool::Select {
            return;
        }
        let selected = self.seen.selected.and_then(|id| self.present().mark(id));
        if let Some(mark) = selected.filter(|mark| !mark.is_pixelate()).cloned() {
            let mut style = mark.style;
            set(&mut style);
            self.apply(|doc| doc.with_style(mark.id, style));
        }
    }

    /// Shows a background as it changes; [`Editor::settle_backdrop`] ends the
    /// step that undo takes back.
    pub fn preview_backdrop(&mut self, backdrop: Backdrop) -> bool {
        self.preview(|doc| doc.backdrop = backdrop)
    }

    /// One of [`crate::ASPECTS`]; settled like the background.
    pub fn preview_aspect(&mut self, aspect: &str) -> bool {
        self.preview(|doc| doc.aspect = aspect.into())
    }

    fn preview(&mut self, set: impl FnOnce(&mut Doc)) -> bool {
        self.change(|this| {
            this.commit_edit();
            let mut next = Doc::clone(this.backdrop_draft.as_ref().unwrap_or(this.present()));
            set(&mut next);
            let next = Arc::new(next);
            this.backdrop_draft = Some(next.clone());
            this.draft = Some(next);
        })
    }

    pub fn settle_backdrop(&mut self) -> bool {
        self.change(|this| {
            let Some(next) = this.backdrop_draft.take() else {
                return;
            };
            this.draft = None;
            this.apply(|doc| {
                Some(Doc {
                    backdrop: next.backdrop.clone(),
                    aspect: next.aspect.clone(),
                    ..doc.clone()
                })
            });
        })
    }

    pub fn undo(&mut self) -> bool {
        self.travel(History::undo)
    }

    pub fn redo(&mut self) -> bool {
        self.travel(History::redo)
    }

    fn travel(&mut self, step: fn(&mut History<Doc>)) -> bool {
        self.change(|this| {
            if this.interaction.is_some() {
                return;
            }
            this.commit_edit();
            step(&mut this.history);
            if this.is_cropping() {
                this.seen.crop_draft = this.present().crop;
            }
        })
    }

    pub fn apply_crop(&mut self) -> bool {
        self.change(|this| {
            let crop = this.seen.crop_draft;
            if crop.is_some_and(|crop| crop_is_big_enough(crop, this.present().scale)) {
                this.apply(|doc| doc.with_crop(crop));
            }
            this.leave_crop();
        })
    }

    pub fn cancel_crop(&mut self) -> bool {
        self.change(|this| {
            this.interaction = None;
            this.leave_crop();
        })
    }

    fn leave_crop(&mut self) {
        self.seen.crop_draft = None;
        self.seen.view_state = ViewState::default();
        self.seen.tool = Tool::Select;
    }

    /// Takes the crop off and stays cropping.
    pub fn reset_crop(&mut self) -> bool {
        self.change(|this| {
            this.apply(|doc| doc.with_crop(None));
            this.seen.crop_draft = None;
        })
    }

    pub fn zoom_in(&mut self) -> bool {
        self.zoom_by(ZOOM_IN, None)
    }

    pub fn zoom_out(&mut self) -> bool {
        self.zoom_by(ZOOM_OUT, None)
    }

    pub fn zoom_fit(&mut self) -> bool {
        self.change(|this| this.seen.view_state = ViewState::default())
    }

    /// `at` stays where it is; the middle does when `None`. For a trackpad's
    /// pinch too.
    pub fn zoom_by(&mut self, factor: f64, at: Option<Point>) -> bool {
        self.change(|this| {
            let (stage, region, scale) = (this.seen.stage, this.region(), this.doc().scale);
            let state = this.seen.view_state;
            this.seen.view_state = zoom_around(stage, region, scale, state, factor, at);
        })
    }

    /// `dx` and `dy` as a browser gives them: positive scrolls down and right.
    pub fn wheel(&mut self, at: Point, dx: f64, dy: f64, modifiers: Modifiers) -> bool {
        if modifiers.command {
            return self.zoom_by((-dy * 0.01).exp(), Some(at));
        }
        self.change(|this| this.pan(-dx, -dy))
    }

    fn pan(&mut self, dx: f64, dy: f64) {
        let (stage, region, scale) = (self.seen.stage, self.region(), self.doc().scale);
        self.seen.view_state = pan_by(stage, region, scale, self.seen.view_state, dx, dy);
    }

    pub fn pointer_down(&mut self, at: Point, button: Button) -> bool {
        self.change(|this| this.press(at, button))
    }

    fn press(&mut self, at: Point, button: Button) {
        if button == Button::Right {
            return;
        }
        if self.seen.text_edit.is_some() {
            self.commit_edit();
            return;
        }
        self.seen.confirm_close = false;
        self.settle_backdrop();
        if self.space_held || button == Button::Middle {
            self.interaction = Some(Interaction::Pan { last: at });
            self.seen.hover_cursor = Some(Cursor::Grabbing);
            return;
        }
        let p = self.view().to_image(at);
        let base = self.present().clone();
        let segment = |kind| Shape::Segment {
            kind,
            from: p,
            to: p,
        };
        let boxed = |kind| Shape::Box {
            kind,
            from: p,
            to: p,
        };
        let stroke = |kind| Shape::Stroke {
            kind,
            points: vec![p],
        };
        let shape = match self.seen.tool {
            Tool::Select => {
                if let Some((id, handle)) = self.selected_handle(p) {
                    self.interaction = Some(Interaction::Resize { id, handle, base });
                    return;
                }
                self.seen.selected = self.hit(p);
                if let Some(id) = self.seen.selected {
                    self.interaction = Some(Interaction::Move {
                        id,
                        origin: p,
                        base,
                    });
                }
                return;
            }
            Tool::Crop => {
                self.interaction = Some(match (self.crop_handle(p), self.seen.crop_draft) {
                    (Some((base, handle)), _) => Interaction::CropResize { handle, base },
                    (None, Some(base)) if base.contains(p) => {
                        Interaction::CropMove { origin: p, base }
                    }
                    (None, base) => Interaction::CropNew { origin: p, base },
                });
                return;
            }
            Tool::Text => {
                self.start_text(p);
                return;
            }
            Tool::Counter => {
                let value = base.next_counter_value();
                let mark = Mark::new(self.seen.style, Shape::Counter { at: p, value });
                self.apply(|doc| Some(doc.with_mark(mark)));
                return;
            }
            Tool::Arrow => segment(SegmentKind::Arrow),
            Tool::Line => segment(SegmentKind::Line),
            Tool::Rect => boxed(BoxKind::Rect),
            Tool::Ellipse => boxed(BoxKind::Ellipse),
            Tool::Pixelate => boxed(BoxKind::Pixelate),
            Tool::Pen => stroke(StrokeKind::Pen),
            Tool::Highlighter => stroke(StrokeKind::Highlighter),
        };
        let mark = Mark::new(self.seen.style, shape);
        self.draft = Some(Arc::new(base.with_mark(mark.clone())));
        self.interaction = Some(Interaction::Draw { mark });
    }

    /// Of the pointer over the canvas, and anywhere while a button is held.
    pub fn pointer_move(&mut self, at: Point, shift: bool) -> bool {
        self.change(|this| match this.interaction.take() {
            None => this.hover(at),
            Some(mut interaction) => {
                this.drag(&mut interaction, at, shift);
                this.interaction = Some(interaction);
            }
        })
    }

    fn hover(&mut self, at: Point) {
        let p = self.view().to_image(at);
        self.seen.hover_cursor = if self.space_held {
            Some(Cursor::Grab)
        } else {
            match self.seen.tool {
                Tool::Select => match self.selected_handle(p) {
                    Some((_, handle)) => Some(handle.into()),
                    None => self.hit(p).map(|_| Cursor::Move),
                },
                Tool::Crop => match self.crop_handle(p) {
                    Some((_, handle)) => Some(handle.into()),
                    None => self
                        .seen
                        .crop_draft
                        .is_some_and(|crop| crop.contains(p))
                        .then_some(Cursor::Move),
                },
                _ => None,
            }
        };
    }

    fn drag(&mut self, interaction: &mut Interaction, at: Point, shift: bool) {
        let p = self.view().to_image(at);
        let present = self.present().clone();
        let (width, height) = (present.width, present.height);
        match interaction {
            Interaction::Pan { last } => {
                self.pan(at.x - last.x, at.y - last.y);
                *last = at;
            }
            Interaction::Draw { mark } => {
                match &mut mark.shape {
                    Shape::Stroke { points, .. } => {
                        let near = 0.75 * present.scale;
                        if points.last().is_some_and(|last| p.distance(*last) < near) {
                            return;
                        }
                        points.push(p);
                    }
                    Shape::Segment { from, to, .. } => {
                        *to = if shift { constrain_angle(*from, p) } else { p };
                    }
                    Shape::Box { from, to, .. } => {
                        *to = if shift { constrain_square(*from, p) } else { p };
                    }
                    Shape::Text { .. } | Shape::Counter { .. } => {}
                }
                self.draft = Some(Arc::new(present.with_mark(mark.clone())));
            }
            Interaction::Move { id, origin, base } => {
                self.draft = base
                    .with_moved(*id, p.x - origin.x, p.y - origin.y)
                    .map(Arc::new);
            }
            Interaction::Resize { id, handle, base } => {
                if let Some(mark) = base.mark(*id) {
                    let resized = mark.resized(*handle, p, shift);
                    self.draft = Some(Arc::new(base.with_replaced(resized)));
                }
            }
            Interaction::CropNew { origin, .. } => {
                self.seen.crop_draft = Some(Rect::between(*origin, p).clamped(width, height));
            }
            Interaction::CropResize { handle, base } => {
                self.seen.crop_draft = Some(base.resized(*handle, p).clamped(width, height));
            }
            Interaction::CropMove { origin, base } => {
                let (dx, dy) = (p.x - origin.x, p.y - origin.y);
                self.seen.crop_draft = Some(base.moved_within(dx, dy, width, height));
            }
        }
    }

    pub fn pointer_up(&mut self) -> bool {
        self.change(|this| {
            let scale = this.present().scale;
            match this.interaction.take() {
                None => {}
                Some(Interaction::Pan { .. }) => {
                    this.seen.hover_cursor = this.space_held.then_some(Cursor::Grab);
                }
                Some(Interaction::Draw { mark }) => {
                    this.draft = None;
                    if mark.is_big_enough(scale) {
                        this.apply(|doc| Some(doc.with_mark(mark)));
                    }
                }
                Some(Interaction::Move { base, .. } | Interaction::Resize { base, .. }) => {
                    let next = this.draft.take();
                    if Arc::ptr_eq(this.present(), &base) {
                        this.apply(|_| next.map(Arc::unwrap_or_clone));
                    }
                }
                Some(Interaction::CropNew { base, .. }) => this.keep_crop(base),
                Some(Interaction::CropResize { base, .. } | Interaction::CropMove { base, .. }) => {
                    this.keep_crop(Some(base))
                }
            }
        })
    }

    fn keep_crop(&mut self, base: Option<Rect>) {
        let scale = self.present().scale;
        let drawn = self.seen.crop_draft;
        self.seen.crop_draft = drawn
            .filter(|crop| crop_is_big_enough(*crop, scale))
            .or(base);
    }

    /// The system took the pointer: the drag is undone.
    pub fn pointer_cancel(&mut self) -> bool {
        self.change(|this| {
            this.draft = None;
            match this.interaction.take() {
                Some(Interaction::CropNew { base, .. }) => this.seen.crop_draft = base,
                Some(Interaction::CropResize { base, .. } | Interaction::CropMove { base, .. }) => {
                    this.seen.crop_draft = Some(base)
                }
                _ => {}
            }
        })
    }

    /// After the second release, as a browser sends it.
    pub fn double_click(&mut self, at: Point) -> bool {
        self.change(|this| {
            let p = this.view().to_image(at);
            if this.seen.tool == Tool::Select && this.edit_text_at(p) {
                this.seen.selected = None;
            }
        })
    }

    fn edit_text_at(&mut self, p: Point) -> bool {
        let mark = self.hit(p).and_then(|id| self.present().mark(id));
        let Some(mark) = mark else {
            return false;
        };
        let Shape::Text { at, text } = &mark.shape else {
            return false;
        };
        self.seen.text_edit = Some(TextEdit {
            id: Some(mark.id),
            at: *at,
            text: text.clone(),
            style: mark.style,
        });
        true
    }

    fn start_text(&mut self, p: Point) {
        if self.edit_text_at(p) {
            return;
        }
        let style = self.seen.style;
        let half = text_line_height(text_px(style.size, self.present().scale)) / 2.0;
        self.seen.text_edit = Some(TextEdit {
            id: None,
            at: p.shifted(0.0, -half),
            text: String::new(),
            style,
        });
    }

    pub fn update_text(&mut self, text: &str) -> bool {
        self.change(|this| {
            if let Some(edit) = &mut this.seen.text_edit {
                edit.text = text.into();
            }
        })
    }

    /// Ends the typing, also for when its input loses the focus.
    pub fn commit_text(&mut self) -> bool {
        self.change(Self::commit_edit)
    }

    fn commit_edit(&mut self) {
        if let Some(edit) = self.seen.text_edit.take() {
            self.apply(|doc| doc.with_text(&edit));
        }
    }

    /// A key pressed anywhere in the window but in an input. While text is
    /// typed only Escape is used, so the rest is for its input. A button that
    /// has the focus keeps Enter and Space.
    pub fn key_down(&mut self, key: Key, modifiers: Modifiers, repeat: bool) -> KeyOutcome {
        let mut used = None;
        let changed = self.change(|this| used = this.press_key(key, modifiers, repeat));
        KeyOutcome {
            handled: used.is_some(),
            changed,
            request: used.flatten(),
        }
    }

    /// `None` when the key does nothing here.
    fn press_key(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        repeat: bool,
    ) -> Option<Option<Request>> {
        let shift = modifiers.shift;
        if self.seen.text_edit.is_some() {
            return (key == Key::Escape).then(|| {
                self.commit_edit();
                None
            });
        }
        if modifiers.command {
            let Key::Char(char) = key else {
                return None;
            };
            let run = |action| Some(Some(Request::Run(action)));
            match char.to_ascii_lowercase() {
                'z' if shift => self.redo(),
                'z' => self.undo(),
                'y' => self.redo(),
                'c' if !shift => return run(Action::Copy),
                's' if shift => return run(Action::SaveAs),
                's' => return run(Action::Save),
                'e' if !shift => return run(Action::Open),
                'w' => return Some(self.close_request()),
                '=' | '+' => self.zoom_in(),
                '-' => self.zoom_out(),
                '0' => self.zoom_fit(),
                _ => return None,
            };
            return Some(None);
        }
        if modifiers.alt {
            return None;
        }
        let selected = self.selected().map(|mark| mark.id);
        match (key, selected) {
            (Key::Escape, _) => {
                if self.seen.confirm_close {
                    self.seen.confirm_close = false;
                } else if self.interaction.is_some() {
                    self.pointer_cancel();
                } else if self.is_cropping() {
                    self.cancel_crop();
                } else if selected.is_some() {
                    self.seen.selected = None;
                } else {
                    return Some(self.close_request());
                }
            }
            (Key::Enter, _) if self.is_cropping() => {
                self.apply_crop();
            }
            (Key::Space, _) => {
                if !self.space_held {
                    self.space_held = true;
                    if self.interaction.is_none() {
                        self.seen.hover_cursor = Some(Cursor::Grab);
                    }
                }
            }
            (Key::Delete | Key::Backspace, Some(id)) => {
                self.apply(|doc| doc.without_mark(id));
                self.seen.selected = None;
            }
            (Key::Left | Key::Right | Key::Up | Key::Down, Some(id))
                if self.interaction.is_none() =>
            {
                let step = self.present().scale * if shift { 10.0 } else { 1.0 };
                let (dx, dy) = match key {
                    Key::Left => (-step, 0.0),
                    Key::Right => (step, 0.0),
                    Key::Up => (0.0, -step),
                    _ => (0.0, step),
                };
                self.apply(|doc| doc.with_moved(id, dx, dy));
            }
            (Key::Char(char), _) if !shift && !repeat => {
                let char = char.to_ascii_lowercase();
                let item = TOOLS.iter().find(|item| item.key == char)?;
                self.set_tool(item.tool);
            }
            _ => return None,
        }
        Some(None)
    }

    pub fn key_up(&mut self, key: Key) -> bool {
        self.change(|this| {
            if key == Key::Space {
                this.space_held = false;
                if !matches!(this.interaction, Some(Interaction::Pan { .. })) {
                    this.seen.hover_cursor = None;
                }
            }
        })
    }

    /// The window lost the focus, so no release of Space will come.
    pub fn blur(&mut self) {
        self.space_held = false;
    }

    /// The document to flatten for `action`; `None` while another one runs.
    pub fn run(&mut self, action: Action) -> Option<Job> {
        self.commit_edit();
        self.settle_backdrop();
        if self.running {
            return None;
        }
        self.running = true;
        Some(Job {
            action,
            doc: self.present().clone(),
            edited: self.is_edited(),
        })
    }

    /// `written` is false when it failed or the user cancelled it. Returns
    /// whether a window set to close after a copy may: what was drawn while it
    /// copied, or an area not cropped yet, stays.
    pub fn finish(&mut self, job: &Job, written: bool) -> bool {
        self.running = false;
        if !written {
            return false;
        }
        self.saved = job.doc.clone();
        job.action == Action::Copy
            && !self.is_edited()
            && self.interaction.is_none()
            && self.seen.text_edit.is_none()
            && self.seen.crop_draft.is_none()
    }

    /// Whether the window may close now; if not, [`Editor::confirms_close`].
    pub fn request_close(&mut self) -> bool {
        self.close_request().is_some()
    }

    fn close_request(&mut self) -> Option<Request> {
        self.commit_edit();
        self.settle_backdrop();
        if self.is_edited() {
            self.seen.confirm_close = true;
            return None;
        }
        Some(Request::Close)
    }

    pub fn keep_editing(&mut self) -> bool {
        self.change(|this| this.seen.confirm_close = false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fonts;

    const PLAIN: Modifiers = Modifiers {
        shift: false,
        alt: false,
        command: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..PLAIN
    };
    const COMMAND: Modifiers = Modifiers {
        command: true,
        ..PLAIN
    };

    /// Shows the picture at half its size, from (24, 24).
    fn editor() -> Editor {
        let mut editor = Editor::new(1600, 1000, 2.0, test_fonts());
        editor.set_stage(Stage {
            width: 848.0,
            height: 548.0,
        });
        editor
    }

    /// The stage's point of one of the picture.
    fn at(x: f64, y: f64) -> Point {
        Point::new(24.0 + x / 2.0, 24.0 + y / 2.0)
    }

    fn press(editor: &mut Editor, key: &str, modifiers: Modifiers) -> KeyOutcome {
        editor.key_down(Key::named(key).unwrap(), modifiers, false)
    }

    fn drag(editor: &mut Editor, from: Point, to: Point) {
        editor.pointer_down(from, Button::Left);
        editor.pointer_move(to, false);
        editor.pointer_up();
    }

    fn draw_rectangle(editor: &mut Editor) {
        press(editor, "r", PLAIN);
        drag(editor, at(100.0, 100.0), at(300.0, 200.0));
    }

    fn corners(editor: &Editor) -> Rect {
        match editor.doc().marks[0].shape {
            Shape::Box { from, to, .. } => Rect::between(from, to),
            _ => panic!("not a box"),
        }
    }

    #[test]
    fn undoing_the_only_drawn_mark_leaves_nothing_to_discard_on_close() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        assert_eq!(corners(&editor), Rect::new(100.0, 100.0, 200.0, 100.0));
        assert!(editor.can_undo());
        assert!(press(&mut editor, "z", COMMAND).changed);
        assert!(!editor.can_undo());
        let escape = press(&mut editor, "escape", PLAIN);
        assert_eq!(escape.request, Some(Request::Close));
    }

    #[test]
    fn closes_after_a_copy_which_says_when_it_holds_marks_no_file_has() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        let copy = press(&mut editor, "c", COMMAND);
        assert_eq!(copy.request, Some(Request::Run(Action::Copy)));
        let job = editor.run(Action::Copy).unwrap();
        assert!(job.edited);
        assert!(editor.run(Action::Save).is_none());
        assert!(editor.finish(&job, true));
        assert!(!editor.is_edited());

        let job = editor.run(Action::Copy).unwrap();
        assert!(!job.edited);
        draw_rectangle(&mut editor);
        assert!(!editor.finish(&job, true));
        assert!(editor.is_edited());
    }

    #[test]
    fn stays_open_when_copying_failed_with_the_marks_still_unsaved() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        let job = editor.run(Action::Copy).unwrap();
        assert!(!editor.finish(&job, false));
        assert_eq!(press(&mut editor, "escape", PLAIN).request, None);
        assert!(editor.confirms_close());
    }

    #[test]
    fn asks_before_closing_with_unsaved_changes() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        assert!(!editor.request_close());
        assert!(editor.confirms_close());
        assert!(press(&mut editor, "escape", PLAIN).changed);
        assert!(!editor.confirms_close());
    }

    #[test]
    fn moves_resizes_nudges_and_deletes_the_selected_mark() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        press(&mut editor, "v", PLAIN);
        editor.pointer_move(at(200.0, 100.0), false);
        assert_eq!(editor.cursor(), Cursor::Move);
        drag(&mut editor, at(200.0, 100.0), at(250.0, 110.0));
        assert_eq!(corners(&editor), Rect::new(150.0, 110.0, 200.0, 100.0));
        editor.pointer_move(at(350.0, 210.0), false);
        assert_eq!(editor.cursor(), Cursor::ResizeNwSe);
        drag(&mut editor, at(350.0, 210.0), at(450.0, 310.0));
        assert_eq!(corners(&editor), Rect::new(150.0, 110.0, 300.0, 200.0));
        press(&mut editor, "left", SHIFT);
        press(&mut editor, "ArrowDown", PLAIN);
        assert_eq!(corners(&editor), Rect::new(130.0, 112.0, 300.0, 200.0));
        assert_eq!(editor.selection().unwrap().handles.len(), 4);
        press(&mut editor, "backspace", PLAIN);
        assert!(editor.doc().marks.is_empty());
        for _ in 0..5 {
            editor.undo();
        }
        assert_eq!(corners(&editor), Rect::new(100.0, 100.0, 200.0, 100.0));
        assert!(editor.can_undo());
    }

    #[test]
    fn a_click_that_moves_nothing_is_no_step_to_undo() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        press(&mut editor, "v", PLAIN);
        drag(&mut editor, at(200.0, 100.0), at(200.0, 100.0));
        assert!(editor.selected().is_some());
        press(&mut editor, "a", PLAIN);
        drag(&mut editor, at(0.0, 0.0), at(2.0, 2.0));
        editor.undo();
        assert!(!editor.can_undo());
    }

    #[test]
    fn cancels_a_drag_with_escape() {
        let mut editor = editor();
        draw_rectangle(&mut editor);
        press(&mut editor, "v", PLAIN);
        editor.pointer_down(at(200.0, 100.0), Button::Left);
        assert!(editor.pointer_move(at(400.0, 400.0), false));
        press(&mut editor, "escape", PLAIN);
        editor.pointer_up();
        assert_eq!(corners(&editor), Rect::new(100.0, 100.0, 200.0, 100.0));
    }

    #[test]
    fn types_restyles_and_edits_text() {
        let mut editor = editor();
        press(&mut editor, "t", PLAIN);
        editor.pointer_down(at(400.0, 400.0), Button::Left);
        editor.pointer_up();
        editor.update_text("Hello");
        assert!(!press(&mut editor, "a", PLAIN).handled);
        editor.set_color(Color::BLACK);
        let text = editor.text_box().unwrap();
        assert_eq!(text.bounds.y, at(0.0, 400.0 - 44.0 * 0.6).y);
        press(&mut editor, "escape", PLAIN);
        assert_eq!(editor.text_edit(), None);
        assert_eq!(editor.doc().marks[0].style.color, Color::BLACK);

        press(&mut editor, "v", PLAIN);
        editor.double_click(at(420.0, 400.0));
        assert_eq!(editor.text_edit().unwrap().text, "Hello");
        editor.update_text("Bye");
        let marks = editor.marks_layer(1.0).unwrap().doc.marks.clone();
        assert!(
            matches!(&marks[..], [mark] if mark.id == editor.doc().marks[0].id
            && matches!(&mark.shape, Shape::Text { text, .. } if text == "Bye"))
        );
        editor.update_text(" ");
        // A press outside only ends the typing.
        editor.pointer_down(at(1000.0, 800.0), Button::Left);
        assert!(editor.doc().marks.is_empty());
        editor.undo();
        assert_eq!(editor.doc().marks.len(), 1);
    }

    #[test]
    fn crops_and_takes_the_crop_off() {
        let mut editor = editor();
        press(&mut editor, "c", PLAIN);
        drag(&mut editor, at(100.0, 100.0), at(2000.0, 500.0));
        let crop = Rect::new(100.0, 100.0, 1500.0, 400.0);
        assert_eq!(editor.crop_draft(), Some(crop));
        // Too small to be one: the last one stays.
        drag(&mut editor, at(10.0, 10.0), at(14.0, 14.0));
        assert_eq!(editor.crop_draft(), Some(crop));
        assert!(!editor.has_crop());
        press(&mut editor, "enter", PLAIN);
        assert_eq!(editor.tool(), Tool::Select);
        assert_eq!(editor.region(), crop);
        press(&mut editor, "c", PLAIN);
        assert_eq!(editor.region(), editor.doc().bounds());
        editor.reset_crop();
        assert!(!editor.has_crop());
    }

    #[test]
    fn a_background_changed_by_a_slider_is_one_step() {
        let mut editor = editor();
        let backdrop = editor.doc().backdrop.with_colors(&[Color::WHITE]);
        for padding in [0.1, 0.2, 0.3] {
            let backdrop = Backdrop {
                padding,
                ..backdrop.clone()
            };
            assert!(editor.preview_backdrop(backdrop));
        }
        assert!(!editor.can_undo());
        editor.preview_aspect("1:1");
        editor.settle_backdrop();
        assert_eq!(editor.doc().backdrop.padding, 0.3);
        assert_eq!(editor.doc().aspect, "1:1");
        editor.undo();
        assert!(!editor.doc().backdrop.is_shown());
        assert!(!editor.can_undo());
    }

    #[test]
    fn space_and_the_middle_button_move_a_zoomed_picture() {
        let mut editor = editor();
        editor.zoom_by(4.0, None);
        let before = editor.view();
        press(&mut editor, "space", PLAIN);
        assert_eq!(editor.cursor(), Cursor::Grab);
        drag(
            &mut editor,
            Point::new(300.0, 300.0),
            Point::new(310.0, 280.0),
        );
        editor.key_up(Key::Space);
        let after = editor.view();
        assert!((after.x - before.x - 10.0).abs() < 1e-9);
        assert!((after.y - before.y + 20.0).abs() < 1e-9);
        assert_eq!(editor.cursor(), Cursor::Default);
    }

    #[test]
    fn a_layer_is_what_the_stage_shows_in_whole_pixels() {
        let mut editor = editor();
        let whole = editor.marks_layer(2.0).unwrap();
        assert_eq!(whole.region, Rect::new(0.0, 0.0, 1600.0, 1000.0));
        assert_eq!(whole.pixels, 1.0);
        assert!(editor.backdrop_layer(2.0).is_none());
        editor.zoom_by(16.0, None);
        let part = editor.marks_layer(2.0).unwrap();
        assert_eq!(
            part.region.width * part.pixels,
            (848.0 + 2.0 * MARGIN) * 2.0
        );
        let place = editor.view().rect_to_stage(part.region);
        assert!((place.x + MARGIN).abs() < 1e-9 && (place.y + MARGIN).abs() < 1e-9);
    }
}
