//! What GPUI can't ask of the desktop for the HUD: where the pointer and the
//! screens' free room are, moving a window, and letting clicks through it.
//! Everything here is in the screen's own pixels.

#[cfg(target_os = "linux")]
pub use x11::{Desktop, id};

#[cfg(target_os = "windows")]
pub use win32::Desktop;

/// Under Wayland there is no such desktop: an app is told neither the pointer
/// nor the screens' room, and the compositor places the HUD.
#[cfg(target_os = "linux")]
mod x11 {
    use anyhow::{Context as _, bail};
    use raw_window_handle::RawWindowHandle;
    use x11rb::{
        connection::Connection as _,
        protocol::{
            randr::ConnectionExt as _,
            shape::{ConnectionExt as _, SK, SO},
            xproto::{
                AtomEnum, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, InputFocus,
                Rectangle, StackMode,
            },
        },
        rust_connection::RustConnection,
    };

    use crate::dictation::hud::place::Area;

    pub struct Desktop {
        x: RustConnection,
        root: u32,
    }

    impl Desktop {
        pub fn connect() -> anyhow::Result<Self> {
            let (x, screen) = x11rb::connect(None)?;
            let root = x.setup().roots[screen].root;
            Ok(Self { x, root })
        }

        pub fn pointer(&self) -> anyhow::Result<(i32, i32)> {
            let pointer = self.x.query_pointer(self.root)?.reply()?;
            Ok((pointer.root_x.into(), pointer.root_y.into()))
        }

        /// The free room of the monitor that has `point`.
        pub fn work_area(&self, point: (i32, i32)) -> anyhow::Result<Area> {
            let monitors = self.monitors()?;
            let has = |monitor: &&Monitor| {
                let (x, y) = (point.0 as f32, point.1 as f32);
                let area = monitor.whole;
                (area.x..area.x + area.width).contains(&x)
                    && (area.y..area.y + area.height).contains(&y)
            };
            let monitor = monitors
                .iter()
                .find(has)
                .or_else(|| monitors.iter().find(|monitor| monitor.primary))
                .or_else(|| monitors.first())
                .context("no monitor")?;
            Ok(monitor.free)
        }

        /// The free room of the main monitor.
        pub fn main_area(&self) -> anyhow::Result<Area> {
            let monitors = self.monitors()?;
            let main = monitors.iter().find(|monitor| monitor.primary);
            Ok(main.or(monitors.first()).context("no monitor")?.free)
        }

        pub fn monitors(&self) -> anyhow::Result<Vec<Monitor>> {
            let monitors = self
                .x
                .randr_get_monitors(self.root, true)?
                .reply()?
                .monitors;
            // One rectangle for all the monitors, so it takes the panels off
            // the edges of the desktop only.
            let free = self.numbers("_NET_WORKAREA")?;
            let desktop = self.numbers("_NET_CURRENT_DESKTOP")?.first().copied();
            let free = free.as_chunks().0.get(desktop.unwrap_or(0) as usize).map(
                |&[x, y, width, height]| Area {
                    x: x as i32 as f32,
                    y: y as i32 as f32,
                    width: width as f32,
                    height: height as f32,
                },
            );
            let monitors = monitors.into_iter().map(|monitor| {
                let whole = Area {
                    x: monitor.x.into(),
                    y: monitor.y.into(),
                    width: monitor.width.into(),
                    height: monitor.height.into(),
                };
                Monitor {
                    whole,
                    free: free.and_then(|free| common(whole, free)).unwrap_or(whole),
                    primary: monitor.primary,
                }
            });
            Ok(monitors.collect())
        }

        /// How wide all the monitors are together.
        pub fn width(&self) -> anyhow::Result<u16> {
            Ok(self.x.get_geometry(self.root)?.reply()?.width)
        }

        fn numbers(&self, property: &str) -> anyhow::Result<Vec<u32>> {
            let atom = self.x.intern_atom(false, property.as_bytes())?.reply()?;
            let property = self
                .x
                .get_property(false, self.root, atom.atom, AtomEnum::CARDINAL, 0, 1024)?
                .reply()?;
            Ok(property
                .value32()
                .map(Iterator::collect)
                .unwrap_or_default())
        }

        pub fn move_to(&self, window: RawWindowHandle, x: i32, y: i32) -> anyhow::Result<()> {
            self.x
                .configure_window(id(window)?, &ConfigureWindowAux::new().x(x).y(y))?
                .check()?;
            Ok(())
        }

        /// Puts the window over the others.
        pub fn cover(
            &self,
            window: RawWindowHandle,
            (x, y): (i32, i32),
            (width, height): (u32, u32),
        ) -> anyhow::Result<()> {
            let place = ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .width(width)
                .height(height)
                .stack_mode(StackMode::ABOVE);
            self.x.configure_window(id(window)?, &place)?.check()?;
            Ok(())
        }

        /// The keys go to the window, which the window manager doesn't know.
        pub fn focus(&self, window: RawWindowHandle) -> anyhow::Result<()> {
            self.x
                .set_input_focus(InputFocus::PARENT, id(window)?, x11rb::CURRENT_TIME)?
                .check()?;
            Ok(())
        }

        /// Which window has the keys, to give them back.
        pub fn focused(&self) -> anyhow::Result<u32> {
            Ok(self.x.get_input_focus()?.reply()?.focus)
        }

        pub fn focus_again(&self, window: u32) -> anyhow::Result<()> {
            self.x
                .set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)?
                .check()?;
            Ok(())
        }

        pub fn let_clicks_through(&self, window: RawWindowHandle) -> anyhow::Result<()> {
            self.take_clicks(window, &[])
        }

        /// The window takes the pointer in these places only.
        pub fn take_clicks(
            &self,
            window: RawWindowHandle,
            places: &[Rectangle],
        ) -> anyhow::Result<()> {
            self.x
                .shape_rectangles(
                    SO::SET,
                    SK::INPUT,
                    ClipOrdering::UNSORTED,
                    id(window)?,
                    0,
                    0,
                    places,
                )?
                .check()?;
            Ok(())
        }
    }

    /// A monitor, and the part of it without the desktop's panels.
    pub struct Monitor {
        pub whole: Area,
        pub free: Area,
        pub primary: bool,
    }

    pub fn id(window: RawWindowHandle) -> anyhow::Result<u32> {
        match window {
            RawWindowHandle::Xcb(window) => Ok(window.window.get()),
            _ => bail!("not an X11 window"),
        }
    }

    fn common(a: Area, b: Area) -> Option<Area> {
        let (x, y) = (a.x.max(b.x), a.y.max(b.y));
        let width = (a.x + a.width).min(b.x + b.width) - x;
        let height = (a.y + a.height).min(b.y + b.height) - y;
        (width > 0. && height > 0.).then_some(Area {
            x,
            y,
            width,
            height,
        })
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    use anyhow::{bail, ensure};
    use raw_window_handle::RawWindowHandle;

    use crate::dictation::hud::place::Area;

    const EX_STYLE: i32 = -20;
    const EX_TRANSPARENT: isize = 0x20;
    const EX_LAYERED: isize = 0x8_0000;
    const EX_NO_ACTIVATE: isize = 0x800_0000;
    /// Keep the size and the order, and don't activate.
    const ONLY_MOVE: u32 = 0x1 | 0x4 | 0x10;
    const NO_ACTIVATE: u32 = 0x10;
    const NEAREST_MONITOR: u32 = 2;
    const EXCLUDE_FROM_CAPTURE: u32 = 0x11;

    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(point: *mut Point) -> i32;
        fn MonitorFromPoint(point: Point, flags: u32) -> *mut c_void;
        fn GetMonitorInfoW(monitor: *mut c_void, info: *mut MonitorInfo) -> i32;
        fn SetWindowPos(
            window: *mut c_void,
            after: *mut c_void,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn GetWindowLongPtrW(window: *mut c_void, index: i32) -> isize;
        fn SetWindowLongPtrW(window: *mut c_void, index: i32, value: isize) -> isize;
        fn SetWindowDisplayAffinity(window: *mut c_void, affinity: u32) -> i32;
    }

    pub struct Desktop;

    impl Desktop {
        pub fn connect() -> anyhow::Result<Self> {
            Ok(Self)
        }

        pub fn pointer(&self) -> anyhow::Result<(i32, i32)> {
            let mut point = Point::default();
            // SAFETY: the point outlives the call.
            ensure!(unsafe { GetCursorPos(&mut point) } != 0, "no pointer");
            Ok((point.x, point.y))
        }

        /// The free room of the monitor nearest to `point`.
        pub fn work_area(&self, point: (i32, i32)) -> anyhow::Result<Area> {
            let mut info = MonitorInfo {
                size: size_of::<MonitorInfo>() as u32,
                ..Default::default()
            };
            let point = Point {
                x: point.0,
                y: point.1,
            };
            // SAFETY: the info outlives the call and has its size.
            let known =
                unsafe { GetMonitorInfoW(MonitorFromPoint(point, NEAREST_MONITOR), &mut info) };
            ensure!(known != 0, "no monitor");
            let work = info.work;
            Ok(Area {
                x: work.left as f32,
                y: work.top as f32,
                width: (work.right - work.left) as f32,
                height: (work.bottom - work.top) as f32,
            })
        }

        pub fn move_to(&self, window: RawWindowHandle, x: i32, y: i32) -> anyhow::Result<()> {
            let window = handle(window)?;
            // SAFETY: the window is GPUI's, alive while its handle is.
            let moved =
                unsafe { SetWindowPos(window, std::ptr::null_mut(), x, y, 0, 0, ONLY_MOVE) };
            ensure!(moved != 0, "the window did not move");
            Ok(())
        }

        /// The free room of the main monitor, which has the first point.
        pub fn main_area(&self) -> anyhow::Result<Area> {
            self.work_area((0, 0))
        }

        /// Puts the window over the others.
        pub fn cover(
            &self,
            window: RawWindowHandle,
            (x, y): (i32, i32),
            (width, height): (u32, u32),
        ) -> anyhow::Result<()> {
            let window = handle(window)?;
            let topmost = -1_isize as *mut c_void;
            let (width, height) = (width as i32, height as i32);
            // SAFETY: the window is GPUI's, alive while its handle is.
            let placed = unsafe { SetWindowPos(window, topmost, x, y, width, height, NO_ACTIVATE) };
            ensure!(placed != 0, "the window did not move");
            Ok(())
        }

        /// And keeps the window out of recordings of the screen.
        pub fn let_clicks_through(&self, window: RawWindowHandle) -> anyhow::Result<()> {
            let window = handle(window)?;
            // SAFETY: as above.
            unsafe {
                let style = GetWindowLongPtrW(window, EX_STYLE);
                let style = style | EX_TRANSPARENT | EX_LAYERED | EX_NO_ACTIVATE;
                SetWindowLongPtrW(window, EX_STYLE, style);
                SetWindowDisplayAffinity(window, EXCLUDE_FROM_CAPTURE);
            }
            Ok(())
        }
    }

    fn handle(window: RawWindowHandle) -> anyhow::Result<*mut c_void> {
        match window {
            RawWindowHandle::Win32(window) => Ok(window.hwnd.get() as *mut c_void),
            _ => bail!("not a window of this system"),
        }
    }
}
