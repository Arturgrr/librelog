use serde::{Deserialize, Serialize};

use crate::geometry::round;
use crate::{Color, Point, Rect};

/// What is drawn behind and around a picture, stored with the edits of a
/// recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Backdrop {
    /// None for no background, one for a plain one, more for a gradient.
    pub colors: Vec<Color>,
    /// Degrees, as CSS counts them.
    pub angle: f64,
    /// A picture's path, instead of the colors.
    pub image: Option<String>,
    /// A share of the output's shorter side.
    pub padding: f64,
    /// A share of the picture's shorter side.
    pub radius: f64,
    /// 0 to 1.
    pub shadow: f64,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            colors: Vec::new(),
            angle: 135.0,
            image: None,
            padding: 0.0,
            radius: 0.0,
            shadow: 0.0,
        }
    }
}

/// The full shadow: shares of the output's shorter side, and its opacity.
pub(crate) const SHADOW_BLUR: f64 = 0.06;
pub(crate) const SHADOW_DROP: f64 = 0.02;
pub(crate) const SHADOW_ALPHA: f64 = 0.6;

impl Backdrop {
    pub fn is_shown(&self) -> bool {
        !self.colors.is_empty() || self.image.as_ref().is_some_and(|path| !path.is_empty())
    }

    /// What a control of the panel changes: this background, or the one a
    /// picture without any starts with.
    pub fn or_start(&self) -> Self {
        if self.is_shown() {
            return self.clone();
        }
        Self {
            padding: 0.08,
            radius: 0.03,
            shadow: 0.6,
            ..Self::default()
        }
    }

    pub fn with_colors(&self, colors: &[Color]) -> Self {
        Self {
            colors: colors.to_vec(),
            image: None,
            ..self.or_start()
        }
    }

    pub fn with_image(&self, path: String) -> Self {
        Self {
            colors: Vec::new(),
            image: Some(path),
            ..self.or_start()
        }
    }

    /// The picture and its background around `inner`, which keeps its pixels:
    /// the output grows instead.
    pub fn outer(&self, inner: Rect, aspect: &str) -> Rect {
        if !self.is_shown() {
            return inner;
        }
        let share = self.padding.clamp(0.0, 0.4);
        let pad = share * inner.width.min(inner.height) / (1.0 - 2.0 * share).max(0.2);
        let (width, height) = shaped(inner.width + 2.0 * pad, inner.height + 2.0 * pad, aspect);
        let (width, height) = (round(width), round(height));
        Rect::new(
            round(inner.x - (width - inner.width) / 2.0),
            round(inner.y - (height - inner.height) / 2.0),
            width,
            height,
        )
    }

    /// The radius of the corners of `inner`.
    pub fn corner(&self, inner: Rect) -> f64 {
        if !self.is_shown() {
            return 0.0;
        }
        self.radius.clamp(0.0, 0.5) * inner.width.min(inner.height)
    }
}

/// Width over height; `None` for the picture's own shape.
pub fn aspect_ratio(aspect: &str) -> Option<f64> {
    let (width, height) = aspect.split_once(':')?;
    let (width, height): (f64, f64) = (width.parse().ok()?, height.parse().ok()?);
    (width > 0.0 && height > 0.0).then_some(width / height)
}

/// The smallest box of shape `aspect` that holds a size.
fn shaped(width: f64, height: f64, aspect: &str) -> (f64, f64) {
    match aspect_ratio(aspect) {
        None => (width, height),
        Some(ratio) if ratio > width / height => (height * ratio, height),
        Some(ratio) => (width, width / ratio),
    }
}

/// The ends of a CSS gradient at `angle` over `rect`.
pub fn gradient_ends(angle: f64, rect: Rect) -> (Point, Point) {
    let (dx, down) = angle.to_radians().sin_cos();
    let dy = -down;
    let half = ((rect.width * dx).abs() + (rect.height * dy).abs()) / 2.0;
    let middle = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    (
        middle.shifted(-dx * half, -dy * half),
        middle.shifted(dx * half, dy * half),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_a_screenshots_canvas_instead_of_shrinking_the_screenshot() {
        let inner = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let backdrop = Backdrop {
            colors: vec![Color::WHITE],
            padding: 0.1,
            ..Backdrop::default()
        };
        assert_eq!(Backdrop::default().outer(inner, "1:1"), inner);
        assert_eq!(
            backdrop.outer(inner, "auto"),
            Rect::new(-100.0, -100.0, 1200.0, 1000.0)
        );
        assert_eq!(
            backdrop.outer(inner, "1:1"),
            Rect::new(-100.0, -200.0, 1200.0, 1200.0)
        );
    }

    #[test]
    fn runs_a_gradient_from_corner_to_corner_as_css_does() {
        let (from, to) = gradient_ends(135.0, Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!(from.distance(Point::new(0.0, 0.0)) < 1e-9);
        assert!(to.distance(Point::new(100.0, 100.0)) < 1e-9);
    }

    #[test]
    fn reads_and_writes_the_stored_format() {
        let stored = concat!(
            r##"{"colors":["#6366f1","#ec4899"],"angle":90.0,"image":null,"##,
            r##""padding":0.08,"radius":0.03,"shadow":0.6}"##
        );
        let backdrop: Backdrop = serde_json::from_str(stored).unwrap();
        assert_eq!(backdrop.colors, [Color(0x6366f1), Color(0xec4899)]);
        assert_eq!(serde_json::to_string(&backdrop).unwrap(), stored);
    }
}
