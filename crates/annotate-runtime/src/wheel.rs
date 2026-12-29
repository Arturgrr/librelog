/// A wheel click's worth of a scroll in pixels, as WebKitGTK reports one.
pub const PIXELS_PER_CLICK: f64 = 53.0;
/// X scrolls three lines per wheel click.
pub const LINES_PER_CLICK: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollUnit {
    Pixels,
    Lines,
    /// Rare from a wheel: one counts as a click.
    Pages,
}

/// Gathers a scroll into whole wheel clicks: a touchpad's many small deltas add up to the clicks
/// they are worth, instead of one click each. Returns the clicks along x and y, and what is left
/// over for the next event.
pub fn wheel_clicks(
    pending: (f64, f64),
    delta: (f64, f64),
    unit: ScrollUnit,
) -> ((i32, i32), (f64, f64)) {
    let click = match unit {
        ScrollUnit::Pixels => PIXELS_PER_CLICK,
        ScrollUnit::Lines => LINES_PER_CLICK,
        ScrollUnit::Pages => 1.0,
    };
    let x = pending.0 + delta.0 / click;
    let y = pending.1 + delta.1 / click;
    ((x.trunc() as i32, y.trunc() as i32), (x.fract(), y.fract()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touchpads_small_deltas_add_up_to_whole_clicks() {
        let mut pending = (0.0, 0.0);
        let mut total = 0;
        for _ in 0..20 {
            let (clicks, rest) = wheel_clicks(pending, (0.0, 8.0), ScrollUnit::Pixels);
            total += clicks.1;
            pending = rest;
        }
        assert_eq!(total, (20.0 * 8.0 / PIXELS_PER_CLICK) as i32);
        let (lines, _) = wheel_clicks((0.0, 0.0), (0.0, -3.0), ScrollUnit::Lines);
        assert_eq!(lines, (0, -1));
    }
}
