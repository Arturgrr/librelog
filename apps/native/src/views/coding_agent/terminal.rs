//! The terminal of an agent, as it is drawn and used.

use std::ops::Range;

use alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use gpui::{
    App, Bounds, ClipboardItem, Context, DispatchPhase, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, Font, FontStyle, FontWeight, Hsla, KeyBinding,
    KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NoAction,
    Pixels, Point, Render, Role, ScrollDelta, ScrollEvent, SharedString, StrikethroughStyle,
    Subscription, TextRun, UTF16Selection, UnderlineStyle, Window, canvas, div, fill, font,
    outline, point, prelude::*, px, rgba, size,
};

use crate::{
    coding_agent::{
        RunningAgent, name,
        screen::{BACKGROUND, Drawn, FOREGROUND, Look, Press, Size},
    },
    ui::{caret::Caret, theme::MONO},
};

const TEXT_SIZE: Pixels = px(12.);
const CONTEXT: &str = "Terminal";

/// The shortcuts of the window that are keys of a terminal too go to it.
pub fn bind_keys(cx: &mut App) {
    if cfg!(target_os = "macos") {
        return;
    }
    let keys = ["ctrl-k", "ctrl-n", "ctrl-\\", "ctrl-f", "ctrl-h", "ctrl-j"];
    cx.bind_keys(keys.map(|key| KeyBinding::new(key, NoAction {}, Some(CONTEXT))));
}

#[derive(Clone, Copy, Default)]
struct Cells {
    area: Bounds<Pixels>,
    cell: gpui::Size<Pixels>,
}

impl Cells {
    /// The cell at a place, and whether it is in its right half.
    fn at(&self, place: Point<Pixels>) -> ((usize, usize), bool) {
        let across = ((place.x - self.area.left()) / self.cell.width.max(px(1.))).max(0.);
        let down = ((place.y - self.area.top()) / self.cell.height.max(px(1.))).max(0.);
        ((across as usize, down as usize), across.fract() >= 0.5)
    }

    fn origin(&self, col: usize, row: usize) -> Point<Pixels> {
        let to = point(self.cell.width * col as f32, self.cell.height * row as f32);
        self.area.origin + to
    }

    fn of(&self, row: usize, cols: &Range<usize>) -> Bounds<Pixels> {
        Bounds::new(
            self.origin(cols.start, row),
            size(self.cell.width * cols.len() as f32, self.cell.height),
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Selecting,
    /// The program hears the mouse, from this cell on.
    Told(u8, (usize, usize)),
}

pub struct TerminalView {
    agent: Entity<RunningAgent>,
    focus: FocusHandle,
    caret: Entity<Caret>,
    cells: Cells,
    held: Option<Held>,
    /// What an input method is still writing.
    marked: Option<String>,
    /// Less than a line of the wheel.
    scrolled: f32,
    _changes: Vec<Subscription>,
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    pub fn new(agent: Entity<RunningAgent>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        Self {
            caret: Caret::new(&focus, window, cx),
            _changes: vec![
                cx.observe(&agent, |_, _, cx| cx.notify()),
                cx.on_focus(&focus, window, |this, _, cx| this.tell_focus(true, cx)),
                cx.on_blur(&focus, window, |this, _, cx| this.tell_focus(false, cx)),
            ],
            agent,
            focus,
            cells: Cells::default(),
            held: None,
            marked: None,
            scrolled: 0.,
        }
    }

    fn tell_focus(&mut self, on: bool, cx: &mut Context<Self>) {
        let agent = self.agent.read(cx);
        agent.tell(agent.screen.focus(on));
    }

    fn type_in(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.agent.update(cx, |it, cx| it.type_in(bytes, cx));
        Caret::reset_entity(&self.caret, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let stroke = &event.keystroke;
        let (key, held) = (&*stroke.key, stroke.modifiers);
        let mac = cfg!(target_os = "macos");
        let for_app = if mac {
            held.platform && !held.control && !held.alt
        } else {
            held.control && held.shift && !held.alt
        };
        let pastes = (for_app && key == "v") || (!mac && held.shift && key == "insert");
        if for_app && key == "c" {
            if let Some(text) = self.agent.read(cx).screen.selected() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        } else if pastes {
            if let Some(text) = cx.read_from_clipboard().and_then(|it| it.text()) {
                let text = self.agent.read(cx).screen.paste(&text);
                self.type_in(text, cx);
            }
        } else {
            let Some(bytes) = self.agent.read(cx).screen.key(stroke) else {
                return;
            };
            self.type_in(bytes, cx);
        }
        cx.stop_propagation();
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        cx.stop_propagation();
        let (at, right) = self.cells.at(event.position);
        let (button, held) = (button(event.button), event.modifiers);
        let is_told = self.is_told(held, cx);
        self.agent.update(cx, |it, cx| {
            if is_told {
                it.tell(it.screen.mouse(Press::Down, button, at, held));
                self.held = Some(Held::Told(button, at));
            } else if event.button == MouseButton::Left {
                it.screen.select(at, right, event.click_count);
                self.held = Some(Held::Selecting);
                cx.notify();
            }
        });
    }

    fn is_told(&self, held: Modifiers, cx: &App) -> bool {
        let agent = self.agent.read(cx);
        !held.shift && agent.exited.is_none() && agent.screen.takes_mouse()
    }

    fn moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(held) = self.held else { return };
        let (at, right) = self.cells.at(event.position);
        self.agent.update(cx, |it, cx| match held {
            Held::Selecting => {
                it.screen.select_to(at, right);
                cx.notify();
            }
            Held::Told(button, last) if last != at => {
                let at = inside(at, it.screen.size());
                it.tell(it.screen.mouse(Press::Drag, button, at, event.modifiers));
                self.held = Some(Held::Told(button, at));
            }
            Held::Told(..) => {}
        });
    }

    fn released(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(Held::Told(button, _)) = self.held.take() {
            let agent = self.agent.read(cx);
            let at = inside(self.cells.at(event.position).0, agent.screen.size());
            agent.tell(agent.screen.mouse(Press::Up, button, at, event.modifiers));
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.scrolled += match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(moved) => moved.y / self.cells.cell.height.max(px(1.)),
        };
        let lines = self.scrolled.trunc();
        self.scrolled -= lines;
        if lines == 0. {
            return;
        }
        let at = self.cells.at(event.position).0;
        let is_told = self.is_told(event.modifiers, cx);
        self.agent.update(cx, |it, cx| {
            if is_told {
                let press = if lines > 0. {
                    Press::WheelUp
                } else {
                    Press::WheelDown
                };
                let turn = it.screen.mouse(press, 0, at, event.modifiers);
                it.tell(turn.repeat(lines.abs() as usize));
            } else {
                let arrows = it.screen.scroll(lines as i32);
                it.tell(arrows);
                cx.notify();
            }
        });
    }

    /// Makes the terminal as big as its place, and reads what is on it.
    fn fit(&mut self, area: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) -> Drawn {
        let text = window.text_system();
        let id = text.resolve_font(&font(MONO));
        let wide = text
            .advance(id, TEXT_SIZE, 'm')
            .map_or(px(7.), |it| it.width);
        let high = (text.ascent(id, TEXT_SIZE) + text.descent(id, TEXT_SIZE).abs()).ceil();
        self.cells = Cells {
            area,
            cell: size(wide.max(px(1.)), high.max(px(1.))),
        };
        let fits = |place: Pixels, cell: Pixels, least| ((place / cell) as u16).clamp(least, 1000);
        let size = Size {
            cols: fits(area.size.width, self.cells.cell.width, 2),
            rows: fits(area.size.height, self.cells.cell.height, 1),
        };
        self.agent.update(cx, |it, _| {
            it.resize(size);
            it.screen.draw()
        })
    }

    fn cursor_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let cursor = self.agent.read(cx).screen.draw().cursor?;
        Some(self.cells.of(cursor.row, &(cursor.col..cursor.col + 1)))
    }

    fn paint(&self, drawn: &Drawn, window: &mut Window, cx: &mut Context<Self>) {
        for run in &drawn.runs {
            if let Some(paper) = run.look.paper {
                window.paint_quad(fill(self.cells.of(run.row, &run.cols), color(paper)));
            }
        }
        for (row, cols) in &drawn.selected {
            window.paint_quad(fill(self.cells.of(*row, cols), rgba(0xffff_ff4d)));
        }
        for run in &drawn.runs {
            let at = self.cells.origin(run.cols.start, run.row);
            self.write(&run.text, run.look, at, window, cx);
        }
        let Some(cursor) = &drawn.cursor else { return };
        let end = cursor.col + if cursor.wide { 2 } else { 1 };
        let place = self.cells.of(cursor.row, &(cursor.col..end));
        if let Some(marked) = &self.marked {
            let look = Look {
                underline: true,
                ..PLAIN
            };
            let wide = self.cells.cell.width * marked.chars().count() as f32;
            let under = Bounds::new(place.origin, size(wide, place.size.height));
            window.paint_quad(fill(under, color(BACKGROUND)));
            self.write(marked, look, place.origin, window, cx);
            return;
        }
        if self.agent.read(cx).exited.is_some() {
            return;
        }
        let ink = color(FOREGROUND);
        if !self.focus.is_focused(window) || !window.is_window_active() {
            window.paint_quad(outline(place, ink, gpui::BorderStyle::default()));
            return;
        }
        if !self.caret.read(cx).visible(window) {
            return;
        }
        match cursor.shape {
            CursorShape::Beam => {
                let line = Bounds::new(place.origin, size(px(1.), place.size.height));
                window.paint_quad(fill(line, ink));
            }
            CursorShape::Underline => {
                let at = point(place.left(), place.bottom() - px(1.));
                let line = Bounds::new(at, size(place.size.width, px(1.)));
                window.paint_quad(fill(line, ink));
            }
            _ => {
                window.paint_quad(fill(place, ink));
                let look = Look {
                    ink: BACKGROUND,
                    ..PLAIN
                };
                self.write(&cursor.letter, look, place.origin, window, cx);
            }
        }
    }

    fn write(
        &self,
        text: &str,
        look: Look,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() && !look.underline && !look.strikeout {
            return;
        }
        let mut ink = color(look.ink);
        if look.faint {
            ink.a *= 0.5;
        }
        let run = TextRun {
            len: text.len(),
            font: Font {
                weight: if look.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if look.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..font(MONO)
            },
            color: ink,
            background_color: None,
            underline: look.underline.then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(ink),
                wavy: false,
            }),
            strikethrough: look.strikeout.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(ink),
            }),
        };
        // Each letter in its cell.
        let wide = text.is_ascii().then_some(self.cells.cell.width);
        let text = SharedString::from(text.to_owned());
        let line = window
            .text_system()
            .shape_line(text, TEXT_SIZE, &[run], wide);
        let high = self.cells.cell.height;
        if let Err(error) = line.paint(at, high, gpui::TextAlign::Left, None, window, cx) {
            tracing::warn!(%error, "a line of a terminal was not drawn");
        }
    }
}

const PLAIN: Look = Look {
    ink: FOREGROUND,
    paper: None,
    bold: false,
    italic: false,
    underline: false,
    strikeout: false,
    faint: false,
};

fn color(color: Rgb) -> Hsla {
    let Rgb { r, g, b } = color;
    gpui::rgb(u32::from_be_bytes([0, r, g, b])).into()
}

fn button(button: MouseButton) -> u8 {
    match button {
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        _ => 0,
    }
}

fn inside((col, row): (usize, usize), size: Size) -> (usize, usize) {
    let last = |count: u16| usize::from(count) - 1;
    (col.min(last(size.cols)), row.min(last(size.rows)))
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.as_ref()?;
        Some(0..marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        self.type_in(text.into(), cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = Some(text.to_owned()).filter(|text| !text.is_empty());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds(cx)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let agent = self.agent.read(cx);
        let (label, runs) = (name(agent.agent), agent.exited.is_none());
        let text = window.is_a11y_active().then(|| agent.screen.text());
        self.caret
            .update(cx, |caret, cx| caret.set_enabled(runs, window, cx));
        let (view, painted) = (cx.entity(), cx.entity());
        let area = canvas(
            move |area, window, cx| view.update(cx, |view, cx| view.fit(area, window, cx)),
            move |area, drawn, window, cx| {
                let focus = painted.read(cx).focus.clone();
                if runs {
                    let input = ElementInputHandler::new(area, painted.clone());
                    window.handle_input(&focus, input, cx);
                }
                let (moving, ending) = (painted.clone(), painted.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        moving.update(cx, |view, cx| view.moved(event, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        ending.update(cx, |view, cx| view.released(event, cx));
                    }
                });
                painted.update(cx, |view, cx| view.paint(&drawn, window, cx));
            },
        );
        div()
            .id("terminal")
            .debug_selector(|| "terminal".into())
            .key_context(CONTEXT)
            .role(Role::Terminal)
            .aria_label(label)
            .when_some(text, |view, text| view.aria_value(text))
            .size_full()
            .overflow_hidden()
            .cursor_text()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_any_mouse_down(cx.listener(Self::pressed))
            .on_scroll(cx.listener(Self::wheel))
            .child(area.size_full())
    }
}
