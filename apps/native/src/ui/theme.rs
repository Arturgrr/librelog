use std::{
    borrow::Cow,
    sync::atomic::{AtomicU8, AtomicUsize, Ordering},
};

use gpui::{App, FontWeight, SharedString, Window, WindowAppearance, rgb};

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));

pub mod radius {
    use gpui::{Pixels, px};

    pub const XS: Pixels = px(2.);
    pub const SM: Pixels = px(4.);
    pub const MD: Pixels = px(6.);
    pub const LG: Pixels = px(8.);
    pub const XL: Pixels = px(10.);
    pub const FULL: Pixels = px(9999.);
}

pub const SANS: &str = "Inter";
pub const MONO: &str = "IBM Plex Mono";

/// The interface asks for 530, and the bundled static fonts have 500.
pub const MEDIUM: FontWeight = FontWeight::MEDIUM;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Appearance {
    /// A new install is dark until the person changes it.
    #[default]
    Dark,
    Light,
    System,
}

impl Appearance {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }
}

static APPEARANCE: AtomicU8 = AtomicU8::new(Appearance::Dark as u8);

pub fn appearance() -> Appearance {
    match APPEARANCE.load(Ordering::Relaxed) {
        1 => Appearance::Light,
        2 => Appearance::System,
        _ => Appearance::Dark,
    }
}

pub fn set_appearance(appearance: Appearance, cx: &mut App) {
    APPEARANCE.store(appearance as u8, Ordering::Relaxed);
    cx.refresh_windows();
}

pub fn is_dark(window: &Window) -> bool {
    match appearance() {
        Appearance::Dark => true,
        Appearance::Light => false,
        Appearance::System => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

/// The colors that a person can choose for the buttons, the switches and the
/// outlines, on light and on dark.
pub const ACCENTS: &[(&str, u32, u32)] = &[
    ("blue", 0x2563eb, 0x3b82f6),
    ("violet", 0x7c3aed, 0x8b5cf6),
    ("pink", 0xdb2777, 0xec4899),
    ("red", 0xdc2626, 0xef4444),
    ("orange", 0xea580c, 0xf97316),
    ("green", 0x16a34a, 0x22c55e),
    ("teal", 0x0d9488, 0x14b8a6),
];

/// The place of the chosen one in the list, or its length for none.
static ACCENT: AtomicUsize = AtomicUsize::new(ACCENTS.len());

/// Any name that is not in the list is the neutral one.
pub fn set_accent(name: &str, cx: &mut App) {
    let at = ACCENTS.iter().position(|(other, ..)| *other == name);
    ACCENT.store(at.unwrap_or(ACCENTS.len()), Ordering::Relaxed);
    cx.refresh_windows();
}

/// Around what the keyboard is on, seen on light and on dark.
pub fn focus_ring() -> gpui::Hsla {
    let accent = ACCENTS.get(ACCENT.load(Ordering::Relaxed));
    rgb(accent.map_or(0x808080, |(_, _, on_dark)| *on_dark)).into()
}

pub fn theme(window: &Window) -> Theme {
    let dark = is_dark(window);
    let mut theme = if dark { Theme::dark() } else { Theme::light() };
    if let Some((_, on_light, on_dark)) = ACCENTS.get(ACCENT.load(Ordering::Relaxed)) {
        let color = rgb(if dark { *on_dark } else { *on_light }).into();
        theme.bg_contrast = color;
        theme.primary = color;
        theme.ring = color;
        theme.text_contrast = gpui::white();
        theme.primary_foreground = gpui::white();
    }
    theme
}

pub fn text_selection(window: &Window) -> gpui::Hsla {
    theme(window).selection
}

pub fn load_fonts(cx: &App) -> anyhow::Result<()> {
    macro_rules! font {
        ($name:literal) => {
            Cow::Borrowed(include_bytes!(concat!("../../assets/fonts/", $name)).as_slice())
        };
    }
    cx.text_system().add_fonts(vec![
        font!("Inter_400Regular.ttf"),
        font!("Inter_400Regular_Italic.ttf"),
        font!("Inter_500Medium.ttf"),
        font!("Inter_600SemiBold.ttf"),
        font!("Inter_600SemiBold_Italic.ttf"),
        font!("Inter_700Bold.ttf"),
        font!("IBMPlexMono_400Regular.ttf"),
        font!("IBMPlexMono_500Medium.ttf"),
    ])
}

pub fn monospace_font(_: &App) -> SharedString {
    MONO.into()
}
