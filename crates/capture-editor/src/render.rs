use std::collections::VecDeque;
use std::io::Cursor;
use std::path::Path as FilePath;
use std::sync::{Arc, Mutex, PoisonError};

use image::{ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, GradientStop, IntSize, LineCap, LineJoin, LinearGradient,
    Mask, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, PremultipliedColorU8, Shader,
    SpreadMode, Stroke, Transform,
};

use crate::backdrop::{SHADOW_ALPHA, SHADOW_BLUR, SHADOW_DROP};
use crate::geometry::round;
use crate::{
    Backdrop, BoxKind, Color, Doc, Fonts, Mark, Point, Rect, SegmentKind, Shape, StrokeKind,
    arrow_head, counter_radius, gradient_ends, pixel_block, smooth_points, text_line_height,
    text_px,
};

const HIGHLIGHTER_ALPHA: f32 = 0.4;
/// The largest side a browser's canvas takes.
const MAX_SIDE: f64 = 32767.0;
const MAX_TILES: usize = 32;

/// What to draw of a document on screen: `region` of it, `pixels` to each of
/// the picture's. The result covers `region` exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub doc: Arc<Doc>,
    pub region: Rect,
    pub pixels: f64,
    /// While cropping, the whole picture shows and its background doesn't.
    pub cropping: bool,
}

impl Layer {
    /// Whether [`render_backdrop`] draws the same for both.
    pub fn has_backdrop_of(&self, other: &Self) -> bool {
        self.region == other.region
            && self.pixels == other.pixels
            && self.cropping == other.cropping
            && self.doc.backdrop == other.doc.backdrop
            && self.doc.aspect == other.doc.aspect
            && self.doc.kept() == other.doc.kept()
    }
}

/// Draws the marks of a picture.
pub struct Renderer {
    picture: Pixmap,
    fonts: Fonts,
    tiles: Mutex<VecDeque<(Rect, Arc<Pixmap>)>>,
}

/// A background picture, turned as its EXIF data says.
pub fn load_backdrop(path: &FilePath) -> image::ImageResult<RgbaImage> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(picture.into_rgba8())
}

/// The bytes of a PNG file.
pub fn to_png(picture: &RgbaImage) -> image::ImageResult<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

/// The background of `layer.doc` and the picture's shadow on it, to go under
/// the picture. `picture` is what [`load_backdrop`] gives for its path.
pub fn render_backdrop(layer: &Layer, picture: Option<&RgbaImage>) -> RgbaImage {
    let mut canvas = Canvas::new(layer.region, layer.pixels);
    if !layer.cropping {
        canvas.backdrop(&layer.doc, picture);
    }
    canvas.into_image()
}

impl Renderer {
    /// `None` when the picture has no pixels.
    pub fn new(picture: RgbaImage, fonts: Fonts) -> Option<Self> {
        Some(Self {
            picture: to_pixmap(picture)?,
            fonts,
            tiles: Mutex::default(),
        })
    }

    /// The picture cropped, with its marks and its background: what is saved.
    pub fn flatten(&self, doc: &Doc, backdrop: Option<&RgbaImage>) -> RgbaImage {
        let kept = doc.kept();
        let mut canvas = Canvas::new(doc.backdrop.outer(kept, &doc.aspect), 1.0);
        if doc.backdrop.is_shown() {
            canvas.backdrop(doc, backdrop);
            canvas.clip(kept, doc.backdrop.corner(kept));
        }
        canvas.pixmap.draw_pixmap(
            -canvas.region.x as i32,
            -canvas.region.y as i32,
            self.picture.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            canvas.clip.as_ref(),
        );
        let measure = |text: &str, px| self.fonts.measure(text, px);
        for mark in doc.marks_in(kept, &measure) {
            self.draw_mark(&mut canvas, mark, doc.scale);
        }
        canvas.into_image()
    }

    /// Only the marks, on nothing, to go over the picture. Under a highlighter
    /// it holds the picture too, because that multiplies what it is on.
    pub fn render_marks(&self, layer: &Layer) -> RgbaImage {
        let doc = &layer.doc;
        let mut canvas = Canvas::new(layer.region, layer.pixels);
        if doc.marks.is_empty() {
            return canvas.into_image();
        }
        if layer.cropping {
            canvas.clip(doc.bounds(), 0.0);
        } else {
            canvas.clip(doc.kept(), doc.backdrop.corner(doc.kept()));
        }
        let measure = |text: &str, px| self.fonts.measure(text, px);
        for mark in doc.marks_in(layer.region, &measure) {
            self.draw_mark(&mut canvas, mark, doc.scale);
        }
        canvas.into_image()
    }

    fn draw_mark(&self, canvas: &mut Canvas, mark: &Mark, scale: f64) {
        let color = mark.style.color;
        let width = mark.line_width(scale);
        match &mark.shape {
            Shape::Segment { kind, from, to } => {
                if from == to {
                    return;
                }
                canvas.stroke(line(&[*from, *to]), color, width);
                if *kind == SegmentKind::Arrow {
                    let [left, right] = arrow_head(*from, *to, width);
                    canvas.stroke(line(&[left, *to, right]), color, width);
                }
            }
            Shape::Box { kind, from, to } => {
                let rect = Rect::between(*from, *to);
                match kind {
                    BoxKind::Rect => canvas.stroke(rounded(rect, 0.0), color, width),
                    BoxKind::Ellipse => canvas.stroke(ellipse(rect), color, width),
                    BoxKind::Pixelate => self.pixelate(canvas, rect),
                }
            }
            Shape::Stroke { kind, points } => {
                let points = smooth_points(points);
                let r = width / 2.0;
                match (kind, &points[..]) {
                    (_, []) => {}
                    (StrokeKind::Pen, [p]) => canvas.fill(circle(*p, r), color),
                    (StrokeKind::Pen, points) => canvas.stroke(line(points), color, width),
                    (StrokeKind::Highlighter, [p]) => {
                        let square = Rect::new(p.x - r, p.y - r, width, width);
                        self.highlight(canvas, rounded(square, 0.0), color);
                    }
                    (StrokeKind::Highlighter, points) => {
                        let stroke = Stroke {
                            line_cap: LineCap::Butt,
                            ..round_stroke(width)
                        };
                        let path =
                            line(points).and_then(|path| path.stroke(&stroke, canvas.pixels()));
                        self.highlight(canvas, path, color);
                    }
                }
            }
            Shape::Text { at, text } => {
                let px = text_px(mark.style.size, scale);
                for (i, text) in text.split('\n').enumerate() {
                    let y = at.y + (i as f64 + 0.5) * text_line_height(px);
                    let line = self.fonts.line(text, px);
                    let place = translation(at.x, y + line.middle);
                    let path = line.path.and_then(|path| path.transform(place));
                    canvas.stroke(path.clone(), color.contrast(), text_outline(px, scale));
                    canvas.fill(path, color);
                    for (x, y, image) in line.images {
                        canvas.image(&image, place.pre_translate(x, y), FilterQuality::Bilinear);
                    }
                }
            }
            Shape::Counter { at, value } => {
                let r = counter_radius(mark.style.size, scale);
                let contrast = color.contrast();
                canvas.fill(circle(*at, r), color);
                canvas.stroke(circle(*at, r), contrast, text_outline(r, scale));
                let label = value.to_string();
                let line = self
                    .fonts
                    .line(&label, r * if label.len() > 1 { 0.95 } else { 1.15 });
                let place = translation(at.x - line.width / 2.0, at.y + r * 0.04 + line.middle);
                canvas.fill(line.path.and_then(|path| path.transform(place)), contrast);
            }
        }
    }

    fn pixelate(&self, canvas: &mut Canvas, rect: Rect) {
        let (width, height) = (self.picture.width().into(), self.picture.height().into());
        let rect = rect.clamped(width, height);
        if rect.width < 1.0 || rect.height < 1.0 {
            return;
        }
        let tile = self.tile(rect);
        let block = pixel_block(rect) as f32;
        let paint = Paint {
            shader: Pattern::new(
                (*tile).as_ref(),
                SpreadMode::Pad,
                FilterQuality::Nearest,
                1.0,
                translation(rect.x, rect.y).pre_scale(block, block),
            ),
            ..Paint::default()
        };
        canvas.paint(rounded(rect, 0.0), &paint);
    }

    /// One pixel for each square of a pixelated `rect`: its mean.
    fn tile(&self, rect: Rect) -> Arc<Pixmap> {
        let mut tiles = self.tiles.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, tile)) = tiles.iter().find(|(key, _)| *key == rect) {
            return tile.clone();
        }
        let block = pixel_block(rect) as usize;
        let (left, top) = (rect.x as usize, rect.y as usize);
        let (width, height) = (rect.width as usize, rect.height as usize);
        let cols = width.div_ceil(block);
        let mut sums = vec![[0_u64; 5]; cols * height.div_ceil(block)];
        let stride = self.picture.width() as usize;
        for y in 0..height {
            let start = (top + y) * stride + left;
            for (x, pixel) in self.picture.pixels()[start..start + width]
                .iter()
                .enumerate()
            {
                let sum = &mut sums[y / block * cols + x / block];
                let pixel = pixel.demultiply();
                let channels = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha(), 1];
                for (sum, value) in sum.iter_mut().zip(channels) {
                    *sum += u64::from(value);
                }
            }
        }
        let means = sums.iter().flat_map(|sum| {
            let mean = |i: usize| (sum[i] as f64 / sum[4] as f64).round_ties_even() as u8;
            [mean(0), mean(1), mean(2), mean(3)]
        });
        let mut data: Vec<u8> = means.collect();
        premultiply(&mut data);
        let rows = height.div_ceil(block);
        let size = IntSize::from_wh(cols as u32, rows as u32).expect("the rect has pixels");
        let tile = Arc::new(Pixmap::from_vec(data, size).expect("a color for each square"));
        if tiles.len() == MAX_TILES {
            tiles.pop_front();
        }
        tiles.push_back((rect, tile.clone()));
        tile
    }

    /// Multiplies what is under `path`. Where the canvas lets the picture under
    /// it through, that counts too, and the result covers it.
    fn highlight(&self, canvas: &mut Canvas, path: Option<Path>, color: Color) {
        let Some(path) = path.and_then(|path| path.transform(canvas.to_pixels)) else {
            return;
        };
        let bounds = path.bounds();
        let (width, height) = (canvas.pixmap.width(), canvas.pixmap.height());
        let left = bounds.left().floor().max(0.0) as u32;
        let top = bounds.top().floor().max(0.0) as u32;
        let right = (bounds.right().ceil().max(0.0) as u32).min(width);
        let bottom = (bounds.bottom().ceil().max(0.0) as u32).min(height);
        if left >= right || top >= bottom {
            return;
        }
        let shift = Transform::from_translate(-(left as f32), -(top as f32));
        let (across, down) = (right - left, bottom - top);
        let (Some(mut mask), Some(mut under)) =
            (Mask::new(across, down), Pixmap::new(across, down))
        else {
            return;
        };
        mask.fill_path(&path, FillRule::Winding, true, shift);
        under.draw_pixmap(
            0,
            0,
            self.picture.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..PixmapPaint::default()
            },
            canvas.to_pixels.post_concat(shift),
            None,
        );
        let source = color.rgb().map(|channel| f32::from(channel) / 255.0);
        let clip = canvas.clip.as_ref().map(Mask::data);
        let pixels = canvas.pixmap.pixels_mut();
        for y in top..bottom {
            for x in left..right {
                let small = ((y - top) * across + x - left) as usize;
                let coverage = mask.data()[small];
                if coverage == 0 {
                    continue;
                }
                let at = (y * width + x) as usize;
                let clipped = clip.map_or(255, |clip| clip[at]);
                let coverage = f32::from(coverage) * f32::from(clipped) / (255.0 * 255.0);
                let old = channels(pixels[at]);
                let below = channels(under.pixels()[small]);
                let backdrop: [f32; 4] =
                    std::array::from_fn(|i| old[i] + (1.0 - old[3]) * below[i]);
                let alpha = HIGHLIGHTER_ALPHA + backdrop[3] * (1.0 - HIGHLIGHTER_ALPHA);
                let multiplied: [f32; 4] = std::array::from_fn(|i| {
                    if i == 3 {
                        return alpha;
                    }
                    source[i] * HIGHLIGHTER_ALPHA * (1.0 - backdrop[3])
                        + backdrop[i] * (1.0 - HIGHLIGHTER_ALPHA)
                        + source[i] * HIGHLIGHTER_ALPHA * backdrop[i]
                });
                pixels[at] = pixel(std::array::from_fn(|i| {
                    old[i] + (multiplied[i] - old[i]) * coverage
                }));
            }
        }
    }
}

/// The width of the line around text and counters.
pub fn text_outline(px: f64, scale: f64) -> f64 {
    (px * 0.12).max(scale)
}

struct Canvas {
    pixmap: Pixmap,
    region: Rect,
    /// From the picture's coordinates to the canvas's.
    to_pixels: Transform,
    clip: Option<Mask>,
}

impl Canvas {
    fn new(region: Rect, pixels: f64) -> Self {
        let side = |length: f64| round(length * pixels).clamp(1.0, MAX_SIDE);
        let (width, height) = (side(region.width), side(region.height));
        let to_pixels = Transform::from_scale(
            (width / region.width) as f32,
            (height / region.height) as f32,
        )
        .pre_translate(-region.x as f32, -region.y as f32);
        Self {
            pixmap: Pixmap::new(width as u32, height as u32).expect("the sides are in range"),
            region,
            to_pixels,
            clip: None,
        }
    }

    fn pixels(&self) -> f32 {
        self.to_pixels.sx
    }

    fn into_image(self) -> RgbaImage {
        let (width, height) = (self.pixmap.width(), self.pixmap.height());
        let mut data = self.pixmap.take();
        for pixel in data.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            if alpha != 0 && alpha != 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        RgbaImage::from_raw(width, height, data).expect("the pixmap has as many pixels")
    }

    fn clip(&mut self, rect: Rect, radius: f64) {
        let mut mask =
            Mask::new(self.pixmap.width(), self.pixmap.height()).expect("the canvas has pixels");
        if let Some(path) = rounded(rect, radius) {
            mask.fill_path(&path, FillRule::Winding, true, self.to_pixels);
        }
        self.clip = Some(mask);
    }

    fn paint(&mut self, path: Option<Path>, paint: &Paint) {
        if let Some(path) = path {
            let clip = self.clip.as_ref();
            self.pixmap
                .fill_path(&path, paint, FillRule::Winding, self.to_pixels, clip);
        }
    }

    fn fill(&mut self, path: Option<Path>, color: Color) {
        self.paint(path, &solid(color));
    }

    fn stroke(&mut self, path: Option<Path>, color: Color, width: f64) {
        if let Some(path) = path {
            self.pixmap.stroke_path(
                &path,
                &solid(color),
                &round_stroke(width),
                self.to_pixels,
                self.clip.as_ref(),
            );
        }
    }

    /// Draws `image` where `place` puts it in the picture.
    fn image(&mut self, image: &Pixmap, place: Transform, quality: FilterQuality) {
        self.pixmap.draw_pixmap(
            0,
            0,
            image.as_ref(),
            &PixmapPaint {
                quality,
                ..PixmapPaint::default()
            },
            self.to_pixels.pre_concat(place),
            self.clip.as_ref(),
        );
    }

    fn backdrop(&mut self, doc: &Doc, picture: Option<&RgbaImage>) {
        let backdrop = &doc.backdrop;
        if !backdrop.is_shown() {
            return;
        }
        let inner = doc.kept();
        let outer = backdrop.outer(inner, &doc.aspect);
        let has_picture = backdrop.image.as_ref().is_some_and(|path| !path.is_empty());
        match picture.filter(|_| has_picture) {
            Some(picture) => self.cover(outer, picture),
            None => {
                let shader = background(backdrop, outer);
                self.paint(
                    rounded(outer, 0.0),
                    &Paint {
                        shader,
                        ..Paint::default()
                    },
                );
            }
        }
        if backdrop.shadow > 0.0 {
            let radius = backdrop.corner(inner);
            self.shadow(inner, radius, outer, backdrop.shadow.min(1.0));
            self.fill(rounded(inner, radius), Color::BLACK);
        }
    }

    /// Fills `outer` with the middle of `picture`.
    fn cover(&mut self, outer: Rect, picture: &RgbaImage) {
        let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
        if picture.is_empty() {
            return;
        }
        let fill = (outer.width / width).max(outer.height / height);
        // Enlarging happens as it is drawn; that would skip pixels when making
        // it smaller.
        let shrink = (fill * f64::from(self.pixels())).min(1.0);
        let small = if shrink < 1.0 {
            let side = |length: f64| round(length * shrink).max(1.0) as u32;
            image::imageops::thumbnail(picture, side(width), side(height))
        } else {
            picture.clone()
        };
        let place = translation(
            outer.x + (outer.width - width * fill) / 2.0,
            outer.y + (outer.height - height * fill) / 2.0,
        )
        .pre_scale(
            (width * fill / f64::from(small.width())) as f32,
            (height * fill / f64::from(small.height())) as f32,
        );
        if let Some(small) = to_pixmap(small) {
            let paint = Paint {
                shader: Pattern::new(
                    small.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    1.0,
                    place,
                ),
                ..Paint::default()
            };
            self.paint(rounded(outer, 0.0), &paint);
        }
    }

    /// The blurred shadow of a rounded `inner`, as `shadowBlur` draws it.
    fn shadow(&mut self, inner: Rect, radius: f64, outer: Rect, opacity: f64) {
        let pixels = f64::from(self.pixels());
        let side = outer.width.min(outer.height) * pixels;
        let sigma = side * SHADOW_BLUR / 2.0;
        let drop = side * SHADOW_DROP;
        let alpha = (opacity * SHADOW_ALPHA) as f32;
        // Blurred this much, it can be worked out on fewer pixels.
        let step = (sigma / 4.0).floor().max(1.0);
        let area = Rect::new(
            (inner.x - self.region.x) * pixels,
            (inner.y - self.region.y) * pixels + drop,
            inner.width * pixels,
            inner.height * pixels,
        );
        let spread = area.inflated((sigma * 3.0).max(step));
        let (width, height) = (
            (spread.width / step).ceil() as usize,
            (spread.height / step).ceil() as usize,
        );
        let Some(mut mask) = Mask::new(width as u32, height as u32) else {
            return;
        };
        let to_grid = Transform::from_scale((1.0 / step) as f32, (1.0 / step) as f32)
            .pre_translate(-spread.x as f32, -spread.y as f32);
        if let Some(path) = rounded(area, radius * pixels) {
            mask.fill_path(&path, FillRule::Winding, true, to_grid);
        }
        let blurred = blur(mask.data(), width, height, sigma / step);

        // The two cells either side of a pixel's center, and how far it is
        // from the first.
        let cell = |pixel: usize, start: f64| {
            let at = (pixel as f64 + 0.5 - start) / step - 0.5;
            (at.floor() as i64, (at - at.floor()) as f32)
        };
        let value = |x: i64, y: i64| {
            let inside = (0..width as i64).contains(&x) && (0..height as i64).contains(&y);
            if inside {
                blurred[y as usize * width + x as usize]
            } else {
                0.0
            }
        };
        let columns: Vec<_> = (0..self.pixmap.width() as usize)
            .map(|x| cell(x, spread.x))
            .collect();
        for (y, row) in self
            .pixmap
            .pixels_mut()
            .chunks_exact_mut(columns.len())
            .enumerate()
        {
            let (gy, ty) = cell(y, spread.y);
            if gy < -1 || gy >= height as i64 {
                continue;
            }
            for (pixel_, &(gx, tx)) in row.iter_mut().zip(&columns) {
                let mix = |y| value(gx, y) * (1.0 - tx) + value(gx + 1, y) * tx;
                let shade = (mix(gy) * (1.0 - ty) + mix(gy + 1) * ty) * alpha;
                if shade > 0.0 {
                    let old = channels(*pixel_);
                    *pixel_ = pixel(std::array::from_fn(|i| {
                        old[i] * (1.0 - shade) + if i == 3 { shade } else { 0.0 }
                    }));
                }
            }
        }
    }
}

/// A Gaussian blur, 0 to 1.
fn blur(mask: &[u8], width: usize, height: usize, sigma: f64) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil() as usize;
    let weights: Vec<f64> = (0..=radius * 2)
        .map(|i| i as f64 - radius as f64)
        .map(|x| (-x * x / (2.0 * sigma * sigma).max(f64::EPSILON)).exp())
        .collect();
    let total: f64 = weights.iter().sum();
    let weights: Vec<f32> = weights.iter().map(|w| (w / total) as f32).collect();
    let pass = |from: &[f32], count: usize, length: usize, stride: usize, across: usize| {
        let mut to = vec![0.0; from.len()];
        for line in 0..count {
            for at in 0..length {
                let first = at.saturating_sub(radius);
                let last = (at + radius).min(length - 1);
                to[line * across + at * stride] = (first..=last)
                    .map(|i| from[line * across + i * stride] * weights[i + radius - at])
                    .sum();
            }
        }
        to
    };
    let start: Vec<f32> = mask.iter().map(|value| f32::from(*value) / 255.0).collect();
    let rows = pass(&start, height, width, 1, width);
    pass(&rows, width, height, width, 1)
}

fn background(backdrop: &Backdrop, outer: Rect) -> Shader<'static> {
    let color = |color: Color| {
        let [r, g, b] = color.rgb();
        tiny_skia::Color::from_rgba8(r, g, b, 255)
    };
    let first = backdrop.colors.first().copied().unwrap_or(Color::BLACK);
    let (from, to) = gradient_ends(backdrop.angle, outer);
    let last = backdrop.colors.len().saturating_sub(1).max(1);
    let stops = backdrop
        .colors
        .iter()
        .enumerate()
        .map(|(i, stop)| GradientStop::new(i as f32 / last as f32, color(*stop)))
        .collect();
    let gradient = (backdrop.colors.len() > 1).then(|| {
        LinearGradient::new(
            skia(from),
            skia(to),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        )
    });
    gradient
        .flatten()
        .unwrap_or(Shader::SolidColor(color(first)))
}

fn channels(pixel: PremultipliedColorU8) -> [f32; 4] {
    [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        .map(|channel| f32::from(channel) / 255.0)
}

fn pixel(channels: [f32; 4]) -> PremultipliedColorU8 {
    let [r, g, b, a] = channels.map(|channel| (channel * 255.0).round() as u8);
    PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a)
        .expect("no channel is over alpha")
}

pub(crate) fn premultiply(data: &mut [u8]) {
    for pixel in data.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
}

fn to_pixmap(image: RgbaImage) -> Option<Pixmap> {
    let size = IntSize::from_wh(image.width(), image.height())?;
    let mut data = image.into_raw();
    premultiply(&mut data);
    Pixmap::from_vec(data, size)
}

fn solid(color: Color) -> Paint<'static> {
    let [r, g, b] = color.rgb();
    let mut paint = Paint {
        blend_mode: BlendMode::SourceOver,
        ..Paint::default()
    };
    paint.set_color_rgba8(r, g, b, 255);
    paint
}

fn round_stroke(width: f64) -> Stroke {
    Stroke {
        width: width as f32,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

fn translation(x: f64, y: f64) -> Transform {
    Transform::from_translate(x as f32, y as f32)
}

fn skia(p: Point) -> tiny_skia::Point {
    tiny_skia::Point::from_xy(p.x as f32, p.y as f32)
}

fn line(points: &[Point]) -> Option<Path> {
    let (first, rest) = points.split_first()?;
    let mut path = PathBuilder::new();
    path.move_to(first.x as f32, first.y as f32);
    for p in rest {
        path.line_to(p.x as f32, p.y as f32);
    }
    path.finish()
}

fn rounded(rect: Rect, radius: f64) -> Option<Path> {
    /// How far a cubic's handles reach for a quarter of a circle.
    const ARC: f64 = 0.552_284_8;
    let (x0, y0) = (rect.x as f32, rect.y as f32);
    let (x1, y1) = (rect.right() as f32, rect.bottom() as f32);
    let r = radius as f32;
    let k = (radius * (1.0 - ARC)) as f32;
    let mut path = PathBuilder::new();
    if r <= 0.0 {
        path.move_to(x0, y0);
        path.line_to(x1, y0);
        path.line_to(x1, y1);
        path.line_to(x0, y1);
    } else {
        path.move_to(x0 + r, y0);
        path.line_to(x1 - r, y0);
        path.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + r);
        path.line_to(x1, y1 - r);
        path.cubic_to(x1, y1 - k, x1 - k, y1, x1 - r, y1);
        path.line_to(x0 + r, y1);
        path.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - r);
        path.line_to(x0, y0 + r);
        path.cubic_to(x0, y0 + k, x0 + k, y0, x0 + r, y0);
    }
    path.close();
    path.finish()
}

fn ellipse(rect: Rect) -> Option<Path> {
    let rect = tiny_skia::Rect::from_xywh(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    )?;
    PathBuilder::from_oval(rect)
}

fn circle(center: Point, r: f64) -> Option<Path> {
    ellipse(Rect::new(center.x - r, center.y - r, r * 2.0, r * 2.0))
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;
    use crate::{Size, Style, test_fonts};

    const RED: Color = Color(0xff3b30);
    const YELLOW: Color = Color(0xffcc00);

    fn gradient(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        })
    }

    fn white(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba([255; 4]))
    }

    fn renderer(picture: RgbaImage) -> Renderer {
        Renderer::new(picture, test_fonts()).unwrap()
    }

    fn doc(picture: &RgbaImage, shapes: impl IntoIterator<Item = (Color, Shape)>) -> Doc {
        let doc = Doc::new(picture.width(), picture.height(), 1.0);
        shapes.into_iter().fold(doc, |doc, (color, shape)| {
            let style = Style {
                color,
                size: Size::M,
            };
            doc.with_mark(Mark::new(style, shape))
        })
    }

    fn boxed(kind: BoxKind, rect: Rect) -> Shape {
        Shape::Box {
            kind,
            from: Point::new(rect.x, rect.y),
            to: Point::new(rect.right(), rect.bottom()),
        }
    }

    fn highlighter(from: Point, to: Point) -> Shape {
        Shape::Stroke {
            kind: StrokeKind::Highlighter,
            points: vec![from, to],
        }
    }

    fn assert_near(actual: &Rgba<u8>, expected: [u8; 4], by: u8) {
        let near = actual
            .0
            .iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= by);
        assert!(near, "{actual:?} is not {expected:?}");
    }

    #[test]
    fn keeps_every_pixel_of_a_picture_without_marks_and_of_its_crop() {
        let picture = gradient(300, 200);
        let doc = doc(&picture, []);
        let renderer = renderer(picture.clone());
        assert_eq!(renderer.flatten(&doc, None), picture);
        let cropped = doc.with_crop(Some(Rect::new(20.0, 30.0, 100.0, 50.0)));
        assert_eq!(
            renderer.flatten(&cropped.unwrap(), None),
            image::imageops::crop_imm(&picture, 20, 30, 100, 50).to_image()
        );
    }

    #[test]
    fn draws_a_rectangle_as_wide_as_its_line() {
        let picture = white(100, 100);
        let rect = boxed(BoxKind::Rect, Rect::new(20.0, 20.0, 60.0, 60.0));
        let out = renderer(picture.clone()).flatten(&doc(&picture, [(RED, rect)]), None);
        for x in 18..22 {
            assert_eq!(out.get_pixel(x, 50).0, [255, 59, 48, 255]);
        }
        for x in [17, 22, 50] {
            assert_eq!(out.get_pixel(x, 50).0, [255; 4]);
        }
    }

    #[test]
    fn pixelates_with_the_mean_of_each_square() {
        let picture = gradient(200, 200);
        let rect = boxed(BoxKind::Pixelate, Rect::new(10.0, 20.0, 100.0, 60.0));
        let out = renderer(picture.clone()).flatten(&doc(&picture, [(RED, rect)]), None);
        // Squares of 8: columns 10 to 17 have a mean of 13.5, which rounds to
        // the even 14.
        for (x, y) in [(10, 20), (17, 27)] {
            assert_eq!(out.get_pixel(x, y).0, [14, 24, 128, 255]);
        }
        assert_eq!(out.get_pixel(18, 20).0, [22, 24, 128, 255]);
        assert_eq!(out.get_pixel(9, 20), picture.get_pixel(9, 20));
        // The last ones are cut by the edge: 106 to 109 and 76 to 79.
        assert_eq!(out.get_pixel(109, 79).0, [108, 78, 128, 255]);
        assert_eq!(out.get_pixel(110, 79), picture.get_pixel(110, 79));
    }

    #[test]
    fn highlights_by_multiplying_what_is_under() {
        let picture = RgbaImage::from_fn(100, 100, |x, _| {
            Rgba(if x < 50 { [255; 4] } else { [0, 0, 0, 255] })
        });
        let shape = highlighter(Point::new(10.0, 50.0), Point::new(90.0, 50.0));
        let out = renderer(picture.clone()).flatten(&doc(&picture, [(YELLOW, shape)]), None);
        assert_near(out.get_pixel(30, 50), [255, 235, 153, 255], 1);
        assert_eq!(out.get_pixel(70, 50).0, [0, 0, 0, 255]);
        // Flat ends, 20 px wide.
        assert_eq!(out.get_pixel(8, 50).0, [255; 4]);
        assert_near(out.get_pixel(30, 41), [255, 235, 153, 255], 1);
        assert_eq!(out.get_pixel(30, 39).0, [255; 4]);
    }

    #[test]
    fn writes_text_and_counters_where_they_were_put() {
        let picture = white(200, 100);
        let shapes = [
            (
                RED,
                Shape::Text {
                    at: Point::new(10.0, 20.0),
                    text: "HI".into(),
                },
            ),
            (
                RED,
                Shape::Counter {
                    at: Point::new(150.0, 50.0),
                    value: 1,
                },
            ),
        ];
        let out = renderer(picture.clone()).flatten(&doc(&picture, shapes), None);
        let red = |x0, y0, x1, y1| {
            let mut found = None::<(u32, u32, u32, u32)>;
            for (x, y, pixel) in out.enumerate_pixels() {
                if (x0..x1).contains(&x) && (y0..y1).contains(&y) && pixel.0 == [255, 59, 48, 255] {
                    let (l, t, r, b) = found.unwrap_or((x, y, x, y));
                    found = Some((l.min(x), t.min(y), r.max(x), b.max(y)));
                }
            }
            found.expect("something red")
        };
        // Capitals of 16 px in a line of 26.4 px from 20.
        let (left, top, right, bottom) = red(0, 0, 100, 100);
        assert!((10..14).contains(&left) && (26..38).contains(&right));
        assert!((13..=17).contains(&(bottom - top + 1)));
        assert!((23..=28).contains(&top));
        assert_eq!(red(120, 0, 200, 100), (137, 37, 162, 62));
        let digit = (145..155).any(|x| out.get_pixel(x, 50).0 == [255; 4]);
        assert!(digit);
    }

    #[test]
    fn draws_a_background_with_a_shadow_and_round_corners() {
        let picture = RgbaImage::from_pixel(400, 300, Rgba([0, 0, 255, 255]));
        let mut doc = doc(&picture, []);
        doc.backdrop = Backdrop {
            colors: vec![Color::WHITE],
            padding: 0.1,
            radius: 0.1,
            shadow: 1.0,
            ..Backdrop::default()
        };
        let out = renderer(picture).flatten(&doc, None);
        // 300 * 0.1 / 0.8 around it.
        assert_eq!(out.dimensions(), (475, 375));
        assert_eq!(out.get_pixel(237, 187).0, [0, 0, 255, 255]);
        let red = |x, y| out.get_pixel(x, y)[0];
        // Outside the round corner, over the shadow.
        assert!((60..250).contains(&red(39, 39)));
        // On the middle of an edge a blur is half as dark; the drop moves it.
        assert!(red(237, 340) < red(237, 36));
        assert!(red(237, 340) < red(237, 350));
        assert_near(out.get_pixel(0, 0), [255; 4], 2);
        let beside = f64::from(red(36, 187)) / 255.0;
        assert!((beside - (1.0 - 0.6 * 0.49)).abs() < 0.02, "{beside}");
    }

    #[test]
    fn runs_a_gradient_across_the_background() {
        let picture = white(100, 100);
        let mut doc = doc(&picture, []);
        doc.backdrop = Backdrop {
            colors: vec![Color::BLACK, RED],
            angle: 90.0,
            padding: 0.25,
            ..Backdrop::default()
        };
        let out = renderer(picture).flatten(&doc, None);
        assert_eq!(out.width(), 200);
        assert_near(out.get_pixel(0, 5), [0, 0, 0, 255], 2);
        assert_near(out.get_pixel(100, 5), [128, 30, 24, 255], 2);
        assert_near(out.get_pixel(199, 5), [255, 59, 48, 255], 2);
    }

    #[test]
    fn covers_the_background_with_the_middle_of_a_picture() {
        let picture = white(100, 100);
        let mut doc = doc(&picture, []);
        doc.backdrop = Backdrop {
            image: Some("beach.png".into()),
            padding: 0.25,
            ..Backdrop::default()
        };
        // Red, green and blue; only the green third fits.
        let beach = RgbaImage::from_fn(1200, 400, |x, _| {
            let mut pixel = [0, 0, 0, 255];
            pixel[x as usize / 400] = 255;
            Rgba(pixel)
        });
        let renderer = renderer(picture);
        let out = renderer.flatten(&doc, Some(&beach));
        for x in [2, 100, 197] {
            assert_eq!(out.get_pixel(x, 5).0, [0, 255, 0, 255]);
        }
        // The picture could not be read.
        assert_eq!(
            renderer.flatten(&doc, None).get_pixel(5, 5).0,
            [0, 0, 0, 255]
        );
    }

    #[test]
    fn the_layers_over_each_other_are_the_flattened_picture() {
        let picture = gradient(200, 150);
        let (from, to) = (Point::new(20.0, 30.0), Point::new(180.0, 120.0));
        let shapes = [
            (
                RED,
                boxed(BoxKind::Ellipse, Rect::new(30.0, 30.0, 120.0, 80.0)),
            ),
            (YELLOW, highlighter(from, to)),
            (
                RED,
                Shape::Segment {
                    kind: SegmentKind::Arrow,
                    from,
                    to,
                },
            ),
        ];
        let mut doc = doc(&picture, shapes);
        doc.backdrop = Backdrop::default().with_colors(&[RED, YELLOW]);
        let doc = Arc::new(doc);
        let renderer = renderer(picture.clone());
        let flat = renderer.flatten(&doc, None);

        let layer = |region| Layer {
            doc: doc.clone(),
            region,
            pixels: 1.0,
            cropping: false,
        };
        let outer = doc.backdrop.outer(doc.kept(), &doc.aspect);
        let mut out = render_backdrop(&layer(outer), None);
        assert_eq!(out.dimensions(), flat.dimensions());
        let (x, y) = (-outer.x as i64, -outer.y as i64);
        image::imageops::overlay(&mut out, &picture, x, y);
        let marks = renderer.render_marks(&layer(doc.kept()));
        assert_eq!(marks.get_pixel(5, 140).0, [0; 4]);
        image::imageops::overlay(&mut out, &marks, x, y);
        for (x, y, pixel) in flat.enumerate_pixels() {
            // Not the picture's corners, which its own view rounds.
            let corner = |value: u32, length: f64, start: f64| {
                let value = f64::from(value) + start;
                value < 6.0 || value > length - 6.0
            };
            if corner(x, 200.0, outer.x) && corner(y, 150.0, outer.y) {
                continue;
            }
            assert_near(out.get_pixel(x, y), pixel.0, 2);
        }
    }

    #[test]
    fn draws_a_part_scaled() {
        let picture = white(100, 100);
        let doc = Arc::new(doc(
            &picture,
            [(RED, boxed(BoxKind::Rect, Rect::new(20.0, 20.0, 60.0, 60.0)))],
        ));
        let renderer = renderer(picture);
        let layer = Layer {
            region: Rect::new(10.0, 10.0, 50.0, 25.0),
            pixels: 2.0,
            cropping: false,
            doc,
        };
        let marks = renderer.render_marks(&layer);
        assert_eq!(marks.dimensions(), (100, 50));
        assert_eq!(marks.get_pixel(17, 40).0, [255, 59, 48, 255]);
        assert_eq!(marks.get_pixel(14, 40).0, [0; 4]);
    }
}
