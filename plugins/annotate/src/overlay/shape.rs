//! Whether the overlay lets the pointer through, as the window system
//! itself sees it: it confirms what the windowing layer was asked to do, and
//! it lets the pointer go when the main thread does not answer.

/// The window system (X, or Windows), behind a trait for tests. `id` is an
/// X window or a window handle.
pub trait Shape: Send + Sync {
    /// Whether the pointer goes through window `xid`: its input shape is
    /// empty.
    fn passes_pointer(&self, xid: u32) -> Result<bool, String>;
    /// Empties `xid`'s input shape.
    fn release(&self, xid: u32) -> Result<(), String>;
    fn unmap(&self, xid: u32) -> Result<(), String>;
    /// One click of wheel `button` where the pointer is, as if from the
    /// mouse.
    fn scroll(&self, button: u8) -> Result<(), String>;
    /// Whether screen recordings leave the window out.
    fn left_out_of_movies(&self, _xid: u32) -> bool {
        false
    }
}

/// The X wheel button a scroll by `(dx, dy)` is, along its longer axis:
/// 4 up, 5 down, 6 left, 7 right; none for no scroll.
pub fn wheel_button(dx: f64, dy: f64) -> Option<u8> {
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return None;
    }
    Some(if dy.abs() >= dx.abs() {
        if dy < 0.0 { 4 } else { 5 }
    } else if dx < 0.0 {
        6
    } else {
        7
    })
}

const LATE: &str = "the app's windows did not answer in time";

/// After the main thread was asked to make the overlay take (`takes`) or
/// let go of the pointer, with its `answer` (None: not in time): Ok only
/// once the window system shows it. A release that isn't confirmed is made
/// through the window system directly, so the pointer never stays caught.
pub fn settle(
    answer: Option<Result<(), String>>,
    takes: bool,
    xid: u32,
    x11: &dyn Shape,
) -> Result<(), String> {
    let settled = match answer {
        Some(Ok(())) => match x11.passes_pointer(xid) {
            Ok(passes) if passes != takes => Ok(()),
            Ok(_) => Err("the overlay's input shape did not change".to_owned()),
            Err(error) => Err(error),
        },
        Some(Err(error)) => Err(error),
        None => Err(LATE.to_owned()),
    };
    if settled.is_err()
        && !takes
        && let Err(error) = x11.release(xid)
    {
        tracing::warn!(%error, "annotate: releasing the pointer directly");
    }
    settled
}

/// A window the main thread could not close in time is hidden directly.
pub fn closed(answer: Option<()>, xid: Option<u32>, x11: &dyn Shape) {
    if answer.is_none()
        && let Some(xid) = xid
        && let Err(error) = x11.unmap(xid)
    {
        tracing::warn!(%error, "annotate: hiding the overlay directly");
    }
}
