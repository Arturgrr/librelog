use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

use anlg_capture_editor::{Fonts, Renderer, load_backdrop};
use anyhow::Context as _;
use gpui::RenderImage;
use image::{Frame, RgbaImage, imageops::thumbnail};

/// The largest texture that every graphics driver takes.
const MAX_SIDE: u32 = 8192;
/// Pictures this small are not made smaller.
const MIN_SIDE: u32 = 512;

/// A capture ready to edit.
pub(super) struct Picture {
    pub width: u32,
    pub height: u32,
    pub fonts: Fonts,
    pub renderer: Arc<Renderer>,
    pub sizes: Sizes,
}

impl Picture {
    /// Takes a while: not for the main thread.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let picture = load_backdrop(path)?;
        let (width, height) = picture.dimensions();
        let sizes = Sizes::new(&picture);
        let fonts = fonts();
        let renderer =
            Renderer::new(picture, fonts.clone()).context("the picture has no pixels")?;
        Ok(Self {
            width,
            height,
            fonts,
            renderer: Arc::new(renderer),
            sizes,
        })
    }
}

fn fonts() -> Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| Fonts::new([], None)).clone()
}

/// A picture and its halves. GPUI skips pixels when it draws one much smaller
/// than it is.
pub(super) struct Sizes(Vec<Arc<RenderImage>>);

impl Sizes {
    pub fn new(picture: &RgbaImage) -> Self {
        let side = picture.width().max(picture.height());
        let mut next = if side > MAX_SIDE {
            let fit = |length: u32| {
                (u64::from(length) * u64::from(MAX_SIDE) / u64::from(side)).max(1) as u32
            };
            thumbnail(picture, fit(picture.width()), fit(picture.height()))
        } else {
            picture.clone()
        };
        let mut sizes = Vec::new();
        loop {
            let (width, height) = next.dimensions();
            let half = (width.max(height) > MIN_SIDE)
                .then(|| thumbnail(&next, width.div_ceil(2), height.div_ceil(2)));
            sizes.push(to_render(next));
            match half {
                Some(half) => next = half,
                None => return Self(sizes),
            }
        }
    }

    /// The smallest one with at least `width` pixels.
    pub fn for_width(&self, width: f64) -> Arc<RenderImage> {
        self.0
            .iter()
            .rev()
            .find(|image| f64::from(image.size(0).width.0) >= width)
            .unwrap_or(&self.0[0])
            .clone()
    }
}

pub(super) fn to_render(mut picture: RgbaImage) -> Arc<RenderImage> {
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(picture)]))
}
