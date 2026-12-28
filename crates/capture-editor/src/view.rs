use crate::{Point, Rect};

/// How the picture is zoomed and moved; no zoom fits it in the stage.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewState {
    pub zoom: Option<f64>,
    pub pan: Point,
}

/// The size of the canvas, in the window's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stage {
    pub width: f64,
    pub height: f64,
}

/// A picture's point is at `zoom * point + (x, y)` on the stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    pub x: f64,
    pub y: f64,
}

const PAD: f64 = 24.0;
const MIN_ZOOM: f64 = 0.05;
const MAX_ZOOM: f64 = 8.0;

pub fn fit_zoom(stage: Stage, region: Rect, scale: f64) -> f64 {
    ((stage.width - PAD * 2.0) / region.width)
        .min((stage.height - PAD * 2.0) / region.height)
        .min(1.0 / scale)
        .max(MIN_ZOOM)
}

fn axis(size: f64, start: f64, length: f64, zoom: f64, pan: f64) -> f64 {
    let content = length * zoom;
    if content <= size - PAD * 2.0 {
        return (size - content) / 2.0 - start * zoom;
    }
    let offset = (size - content - PAD)
        .max((size - content) / 2.0 + pan)
        .min(PAD);
    offset - start * zoom
}

impl View {
    pub fn new(stage: Stage, region: Rect, scale: f64, state: ViewState) -> Self {
        let zoom = state.zoom.unwrap_or_else(|| fit_zoom(stage, region, scale));
        Self {
            zoom,
            x: axis(stage.width, region.x, region.width, zoom, state.pan.x),
            y: axis(stage.height, region.y, region.height, zoom, state.pan.y),
        }
    }

    pub fn to_image(self, screen: Point) -> Point {
        Point::new(
            (screen.x - self.x) / self.zoom,
            (screen.y - self.y) / self.zoom,
        )
    }

    pub fn to_stage(self, image: Point) -> Point {
        Point::new(image.x * self.zoom + self.x, image.y * self.zoom + self.y)
    }

    pub fn rect_to_stage(self, image: Rect) -> Rect {
        let at = self.to_stage(Point::new(image.x, image.y));
        let (width, height) = (image.width * self.zoom, image.height * self.zoom);
        Rect::new(at.x, at.y, width, height)
    }
}

fn settle(stage: Stage, region: Rect, zoom: f64, origin: Point) -> ViewState {
    let pan = |x: f64, y: f64| {
        Point::new(
            x + region.x * zoom - (stage.width - region.width * zoom) / 2.0,
            y + region.y * zoom - (stage.height - region.height * zoom) / 2.0,
        )
    };
    let zoomed = |pan| ViewState {
        zoom: Some(zoom),
        pan,
    };
    let view = View::new(stage, region, 1.0, zoomed(pan(origin.x, origin.y)));
    zoomed(pan(view.x, view.y))
}

/// Zooms keeping the picture under `anchor` where it is; no anchor is the
/// middle.
pub fn zoom_around(
    stage: Stage,
    region: Rect,
    scale: f64,
    state: ViewState,
    factor: f64,
    anchor: Option<Point>,
) -> ViewState {
    let anchor = anchor.unwrap_or(Point::new(stage.width / 2.0, stage.height / 2.0));
    let view = View::new(stage, region, scale, state);
    let zoom = (view.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    let p = view.to_image(anchor);
    let origin = Point::new(anchor.x - p.x * zoom, anchor.y - p.y * zoom);
    settle(stage, region, zoom, origin)
}

pub fn pan_by(
    stage: Stage,
    region: Rect,
    scale: f64,
    state: ViewState,
    dx: f64,
    dy: f64,
) -> ViewState {
    let view = View::new(stage, region, scale, state);
    settle(
        stage,
        region,
        view.zoom,
        Point::new(view.x + dx, view.y + dy),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: Stage = Stage {
        width: 848.0,
        height: 648.0,
    };
    const REGION: Rect = Rect::new(0.0, 0.0, 1600.0, 1000.0);

    #[test]
    fn fits_and_centers_the_picture() {
        let view = View::new(STAGE, REGION, 1.0, ViewState::default());
        assert_eq!(view.zoom, 0.5);
        assert_eq!((view.x, view.y), (24.0, 74.0));
        let small = View::new(
            STAGE,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            2.0,
            ViewState::default(),
        );
        assert_eq!(small.zoom, 0.5);
    }

    #[test]
    fn zooms_around_the_pointer_and_stops_the_pan_at_the_edges() {
        let anchor = Point::new(424.0, 324.0);
        let fit = ViewState::default();
        let before = View::new(STAGE, REGION, 1.0, fit).to_image(anchor);
        let state = zoom_around(STAGE, REGION, 1.0, fit, 4.0, Some(anchor));
        let view = View::new(STAGE, REGION, 1.0, state);
        assert_eq!(view.zoom, 2.0);
        assert!(view.to_image(anchor).distance(before) < 1e-9);

        let panned = pan_by(STAGE, REGION, 1.0, state, 1e6, 1e6);
        let view = View::new(STAGE, REGION, 1.0, panned);
        assert_eq!((view.x, view.y), (PAD, PAD));
        let back = pan_by(STAGE, REGION, 1.0, panned, -10.0, 0.0);
        assert_eq!(View::new(STAGE, REGION, 1.0, back).x, PAD - 10.0);
    }
}
