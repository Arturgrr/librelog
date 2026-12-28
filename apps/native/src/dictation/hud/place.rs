//! Where the HUD's window goes, in logical points, y down.

use anlg_dictation_engine::hud::{HudAppearance, HudPosition};

/// The window at the usual size: the scope, and the live text at its side.
const WINDOW: (f32, f32) = (560., 100.);
/// The window's margin from the top of the work area, as Hex's.
const TOP_OFFSET: f32 = 12.;
/// The window's margin from the bottom of the work area: clear of the taskbar
/// or a dock, as Hex's bottom position on macOS. The settings may choose
/// another, up to `BOTTOM_GAP_MAX`.
const BOTTOM_OFFSET: f32 = 24.;
const BOTTOM_GAP_MAX: f32 = 400.;
/// The middle of the scope's plate from the window's top, or from its bottom
/// where the window sits at the screen's, and half the plate's height.
pub const PLATE_MIDDLE: f32 = 40.;
const PLATE_HALF: f32 = 13.;
/// Beside the pointer, the gap from its hotspot down to the plate's top, clear
/// of the arrow below it, and up to the plate's bottom where the plate flips
/// above the pointer near the work area's bottom, as Hex's.
const POINTER_BELOW: f32 = 28.;
const POINTER_ABOVE: f32 = 12.;

/// A part of the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Where the settings put the HUD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placing {
    pub position: HudPosition,
    pub follow_pointer: bool,
    pub bottom_gap: Option<u16>,
    pub scale: f32,
}

/// How large the person wants the HUD, 1 for its usual size.
pub fn scale(appearance: Option<HudAppearance>) -> f32 {
    appearance.map_or(1., |look| f32::from(look.scale.clamp(25, 200)) / 100.)
}

/// The window grows with a larger HUD, so nothing is cut, and stays as it is
/// with a smaller one.
fn growth(scale: f32) -> f32 {
    scale.max(1.)
}

pub fn window_size(scale: f32) -> (f32, f32) {
    (WINDOW.0 * growth(scale), WINDOW.1 * growth(scale))
}

/// The plate's middle from the edge of the window that faces the screen's.
pub fn plate_middle(scale: f32) -> f32 {
    PLATE_MIDDLE * growth(scale)
}

impl Placing {
    /// Whether the live text goes above the scope, away from the pointer.
    pub fn at_bottom(&self) -> bool {
        self.position == HudPosition::Bottom
    }

    /// The window's margin from the edge it is at. A larger HUD keeps the
    /// middle of its plate where the usual one has it, as far as it fits.
    pub fn margin(&self) -> f32 {
        let margin = if self.at_bottom() {
            self.bottom_gap
                .map_or(BOTTOM_OFFSET, |gap| f32::from(gap).min(BOTTOM_GAP_MAX))
        } else {
            TOP_OFFSET
        };
        (margin + PLATE_MIDDLE - plate_middle(self.scale)).max(0.)
    }

    /// The window's top left corner in a work area, and whether it is laid out
    /// for the bottom: centred, at the top or the chosen gap above the bottom,
    /// or with its plate just below the `pointer` (above it near the bottom),
    /// inside the work area. A notch is macOS's; here it is the top.
    pub fn origin(&self, area: Area, pointer: Option<(f32, f32)>) -> ((f32, f32), bool) {
        let (width, height) = window_size(self.scale);
        let middle = plate_middle(self.scale);
        // The last one wins where the window is larger than the area.
        let within = |value: f32, low: f32, room: f32| value.min(low + room).max(low);
        if let Some(pointer) = pointer.filter(|_| self.follow_pointer) {
            let x = within(pointer.0 - width / 2., area.x, area.width - width);
            let half = PLATE_HALF * self.scale;
            let below = pointer.1 + POINTER_BELOW + half;
            let bottom = below + half > area.y + area.height;
            let y = if bottom {
                pointer.1 - POINTER_ABOVE - half - (height - middle)
            } else {
                below - middle
            };
            return ((x, within(y, area.y, area.height - height)), bottom);
        }
        let x = area.x + (area.width - width) / 2.;
        if self.at_bottom() {
            // Never above the work area's middle, whatever the gap.
            let y = (area.y + area.height - height - self.margin())
                .max(area.y + (area.height - height) / 2.);
            (((x), y), true)
        } else {
            ((x, area.y + self.margin()), false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1920 × 1080 display right of the primary one, its taskbar 48 px tall
    /// at the bottom: Bottom must clear the taskbar, not cover it.
    const AREA: Area = Area {
        x: 1920.,
        y: 0.,
        width: 1920.,
        height: 1032.,
    };

    fn at(position: HudPosition, bottom_gap: Option<u16>) -> Placing {
        Placing {
            position,
            follow_pointer: false,
            bottom_gap,
            scale: 1.,
        }
    }

    #[test]
    fn sits_at_the_top_or_above_the_taskbar() {
        let place = |placing: Placing| placing.origin(AREA, None);
        let x = 1920. + 680.;
        assert_eq!(place(at(HudPosition::Top, None)), ((x, 12.), false));
        assert_eq!(place(at(HudPosition::Notch, None)), ((x, 12.), false));
        let bottom = |gap| place(at(HudPosition::Bottom, gap));
        assert_eq!(bottom(None), ((x, 1032. - 100. - 24.), true));
        assert_eq!(bottom(Some(120)), ((x, 1032. - 100. - 120.), true));
        // Up to 400 points.
        assert_eq!(bottom(Some(1000)), ((x, 1032. - 100. - 400.), true));
    }

    #[test]
    fn beside_the_pointer_stays_in_the_work_area() {
        let placing = Placing {
            follow_pointer: true,
            ..at(HudPosition::Bottom, None)
        };
        let place = |pointer| placing.origin(AREA, Some(pointer));
        // The plate's middle 28 + 13 below the pointer, 40 into the window.
        assert_eq!(
            place((2900., 500.)),
            ((2900. - 280., 500. + 41. - 40.), false)
        );
        // Near the bottom, 12 + 13 above it, 60 into the window.
        assert_eq!(
            place((2900., 1010.)),
            ((2900. - 280., 1010. - 25. - 60.), true)
        );
        assert_eq!(place((1925., 2.)), ((1920., 3.), false));
    }

    #[test]
    fn a_larger_hud_keeps_its_middle_where_the_usual_one_has_it() {
        let placing = Placing {
            scale: 1.25,
            ..at(HudPosition::Bottom, Some(24))
        };
        let ((_, y), _) = placing.origin(AREA, None);
        let (_, height) = window_size(1.25);
        assert_eq!(y + height - plate_middle(1.25), 1032. - 24. - 40.);
    }
}
