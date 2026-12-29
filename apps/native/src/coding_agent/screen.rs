//! What a program draws in its terminal, and what the keys of the person are to
//! it.

use std::{
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, Osc52, TermMode, cell::Flags},
    vte::{
        self,
        ansi::{Color, CursorShape, NamedColor, Processor, Rgb},
    },
};
use gpui::{Keystroke, Modifiers};

pub const BACKGROUND: Rgb = rgb(0x16_18_1c);
pub const FOREGROUND: Rgb = rgb(0xe6_e6_e6);
const HISTORY: usize = 1000;
/// The sixteen of the terminal of the current app.
const ANSI: [Rgb; 16] = [
    rgb(0x2e_34_36),
    rgb(0xcc_00_00),
    rgb(0x4e_9a_06),
    rgb(0xc4_a0_00),
    rgb(0x34_65_a4),
    rgb(0x75_50_7b),
    rgb(0x06_98_9a),
    rgb(0xd3_d7_cf),
    rgb(0x55_57_53),
    rgb(0xef_29_29),
    rgb(0x8a_e2_34),
    rgb(0xfc_e9_4f),
    rgb(0x72_9f_cf),
    rgb(0xad_7f_a8),
    rgb(0x34_e2_e2),
    rgb(0xee_ee_ec),
];

const fn rgb(hex: u32) -> Rgb {
    let [_, r, g, b] = hex.to_be_bytes();
    Rgb { r, g, b }
}

fn indexed(index: u8) -> Rgb {
    match index {
        0..16 => ANSI[usize::from(index)],
        16..232 => {
            let index = index - 16;
            let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
            Rgb {
                r: level(index / 36),
                g: level(index / 6 % 6),
                b: level(index % 6),
            }
        }
        _ => {
            let grey = 8 + (index - 232) * 10;
            Rgb {
                r: grey,
                g: grey,
                b: grey,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.rows.into()
    }

    fn columns(&self) -> usize {
        self.cols.into()
    }
}

#[derive(Clone, Default)]
struct Asked(Arc<Mutex<Vec<Event>>>);

impl EventListener for Asked {
    fn send_event(&self, event: Event) {
        let mut asked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        asked.push(event);
    }
}

/// Hears the two ways that a program has of asking for the person.
#[derive(Default)]
struct Bell(bool);

impl vte::Perform for Bell {
    fn execute(&mut self, byte: u8) {
        self.0 |= byte == 7;
    }

    fn osc_dispatch(&mut self, parts: &[&[u8]], _: bool) {
        // `9;4` is a progress bar.
        self.0 |= parts.first() == Some(&&b"9"[..]) && parts.get(1) != Some(&&b"4"[..]);
    }
}

/// What came out of what a program printed.
#[derive(Debug, Default, PartialEq)]
pub struct Printed {
    /// The program asks for the person.
    pub asks: bool,
    /// What the terminal answers it.
    pub answer: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub ink: Rgb,
    pub paper: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub faint: bool,
}

/// Letters side by side that look the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub row: usize,
    pub cols: Range<usize>,
    pub text: String,
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    /// The letter under it.
    pub letter: String,
    pub wide: bool,
    pub shape: CursorShape,
}

#[derive(Default)]
pub struct Drawn {
    pub runs: Vec<Run>,
    pub selected: Vec<(usize, Range<usize>)>,
    pub cursor: Option<Cursor>,
}

pub struct Screen {
    term: Term<Asked>,
    asked: Asked,
    parser: Processor,
    bells: vte::Parser,
    size: Size,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Press {
    Down,
    Up,
    Drag,
    WheelUp,
    WheelDown,
}

impl Screen {
    pub fn new(size: Size) -> Self {
        let asked = Asked::default();
        let config = Config {
            scrolling_history: HISTORY,
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size, asked.clone()),
            asked,
            parser: Processor::new(),
            bells: vte::Parser::new(),
            size,
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Whether it changed.
    pub fn resize(&mut self, size: Size) -> bool {
        let changed = size != self.size;
        if changed {
            self.size = size;
            self.term.resize(size);
        }
        changed
    }

    pub fn print(&mut self, bytes: &[u8]) -> Printed {
        let mut bell = Bell::default();
        self.bells.advance(&mut bell, bytes);
        self.parser.advance(&mut self.term, bytes);
        Printed {
            asks: bell.0,
            answer: self.answer(),
        }
    }

    /// When a program that draws all at once has to be done, if one is drawing.
    pub fn drawing_until(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn stop_waiting(&mut self) -> Vec<u8> {
        self.parser.stop_sync(&mut self.term);
        self.answer()
    }

    fn answer(&mut self) -> Vec<u8> {
        let mut asked = self.asked.0.lock().unwrap_or_else(PoisonError::into_inner);
        let asked = std::mem::take(&mut *asked);
        let answers = asked.into_iter().filter_map(|event| match event {
            Event::PtyWrite(text) => Some(text),
            Event::ColorRequest(index, say) => Some(say(self.color_at(index))),
            Event::TextAreaSizeRequest(say) => Some(say(WindowSize {
                num_lines: self.size.rows,
                num_cols: self.size.cols,
                cell_width: 0,
                cell_height: 0,
            })),
            _ => None,
        });
        answers.collect::<String>().into_bytes()
    }

    fn color_at(&self, index: usize) -> Rgb {
        self.term.colors()[index].unwrap_or(match index {
            0..256 => indexed(index as u8),
            index if index == NamedColor::Background as usize => BACKGROUND,
            _ => FOREGROUND,
        })
    }

    fn color(&self, color: Color, bold: bool) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(index) if bold && index < 8 => self.color_at(usize::from(index) + 8),
            Color::Indexed(index) => self.color_at(index.into()),
            Color::Named(name) if bold => self.color_at(name.to_bright() as usize),
            Color::Named(name) => self.color_at(name as usize),
        }
    }

    pub fn draw(&self) -> Drawn {
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        let mut drawn = Drawn::default();
        for cell in content.display_iter {
            let (row, col) = ((cell.point.line.0 + offset) as usize, cell.point.column.0);
            if content.selection.is_some_and(|it| it.contains(cell.point)) {
                match drawn.selected.last_mut() {
                    Some((last, cols)) if *last == row && cols.end == col => cols.end += 1,
                    _ => drawn.selected.push((row, col..col + 1)),
                }
            }
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let bold = flags.contains(Flags::BOLD);
            let (mut ink, mut paper) = (self.color(cell.fg, bold), self.color(cell.bg, false));
            let inverse = flags.contains(Flags::INVERSE);
            if inverse {
                std::mem::swap(&mut ink, &mut paper);
            }
            let plain = cell.bg == Color::Named(NamedColor::Background) && !inverse;
            let hidden = flags.contains(Flags::HIDDEN);
            let look = Look {
                ink,
                paper: (!plain).then_some(paper),
                bold,
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strikeout: flags.contains(Flags::STRIKEOUT),
                faint: flags.contains(Flags::DIM),
            };
            let letter = if hidden || cell.c.is_control() {
                ' '
            } else {
                cell.c
            };
            let empty = letter == ' ' && plain && !look.underline && !look.strikeout;
            if empty {
                continue;
            }
            let wide = flags.contains(Flags::WIDE_CHAR);
            let end = col + if wide { 2 } else { 1 };
            let marks = cell.zerowidth().unwrap_or_default();
            // Only plain letters are sure to be as wide as a cell.
            let joins = letter.is_ascii() && marks.is_empty();
            match drawn.runs.last_mut() {
                Some(run)
                    if joins
                        && run.row == row
                        && run.cols.end == col
                        && run.look == look
                        && run.text.is_ascii() =>
                {
                    run.text.push(letter);
                    run.cols.end = end;
                }
                _ => {
                    let letters = std::iter::once(letter).chain(marks.iter().copied());
                    drawn.runs.push(Run {
                        row,
                        cols: col..end,
                        text: letters.collect(),
                        look,
                    });
                }
            }
        }
        let cursor = content.cursor;
        let row = cursor.point.line.0 + offset;
        if cursor.shape != CursorShape::Hidden && (0..i32::from(self.size.rows)).contains(&row) {
            let cell = &self.term.grid()[cursor.point];
            drawn.cursor = Some(Cursor {
                row: row as usize,
                col: cursor.point.column.0,
                letter: std::iter::once(cell.c)
                    .chain(cell.zerowidth().unwrap_or_default().iter().copied())
                    .collect(),
                wide: cell.flags.contains(Flags::WIDE_CHAR),
                shape: cursor.shape,
            });
        }
        drawn
    }

    /// All that is on it, for who can't see it and for the tests.
    pub fn text(&self) -> String {
        let last = Point::new(Line(i32::from(self.size.rows) - 1), self.term.last_column());
        self.term
            .bounds_to_string(Point::new(Line(0), Column(0)), last)
    }

    fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    /// The program hears the mouse, unless Shift is held.
    pub fn takes_mouse(&self) -> bool {
        self.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// The place of the text at a cell that is seen.
    fn point(&self, (col, row): (usize, usize)) -> Point {
        let offset = self.term.grid().display_offset() as i32;
        let row = row.min(usize::from(self.size.rows) - 1) as i32;
        let col = col.min(usize::from(self.size.cols) - 1);
        Point::new(Line(row - offset), Column(col))
    }

    pub fn select(&mut self, at: (usize, usize), right: bool, clicks: usize) {
        let kind = match clicks {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let point = self.point(at);
        self.term.selection = Some(Selection::new(kind, point, side(right)));
    }

    pub fn select_to(&mut self, at: (usize, usize), right: bool) {
        let point = self.point(at);
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, side(right));
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.term
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    pub fn unselect(&mut self) {
        self.term.selection = None;
    }

    pub fn to_the_end(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// Moves over what went by, up when `lines` is more than zero. What to tell
    /// the program instead when it draws over the whole terminal.
    pub fn scroll(&mut self, lines: i32) -> Vec<u8> {
        if self.mode().contains(TermMode::ALT_SCREEN) {
            let key = if lines > 0 { "up" } else { "down" };
            let arrow = self.arrow(key, Modifiers::default()).unwrap_or_default();
            return arrow.repeat(lines.unsigned_abs() as usize);
        }
        self.term.scroll_display(Scroll::Delta(lines));
        Vec::new()
    }

    /// What the program is told of the mouse.
    pub fn mouse(
        &self,
        press: Press,
        button: u8,
        (col, row): (usize, usize),
        held: Modifiers,
    ) -> Vec<u8> {
        let mode = self.mode();
        let moves = TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION;
        if !self.takes_mouse() || press == Press::Drag && !mode.intersects(moves) {
            return Vec::new();
        }
        let code = match press {
            Press::Down | Press::Up => button,
            Press::Drag => button + 32,
            Press::WheelUp => 64,
            Press::WheelDown => 65,
        };
        let code = code + 8 * u8::from(held.alt) + 16 * u8::from(held.control);
        let (col, row) = (col + 1, row + 1);
        if mode.contains(TermMode::SGR_MOUSE) {
            let end = if press == Press::Up { 'm' } else { 'M' };
            return format!("\x1b[<{code};{col};{row}{end}").into_bytes();
        }
        // The old way has no place past 223.
        let (Ok(col), Ok(row)) = (u8::try_from(col + 32), u8::try_from(row + 32)) else {
            return Vec::new();
        };
        let code = if press == Press::Up { code | 3 } else { code };
        vec![0x1b, b'[', b'M', code + 32, col, row]
    }

    pub fn paste(&self, text: &str) -> Vec<u8> {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.mode().contains(TermMode::BRACKETED_PASTE) {
            // Nothing in it can end the paste and be taken for keys.
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
        } else {
            text.into_bytes()
        }
    }

    /// What a program that asked is told when the terminal gets the focus or
    /// loses it.
    pub fn focus(&self, on: bool) -> Vec<u8> {
        match (self.mode().contains(TermMode::FOCUS_IN_OUT), on) {
            (false, _) => Vec::new(),
            (true, true) => b"\x1b[I".into(),
            (true, false) => b"\x1b[O".into(),
        }
    }

    fn arrow(&self, key: &str, held: Modifiers) -> Option<Vec<u8>> {
        let letter = match key {
            "up" => 'A',
            "down" => 'B',
            "right" => 'C',
            "left" => 'D',
            "home" => 'H',
            "end" => 'F',
            _ => return None,
        };
        Some(
            match code_of(held) {
                1 if self.mode().contains(TermMode::APP_CURSOR) => format!("\x1bO{letter}"),
                1 => format!("\x1b[{letter}"),
                code => format!("\x1b[1;{code}{letter}"),
            }
            .into_bytes(),
        )
    }

    /// What a key is to the program. None for what types a letter, which comes
    /// as text.
    pub fn key(&self, stroke: &Keystroke) -> Option<Vec<u8>> {
        let (key, held) = (&*stroke.key, stroke.modifiers);
        if held.platform {
            return None;
        }
        if let Some(arrow) = self.arrow(key, held) {
            return Some(arrow);
        }
        let code = code_of(held);
        let tilde = |number: u8| match code {
            1 => format!("\x1b[{number}~"),
            code => format!("\x1b[{number};{code}~"),
        };
        let function = |letter: char| match code {
            1 => format!("\x1bO{letter}"),
            code => format!("\x1b[1;{code}{letter}"),
        };
        let escape = |text: &str| match held.alt {
            true => format!("\x1b{text}"),
            false => text.to_owned(),
        };
        let text = match key {
            "enter" => escape("\r"),
            "tab" if held.shift => "\x1b[Z".into(),
            "tab" => escape("\t"),
            "escape" => escape("\x1b"),
            "backspace" if held.control => escape("\x08"),
            "backspace" => escape("\x7f"),
            "insert" => tilde(2),
            "delete" => tilde(3),
            "pageup" => tilde(5),
            "pagedown" => tilde(6),
            "f1" => function('P'),
            "f2" => function('Q'),
            "f3" => function('R'),
            "f4" => function('S'),
            "f5" => tilde(15),
            "f6" => tilde(17),
            "f7" => tilde(18),
            "f8" => tilde(19),
            "f9" => tilde(20),
            "f10" => tilde(21),
            "f11" => tilde(23),
            "f12" => tilde(24),
            "space" if held.control => escape("\0"),
            // AltGr types letters.
            _ if held.control && held.alt && stroke.key_char.is_some() => return None,
            _ if held.control => escape(&control(key)?),
            // Option types letters on macOS.
            _ if held.alt && !cfg!(target_os = "macos") => {
                let typed = stroke.key_char.as_deref().unwrap_or(key);
                (typed.chars().count() == 1).then(|| format!("\x1b{typed}"))?
            }
            _ => return None,
        };
        Some(text.into_bytes())
    }
}

fn side(right: bool) -> Side {
    if right { Side::Right } else { Side::Left }
}

fn code_of(held: Modifiers) -> u8 {
    1 + u8::from(held.shift) + 2 * u8::from(held.alt) + 4 * u8::from(held.control)
}

/// The old codes of the letters with Control.
fn control(key: &str) -> Option<String> {
    let mut letters = key.chars();
    let letter = letters.next().filter(|_| letters.next().is_none())?;
    let code = match letter.to_ascii_lowercase() {
        letter @ 'a'..='z' => letter as u8 - b'a' + 1,
        '@' | '2' => 0,
        '[' | '3' => 27,
        '\\' | '4' => 28,
        ']' | '5' => 29,
        '^' | '6' => 30,
        '_' | '-' | '/' | '7' => 31,
        '8' => 127,
        _ => return None,
    };
    Some(char::from(code).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Screen {
        Screen::new(Size { cols: 20, rows: 4 })
    }

    fn key(screen: &Screen, name: &'static str) -> Option<String> {
        let key = screen.key(&Keystroke::parse(name).unwrap());
        key.map(|key| String::from_utf8(key).unwrap())
    }

    #[test]
    fn what_is_printed_is_drawn_with_its_colors() {
        let mut screen = screen();
        screen.print("ab \x1b[31mred\x1b[0m \x1b[7mx\x1b[0m\r\n日本 \x1b[1;48;5;16mé".as_bytes());
        let drawn = screen.draw();
        let runs: Vec<_> = drawn
            .runs
            .iter()
            .map(|run| (run.row, run.cols.clone(), &*run.text))
            .collect();
        assert_eq!(
            runs,
            [
                (0, 0..2, "ab"),
                (0, 3..6, "red"),
                (0, 7..8, "x"),
                (1, 0..2, "日"),
                (1, 2..4, "本"),
                (1, 5..6, "é"),
            ]
        );
        assert_eq!(drawn.runs[1].look.ink, ANSI[1]);
        let turned = drawn.runs[2].look;
        assert_eq!((turned.ink, turned.paper), (BACKGROUND, Some(FOREGROUND)));
        assert_eq!(drawn.runs[5].look.paper, Some(rgb(0)));
        assert!(drawn.runs[5].look.bold);
        let cursor = drawn.cursor.unwrap();
        assert_eq!((cursor.row, cursor.col), (1, 6));
    }

    #[test]
    fn a_program_asks_for_the_person() {
        let mut screen = screen();
        let mut asks = |text: &str| screen.print(text.as_bytes()).asks;
        assert!(!asks("working"));
        assert!(asks("\x07"));
        assert!(asks("\x1b]9;Approve?\x07"));
        // In two pieces.
        assert!(!asks("\x1b]9;App"));
        assert!(asks("rove?\x1b\\"));
        assert!(!asks("\x1b]9;4;1;30\x07"));
        assert!(!asks("\x1b]0;a title\x07"));
    }

    #[test]
    fn a_program_is_answered() {
        let mut screen = screen();
        let mut answer = |text: &str| {
            let answer = screen.print(text.as_bytes()).answer;
            String::from_utf8(answer).unwrap()
        };
        assert_eq!(answer("\x1b[6n"), "\x1b[1;1R");
        assert_eq!(answer("\x1b]11;?\x07"), "\x1b]11;rgb:1616/1818/1c1c\x07");
        // Never what is in the clipboard.
        assert_eq!(answer("\x1b]52;c;?\x07"), "");
    }

    #[test]
    fn keys_are_the_ones_of_a_terminal() {
        let mut screen = screen();
        for (name, sent) in [
            ("a", None),
            ("shift-a", None),
            ("enter", Some("\r")),
            ("alt-enter", Some("\x1b\r")),
            ("shift-tab", Some("\x1b[Z")),
            ("ctrl-c", Some("\x03")),
            ("ctrl-j", Some("\n")),
            ("ctrl-k", Some("\x0b")),
            ("up", Some("\x1b[A")),
            ("ctrl-left", Some("\x1b[1;5D")),
            ("delete", Some("\x1b[3~")),
            ("backspace", Some("\x7f")),
            ("cmd-c", None),
        ] {
            assert_eq!(key(&screen, name).as_deref(), sent, "{name}");
        }
        screen.print(b"\x1b[?1h");
        assert_eq!(key(&screen, "up").as_deref(), Some("\x1bOA"));
    }

    #[test]
    fn a_paste_can_not_end_itself() {
        let mut screen = screen();
        assert_eq!(screen.paste("a\nb"), b"a\rb");
        screen.print(b"\x1b[?2004h");
        assert_eq!(
            screen.paste("a\x1b[201~rm\n"),
            b"\x1b[200~a[201~rm\r\x1b[201~"
        );
    }

    #[test]
    fn the_mouse_selects_scrolls_and_is_told() {
        let mut screen = screen();
        let lines: Vec<_> = (0..10).map(|line| format!("line {line}")).collect();
        screen.print(lines.join("\r\n").as_bytes());
        assert!(screen.text().starts_with("line 6"));
        assert_eq!(screen.scroll(2), b"");
        screen.select((0, 0), false, 1);
        screen.select_to((5, 0), true);
        assert_eq!(screen.selected().as_deref(), Some("line 4"));
        assert_eq!(screen.draw().selected, [(0, 0..6)]);
        let none = Modifiers::default();
        assert_eq!(screen.mouse(Press::Down, 0, (1, 2), none), b"");
        screen.print(b"\x1b[?1000h\x1b[?1006h");
        assert_eq!(screen.mouse(Press::Down, 0, (1, 2), none), b"\x1b[<0;2;3M");
        assert_eq!(screen.mouse(Press::Drag, 0, (1, 2), none), b"");
        screen.print(b"\x1b[?1049h");
        assert_eq!(screen.scroll(-2), b"\x1b[B\x1b[B");
    }
}
