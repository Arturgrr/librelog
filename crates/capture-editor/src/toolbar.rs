//! What the toolbar and the background's panel list, in order. Labels are the
//! messages the desktop app's catalogs translate.

use crate::{Color, Size, Tool};

pub struct ToolItem {
    pub tool: Tool,
    pub label: &'static str,
    pub key: char,
}

const fn tool(tool: Tool, label: &'static str, key: char) -> ToolItem {
    ToolItem { tool, label, key }
}

pub const TOOLS: [ToolItem; 11] = [
    tool(Tool::Select, "Select", 'v'),
    tool(Tool::Arrow, "Arrow", 'a'),
    tool(Tool::Line, "Line", 'l'),
    tool(Tool::Rect, "Rectangle", 'r'),
    tool(Tool::Ellipse, "Ellipse", 'o'),
    tool(Tool::Pen, "Pen", 'p'),
    tool(Tool::Highlighter, "Highlighter", 'h'),
    tool(Tool::Text, "Text", 't'),
    tool(Tool::Pixelate, "Pixelate", 'x'),
    tool(Tool::Counter, "Counter", 'n'),
    tool(Tool::Crop, "Crop", 'c'),
];

pub const COLORS: [(Color, &str); 7] = [
    (Color(0xff3b30), "Red"),
    (Color(0xff9500), "Orange"),
    (Color(0xffcc00), "Yellow"),
    (Color(0x34c759), "Green"),
    (Color(0x007aff), "Blue"),
    (Color::WHITE, "White"),
    (Color::BLACK, "Black"),
];

/// With the diameter of the dot that stands for each.
pub const SIZES: [(Size, &str, f32); 3] = [
    (Size::S, "Small", 4.0),
    (Size::M, "Medium", 7.0),
    (Size::L, "Large", 10.0),
];

pub const GRADIENTS: [&[Color]; 12] = [
    &[Color(0x6366f1), Color(0xec4899)],
    &[Color(0x0ea5e9), Color(0x6366f1)],
    &[Color(0x14b8a6), Color(0x3b82f6)],
    &[Color(0x22c55e), Color(0x0ea5e9)],
    &[Color(0xf59e0b), Color(0xef4444)],
    &[Color(0xf97316), Color(0xdb2777)],
    &[Color(0xfde68a), Color(0xfca5a5)],
    &[Color(0xc4b5fd), Color(0xfbcfe8)],
    &[Color(0xbae6fd), Color(0xddd6fe)],
    &[Color(0x1e293b), Color(0x475569)],
    &[Color(0x312e81), Color(0x7e22ce), Color(0xdb2777)],
    &[Color(0x064e3b), Color(0x0f766e), Color(0x67e8f9)],
];

pub const PLAIN: [Color; 10] = [
    Color(0xffffff),
    Color(0xe5e7eb),
    Color(0x6b7280),
    Color(0x111827),
    Color(0x000000),
    Color(0xef4444),
    Color(0xf59e0b),
    Color(0x22c55e),
    Color(0x3b82f6),
    Color(0x8b5cf6),
];

/// `auto` is labelled "Original".
pub const ASPECTS: [&str; 7] = ["auto", "16:9", "4:3", "1:1", "4:5", "9:16", "21:9"];

pub struct Slider {
    pub label: &'static str,
    pub max: f64,
    pub step: f64,
}

/// Shown for gradients only.
pub const ANGLE: Slider = Slider {
    label: "Angle",
    max: 360.0,
    step: 5.0,
};
pub const PADDING: Slider = Slider {
    label: "Margin",
    max: 0.3,
    step: 0.01,
};
/// Its value is shown as a share of `max`.
pub const RADIUS: Slider = Slider {
    label: "Rounded corners",
    max: 0.15,
    step: 0.005,
};
pub const SHADOW: Slider = Slider {
    label: "Shadow",
    max: 1.0,
    step: 0.01,
};

/// Each press of zoom in; zoom out is [`ZOOM_OUT`].
pub const ZOOM_IN: f64 = 1.25;
pub const ZOOM_OUT: f64 = 0.8;
