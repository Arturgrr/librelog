use std::{cell::RefCell, collections::HashMap, f64::consts::TAU, sync::Arc};

use gpui::{Image, IntoElement, ObjectFit, Pixels, RenderImage, div, img, prelude::*, px};
use image::{Frame, Rgba, RgbaImage};
use unicode_normalization::UnicodeNormalization as _;

const SIDE: u32 = 64;
const COLORS: usize = 4;
const SPHERES: usize = 4;
const DITHER: f64 = 0.3;
const STEPS: f64 = 6.;
const BAYER: [f64; 16] = [
    0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.,
];
const MAX_KEPT: usize = 512;

thread_local! {
    static DRAWN: RefCell<HashMap<String, Arc<RenderImage>>> = RefCell::default();
}

/// The picture of a person, or one drawn from their name as the current app does.
pub fn avatar(name: &str, photo: Option<Arc<Image>>, size: Pixels) -> impl IntoElement + use<> {
    let frame = div().relative().flex_shrink_0().size(size);
    let (picture, initials) = match photo {
        Some(photo) => (img(photo), None),
        None => (img(drawn(name)), Some(initials(name))),
    };
    frame
        .child(
            picture
                .size(size)
                .rounded_full()
                .object_fit(ObjectFit::Cover),
        )
        .children(initials.map(|initials| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size((size * 0.38).max(px(7.)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(gpui::rgba(0xffffffcc))
                .child(initials)
        }))
}

fn drawn(name: &str) -> Arc<RenderImage> {
    DRAWN.with_borrow_mut(|kept| {
        if let Some(image) = kept.get(name) {
            return image.clone();
        }
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        let shades = shades(name);
        // It is gray, so the order of the channels doesn't matter.
        let picture = RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            let shade = shades[(y * SIDE + x) as usize];
            Rgba([shade, shade, shade, 255])
        });
        let image = Arc::new(RenderImage::new(vec![Frame::new(picture)]));
        kept.insert(name.to_owned(), image.clone());
        image
    })
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.nfkc().find(|letter| letter.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

struct Sphere {
    x: f64,
    y: f64,
    radius: f64,
    shade: f64,
}

/// Follows `createAvatarPixels` in `packages/ui/src/lib/avatar.ts`, so that a
/// person looks the same in both apps.
fn shades(seed: &str) -> Vec<u8> {
    let mut random = random(hash(seed));
    let colors: [f64; COLORS] = std::array::from_fn(|_| (24. + random() * 60.) * 2.55);
    let angle = random() * TAU;
    let spheres: [Sphere; SPHERES] = std::array::from_fn(|index| Sphere {
        x: -0.1 + random() * 1.2,
        y: -0.1 + random() * 1.2,
        radius: 0.24 + random() * 0.42,
        shade: colors[(index + 1) % COLORS],
    });
    let side = f64::from(SIDE);
    (0..SIDE * SIDE)
        .map(|index| {
            let (column, row) = (index % SIDE, index / SIDE);
            let x = (f64::from(column) + 0.5) / side;
            let y = (f64::from(row) + 0.5) / side;
            let along = (0.5 + (x - 0.5) * angle.cos() + (y - 0.5) * angle.sin()).clamp(0., 1.);
            let mut shade = between(&colors, along);
            for sphere in &spheres {
                let distance = (x - sphere.x).powi(2) + (y - sphere.y).powi(2);
                let influence = (-distance / (2. * sphere.radius.powi(2))).exp() * 0.72;
                shade += (sphere.shade - shade) * influence;
            }
            let threshold = (BAYER[((row % 4) * 4 + column % 4) as usize] / 16. - 0.5) * 255.;
            let value = (shade + threshold * DITHER).clamp(0., 255.);
            ((value / 255. * STEPS).round() * (255. / STEPS)).round_ties_even() as u8
        })
        .collect()
}

fn between(colors: &[f64; COLORS], position: f64) -> f64 {
    let scaled = position * (COLORS - 1) as f64;
    let left = scaled as usize;
    let right = (left + 1).min(COLORS - 1);
    colors[left] + (colors[right] - colors[left]) * (scaled - left as f64)
}

fn hash(text: &str) -> u32 {
    text.nfkc().fold(2_166_136_261, |hash: u32, letter| {
        (hash ^ letter as u32).wrapping_mul(16_777_619)
    })
}

fn random(seed: u32) -> impl FnMut() -> f64 {
    let mut state = seed;
    move || {
        state = state.wrapping_add(0x6d2b_79f5);
        let mut value = (state ^ (state >> 15)).wrapping_mul(state | 1);
        value ^= value.wrapping_add((value ^ (value >> 7)).wrapping_mul(value | 61));
        f64::from(value ^ (value >> 14)) / 4_294_967_296.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers come from the current app's function.
    #[test]
    fn a_name_draws_what_it_draws_in_the_current_app() {
        for (name, start, sum, letters) in [
            ("Rafa Lima", [128, 170, 128, 170], 649_415, "RL"),
            ("José Ângelo", [42, 85, 42, 85], 465_838, "JÂ"),
        ] {
            let shades = shades(name);
            assert_eq!(shades[..4], start);
            assert_eq!(
                shades.iter().map(|shade| u32::from(*shade)).sum::<u32>(),
                sum
            );
            assert_eq!(initials(name), letters);
        }
    }
}
