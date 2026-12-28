//! Choosing an area of a frozen screen.

use crate::Rect;
use crate::view::Stage;

/// A drag shorter than this, either way, is a click.
const CLICK: f64 = 4.0;

pub fn is_click(rect: Rect) -> bool {
    rect.width < CLICK && rect.height < CLICK
}

/// Where the frozen picture goes so that `region` (the selector's monitor in
/// it) fills the window.
pub fn picture_layout(picture: Stage, region: Rect, view: Stage) -> Rect {
    let sx = view.width / region.width.max(1.0);
    let sy = view.height / region.height.max(1.0);
    Rect::new(
        0.0 - region.x * sx,
        0.0 - region.y * sy,
        picture.width * sx,
        picture.height * sy,
    )
}

/// A rectangle drawn in the window ([`Rect::between`] two points), in the
/// picture's pixels: inside `region`, rounded outwards to whole pixels.
pub fn to_picture(rect: Rect, region: Rect, view: Stage) -> Rect {
    let sx = region.width / view.width.max(1.0);
    let sy = region.height / view.height.max(1.0);
    let clamp = |value: f64, max: f64| value.max(0.0).min(max);
    let left = (clamp(rect.x, view.width) * sx).floor();
    let top = (clamp(rect.y, view.height) * sy).floor();
    let right = (clamp(rect.right(), view.width) * sx).ceil();
    let bottom = (clamp(rect.bottom(), view.height) * sy).ceil();
    Rect::new(
        region.x + left,
        region.y + top,
        right.min(region.width) - left,
        bottom.min(region.height) - top,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;

    #[test]
    fn maps_an_area_drawn_on_a_scaled_monitor_into_the_frozen_pictures_pixels() {
        // The right of two monitors, 2560 px wide, shown in a 1280 px window.
        let region = Rect::new(1920.0, 0.0, 2560.0, 1440.0);
        let view = Stage {
            width: 1280.0,
            height: 720.0,
        };
        let drawn = Rect::between(Point::new(300.4, 200.6), Point::new(100.2, 50.5));
        assert_eq!(drawn, Rect::new(100.2, 50.5, 300.4 - 100.2, 200.6 - 50.5));
        assert_eq!(
            to_picture(drawn, region, view),
            Rect::new(1920.0 + 200.0, 101.0, 601.0 - 200.0, 402.0 - 101.0)
        );
        // Dragged past the window's edge: kept on the monitor.
        assert_eq!(
            to_picture(Rect::new(1200.0, 700.0, 500.0, 500.0), region, view),
            Rect::new(1920.0 + 2400.0, 1400.0, 160.0, 40.0)
        );
        // The whole picture is laid out so that the monitor fills the window.
        let picture = Stage {
            width: 4480.0,
            height: 1440.0,
        };
        assert_eq!(
            picture_layout(picture, region, view),
            Rect::new(-960.0, 0.0, 2240.0, 720.0)
        );
    }

    #[test]
    fn tells_a_click_from_a_drag() {
        let drag = |x, y| Rect::between(Point::new(10.0, 10.0), Point::new(x, y));
        assert!(is_click(drag(12.0, 13.0)));
        assert!(!is_click(drag(10.0, 30.0)));
    }
}
