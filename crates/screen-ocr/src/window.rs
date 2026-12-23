//! Pictures of one window: the one in front, or a process's. Only that window is in the picture
//! on macOS and Windows; under X it is what the window itself drew.
//!
//! On Linux only X can hand over a window, so a native Wayland app has none here: [`front`]
//! answers `None`, never another window's picture.

use image::RgbaImage;

use crate::Rect;

/// Smaller than this is a tooltip or a menu, not a window anybody reads.
const LEAST: (u32, u32) = (120, 80);

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub id: u32,
    pub pid: u32,
    pub title: String,
    /// On the desktop, in the system's own units.
    pub rect: Rect,
}

impl Window {
    fn readable(&self) -> bool {
        self.rect.width >= LEAST.0 as f32 && self.rect.height >= LEAST.1 as f32
    }
}

/// Whether windows can be pictured: false on macOS without the Screen Recording permission,
/// where a picture would only show the wallpaper. Never asks for it.
pub fn allowed() -> bool {
    #[cfg(target_os = "macos")]
    return objc2_core_graphics::CGPreflightScreenCaptureAccess();
    #[cfg(not(target_os = "macos"))]
    true
}

/// The window in front, or `None` where it can't be told.
pub fn front() -> Option<Window> {
    system::front().filter(Window::readable)
}

/// The largest window of process `pid`, or the one titled `title` when it has it.
pub fn of_process(pid: u32, title: Option<&str>) -> Option<Window> {
    let title = title.map(str::trim).filter(|title| !title.is_empty());
    system::all()
        .into_iter()
        .filter(|window| window.pid == pid && window.readable())
        .max_by(|a, b| {
            let rank = |window: &Window| {
                let titled = title.is_some_and(|title| window.title.trim() == title);
                (titled, window.rect.width * window.rect.height)
            };
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
}

/// The windows of the processes in `pids` that are large enough to read, the largest first.
pub fn of_processes(pids: &[u32]) -> Vec<Window> {
    let mut windows: Vec<Window> = system::all()
        .into_iter()
        .filter(|window| pids.contains(&window.pid) && window.readable())
        .collect();
    let area = |window: &Window| window.rect.width * window.rect.height;
    windows.sort_by(|a, b| area(b).total_cmp(&area(a)));
    windows
}

/// The window's picture, in physical pixels. Blocks: call it off the main thread.
pub fn picture(window: &Window) -> Result<RgbaImage, String> {
    system::picture(window)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod system {
    use super::*;

    fn window(found: &xcap::Window) -> Option<Window> {
        if found.is_minimized().unwrap_or(false) {
            return None;
        }
        Some(Window {
            id: found.id().ok()?,
            pid: found.pid().ok()?,
            title: found.title().unwrap_or_default(),
            rect: Rect {
                x: found.x().ok()? as f32,
                y: found.y().ok()? as f32,
                width: found.width().ok()? as f32,
                height: found.height().ok()? as f32,
            },
        })
    }

    /// Both systems list windows from the front to the back.
    pub fn front() -> Option<Window> {
        xcap::Window::all()
            .ok()?
            .iter()
            .filter(|found| found.is_focused().unwrap_or(false))
            .filter_map(window)
            .find(Window::readable)
    }

    pub fn all() -> Vec<Window> {
        xcap::Window::all()
            .map(|windows| windows.iter().filter_map(window).collect())
            .unwrap_or_default()
    }

    pub fn picture(window: &Window) -> Result<RgbaImage, String> {
        xcap::Window::all()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|found| found.id().is_ok_and(|id| id == window.id))
            .ok_or_else(|| "the window is gone".to_owned())?
            .capture_image()
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "linux")]
mod system {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, ImageFormat, ImageOrder};
    use x11rb::rust_connection::RustConnection;

    use super::*;

    struct X {
        connection: RustConnection,
        root: u32,
    }

    impl X {
        fn connect() -> Option<Self> {
            let (connection, screen) = x11rb::connect(None).ok()?;
            let root = connection.setup().roots.get(screen)?.root;
            Some(Self { connection, root })
        }

        fn atom(&self, name: &str) -> Option<u32> {
            let atom = self.connection.intern_atom(true, name.as_bytes()).ok()?;
            Some(atom.reply().ok()?.atom).filter(|atom| *atom != 0)
        }

        fn numbers(&self, window: u32, name: &str) -> Vec<u32> {
            let read = || {
                self.connection
                    .get_property(false, window, self.atom(name)?, AtomEnum::ANY, 0, 4096)
                    .ok()?
                    .reply()
                    .ok()?
                    .value32()
                    .map(Iterator::collect)
            };
            read().unwrap_or_default()
        }

        fn title(&self, window: u32) -> String {
            let read = |atom: u32| {
                let reply = self
                    .connection
                    .get_property(false, window, atom, AtomEnum::ANY, 0, 1024)
                    .ok()?
                    .reply()
                    .ok()?;
                Some(String::from_utf8_lossy(&reply.value).into_owned())
                    .filter(|title| !title.is_empty())
            };
            self.atom("_NET_WM_NAME")
                .and_then(read)
                .or_else(|| read(AtomEnum::WM_NAME.into()))
                .unwrap_or_default()
        }

        fn window(&self, id: u32) -> Option<Window> {
            let place = self.connection.get_geometry(id).ok()?.reply().ok()?;
            let on_root = self
                .connection
                .translate_coordinates(id, self.root, 0, 0)
                .ok()?
                .reply()
                .ok()?;
            Some(Window {
                id,
                pid: self
                    .numbers(id, "_NET_WM_PID")
                    .first()
                    .copied()
                    .unwrap_or(0),
                title: self.title(id),
                rect: Rect {
                    x: f32::from(on_root.dst_x),
                    y: f32::from(on_root.dst_y),
                    width: f32::from(place.width),
                    height: f32::from(place.height),
                },
            })
        }
    }

    pub fn front() -> Option<Window> {
        let x = X::connect()?;
        // Zero while a native Wayland window has the focus.
        let id = *x.numbers(x.root, "_NET_ACTIVE_WINDOW").first()?;
        (id != 0).then(|| x.window(id)).flatten()
    }

    pub fn all() -> Vec<Window> {
        let Some(x) = X::connect() else {
            return Vec::new();
        };
        x.numbers(x.root, "_NET_CLIENT_LIST")
            .into_iter()
            .filter_map(|id| x.window(id))
            .collect()
    }

    pub fn picture(window: &Window) -> Result<RgbaImage, String> {
        let x = X::connect().ok_or("X can't be reached")?;
        let failed = |error: &dyn std::fmt::Display| format!("the window can't be read: {error}");
        let place = x
            .connection
            .get_geometry(window.id)
            .map_err(|error| failed(&error))?
            .reply()
            .map_err(|error| failed(&error))?;
        let (width, height) = (place.width, place.height);
        let image = x
            .connection
            .get_image(ImageFormat::Z_PIXMAP, window.id, 0, 0, width, height, !0)
            .map_err(|error| failed(&error))?
            .reply()
            .map_err(|error| failed(&error))?;
        let setup = x.connection.setup();
        let format = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == image.depth)
            .ok_or("an unknown picture format")?;
        // Every desktop draws at 8 bits a channel; others are left unread.
        if format.bits_per_pixel != 32 || !matches!(image.depth, 24 | 32) {
            return Err(format!("a picture of {} bits", image.depth));
        }
        let rgba = image
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| match setup.image_byte_order {
                ImageOrder::MSB_FIRST => [pixel[1], pixel[2], pixel[3], 255],
                _ => [pixel[2], pixel[1], pixel[0], 255],
            })
            .collect();
        RgbaImage::from_raw(u32::from(width), u32::from(height), rgba)
            .ok_or_else(|| "the picture came back short".into())
    }
}
