// Deterministic, CPU-rendered review images: red ink and numbered badges on key frames, and the
// contact sheet. Ported from Hex (MIT, © 2026 Christopher Langton) at `3dc7f538`:
// `crates/capture/src/render.rs`, with the portable 5×7 digits in place of CoreText and without
// pins, lasers, clicks and swipes; the rings and trails of gestures and the details are
// Librelog's.

use crate::model::*;
use crate::sketch::{FreehandOptions, freehand_outline, marks_on};

type Color = [u8; 4];
/// `#ff3b30`.
const RED: Color = [255, 59, 48, 255];
/// `#0a84ff`: what the pointer did, never an ink colour, so the two can't be mistaken.
const POINTER: Color = [10, 132, 255, 255];
const POINTER_EDGE: Color = [255, 255, 255, 235];

/// `#rrggbb` as an ink colour; `None` for anything else.
pub fn parse_color(text: &str) -> Option<[u8; 4]> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b, 255])
}

/// Encodes `frame` as an 8-bit RGBA PNG, fast compression.
pub fn encode_png(frame: &RgbaFrame) -> Result<Vec<u8>, crate::Error> {
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)
        .and_then(|n| n.checked_mul(4));
    if frame.width == 0 || frame.height == 0 || expected != Some(frame.rgba.len()) {
        return Err(crate::Error::InvalidFrame {
            width: frame.width,
            height: frame.height,
            len: frame.rgba.len(),
        });
    }
    let mut bytes = Vec::with_capacity((frame.rgba.len() / 8).max(16_384));
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    );
    image::ImageEncoder::write_image(
        encoder,
        &frame.rgba,
        frame.width,
        frame.height,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(bytes)
}

/// Decodes a PNG of any color type and bit depth into 8-bit RGBA, `t_ms` 0.
pub fn decode_png(bytes: &[u8]) -> Result<RgbaFrame, crate::Error> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.into_rgba8();
    let (width, height) = image.dimensions();
    Ok(RgbaFrame::new(0, width, height, image.into_raw()))
}

/// Box-filtered copy at most `max_w` wide, by a whole factor: a cheap way to make candidate
/// frames from full-size ones.
pub fn downscale(frame: &RgbaFrame, max_w: u32) -> RgbaFrame {
    let f = frame.width.div_ceil(max_w.max(1)).max(1);
    if f == 1 {
        return frame.clone();
    }
    let (w, h) = (frame.width / f, frame.height / f);
    let mut rgba = vec![0_u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0_u32; 4];
            for dy in 0..f {
                let row = ((y * f + dy) * frame.width + x * f) as usize * 4;
                for px in frame.rgba[row..row + f as usize * 4].chunks_exact(4) {
                    for (a, v) in acc.iter_mut().zip(px) {
                        *a += u32::from(*v);
                    }
                }
            }
            let i = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                rgba[i + c] = (acc[c] / (f * f)) as u8;
            }
        }
    }
    RgbaFrame::new(frame.t_ms, w, h, rgba)
}

fn solid(width: u32, height: u32, color: Color) -> RgbaFrame {
    let mut rgba = vec![0; width as usize * height as usize * 4];
    for p in rgba.as_chunks_mut::<4>().0 {
        p.copy_from_slice(&color);
    }
    RgbaFrame::new(0, width, height, rgba)
}

/// Source-over, retaining straight alpha even when the input is transparent.
fn blend(frame: &mut RgbaFrame, x: i32, y: i32, color: Color, coverage: f32) {
    if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 {
        return;
    }
    let i = (y as usize * frame.width as usize + x as usize) * 4;
    let Some(dst) = frame.rgba.get_mut(i..i + 4) else {
        return;
    };
    let a = (color[3] as f32 / 255.0 * coverage).clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out = a + da * (1.0 - a);
    for c in 0..3 {
        dst[c] = ((color[c] as f32 * a + dst[c] as f32 * da * (1.0 - a)) / out).round() as u8;
    }
    dst[3] = (out * 255.0).round() as u8;
}

fn rounded_distance(x: f32, y: f32, rect: [f32; 4], radius: f32) -> f32 {
    let [left, top, width, height] = rect;
    let r = radius.max(0.0).min(width * 0.5).min(height * 0.5);
    let qx = (x - left - width * 0.5).abs() - width * 0.5 + r;
    let qy = (y - top - height * 0.5).abs() - height * 0.5 + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn rounded(frame: &mut RgbaFrame, rect: [f32; 4], radius: f32, color: Color) {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let left = (x.floor() as i32 - 1).max(0);
    let right = ((x + w).ceil() as i32 + 1).min(frame.width as i32);
    if left >= right {
        return;
    }
    let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);
    for py in (y.floor() as i32 - 1).max(0)..((y + h).ceil() as i32 + 1).min(frame.height as i32) {
        // Only fully covered, opaque pixels can bypass source-over. Keep the
        // original distance/coverage calculation on all antialiased edges.
        let (start, end) =
            if color[3] == 255 && py >= y.ceil() as i32 && py < (y + h).floor() as i32 {
                let inset = if py >= (y + r).ceil() as i32 && py < (y + h - r).floor() as i32 {
                    0.0
                } else {
                    r
                };
                let start = ((x + inset).ceil() as i32).clamp(left, right);
                let end = ((x + w - inset).floor() as i32).clamp(start, right);
                (start, end)
            } else {
                (left, left)
            };
        let row = py as usize * frame.width as usize * 4;
        for pixel in frame.rgba[row + start as usize * 4..row + end as usize * 4]
            .as_chunks_mut::<4>()
            .0
        {
            pixel.copy_from_slice(&color);
        }
        for px in (left..start).chain(end..right) {
            let coverage = (0.5 - rounded_distance(px as f32 + 0.5, py as f32 + 0.5, rect, radius))
                .clamp(0.0, 1.0);
            blend(frame, px, py, color, coverage);
        }
    }
}
/// Four vertical subpixel scanlines, with exact horizontal span coverage.
fn polygon(frame: &mut RgbaFrame, points: &[[f32; 2]], color: Color) {
    if points.len() < 3 || points.iter().flatten().any(|v| !v.is_finite()) {
        return;
    }
    let top = points
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0) as usize;
    let bottom = points
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .min(frame.height as f32)
        .max(0.0) as usize;
    let left = points
        .iter()
        .map(|p| p[0])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0)
        .min(frame.width as f32) as usize;
    let right = points
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .max(0.0)
        .min(frame.width as f32) as usize;
    if right <= left {
        return;
    }
    let mut coverage = vec![0.0f32; right - left];
    let mut crossings: Vec<(f32, i32)> = Vec::with_capacity(points.len());
    for y in top..bottom {
        coverage.fill(0.0);
        for sample in 0..4 {
            let sy = y as f32 + (sample as f32 + 0.5) / 4.0;
            crossings.clear();
            for i in 0..points.len() {
                let a = points[i];
                let b = points[(i + 1) % points.len()];
                if a[1] <= sy && b[1] > sy {
                    let x = a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    crossings.push((x, 1));
                } else if b[1] <= sy && a[1] > sy {
                    let x = a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    crossings.push((x, -1));
                }
            }
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0_i32;
            let mut span_start = 0.0_f32;
            for &(x, dir) in &crossings {
                if winding == 0 {
                    span_start = x;
                }
                winding += dir;
                if winding == 0 {
                    let a = span_start.max(left as f32);
                    let b = x.min(right as f32);
                    if b > a {
                        for px in a.floor() as usize..(b.ceil() as usize).min(right) {
                            coverage[px - left] +=
                                ((px as f32 + 1.0).min(b) - (px as f32).max(a)).max(0.0) * 0.25;
                        }
                    }
                }
            }
        }
        for (x, &c) in coverage.iter().enumerate() {
            blend(frame, (left + x) as i32, y as i32, color, c);
        }
    }
}

/// The ink's width for a frame of `w × h` pixels. Tuned for ~1280×800 screen frames.
fn ink_size(w: f32, h: f32) -> f32 {
    let k = (w.min(h) / 800.0).max(w.max(h) / 1280.0).clamp(1.0, 2.0);
    (w.min(h) * 0.0065).clamp(4.2, 6.0) * k
}

/// Draws the ink a keyframe shows onto `frame` (which should be what was on screen at
/// `keyframe.t`, at any size): every stroke of the marks it shows (`marks_on`), whole; for a
/// keyframe without marks, the strokes on screen at its time, as far as they were drawn. Also
/// notes whether the badge must dodge ink in the top-left corner. `color` is `#rrggbb`, red when
/// absent.
pub fn draw_ink(
    frame: &mut RgbaFrame,
    keyframe: &Keyframe,
    strokes: &[Stroke],
    marks: &[Mark],
    color: Option<&str>,
) {
    let color = color.and_then(parse_color).unwrap_or(RED);
    frame.t_ms = keyframe.t;
    let w = frame.width as f32;
    let h = frame.height as f32;
    if w == 0.0 || h == 0.0 {
        return;
    }
    let size = ink_size(w, h);
    // A mark keyframe shows every mark drawn on its screen.
    let shown = marks_on(keyframe, marks);
    let active = |index: usize, stroke: &Stroke| {
        shown.iter().any(|m| m.strokes.contains(&index))
            || (shown.is_empty()
                && stroke.t0 <= keyframe.t
                && keyframe.t.saturating_sub(stroke.t1) <= MARK_GAP_MS)
    };
    for (index, stroke) in strokes.iter().enumerate() {
        if !active(index, stroke) {
            continue;
        }
        let belongs = !shown.is_empty();
        let points: Vec<[f32; 2]> = stroke
            .timed_points()
            .into_iter()
            .filter(|&(_, _, t)| belongs || t <= keyframe.t)
            .map(|(x, y, _)| [x * w, y * h])
            .collect();
        if !points.is_empty() {
            let outline = freehand_outline(
                &points,
                &FreehandOptions {
                    size,
                    ..Default::default()
                },
            );
            polygon(frame, &outline, color);
        }
    }

    frame.badge_top_right = strokes.iter().enumerate().any(|(index, s)| {
        active(index, s)
            && s.timed_points()
                .into_iter()
                .any(|(x, y, t)| t <= keyframe.t && in_top_left([x, y]))
    });
}

/// Under the badge, which moves to the other corner then.
fn in_top_left([x, y]: [f32; 2]) -> bool {
    x < 0.30 && y < 0.18
}

/// Draws the gestures a keyframe shows over [`draw_ink`]'s ink, in blue: a click as a ring round
/// a dot (two rings when repeated), pointing as its trail ending in a halo, a rest as a ring.
pub fn draw_gestures(frame: &mut RgbaFrame, keyframe: &Keyframe, gestures: &[Gesture]) {
    let (w, h) = (frame.width as f32, frame.height as f32);
    if w == 0.0 || h == 0.0 {
        return;
    }
    let line = ink_size(w, h) * 0.6;
    let radius = line * 5.0;
    for gesture in gestures
        .iter()
        .filter(|g| g.frame.as_deref() == Some(keyframe.file.as_str()))
    {
        let (x, y) = (gesture.at[0] * w, gesture.at[1] * h);
        match gesture.kind {
            GestureKind::Click => {
                ring(frame, x, y, radius, line);
                if gesture.count > 1 {
                    ring(frame, x, y, radius * 1.7, line);
                }
                disc(frame, x, y, line, POINTER);
            }
            GestureKind::Point => {
                let points: Vec<[f32; 2]> = gesture
                    .path
                    .chunks_exact(3)
                    .map(|p| {
                        [
                            p[0] as f32 / SCALE as f32 * w,
                            p[1] as f32 / SCALE as f32 * h,
                        ]
                    })
                    .collect();
                let outline = freehand_outline(
                    &points,
                    &FreehandOptions {
                        size: line * 2.0,
                        ..Default::default()
                    },
                );
                polygon(frame, &outline, [POINTER[0], POINTER[1], POINTER[2], 150]);
                disc(
                    frame,
                    x,
                    y,
                    radius * 1.7,
                    [POINTER[0], POINTER[1], POINTER[2], 60],
                );
                ring(frame, x, y, radius * 1.7, line);
            }
            GestureKind::Rest => ring(frame, x, y, radius * 1.3, line),
        }
        frame.badge_top_right |= in_top_left(gesture.at);
    }
}

fn disc(frame: &mut RgbaFrame, x: f32, y: f32, radius: f32, color: Color) {
    let side = radius * 2.0;
    rounded(frame, [x - radius, y - radius, side, side], radius, color);
}

/// A blue circle with a light edge on both sides, to show on any screen.
fn ring(frame: &mut RgbaFrame, x: f32, y: f32, radius: f32, line: f32) {
    let edge = (line * 0.35).max(1.0);
    let reach = radius + line * 0.5 + edge + 1.0;
    let (left, right) = ((x - reach).floor() as i32, (x + reach).ceil() as i32);
    let (top, bottom) = ((y - reach).floor() as i32, (y + reach).ceil() as i32);
    for py in top.max(0)..bottom.min(frame.height as i32) {
        for px in left.max(0)..right.min(frame.width as i32) {
            let from = ((px as f32 + 0.5 - x).hypot(py as f32 + 0.5 - y) - radius).abs();
            blend(frame, px, py, POINTER_EDGE, line * 0.5 + edge - from + 0.5);
            blend(frame, px, py, POINTER, line * 0.5 - from + 0.5);
        }
    }
}

/// How much of a side the detail reaches past what it is of, on each side.
const DETAIL_MARGIN: f32 = 0.05;
/// The least of a side a detail shows, so what surrounds a click is in it.
const DETAIL_MIN_SIDE: f32 = 0.24;
/// A detail larger than this share of the frame shows nothing the frame doesn't.
const DETAIL_MAX_AREA: f32 = 0.45;

/// The part of `frame` its marks and gestures are in, at the frame's own resolution: a model sees
/// a large frame shrunk, where small text is lost. `None` when nothing is marked on it or the
/// part is most of the frame. Far-apart ones that don't fit together are left out, the marks and
/// what was spoken of first.
pub fn detail_of(
    frame: &RgbaFrame,
    keyframe: &Keyframe,
    marks: &[Mark],
    gestures: &[Gesture],
) -> Option<RgbaFrame> {
    let mut boxes: Vec<[f32; 4]> = marks_on(keyframe, marks)
        .iter()
        .map(|m| m.box_norm)
        .collect();
    let mut shown: Vec<&Gesture> = gestures
        .iter()
        .filter(|g| g.frame.as_deref() == Some(keyframe.file.as_str()))
        .collect();
    shown.sort_by_key(|g| (g.kind != GestureKind::Point, g.said.is_none(), g.t0));
    boxes.extend(shown.iter().map(|g| [g.at[0], g.at[1], g.at[0], g.at[1]]));
    let mut boxes = boxes.into_iter();
    let mut around = boxes.next()?;
    let mut part = detail_rect(around);
    if area(part) > DETAIL_MAX_AREA {
        return None;
    }
    for next in boxes {
        let joined = [
            around[0].min(next[0]),
            around[1].min(next[1]),
            around[2].max(next[2]),
            around[3].max(next[3]),
        ];
        let rect = detail_rect(joined);
        if area(rect) <= DETAIL_MAX_AREA {
            (around, part) = (joined, rect);
        }
    }
    crop(frame, part)
}

fn area([x0, y0, x1, y1]: [f32; 4]) -> f32 {
    (x1 - x0) * (y1 - y0)
}

/// `around` with its margin, at least the smallest detail, kept on the frame by moving it.
fn detail_rect(around: [f32; 4]) -> [f32; 4] {
    let span = |lo: f32, hi: f32| {
        let side = (hi - lo + 2.0 * DETAIL_MARGIN).clamp(DETAIL_MIN_SIDE, 1.0);
        let start = ((lo + hi - side) * 0.5).clamp(0.0, 1.0 - side);
        (start, start + side)
    };
    let ((x0, x1), (y0, y1)) = (span(around[0], around[2]), span(around[1], around[3]));
    [x0, y0, x1, y1]
}

fn crop(frame: &RgbaFrame, [x0, y0, x1, y1]: [f32; 4]) -> Option<RgbaFrame> {
    let span = |lo: f32, hi: f32, size: u32| {
        let lo = (lo * size as f32).floor() as u32;
        let hi = ((hi * size as f32).ceil() as u32).min(size);
        (hi > lo).then_some((lo as usize, hi as usize))
    };
    let (left, right) = span(x0, x1, frame.width)?;
    let (top, bottom) = span(y0, y1, frame.height)?;
    let stride = frame.width as usize * 4;
    let mut rgba = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for row in top..bottom {
        rgba.extend_from_slice(
            frame
                .rgba
                .get(row * stride + left * 4..row * stride + right * 4)?,
        );
    }
    Some(RgbaFrame::new(
        frame.t_ms,
        (right - left) as u32,
        (bottom - top) as u32,
        rgba,
    ))
}

/// Draws the keyframe's number in its corner, sized to the frame: top-left, or top-right when
/// [`draw_ink`] or [`draw_gestures`] drew there.
pub fn draw_badge(frame: &mut RgbaFrame, keyframe: &Keyframe) {
    let w = frame.width as f32;
    let h = frame.height as f32;
    if w == 0.0 || h == 0.0 {
        return;
    }
    let badge_k = (h / 480.0).min(w / 280.0).max(0.45);
    let dodge = frame.badge_top_right;
    draw_keyframe_badge(frame, [0.0, 0.0, w, h], keyframe, badge_k, dodge);
}

/// Where the vertical middle of a digit sits below the top of a text mask, as a fraction of the
/// font size (the 5×7 digits).
const DIGIT_MIDDLE: f32 = 0.5;

/// The keyframe's number, bold black on a small white rounded square with a thin dark ring,
/// inset from the top-left corner of `rect` (top-right when ink is there). `k` scales it: 1 is a
/// 24 px square. A shaped container keeps a model from reading it as a number on the screen,
/// and summary.md carries the time.
fn draw_keyframe_badge(
    dst: &mut RgbaFrame,
    rect: [f32; 4],
    keyframe: &Keyframe,
    k: f32,
    dodge: bool,
) {
    let [rx, ry, rw, rh] = rect;
    if rw <= 0.0 || rh <= 0.0 {
        return;
    }
    let k = k.max(0.45);
    let label = keyframe.index.to_string();
    let size = 16.0 * k;
    let text_w = text_width(&label, size);
    let h = size * 1.5;
    let w = (text_w + size * 0.62).max(h);
    let inset = 5.0 * k;
    let ring = (1.4 * k).max(1.0);
    let radius = size * 0.3;
    let x = if dodge {
        (rx + rw - w - inset).max(rx + inset)
    } else {
        rx + inset
    };
    let y = ry + inset;
    rounded(
        dst,
        [x - ring, y - ring, w + 2.0 * ring, h + 2.0 * ring],
        radius + ring,
        CHIP_RING,
    );
    rounded(dst, [x, y, w, h], radius, CHIP_FILL);
    draw_text(
        dst,
        &label,
        x + (w - text_w) * 0.5,
        y + h * 0.5 - size * DIGIT_MIDDLE,
        size,
        CHIP_INK,
    );
}

const CHIP_RING: Color = [16, 17, 20, 230];
const CHIP_FILL: Color = [250, 250, 252, 255];
const CHIP_INK: Color = [16, 17, 20, 255];

const SHEET_PAD: u32 = 6;
const SHEET_GAP: u32 = 6;
const SHEET_BG: Color = [28, 29, 34, 255];
/// One chip size on every tile, about 24 px square with its ring: the smallest that models still
/// read on a sheet shown at half size (20 px wasn't).
const SHEET_CHIP_K: f32 = 0.9;
const SHEET_MAX_EDGE: f32 = 1600.0;
const SHEET_MAX_PIXELS: f32 = 1_560_000.0;

/// Partition `aspects` (in chronological order) into justified rows of 1..=6 frames so that
/// per-frame displayed areas are balanced across wide and tall crops and the overall sheet aspect
/// ratio sits near the vision-model sweet spot.
#[allow(clippy::single_range_in_vec_init)]
fn plan_contact_sheet_rows(aspects: &[f32]) -> Vec<std::ops::Range<usize>> {
    let n = aspects.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![0..1];
    }
    if n == 2 {
        return if aspects[0] + aspects[1] > 3.6 {
            vec![0..1, 1..2]
        } else {
            vec![0..2]
        };
    }

    let avg_a = aspects.iter().sum::<f32>() / n as f32;
    let total_a = aspects.iter().sum::<f32>();
    let target_sheet = if avg_a < 0.7 { 1.05 } else { 1.25 };
    let target_row_a = (total_a * target_sheet).sqrt().max(avg_a);
    let max_cols = 6usize;

    let mut best_rows = Vec::new();
    let mut best_cost = f32::INFINITY;
    let mut current = Vec::with_capacity(n);

    #[allow(clippy::too_many_arguments)]
    fn search(
        idx: usize,
        n: usize,
        max_cols: usize,
        aspects: &[f32],
        avg_a: f32,
        target_sheet: f32,
        target_row_a: f32,
        current: &mut Vec<std::ops::Range<usize>>,
        best_cost: &mut f32,
        best_rows: &mut Vec<std::ops::Range<usize>>,
    ) {
        if idx == n {
            let r_count = current.len() as f32;
            let mut row_aspects = [0.0f32; MAX_KEYFRAMES];
            let mut inv_sum = 0.0f32;
            let mut log_row_sum = 0.0f32;
            for (r_idx, row) in current.iter().enumerate() {
                let a: f32 = aspects[row.clone()].iter().sum();
                row_aspects[r_idx] = a;
                inv_sum += 1.0 / a;
                log_row_sum += a.ln();
            }
            let sheet_aspect = 1.0 / inv_sum;
            let sheet_pen = (sheet_aspect / target_sheet).ln().powi(2) * 1.8;

            // Relative displayed area of frame `i` in row `r` is `a_i / A_r^2`.
            let mut areas = [0.0f32; MAX_KEYFRAMES];
            let mut log_areas = [0.0f32; MAX_KEYFRAMES];
            let mut log_area_sum = 0.0f32;
            for (r_idx, row) in current.iter().enumerate() {
                let a_r = row_aspects[r_idx];
                let inv_a_r2 = 1.0 / (a_r * a_r);
                for i in row.clone() {
                    let ar = aspects[i] * inv_a_r2;
                    areas[i] = ar;
                    let la = ar.ln();
                    log_areas[i] = la;
                    log_area_sum += la;
                }
            }
            let mean_log_area = log_area_sum / n as f32;
            let area_var = log_areas[..n]
                .iter()
                .map(|&la| (la - mean_log_area).powi(2))
                .sum::<f32>()
                / n as f32;

            let mut sorted_areas = areas;
            sorted_areas[..n].sort_by(f32::total_cmp);
            let median_area = (sorted_areas[(n - 1) / 2] + sorted_areas[n / 2]).max(1e-6) * 0.5;
            let mut under_pen = 0.0f32;
            for &ar in &areas[..n] {
                let ratio = ar / median_area;
                if ratio < 0.58 {
                    under_pen += ((0.58 - ratio) / 0.58).powi(2) * 18.0;
                }
                if ratio > 2.3 {
                    under_pen += ((ratio - 2.3) / 2.3).powi(2) * 4.0;
                }
            }

            let mean_log_a = log_row_sum / r_count;
            let mut row_var = 0.0f32;
            let mut row_pen = 0.0f32;
            let mut cramp_pen = 0.0f32;
            if current.len() > 4 {
                cramp_pen += (current.len() - 4) as f32 * 2.5;
            }
            let mut tie = 0.0f32;

            for (r_idx, row) in current.iter().enumerate() {
                let a_r = row_aspects[r_idx];
                let dl = a_r.ln() - mean_log_a;
                row_var += dl * dl;
                let dt = (a_r / target_row_a).ln();
                row_pen += dt * dt;

                for &a_i in &aspects[row.clone()] {
                    let w_frac = (a_i / a_r) * sheet_aspect.min(1.0);
                    if w_frac < 0.16 {
                        cramp_pen += ((0.16 - w_frac) / 0.16).powi(2) * 8.0;
                    }
                }
                let cols = row.len();
                if cols > 4 && avg_a > 0.75 {
                    cramp_pen += (cols - 4) as f32 * 2.0;
                }
                if cols > 3 && avg_a > 1.15 {
                    cramp_pen += (cols - 3) as f32 * 2.0;
                }
                tie += r_idx as f32 * 1e-4 * cols as f32;
            }
            let cost = sheet_pen
                + area_var * 8.0
                + under_pen
                + (row_var / r_count) * 0.6
                + (row_pen / r_count) * 0.4
                + cramp_pen
                + tie;
            if cost < *best_cost {
                *best_cost = cost;
                *best_rows = current.clone();
            }
            return;
        }

        let limit = max_cols.min(n - idx);
        for k in 1..=limit {
            if k == 1 && n >= 3 && aspects[idx] < 1.85 {
                continue;
            }
            current.push(idx..idx + k);
            search(
                idx + k,
                n,
                max_cols,
                aspects,
                avg_a,
                target_sheet,
                target_row_a,
                current,
                best_cost,
                best_rows,
            );
            current.pop();
        }
    }

    search(
        0,
        n,
        max_cols,
        aspects,
        avg_a,
        target_sheet,
        target_row_a,
        &mut current,
        &mut best_cost,
        &mut best_rows,
    );
    best_rows
}

/// Lays out up to `MAX_KEYFRAMES` inked frames (from [`draw_ink`], without their badges) in
/// reading order on one sheet at most 1,600 px on its long edge, each with its number. With no
/// frames, a blank 640×360 sheet.
pub fn render_contact_sheet(annotated_frames: &[(Keyframe, RgbaFrame)]) -> RgbaFrame {
    let frames = &annotated_frames[..annotated_frames.len().min(MAX_KEYFRAMES)];
    if frames.is_empty() {
        return solid(640, 360, SHEET_BG);
    }

    let aspects: Vec<f32> = frames
        .iter()
        .map(|(_, f)| (f.width.max(1) as f32 / f.height.max(1) as f32).clamp(0.25, 4.5))
        .collect();
    let rows = plan_contact_sheet_rows(&aspects);
    let row_aspects: Vec<f32> = rows
        .iter()
        .map(|r| aspects[r.clone()].iter().sum::<f32>().max(0.1))
        .collect();
    let inv_sum: f32 = row_aspects.iter().map(|a| 1.0 / a).sum();
    let sheet_aspect = 1.0 / inv_sum.max(0.01);

    let pad = SHEET_PAD as f32;
    let gap = SHEET_GAP as f32;
    let native_row_w = rows
        .iter()
        .map(|r| {
            let sum_w: u32 = frames[r.clone()].iter().map(|(_, f)| f.width).sum();
            sum_w as f32 + gap * r.len().saturating_sub(1) as f32
        })
        .fold(0.0f32, f32::max);
    let min_inner_w = if frames.len() == 1 { 640.0 } else { 960.0 };
    let desired_inner_w = native_row_w.max(min_inner_w);

    let mut w_inner = if sheet_aspect >= 1.0 {
        (SHEET_MAX_EDGE - 2.0 * pad).min(desired_inner_w)
    } else {
        ((SHEET_MAX_EDGE - 2.0 * pad) * sheet_aspect).min(desired_inner_w)
    };

    let calc_h_inner = |wi: f32| -> f32 {
        rows.iter()
            .zip(&row_aspects)
            .map(|(r, &a)| {
                let avail = (wi - gap * r.len().saturating_sub(1) as f32).max(32.0);
                avail / a
            })
            .sum::<f32>()
            + gap * rows.len().saturating_sub(1) as f32
    };

    let h_inner = calc_h_inner(w_inner);
    let mut total_w = w_inner + 2.0 * pad;
    let total_h = h_inner + 2.0 * pad;

    let mut scale = 1.0f32;
    if total_w.max(total_h) > SHEET_MAX_EDGE {
        scale = scale.min(SHEET_MAX_EDGE / total_w.max(total_h));
    }
    if total_w * total_h > SHEET_MAX_PIXELS {
        scale = scale.min((SHEET_MAX_PIXELS / (total_w * total_h)).sqrt());
    }
    if scale < 1.0 {
        w_inner = ((total_w * scale) - 2.0 * pad).max(64.0);
        total_w = w_inner + 2.0 * pad;
    }

    let inner_w_px = total_w.round().max(64.0) as u32 - 2 * SHEET_PAD;
    let row_heights_px: Vec<u32> = rows
        .iter()
        .zip(&row_aspects)
        .map(|(r, &a)| {
            let total_gap = SHEET_GAP * r.len().saturating_sub(1) as u32;
            let avail_w = inner_w_px.saturating_sub(total_gap).max(1);
            (avail_w as f32 / a).round().max(1.0) as u32
        })
        .collect();

    let width = inner_w_px + 2 * SHEET_PAD;
    let height = 2 * SHEET_PAD
        + row_heights_px.iter().sum::<u32>()
        + SHEET_GAP * rows.len().saturating_sub(1) as u32;

    let mut sheet = solid(width, height, SHEET_BG);

    let mut cells = Vec::with_capacity(frames.len());
    let mut row_y = SHEET_PAD;
    for (r_idx, row) in rows.iter().enumerate() {
        let row_h = row_heights_px[r_idx];
        let k = row.len();
        let total_gap = SHEET_GAP * k.saturating_sub(1) as u32;
        let avail_w = inner_w_px.saturating_sub(total_gap);
        let a_row = row_aspects[r_idx];
        let mut cum_a = 0.0f32;

        for (j, i) in row.clone().enumerate() {
            let x0 = (avail_w as f32 * (cum_a / a_row)).round() as u32;
            cum_a += aspects[i];
            let x1 = if j + 1 == k {
                avail_w
            } else {
                (avail_w as f32 * (cum_a / a_row)).round() as u32
            };
            let cell_w = x1.saturating_sub(x0).max(1);
            let cell_x = SHEET_PAD + x0 + j as u32 * SHEET_GAP;
            let rect = [cell_x as f32, row_y as f32, cell_w as f32, row_h as f32];
            cells.push((i, rect));
        }
        row_y += row_h + SHEET_GAP;
    }

    for (i, rect) in cells {
        let (kf, image) = &frames[i];
        blit_scaled(&mut sheet, image, rect, 0.0);
        draw_keyframe_badge(&mut sheet, rect, kf, SHEET_CHIP_K, image.badge_top_right);
    }
    sheet
}

fn sample_bilinear(
    src: &RgbaFrame,
    row0: usize,
    row1: usize,
    fy: f32,
    x0: usize,
    x1: usize,
    fx: f32,
) -> [f32; 4] {
    let w_y0 = 1.0 - fy;
    let w00 = (1.0 - fx) * w_y0;
    let w10 = fx * w_y0;
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    let i00 = row0 + x0 * 4;
    let i10 = row0 + x1 * 4;
    let i01 = row1 + x0 * 4;
    let i11 = row1 + x1 * 4;
    let p00 = &src.rgba[i00..i00 + 4];
    let p10 = &src.rgba[i10..i10 + 4];
    let p01 = &src.rgba[i01..i01 + 4];
    let p11 = &src.rgba[i11..i11 + 4];
    if (p00[3] & p10[3] & p01[3] & p11[3]) == 255 {
        return [
            p00[0] as f32 * w00 + p10[0] as f32 * w10 + p01[0] as f32 * w01 + p11[0] as f32 * w11,
            p00[1] as f32 * w00 + p10[1] as f32 * w10 + p01[1] as f32 * w01 + p11[1] as f32 * w11,
            p00[2] as f32 * w00 + p10[2] as f32 * w10 + p01[2] as f32 * w01 + p11[2] as f32 * w11,
            255.0,
        ];
    }
    let mut accum = [0.0f32; 4];
    for (p, weight) in [(p00, w00), (p10, w10), (p01, w01), (p11, w11)] {
        let a = p[3] as f32 / 255.0;
        for c in 0..3 {
            accum[c] += p[c] as f32 * a * weight;
        }
        accum[3] += a * weight;
    }
    if accum[3] > 0.0 {
        [
            accum[0] / accum[3],
            accum[1] / accum[3],
            accum[2] / accum[3],
            accum[3] * 255.0,
        ]
    } else {
        [0.0; 4]
    }
}

fn blit_scaled(dst: &mut RgbaFrame, src: &RgbaFrame, rect: [f32; 4], radius: f32) {
    let [x, y, w, h] = rect;
    if src.width == 0 || src.height == 0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);
    let src_w = src.width as usize;
    let src_h = src.height as usize;
    let dst_w = dst.width as usize;
    let px_start = (x.floor() as i32).max(0);
    let px_end = ((x + w).ceil() as i32).min(dst.width as i32);
    if px_start >= px_end {
        return;
    }
    let inv_w = src.width as f32 / w;
    let inv_h = src.height as f32 / h;
    let max_sx = src.width.saturating_sub(1) as f32;
    let max_sy = src.height.saturating_sub(1) as f32;
    let supersample = inv_w > 1.35 || inv_h > 1.35;

    let x_tap = |sample_x: f32| -> (usize, usize, f32) {
        let sx = sample_x.clamp(0.0, max_sx);
        let x0 = sx.floor() as usize;
        let x1 = (x0 + 1).min(src_w - 1);
        (x0, x1, sx - x0 as f32)
    };
    let y_tap = |sample_y: f32| -> (usize, usize, f32) {
        let sy = sample_y.clamp(0.0, max_sy);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_h - 1);
        (y0 * src_w * 4, y1 * src_w * 4, sy - y0 as f32)
    };

    // Precompute X sample taps across the horizontal span once.
    let span = (px_end - px_start) as usize;
    let mut x_taps = Vec::with_capacity(span);
    for px in px_start..px_end {
        let cx = px as f32 + 0.5;
        if supersample {
            let sx_a = (cx - 0.25 - x) * inv_w - 0.5;
            let sx_b = (cx + 0.25 - x) * inv_w - 0.5;
            x_taps.push((cx, x_tap(sx_a), x_tap(sx_b)));
        } else {
            let t = x_tap((cx - x) * inv_w - 0.5);
            x_taps.push((cx, t, t));
        }
    }

    for py in (y.floor() as i32).max(0)..((y + h).ceil() as i32).min(dst.height as i32) {
        let cy = py as f32 + 0.5;
        let (ya, yb) = if supersample {
            (
                y_tap((cy - 0.25 - y) * inv_h - 0.5),
                y_tap((cy + 0.25 - y) * inv_h - 0.5),
            )
        } else {
            let t = y_tap((cy - y) * inv_h - 0.5);
            (t, t)
        };
        let dst_row = py as usize * dst_w * 4;
        let y_inside_band = cy >= y + r + 0.5 && cy <= y + h - r - 0.5;
        let y_inside_box = cy >= y + 0.5 && cy <= y + h - 0.5;

        for (idx, &(cx, xa, xb)) in x_taps.iter().enumerate() {
            let px = px_start + idx as i32;
            let full_cov = (y_inside_band && cx >= x + 0.5 && cx <= x + w - 0.5)
                || (y_inside_box && cx >= x + r + 0.5 && cx <= x + w - r - 0.5);
            let coverage = if full_cov {
                1.0
            } else {
                let c = (0.5 - rounded_distance(cx, cy, rect, radius)).clamp(0.0, 1.0);
                if c <= 0.0 {
                    continue;
                }
                c
            };

            let rgba = if supersample {
                let s00 = sample_bilinear(src, ya.0, ya.1, ya.2, xa.0, xa.1, xa.2);
                let s10 = sample_bilinear(src, ya.0, ya.1, ya.2, xb.0, xb.1, xb.2);
                let s01 = sample_bilinear(src, yb.0, yb.1, yb.2, xa.0, xa.1, xa.2);
                let s11 = sample_bilinear(src, yb.0, yb.1, yb.2, xb.0, xb.1, xb.2);
                [
                    ((s00[0] + s10[0] + s01[0] + s11[0]) * 0.25).round() as u8,
                    ((s00[1] + s10[1] + s01[1] + s11[1]) * 0.25).round() as u8,
                    ((s00[2] + s10[2] + s01[2] + s11[2]) * 0.25).round() as u8,
                    ((s00[3] + s10[3] + s01[3] + s11[3]) * 0.25).round() as u8,
                ]
            } else {
                let s = sample_bilinear(src, ya.0, ya.1, ya.2, xa.0, xa.1, xa.2);
                [
                    s[0].round() as u8,
                    s[1].round() as u8,
                    s[2].round() as u8,
                    s[3].round() as u8,
                ]
            };

            if full_cov && rgba[3] == 255 {
                let out_i = dst_row + px as usize * 4;
                dst.rgba[out_i..out_i + 4].copy_from_slice(&rgba);
            } else if rgba[3] > 0 {
                blend(dst, px, py, rgba, coverage);
            }
        }
    }
}

/// Render at a stable design size, then scale to the requested capture geometry. Only for
fn text_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size * 6.0 / 7.0
}

/// Draws `text` in the 5×7 digits, `size` pixels tall, from its top-left corner.
fn draw_text(frame: &mut RgbaFrame, text: &str, x: f32, y: f32, size: f32, color: Color) {
    if text.is_empty() || size <= 0.0 {
        return;
    }
    let scale = size / 7.0;
    for (index, ch) in text.chars().enumerate() {
        let rows = glyph(ch);
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) != 0 {
                    rounded(
                        frame,
                        [
                            x + (index * 6 + col) as f32 * scale,
                            y + row as f32 * scale,
                            scale,
                            scale,
                        ],
                        0.0,
                        color,
                    );
                }
            }
        }
    }
}

/// The 5×7 digits badges need; anything else is a visible replacement glyph.
fn glyph(ch: char) -> [u8; 7] {
    match ch {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        _ => [31, 17, 5, 4, 4, 0, 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(index: usize) -> Keyframe {
        Keyframe {
            index,
            t: 4000,
            reason: KeyframeReason::Mark,
            file: format!("frames/{index}.png"),
            event: "circled region x 0.42–0.58, y 0.26–0.34".into(),
            said: Some("When I click Used 12 tools…".into()),
            mark_id: None,
            detail: None,
        }
    }

    fn render_annotated_keyframe(
        base: &RgbaFrame,
        keyframe: &Keyframe,
        strokes: &[Stroke],
        marks: &[Mark],
    ) -> RgbaFrame {
        let mut frame = base.clone();
        draw_ink(&mut frame, keyframe, strokes, marks, None);
        draw_badge(&mut frame, keyframe);
        frame
    }

    #[test]
    fn opaque_rounded_spans_match_source_over_edges_and_clipping() {
        for rect in [
            [0.0, 0.0, 32.0, 24.0],
            [-4.25, -2.5, 21.75, 16.25],
            [8.75, 5.25, 31.5, 24.75],
            [2.25, 3.75, 0.5, 1.25],
            [-50.0, 0.0, 5.0, 5.0],
            [40.0, 0.0, 5.0, 5.0],
        ] {
            for radius in [0.0, 0.25, 2.5, 10.0, 100.0] {
                for alpha in [0, 127, 255] {
                    let color = [59, 130, 243, alpha];
                    let mut expected = solid(32, 24, [90, 60, 30, 137]);
                    let mut actual = expected.clone();
                    rounded(&mut actual, rect, radius, color);
                    let [x, y, w, h] = rect;
                    for py in (y.floor() as i32 - 1).max(0)..((y + h).ceil() as i32 + 1).min(24) {
                        for px in (x.floor() as i32 - 1).max(0)..((x + w).ceil() as i32 + 1).min(32)
                        {
                            let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);
                            let qx = (px as f32 + 0.5 - x - w * 0.5).abs() - w * 0.5 + r;
                            let qy = (py as f32 + 0.5 - y - h * 0.5).abs() - h * 0.5 + r;
                            let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                            let coverage = (0.5 - distance).clamp(0.0, 1.0);
                            blend(&mut expected, px, py, color, coverage);
                        }
                    }
                    assert_eq!(
                        actual.rgba, expected.rgba,
                        "rect={rect:?} radius={radius} alpha={alpha}"
                    );
                }
            }
        }
    }

    #[test]
    fn png_round_trip_preserves_rgba_including_alpha() {
        let frame = RgbaFrame::new(
            123,
            2,
            2,
            vec![
                255, 59, 48, 255, 3, 5, 7, 0, 23, 42, 91, 128, 255, 255, 255, 255,
            ],
        );
        let result = decode_png(&encode_png(&frame).unwrap()).unwrap();
        assert_eq!((result.width, result.height), (2, 2));
        assert_eq!(result.rgba, frame.rgba);
    }

    #[test]
    fn active_ink_paints_red_but_future_ink_is_hidden() {
        let base = solid(320, 200, [20, 20, 20, 255]);
        let stroke = Stroke {
            t0: 3500,
            t1: 3900,
            fw: 320,
            fh: 200,
            pts: vec![1500, 6000, 0, 5000, 6000, 200, 8500, 6000, 400],
        };
        let result = render_annotated_keyframe(&base, &key(1), std::slice::from_ref(&stroke), &[]);
        let red = result
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(i, p)| i / 320 > 100 && p[0] == 255 && p[3] == 255)
            .count();
        assert!(
            red > 80,
            "Expected opaque red stroke pixels below the badge, got {red}"
        );
        let future = Stroke {
            t0: 5000,
            t1: 5400,
            ..stroke
        };
        let result = render_annotated_keyframe(&base, &key(1), &[future], &[]);
        assert_eq!(&result.rgba[100 * 320 * 4..], &base.rgba[100 * 320 * 4..]);
        assert!(
            base.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [20, 20, 20, 255])
        );
    }

    #[test]
    fn a_grouped_keyframe_shows_every_mark_drawn_on_its_screen() {
        let base = solid(320, 200, [20, 20, 20, 255]);
        // Three strokes across the lower half, drawn long before the keyframe.
        let stroke = |y: i32| Stroke {
            t0: 100,
            t1: 300,
            fw: 320,
            fh: 200,
            pts: vec![1500, y, 0, 5000, y, 100, 8500, y, 200],
        };
        let strokes = [stroke(6000), stroke(7500), stroke(9000)];
        let mark = |id: &str, stroke: usize, frame: &str| Mark {
            id: id.into(),
            strokes: vec![stroke],
            t0: 100,
            t1: 300,
            box_norm: [0.15, 0.6, 0.85, 0.9],
            shape: Shape::Underline,
            from: None,
            to: None,
            description: String::new(),
            frame: Some(frame.into()),
        };
        let mut keyframe = key(1);
        keyframe.mark_id = Some("m1".into());
        let marks = [
            mark("m1", 0, &keyframe.file),
            mark("m2", 1, &keyframe.file),
            mark("m3", 2, "frames/2.png"),
        ];
        let result = render_annotated_keyframe(&base, &keyframe, &strokes, &marks);
        let red_rows = |rows: std::ops::Range<usize>| {
            rows.filter(|y| {
                result.rgba[y * 320 * 4..(y + 1) * 320 * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[0] == 255 && p[1] < 80)
            })
            .count()
        };
        assert!(red_rows(115..125) > 0 && red_rows(145..155) > 0);
        assert_eq!(red_rows(175..185), 0, "another keyframe's mark");

        // No numbered badges beside the marks (the text numbers them): below the corner badge,
        // every pixel is the backdrop or red ink.
        let foreign = result.rgba[60 * 320 * 4..]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3] != [20, 20, 20] && !(p[0] > p[1] && p[0] > p[2]))
            .count();
        assert_eq!(foreign, 0, "pixels that are neither backdrop nor ink");
    }

    /// The box of pixels in `frame` that differ from `base`, as `[x0, y0, x1, y1]` inclusive.
    fn changed_box(frame: &RgbaFrame, base: &RgbaFrame) -> Option<[usize; 4]> {
        let w = frame.width as usize;
        let mut found: Option<[usize; 4]> = None;
        for (i, (a, b)) in frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(base.rgba.as_chunks::<4>().0.iter())
            .enumerate()
        {
            if a != b {
                let (x, y) = (i % w, i / w);
                let r = found.get_or_insert([x, y, x, y]);
                *r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
            }
        }
        found
    }

    #[test]
    fn a_keyframe_is_labelled_by_its_number_alone_in_a_small_white_chip() {
        let base = solid(1280, 800, [120, 130, 140, 255]);
        let mut frame = base.clone();
        draw_badge(&mut frame, &key(7));
        let [x0, y0, x1, y1] = changed_box(&frame, &base).expect("no chip");
        // k = 800 / 480: the chip sits 5k from the corner (its ring just outside) and is square
        // for one digit: no `#`, no time beside it.
        let k = 800.0 / 480.0;
        assert!((x0 as f32 - 3.6 * k).abs() <= 1.5 && (y0 as f32 - 3.6 * k).abs() <= 1.5);
        let (w, h) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        assert!((h - 26.8 * k).abs() <= 2.0, "{w}x{h}");
        assert!(
            (w - h).abs() <= 1.0,
            "a one-digit chip should be square, got {w}x{h}"
        );
        let at = |x: usize, y: usize| &frame.rgba[(y * 1280 + x) * 4..][..4];
        // A white fill with dark digit strokes inside it, and a dark ring around it.
        let inner: Vec<_> = (y0 + 4..y1 - 3)
            .flat_map(|y| (x0 + 4..x1 - 3).map(move |x| (x, y)))
            .map(|(x, y)| at(x, y)[0])
            .collect();
        assert!(inner.iter().filter(|&&v| v > 240).count() > inner.len() / 2);
        assert!(inner.iter().filter(|&&v| v < 40).count() > 20, "no digit");
        assert!(at(x0 + 1, (y0 + y1) / 2)[0] < 40, "no ring");

        // Two digits widen it but keep it small.
        let mut wide = base.clone();
        draw_badge(&mut wide, &key(12));
        let [a0, _, a1, _] = changed_box(&wide, &base).unwrap();
        let w12 = (a1 - a0 + 1) as f32;
        assert!(w12 > w && w12 < 2.0 * h, "{w12}");
    }

    #[test]
    fn the_chip_moves_to_the_top_right_when_ink_is_top_left() {
        let base = solid(1280, 800, [120, 130, 140, 255]);
        let corner = Stroke {
            t0: 3_500,
            t1: 3_700,
            fw: 1280,
            fh: 800,
            pts: vec![500, 500, 0, 1500, 900, 200],
        };
        let mut inked = base.clone();
        draw_ink(
            &mut inked,
            &key(3),
            std::slice::from_ref(&corner),
            &[],
            None,
        );
        let mut badged = inked.clone();
        draw_badge(&mut badged, &key(3));
        let [x0, y0, x1, _] = changed_box(&badged, &inked).unwrap();
        let k = 800.0 / 480.0;
        assert!(x0 > 1200, "chip at x {x0}");
        assert!((1279.0 - x1 as f32 - 3.6 * k).abs() <= 1.5);
        assert!((y0 as f32 - 3.6 * k).abs() <= 1.5);
    }

    #[test]
    fn contact_sheet_chips_are_one_readable_size_in_every_tile() {
        // Twelve tiles of mixed shapes: every chip is about 24 px whatever the tile's size.
        let dims = [(1280, 800), (736, 1600), (930, 975), (1054, 327)];
        let frames: Vec<_> = (1..=12)
            .map(|i| {
                let (w, h) = dims[i % dims.len()];
                let mut frame = solid(w, h, [120, 130, 140, 255]);
                frame.badge_top_right = i % 3 == 0;
                (key(i), frame)
            })
            .collect();
        let sheet = render_contact_sheet(&frames);
        // Chip pixels are the near-white fill; group them by tile through the gray around them.
        let w = sheet.width as usize;
        let white: Vec<(usize, usize)> = sheet
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, p)| p[0] > 240 && p[1] > 240 && p[2] > 240)
            .map(|(i, _)| (i % w, i / w))
            .collect();
        let mut chips: Vec<[usize; 4]> = Vec::new();
        for (x, y) in white {
            match chips
                .iter_mut()
                .find(|c| x + 4 >= c[0] && x <= c[2] + 4 && y + 4 >= c[1] && y <= c[3] + 4)
            {
                Some(c) => *c = [c[0].min(x), c[1].min(y), c[2].max(x), c[3].max(y)],
                None => chips.push([x, y, x, y]),
            }
        }
        assert_eq!(chips.len(), 12, "{chips:?}");
        for c in chips {
            // The white fill is the chip less its ring: 21.6 px, so about 24 px with the ring.
            let h = c[3] - c[1] + 1;
            assert!((20..=23).contains(&h), "chip fill {h} px tall: {c:?}");
        }
    }

    #[test]
    fn contact_sheets_lay_out_up_to_twelve_frames() {
        for count in [1, 2, 3, 4, 7, 9, 12] {
            for size in [(1280, 800), (736, 1600), (930, 975)] {
                let frames: Vec<_> = (1..=count)
                    .map(|i| {
                        (
                            key(i),
                            solid(size.0, size.1, [40 + i as u8 * 10, 60, 80, 255]),
                        )
                    })
                    .collect();
                let sheet = render_contact_sheet(&frames);
                assert!(
                    sheet.width <= SHEET_MAX_EDGE as u32 && sheet.height <= SHEET_MAX_EDGE as u32,
                    "Sheet {}x{} exceeded max edge for count={count} size={size:?}",
                    sheet.width,
                    sheet.height
                );
                assert!(
                    (sheet.width as f32 * sheet.height as f32) <= SHEET_MAX_PIXELS * 1.03,
                    "Sheet {}x{} exceeded pixel budget for count={count} size={size:?}",
                    sheet.width,
                    sheet.height
                );
                let mut centroids = Vec::with_capacity(count);
                for i in 1..=count {
                    let color = [40 + i as u8 * 10, 60, 80, 255];
                    let mut sum_x = 0usize;
                    let mut sum_y = 0usize;
                    let mut n_px = 0usize;
                    for (idx, p) in sheet.rgba.as_chunks::<4>().0.iter().enumerate() {
                        if *p == color {
                            sum_x += idx % sheet.width as usize;
                            sum_y += idx / sheet.width as usize;
                            n_px += 1;
                        }
                    }
                    assert!(n_px > 500, "Missing card {i} of {count}");
                    centroids.push((sum_x as f32 / n_px as f32, sum_y as f32 / n_px as f32));
                }
                // Reading order: every frame is either to the right on the same row, or on a lower row.
                for pair in centroids.windows(2) {
                    let (x0, y0) = pair[0];
                    let (x1, y1) = pair[1];
                    let same_row = (y1 - y0).abs() < 20.0;
                    assert!(
                        (same_row && x1 > x0) || (!same_row && y1 > y0),
                        "Reading order violated for count={count} size={size:?}: {centroids:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn contact_sheets_pack_mixed_aspects_and_fill_width_without_letterboxing() {
        // Mixed aspect ratios like an auto-cropped screen capture: wide strip, landscape, square, tall portrait.
        let dims = [
            (1054, 327),
            (1183, 837),
            (1183, 837),
            (685, 648),
            (694, 1416),
            (898, 1416),
            (898, 1416),
        ];
        let frames: Vec<_> = dims
            .iter()
            .enumerate()
            .map(|(idx, &(w, h))| {
                let i = idx + 1;
                (key(i), solid(w, h, [50 + i as u8 * 15, 90, 130, 255]))
            })
            .collect();
        let sheet = render_contact_sheet(&frames);
        let w = sheet.width as usize;
        let h = sheet.height as usize;
        let pad = SHEET_PAD as usize;
        assert_eq!(sheet.rgba.len(), w * h * 4);
        assert!(sheet.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));

        // Every non-gutter scanline inside [pad..h-pad] must start with a frame pixel at x=pad
        // and end with a frame pixel at x=w-pad-1 (every row fills the inner width completely).
        let is_card = |p: &[u8]| p != SHEET_BG;
        let mut content_rows = 0usize;
        for y in pad..h - pad {
            let left = &sheet.rgba[(y * w + pad) * 4..(y * w + pad + 1) * 4];
            let right = &sheet.rgba[(y * w + w - pad - 1) * 4..(y * w + w - pad) * 4];
            if is_card(left) || is_card(right) {
                assert!(
                    is_card(left) && is_card(right),
                    "Row y={y} did not fill full inner width"
                );
                content_rows += 1;
                // Count non-gutter pixels in this scanline: only thin horizontal gutters may be SHEET_BG.
                let bg_px = (pad..w - pad)
                    .filter(|&x| !is_card(&sheet.rgba[(y * w + x) * 4..(y * w + x + 1) * 4]))
                    .count();
                assert!(
                    bg_px <= 5 * SHEET_GAP as usize,
                    "Unexpected blank space ({bg_px} px) on scanline y={y}"
                );
            }
        }
        assert!(content_rows > h * 4 / 5, "Too many empty scanlines");
    }

    #[test]
    fn contact_sheet_balances_per_frame_area_across_wide_and_tall_crops() {
        // Aspect mix from 17e3c-9: 5 landscape/square crops followed by 3 tall portrait crops.
        let dims = [
            (685, 648),
            (1183, 837),
            (1183, 837),
            (694, 726),
            (1183, 1095),
            (694, 1416),
            (898, 1416),
            (898, 1416),
        ];
        let aspects: Vec<f32> = dims.iter().map(|&(w, h)| w as f32 / h as f32).collect();
        let rows = plan_contact_sheet_rows(&aspects);
        let mut areas: Vec<f32> = rows
            .iter()
            .flat_map(|row| {
                let a_row: f32 = aspects[row.clone()].iter().sum();
                aspects[row.clone()]
                    .iter()
                    .map(move |&a_i| a_i / (a_row * a_row))
            })
            .collect();
        areas.sort_by(f32::total_cmp);
        let n = areas.len();
        let median = 0.5 * (areas[(n - 1) / 2] + areas[n / 2]);
        let min_ratio = areas[0] / median;
        assert!(
            min_ratio >= 0.55,
            "Tall crops were crushed relative to median frame area: min/median = {min_ratio:.2} (rows={rows:?})"
        );
    }

    #[test]
    fn portrait_frames_scale_without_smearing_lower_rows() {
        // Rows past the frame's width once blended with row `width - 1`.
        let mut frame = solid(100, 400, [200, 0, 0, 255]);
        frame.rgba[200 * 100 * 4..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p.copy_from_slice(&[0, 0, 200, 255]));
        let mut sheet = solid(100, 400, [0, 0, 0, 255]);
        blit_scaled(&mut sheet, &frame, [0.0, 0.0, 100.0, 400.0], 0.0);
        let at = |x: usize, y: usize| &sheet.rgba[(y * 100 + x) * 4..][..4];
        assert_eq!(at(50, 150), [200, 0, 0, 255]);
        assert_eq!(at(50, 300), [0, 0, 200, 255]);
        assert_eq!(at(50, 399), [0, 0, 200, 255]);
    }

    #[test]
    fn an_empty_sheet_is_blank() {
        let sheet = render_contact_sheet(&[]);
        assert_eq!((sheet.width, sheet.height), (640, 360));
    }

    fn gesture(kind: GestureKind, at: [f32; 2]) -> Gesture {
        Gesture {
            id: "g1".into(),
            kind,
            t0: 3_000,
            t1: 4_000,
            at,
            path: vec![1_000, 5_000, 0, 5_000, 5_000, 900],
            count: 1,
            secondary: false,
            label: None,
            role: None,
            said: None,
            said_at: None,
            description: String::new(),
            frame: Some("frames/1.png".into()),
        }
    }

    #[test]
    fn colors_are_read_from_six_hex_digits_only() {
        assert_eq!(parse_color("#ffCC00"), Some([255, 204, 0, 255]));
        for wrong in [
            "ffcc00", "#fc0", "#ffcc0", "#ffcc000", "#ffcg00", "#+fcc00", "",
        ] {
            assert_eq!(parse_color(wrong), None, "{wrong}");
        }
        assert_eq!(parse_color(DEFAULT_INK), Some(RED));
    }

    #[test]
    fn gestures_are_drawn_in_blue_where_they_were_and_only_on_their_keyframe() {
        let base = solid(400, 200, [255, 255, 255, 255]);
        let blue = |frame: &RgbaFrame, x: usize, y: usize| {
            frame.rgba[(y * 400 + x) * 4..][..3] == POINTER[..3]
        };
        let mut clicked = base.clone();
        draw_gestures(
            &mut clicked,
            &key(1),
            &[gesture(GestureKind::Click, [0.5, 0.5])],
        );
        assert!(blue(&clicked, 200, 100));
        assert_eq!(
            clicked.rgba[(100 * 400 + 206) * 4],
            255,
            "clear inside the ring"
        );
        assert!(!clicked.badge_top_right);

        let mut pointed = base.clone();
        draw_gestures(
            &mut pointed,
            &key(1),
            &[gesture(GestureKind::Point, [0.5, 0.5])],
        );
        let trail = &pointed.rgba[(100 * 400 + 100) * 4..][..3];
        assert!(trail[2] > trail[0], "{trail:?}");

        let mut other = base.clone();
        draw_gestures(
            &mut other,
            &key(2),
            &[gesture(GestureKind::Click, [0.5, 0.5])],
        );
        assert_eq!(other.rgba, base.rgba);

        // At the very edge nothing is written outside the frame.
        let mut corner = base.clone();
        draw_gestures(
            &mut corner,
            &key(1),
            &[gesture(GestureKind::Click, [0.0, 0.0])],
        );
        assert!(corner.badge_top_right);
    }

    #[test]
    fn a_detail_shows_the_marked_part_at_full_size() {
        let frame = solid(1_000, 500, [9, 9, 9, 255]);
        let click = gesture(GestureKind::Click, [0.99, 0.5]);
        let detail = detail_of(&frame, &key(1), &[], std::slice::from_ref(&click)).unwrap();
        assert_eq!((detail.width, detail.height), (240, 120));

        // One too far away to share it is left out, a near one is not.
        let far = gesture(GestureKind::Click, [0.05, 0.05]);
        let near = gesture(GestureKind::Click, [0.6, 0.5]);
        let both = detail_of(&frame, &key(1), &[], &[click.clone(), far]).unwrap();
        assert_eq!((both.width, both.height), (240, 120));
        let both = detail_of(&frame, &key(1), &[], &[click, near]).unwrap();
        assert!((489..=491).contains(&both.width), "{}", both.width);

        assert!(detail_of(&frame, &key(1), &[], &[]).is_none());
        let wide = Mark {
            id: "m1".into(),
            strokes: vec![0],
            t0: 0,
            t1: 1,
            box_norm: [0.1, 0.1, 0.9, 0.9],
            shape: Shape::Circle,
            from: None,
            to: None,
            description: String::new(),
            frame: Some("frames/1.png".into()),
        };
        assert!(detail_of(&frame, &key(1), &[wide], &[]).is_none());
    }
}
