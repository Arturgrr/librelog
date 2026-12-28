use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Command, Family, FontSystem, Metrics, Shaping,
    SwashCache, SwashContent, SwashImage, Weight, Wrap, fontdb,
};
use tiny_skia::{IntSize, Path, PathBuilder, Pixmap};

use crate::render::premultiply;

/// The system's own font, where it can be found by name.
const SYSTEM_FAMILIES: [&str; 3] = [".SF NS", "System Font", "Segoe UI"];
/// When fontconfig's `sans-serif` isn't installed.
const COMMON_FAMILIES: [&str; 4] = [
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Helvetica Neue",
];

/// The font of the marks' text. Finding the system's fonts takes a while, so
/// make one and clone it.
#[derive(Clone)]
pub struct Fonts(Arc<Mutex<Inner>>);

struct Inner {
    system: FontSystem,
    cache: SwashCache,
    family: Option<String>,
    weight: Weight,
}

/// A line of text from x 0, with its baseline at y 0.
pub(crate) struct Line {
    pub width: f64,
    /// From the baseline up to the middle of the font.
    pub middle: f64,
    pub path: Option<Path>,
    /// Emoji, with their left and top.
    pub images: Vec<(f32, f32, Pixmap)>,
}

impl Fonts {
    /// The system's fonts and `extra` ones, given as the bytes of their files.
    /// `family` is the one to write with, the system's when `None`.
    pub fn new(extra: impl IntoIterator<Item = Vec<u8>>, family: Option<&str>) -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        for data in extra {
            db.load_font_data(data);
        }
        let family = family
            .into_iter()
            .chain(SYSTEM_FAMILIES)
            .chain([db.family_name(&Family::SansSerif)])
            .chain(COMMON_FAMILIES)
            .find(|family| {
                db.faces()
                    .any(|face| face.families.iter().any(|(name, _)| name == family))
            })
            .map(str::to_owned);
        let weight = bold(&db, family.as_deref());
        let locale = sys_locale::get_locale().unwrap_or_else(|| "en-US".into());
        Self(Arc::new(Mutex::new(Inner {
            system: FontSystem::new_with_locale_and_db(locale, db),
            cache: SwashCache::new(),
            family,
            weight,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The name of the font, for an input that writes the same text.
    pub fn family(&self) -> Option<String> {
        self.lock().family.clone()
    }

    /// The width of a line of text at a size in pixels.
    pub fn measure(&self, text: &str, px: f64) -> f64 {
        width(&self.lock().shape(text, px))
    }

    pub(crate) fn line(&self, text: &str, px: f64) -> Line {
        self.lock().line(text, px)
    }
}

/// Some fonts call another weight bold, and a family without the very weight
/// that is asked for gives its place to another one. Variable fonts, listed by
/// their regular weight, have them all.
fn bold(db: &fontdb::Database, family: Option<&str>) -> Weight {
    db.faces()
        .filter(|face| face.style == fontdb::Style::Normal)
        .filter(|face| {
            face.families
                .iter()
                .any(|(name, _)| Some(name.as_str()) == family)
        })
        .map(|face| face.weight)
        .filter(|weight| *weight >= Weight::SEMIBOLD)
        .min_by_key(|weight| weight.0.abs_diff(Weight::BOLD.0))
        .unwrap_or(Weight::BOLD)
}

fn width(buffer: &Buffer) -> f64 {
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs)
        .map(|glyph| f64::from(glyph.w))
        .sum()
}

impl Inner {
    fn shape(&mut self, text: &str, px: f64) -> Buffer {
        let px = px as f32;
        // A canvas draws every blank as a space.
        let text = text.replace(|c: char| c.is_ascii_whitespace(), " ");
        let family = match &self.family {
            Some(family) => Family::Name(family),
            None => Family::SansSerif,
        };
        let attrs = Attrs::new()
            .family(family)
            .weight(self.weight)
            .cache_key_flags(CacheKeyFlags::DISABLE_HINTING);
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(px, px * 1.2));
        buffer.set_wrap(Wrap::None);
        buffer.set_size(None, None);
        buffer.set_text(&text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        buffer
    }

    fn middle(&mut self, px: f64) -> f64 {
        let sample = self.shape("x", px);
        let glyph = sample.layout_runs().flat_map(|run| run.glyphs).next();
        let font = glyph.and_then(|glyph| self.system.get_font(glyph.font_id, glyph.font_weight));
        let Some(font) = font else {
            return 0.0;
        };
        let metrics = font.as_swash().metrics(&[]).scale(px as f32);
        f64::from(metrics.ascent - metrics.descent) / 2.0
    }

    fn line(&mut self, text: &str, px: f64) -> Line {
        let buffer = self.shape(text, px);
        let mut path = PathBuilder::new();
        let mut images = Vec::new();
        for glyph in buffer.layout_runs().flat_map(|run| run.glyphs) {
            let x = glyph.x + glyph.x_offset * glyph.font_size;
            let y = -glyph.y_offset * glyph.font_size;
            let key = glyph.physical((0.0, 0.0), 1.0).cache_key;
            if let Some(image) = self.color_image(key) {
                let (left, top) = (image.placement.left as f32, image.placement.top as f32);
                if let Some(pixmap) = color_pixmap(image) {
                    images.push((x + left, y - top, pixmap));
                }
                continue;
            }
            let outline = self
                .cache
                .get_outline_commands_uncached(&mut self.system, key);
            for command in outline.iter().flatten() {
                match command {
                    Command::MoveTo(p) => path.move_to(x + p.x, y - p.y),
                    Command::LineTo(p) => path.line_to(x + p.x, y - p.y),
                    Command::QuadTo(a, p) => path.quad_to(x + a.x, y - a.y, x + p.x, y - p.y),
                    Command::CurveTo(a, b, p) => {
                        path.cubic_to(x + a.x, y - a.y, x + b.x, y - b.y, x + p.x, y - p.y)
                    }
                    Command::Close => path.close(),
                }
            }
        }
        Line {
            width: width(&buffer),
            middle: self.middle(px),
            path: path.finish(),
            images,
        }
    }

    fn color_image(&mut self, key: CacheKey) -> Option<SwashImage> {
        let font = self.system.get_font(key.font_id, key.font_weight)?;
        let font = font.as_swash();
        if font.color_palettes().next().is_none() && font.color_strikes().next().is_none() {
            return None;
        }
        self.cache
            .get_image_uncached(&mut self.system, key)
            .filter(|image| image.content == SwashContent::Color)
    }
}

fn color_pixmap(image: SwashImage) -> Option<Pixmap> {
    let size = IntSize::from_wh(image.placement.width, image.placement.height)?;
    let mut data = image.data;
    premultiply(&mut data);
    Pixmap::from_vec(data, size)
}

#[cfg(test)]
pub(crate) fn test_fonts() -> Fonts {
    let inter = include_bytes!("../../../apps/native/assets/fonts/Inter_700Bold.ttf");
    Fonts::new([inter.to_vec()], Some("Inter"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_the_bold_that_the_family_has() {
        let mut db = fontdb::Database::new();
        let add = |db: &mut fontdb::Database, file: &[u8]| db.load_font_data(file.to_vec());
        add(
            &mut db,
            include_bytes!("../../../apps/native/assets/fonts/Inter_400Regular.ttf"),
        );
        assert_eq!(bold(&db, Some("Inter")), Weight::BOLD);
        add(
            &mut db,
            include_bytes!("../../../apps/native/assets/fonts/Inter_600SemiBold.ttf"),
        );
        assert_eq!(bold(&db, Some("Inter")), Weight::SEMIBOLD);
    }

    #[test]
    fn measures_text_in_proportion_to_its_size() {
        let fonts = test_fonts();
        let width = fonts.measure("Hello", 20.0);
        assert!((40.0..70.0).contains(&width), "{width}");
        assert!((fonts.measure("Hello", 40.0) - width * 2.0).abs() < 0.01);
        assert!(fonts.measure("Hello ", 20.0) > width);
        assert_eq!(fonts.measure("", 20.0), 0.0);
    }
}
