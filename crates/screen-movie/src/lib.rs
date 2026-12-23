//! Screen movies on Windows: a monitor's pictures (Windows.Graphics.Capture), H.264 movies written
//! and read back with Media Foundation, and the few questions about monitors, windows and the
//! pointer a recorder asks. macOS records with ScreenCaptureKit (`anlg_annotate_macos`) and Linux
//! with the desktop's portal and GStreamer (`tauri_plugin_capture`), so the rest of this crate is
//! only the arithmetic, which is tested everywhere.

mod timeline;
#[cfg(target_os = "windows")]
mod windows;

pub use timeline::{Cadence, Downsampler};
#[cfg(target_os = "windows")]
pub use windows::*;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && y >= self.y
            && i64::from(x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(y) < i64::from(self.y) + i64::from(self.height)
    }

    /// The part inside `bounds`; `None` when nothing is.
    pub fn within(&self, bounds: Rect) -> Option<Rect> {
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(bounds.x) + i64::from(bounds.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(bounds.y) + i64::from(bounds.height));
        let (x, y) = (self.x.max(bounds.x), self.y.max(bounds.y));
        let (width, height) = (right - i64::from(x), bottom - i64::from(y));
        (width > 0 && height > 0).then_some(Rect {
            x,
            y,
            width: width as u32,
            height: height as u32,
        })
    }
}

/// `rect` of a `width`-wide picture of 4-byte pixels, row after row; the picture must hold it.
pub fn crop(picture: &[u8], width: u32, rect: Rect) -> Vec<u8> {
    let row = rect.width as usize * 4;
    let mut out = Vec::with_capacity(row * rect.height as usize);
    for y in 0..rect.height as usize {
        let start = ((rect.y as usize + y) * width as usize + rect.x as usize) * 4;
        out.extend_from_slice(&picture[start..start + row]);
    }
    out
}

/// The parts of `rect` that none of `above` covers.
pub fn uncovered(rect: Rect, above: &[Rect]) -> Vec<Rect> {
    let mut parts = vec![rect];
    for cover in above {
        parts = parts
            .into_iter()
            .flat_map(|part| {
                let Some(hidden) = part.within(*cover) else {
                    return vec![part];
                };
                let below = hidden.y + hidden.height as i32;
                let right = hidden.x + hidden.width as i32;
                [
                    Rect {
                        height: (hidden.y - part.y) as u32,
                        ..part
                    },
                    Rect {
                        y: below,
                        height: (part.y + part.height as i32 - below) as u32,
                        ..part
                    },
                    Rect {
                        width: (hidden.x - part.x) as u32,
                        y: hidden.y,
                        height: hidden.height,
                        ..part
                    },
                    Rect {
                        x: right,
                        width: (part.x + part.width as i32 - right) as u32,
                        ..hidden
                    },
                ]
                .into_iter()
                .filter(|part| part.width > 0 && part.height > 0)
                .collect()
            })
            .collect();
    }
    parts
}

/// Paints `rect` of a `width`-wide picture black.
pub fn blacken(picture: &mut [u8], width: u32, rect: Rect) {
    for y in 0..rect.height as usize {
        let start = ((rect.y as usize + y) * width as usize + rect.x as usize) * 4;
        for pixel in picture[start..start + rect.width as usize * 4].chunks_exact_mut(4) {
            pixel.copy_from_slice(&[0, 0, 0, 255]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_covers_a_hidden_window_stays_visible() {
        let hidden = Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let above = [
            Rect {
                x: 4,
                y: 4,
                width: 2,
                height: 2,
            },
            Rect {
                x: -5,
                y: 8,
                width: 30,
                height: 9,
            },
        ];
        let parts = uncovered(hidden, &above);
        for y in 0..10 {
            for x in 0..10 {
                let covered = (4..6).contains(&x) && (4..6).contains(&y) || y >= 8;
                let painted = parts.iter().filter(|part| part.contains(x, y)).count();
                assert_eq!(painted, usize::from(!covered), "{x},{y}");
            }
        }
        assert!(uncovered(hidden, &[hidden]).is_empty());
    }

    #[test]
    fn a_window_partly_off_the_monitor_is_hidden_only_where_it_shows() {
        let monitor = Rect {
            x: -4,
            y: 0,
            width: 4,
            height: 3,
        };
        let window = Rect {
            x: -2,
            y: 1,
            width: 10,
            height: 10,
        };
        let shown = window.within(monitor).unwrap();
        assert_eq!(
            shown,
            Rect {
                x: -2,
                y: 1,
                width: 2,
                height: 2
            }
        );
        assert_eq!(Rect { x: 0, ..window }.within(monitor), None);

        let mut picture = vec![9_u8; 4 * 3 * 4];
        let local = Rect {
            x: shown.x - monitor.x,
            y: shown.y - monitor.y,
            ..shown
        };
        blacken(&mut picture, 4, local);
        assert_eq!(crop(&picture, 4, local), [0, 0, 0, 255].repeat(4));
        assert_eq!(picture.iter().filter(|byte| **byte == 9).count(), 8 * 4);
    }
}
