//! Where the floating bar's window goes and how large it is, in logical points,
//! y down.

use crate::dictation::hud::place::Area;

/// Room for the shadow around the plate.
pub const INSET: f32 = 4.;
const MARGIN: f32 = 8.;
pub const BAR: f32 = 38.;
pub const PADDING: f32 = 4.;
pub const BUTTON: f32 = 30.;
const STOP: f32 = 62.;
/// Without the pin beside it.
const STOP_ALONE: f32 = 68.;
pub const EXPANDED: (f32, f32) = (360., 430.);
pub const HANDLE_ABOVE: f32 = 7.;
pub const HANDLE: f32 = 12.;
/// The handle and the room around it, which is there also when it doesn't show.
pub const HANDLE_ROOM: f32 = HANDLE_ABOVE + HANDLE + 2.;

pub fn stop_width(pins: bool) -> f32 {
    if pins { STOP } else { STOP_ALONE }
}

/// To stop, pause, mute, pin when there is something to pin, and hide.
pub fn controls_width(pins: bool) -> f32 {
    let buttons = if pins { 4. } else { 3. };
    stop_width(pins) + buttons * BUTTON
}

/// What the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub expanded: bool,
    pub pins: bool,
}

impl Shape {
    pub fn size(self) -> (f32, f32) {
        let (width, height) = if self.expanded {
            EXPANDED
        } else {
            (controls_width(self.pins) + PADDING * 2., BAR)
        };
        (width + INSET * 2., height + HANDLE_ROOM + INSET * 2.)
    }
}

/// Where the window is, and the controls in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub frame: Area,
    /// The transcript is over the controls.
    pub upward: bool,
    /// The middle of the controls from the left of the window.
    pub controls: f32,
}

impl Placed {
    /// The middle of the controls on the screen.
    pub fn anchor(&self) -> (f32, f32) {
        let height = self.frame.height;
        (
            self.frame.x + self.controls,
            self.frame.y + controls_middle(height, self.upward),
        )
    }
}

fn controls_middle(height: f32, upward: bool) -> f32 {
    if upward {
        height - INSET - BAR / 2.
    } else {
        INSET + HANDLE_ROOM + BAR / 2.
    }
}

fn within(value: f32, from: f32, to: f32) -> f32 {
    value.min(to).max(from)
}

/// Keeps the controls where they are on the screen, and opens the transcript to
/// the side with more room. Without an anchor it is at the bottom, in the middle.
pub fn place(shape: Shape, anchor: Option<(f32, f32)>, free: Area) -> Placed {
    let compact = Shape {
        expanded: false,
        ..shape
    }
    .size();
    let anchor = anchor.unwrap_or((
        free.x + free.width / 2.,
        free.y + free.height - MARGIN - compact.1 + controls_middle(compact.1, false),
    ));
    let (width, height) = shape.size();
    let width = width.min(free.width);
    let least = height.min(compact.1).min(free.height);
    let bottom = free.y + free.height;
    let upward = shape.expanded && anchor.1 - free.y > bottom - anchor.1;
    let (y, height) = if upward {
        let end = within(anchor.1 + INSET + BAR / 2., free.y + least, bottom);
        let height = height.min(end - free.y);
        (end - height, height)
    } else {
        let y = anchor.1 - controls_middle(height, false);
        let y = within(y, free.y, bottom - least);
        (y, height.min(bottom - y))
    };
    let x = within(anchor.0 - width / 2., free.x, free.x + free.width - width);
    let half = controls_width(shape.pins) / 2. + INSET;
    Placed {
        frame: Area {
            x,
            y,
            width,
            height,
        },
        upward,
        controls: within(anchor.0 - x, half, width - half),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 0.,
        y: 0.,
        width: 1920.,
        height: 1040.,
    };
    const SMALL: Shape = Shape {
        expanded: false,
        pins: true,
    };
    const LARGE: Shape = Shape {
        expanded: true,
        pins: true,
    };

    #[test]
    fn it_begins_at_the_bottom_in_the_middle() {
        let placed = place(SMALL, None, SCREEN);
        assert_eq!((placed.frame.width, placed.frame.height), (198., 67.));
        assert_eq!((placed.frame.x, placed.frame.y), (861., 965.));
        assert_eq!(place(SMALL, Some(placed.anchor()), SCREEN), placed);
    }

    #[test]
    fn the_controls_stay_where_they_are_when_it_opens_and_shuts() {
        for anchor in [(960., 1000.), (960., 60.), (400., 500.)] {
            let open = place(LARGE, Some(anchor), SCREEN);
            assert_eq!(open.anchor(), anchor);
            assert_eq!(open.upward, anchor.1 > 520.);
            let shut = place(SMALL, Some(open.anchor()), SCREEN);
            assert_eq!(shut.anchor(), anchor);
        }
    }

    #[test]
    fn at_the_edge_it_stays_on_the_screen() {
        let shut = place(SMALL, Some((0., 1040.)), SCREEN);
        assert_eq!((shut.frame.x, shut.frame.y), (0., 973.));
        let open = place(LARGE, Some(shut.anchor()), SCREEN);
        assert_eq!(open.frame.x, 0.);
        assert_eq!(open.anchor(), shut.anchor());
        let low = Area {
            height: 300.,
            ..SCREEN
        };
        let open = place(LARGE, Some((960., 280.)), low);
        assert!(open.frame.y >= 0. && open.frame.height <= 300.);
    }
}
