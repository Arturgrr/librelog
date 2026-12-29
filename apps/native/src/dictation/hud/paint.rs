//! The scope's plate and its two traces as anti-aliased strokes, drawn into a
//! small picture for each frame. It is the shader of the current app's page
//! (`apps/desktop/src/dictation/hud/shader.ts`), whose plate follows Hex's
//! `src/rune_hud.wgsl` (MIT, © 2026 Christopher Langton) without the notch
//! island: GPUI takes no shaders from an app, and the plate is small enough to
//! draw here. Positions are in points from the picture's middle, y down.

use image::{Frame, RgbaImage};

use super::scope::{HEIGHT, LINE_WIDTH, Line, SAMPLES, SPAN, Scope};

type Rgb = [f32; 3];

/// What a frame draws, in points: the plate at its widest with its shadow.
pub const CANVAS: (f32, f32) = (176., 80.);

/// The HUD's colours, sRGB, from the graphite design tokens
/// (`packages/design-system/src/tokens.css`).
#[derive(Clone, Copy)]
pub struct Palette {
    /// The text colour, or the colour the person chose for the line.
    pub strong: Rgb,
    faint: Rgb,
    danger: Rgb,
    pub plate: Rgb,
    pub rim: (Rgb, f32),
    shadow: (Rgb, f32),
}

fn hex(value: u32) -> Rgb {
    [16, 8, 0].map(|shift| (value >> shift & 0xff) as f32 / 255.)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

impl Palette {
    pub fn new(dark: bool, accent: Option<u32>) -> Self {
        let (strong, faint, danger, plate, rim, shadow) = if dark {
            (0xfafafa, 0x5c5c5c, 0xf17471, 0x191919, (1., 0.16), 0.45)
        } else {
            (0x161616, 0xaeaeae, 0xb82d35, 0xffffff, (0., 0.12), 0.12)
        };
        Self {
            strong: hex(accent.unwrap_or(strong)),
            faint: hex(faint),
            danger: hex(danger),
            plate: hex(plate),
            rim: ([rim.0; 3], rim.1),
            shadow: ([0.; 3], shadow),
        }
    }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn rounded_box(x: f32, y: f32, half: (f32, f32), radius: f32) -> f32 {
    let (x, y) = (x.abs() - half.0 + radius, y.abs() - half.1 + radius);
    x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - radius
}

fn coverage(distance: f32, softness: f32) -> f32 {
    smoothstep(softness, -softness, distance)
}

/// A premultiplied colour that others go over.
#[derive(Clone, Copy, Default)]
struct Pixel {
    color: Rgb,
    alpha: f32,
}

impl Pixel {
    fn cover(&mut self, color: Rgb, alpha: f32) {
        let alpha = alpha.clamp(0., 1.);
        self.color = std::array::from_fn(|i| color[i] * alpha + self.color[i] * (1. - alpha));
        self.alpha = alpha + self.alpha * (1. - alpha);
    }

    /// As GPUI's pictures are: blue first, and not premultiplied.
    fn bytes(self, opacity: f32) -> [u8; 4] {
        let [r, g, b] = self.color.map(|part| part / self.alpha.max(1e-6));
        [b, g, r, self.alpha * opacity].map(|part| (part * 255.).round().clamp(0., 255.) as u8)
    }
}

struct Plate {
    half: (f32, f32),
    radius: f32,
    aa: f32,
    palette: Palette,
}

impl Plate {
    /// The plate with its shadow and its rim, and how much of the strokes shows.
    fn at(&self, x: f32, y: f32) -> (Pixel, f32) {
        let mut pixel = Pixel::default();
        // A soft drop shadow 4 pt below.
        let shadow = rounded_box(x, y - 4., self.half, self.radius);
        let (color, alpha) = self.palette.shadow;
        pixel.cover(color, alpha * (0.5 - 0.5 * (shadow / 7.).tanh()));
        let distance = rounded_box(x, y, self.half, self.radius);
        let shape = coverage(distance, self.aa);
        pixel.cover(self.palette.plate, shape);
        let (color, alpha) = self.palette.rim;
        pixel.cover(color, alpha * coverage(distance.abs() - 0.25, self.aa));
        // The strokes thin out before the plate's edge.
        (pixel, shape * smoothstep(2., 7., -distance))
    }
}

/// How far (x, y) is from the nearest of the segments around it, and the
/// intensity there.
fn nearest(line: &Line, around: std::ops::Range<usize>, x: f32, y: f32) -> (f32, f32) {
    const STEP: f32 = 2. * SPAN as f32 / (SAMPLES - 1) as f32;
    let mut best = (f32::MAX, 0.);
    for s in around {
        let (from, to) = (line[s], line[s + 1]);
        let (dx, dy) = (x + SPAN as f32 - s as f32 * STEP, y - from.0);
        let rise = to.0 - from.0;
        let t = ((dx * STEP + dy * rise) / (STEP * STEP + rise * rise)).clamp(0., 1.);
        let distance = (dx - STEP * t).hypot(dy - rise * t);
        if distance < best.0 {
            best = (distance, from.1 + (to.1 - from.1) * t);
        }
    }
    best
}

/// Draws the scope with `density` pixels a point.
pub fn draw(scope: &Scope, palette: Palette, density: f32, opacity: f32) -> Frame {
    let pose = scope.pose();
    let (width, height) = (CANVAS.0 * density, CANVAS.1 * density);
    let (width, height) = (width.round() as u32, height.round() as u32);
    let mut picture = RgbaImage::new(width, height);
    let opacity = opacity * pose.opacity as f32;
    if opacity <= 0. {
        return Frame::new(picture);
    }
    let line = mix(palette.strong, palette.faint, pose.cool as f32);
    let line = mix(line, palette.danger, pose.fail as f32);
    let light = mix(palette.strong, palette.danger, pose.fail as f32);
    let scale = pose.scale as f32;
    let pixel = 1. / (density * scale);
    let half = (pose.width as f32 / 2., HEIGHT as f32 / 2.);
    let plate = Plate {
        half,
        radius: half.1,
        aa: pixel * 0.75 + pose.softness as f32 * 0.72,
        palette,
    };
    let straight = half.0 - plate.radius;
    let spacing = 2. * SPAN as f32 / (SAMPLES - 1) as f32;
    // The segments near each column, and how high and low each trace goes there.
    let columns: Vec<_> = (0..width)
        .map(|column| {
            let x = (column as f32 + 0.5 - width as f32 / 2.) * pixel;
            let near = ((x + SPAN as f32) / spacing).floor() as i32;
            let start = (near - 3).clamp(0, SAMPLES as i32 - 1) as usize;
            let end = (near + 4).clamp(0, SAMPLES as i32 - 1) as usize;
            let reach = [0, 1].map(|k| {
                scope.lines[k][start..=end]
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(low, high), (y, _)| {
                        (low.min(*y), high.max(*y))
                    })
            });
            (x, start..end, reach)
        })
        .collect();
    for row in 0..height {
        let y = (row as f32 + 0.5 - height as f32 / 2.) * pixel;
        // Between its round ends the plate is the same along a row.
        let middle = plate.at(0., y);
        for (column, (x, around, reach)) in columns.iter().enumerate() {
            let (mut pixel, inside) = if x.abs() <= straight {
                middle
            } else {
                plate.at(*x, y)
            };
            if inside > 0. {
                // The back trace first, a little thinner and fainter.
                for (k, thick, strength) in [(1, 0.4, 0.5), (0, 0.5, 1.)] {
                    let thick = LINE_WIDTH as f32 * thick;
                    let (low, high) = reach[k];
                    if around.is_empty()
                        || y < low - thick - plate.aa
                        || y > high + thick + plate.aa
                    {
                        continue;
                    }
                    let (distance, intensity) = nearest(&scope.lines[k], around.clone(), *x, y);
                    let alpha = intensity.min(1.)
                        * strength
                        * inside
                        * coverage(distance - thick, plate.aa);
                    pixel.cover(mix(line, light, smoothstep(0.5, 1.1, intensity)), alpha);
                }
            }
            picture.put_pixel(column as u32, row, image::Rgba(pixel.bytes(opacity)));
        }
    }
    Frame::new(picture)
}
