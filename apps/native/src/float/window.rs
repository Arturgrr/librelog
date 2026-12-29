//! The window of the floating bar. X11, Windows and macOS let the app place it;
//! under Wayland it is a layer at the bottom of the screen where the compositor
//! has those, and otherwise a small window wherever it puts it.

use gpui::{
    App, AppContext as _, Bounds, Entity, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, point, px, size,
};

use super::{
    Floating, Place,
    bar::Bar,
    place::{Placed, Shape, place},
};
use crate::{dictation::hud::place::Area, identity::APP_ID, sharing};

const NAME: &str = "Librelog";

#[derive(Default)]
pub struct OnTop {
    window: Option<WindowHandle<Bar>>,
    shape: Shape,
    placed: Option<Placed>,
    /// Where the person left the controls.
    anchor: Option<(f32, f32)>,
    /// Where the pointer took it, from the corner of the window.
    held: Option<(f32, f32)>,
}

impl OnTop {
    fn try_show(
        &mut self,
        floating: &Entity<Floating>,
        shape: Shape,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        let is_open = self
            .window
            .is_some_and(|window| window.update(cx, |_, _, _| {}).is_ok());
        if is_open && self.shape == shape {
            return Ok(());
        }
        self.shape = shape;
        let window = match self.window.filter(|_| is_open) {
            Some(window) => window,
            None => {
                let (width, height) = shape.size();
                let window = open(floating, size(px(width), px(height)), cx)?;
                self.window = Some(window);
                window
            }
        };
        self.put(window, cx)
    }

    /// Places the window by its shape and its anchor.
    fn put(&mut self, window: WindowHandle<Bar>, cx: &mut App) -> anyhow::Result<()> {
        let (shape, anchor) = (self.shape, self.anchor);
        let placed = window.update(cx, |_, window, cx| {
            let Some(free) = system::free(window, anchor, cx)? else {
                // Only the size is the app's to choose.
                let (width, height) = shape.size();
                window.resize(size(px(width), px(height)));
                return Ok(None);
            };
            let placed = place(shape, anchor, free);
            system::cover(window, placed.frame, cx)?;
            anyhow::Ok(Some(placed))
        })??;
        self.placed = placed.or_else(|| {
            let (width, height) = shape.size();
            Some(Placed {
                frame: Area {
                    x: 0.,
                    y: 0.,
                    width,
                    height,
                },
                // Its edge at the bottom of the screen stays.
                upward: shape.expanded,
                controls: width / 2.,
            })
        });
        Ok(())
    }
}

impl Place for OnTop {
    fn show(&mut self, floating: &Entity<Floating>, shape: Shape, cx: &mut App) -> Option<Placed> {
        if let Err(error) = self.try_show(floating, shape, cx) {
            tracing::warn!(%error, "the floating bar can't show");
        }
        self.placed
    }

    fn close(&mut self, cx: &mut App) {
        self.held = None;
        if let Some(window) = self.window.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn take(&mut self, window: &mut Window) {
        match system::pointer(window) {
            Some(pointer) => {
                self.held = self
                    .placed
                    .map(|it| (pointer.0 - it.frame.x, pointer.1 - it.frame.y));
            }
            None => window.start_window_move(),
        }
    }

    fn drag(&mut self, window: &mut Window, cx: &mut App) {
        let (Some(held), Some(placed)) = (self.held, &mut self.placed) else {
            return;
        };
        let Some(pointer) = system::pointer(window) else {
            return;
        };
        placed.frame.x = pointer.0 - held.0;
        placed.frame.y = pointer.1 - held.1;
        self.anchor = Some(placed.anchor());
        if let Err(error) = system::cover(window, placed.frame, cx) {
            tracing::warn!(%error, "the floating bar did not move");
        }
    }

    fn let_go(&mut self, window: &mut Window) {
        self.held = None;
        // The system moved it.
        if let (Some(frame), Some(placed)) = (system::moved(window), &mut self.placed) {
            placed.frame = frame;
            self.anchor = Some(placed.anchor());
        }
    }
}

fn open(
    floating: &Entity<Floating>,
    size: gpui::Size<gpui::Pixels>,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Bar>> {
    let screen = cx
        .primary_display()
        .map(|display| display.visible_bounds())
        .unwrap_or_default();
    let at = point(
        screen.center().x - size.width / 2.,
        screen.bottom() - size.height,
    );
    let options = |kind| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(at, size))),
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: None,
        focus: false,
        kind,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let view = |window: &mut Window, cx: &mut App| {
        // Only the person who records has to see it.
        sharing::keep_out(window);
        window.set_window_title(NAME);
        cx.new(|cx| Bar::new(floating.clone(), cx))
    };
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        use gpui::layer_shell::{
            Anchor, KeyboardInteractivity, Layer, LayerShellNotSupportedError, LayerShellOptions,
        };
        let layer = WindowKind::LayerShell(LayerShellOptions {
            namespace: "librelog-floating-bar".into(),
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            margin: Some((px(0.), px(0.), px(8.), px(0.))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        });
        match cx.open_window(options(layer), |window, cx| view(window, cx)) {
            Err(error) if error.is::<LayerShellNotSupportedError>() => {}
            opened => return opened,
        }
    }
    cx.open_window(options(WindowKind::PopUp), |window, cx| view(window, cx))
}

/// The screen and the window in the logical points of the window's display. None
/// where the app may not know them, which is Wayland.
#[cfg(not(target_os = "macos"))]
mod system {
    use gpui::{App, Window};
    use raw_window_handle::HasWindowHandle;

    use crate::dictation::hud::{place::Area, system::Desktop};

    fn desktop(window: &Window) -> Option<Desktop> {
        #[cfg(target_os = "linux")]
        if !matches!(
            HasWindowHandle::window_handle(window).ok()?.as_raw(),
            raw_window_handle::RawWindowHandle::Xcb(_)
        ) {
            return None;
        }
        let _ = window;
        Desktop::connect().ok()
    }

    /// The free room of the display with `at`, or of the main one.
    pub fn free(window: &Window, at: Option<(f32, f32)>, _: &App) -> anyhow::Result<Option<Area>> {
        let Some(desktop) = desktop(window) else {
            return Ok(None);
        };
        let scale = window.scale_factor();
        let area = match at {
            Some((x, y)) => desktop.work_area(((x * scale) as i32, (y * scale) as i32))?,
            None => desktop.main_area()?,
        };
        Ok(Some(Area {
            x: area.x / scale,
            y: area.y / scale,
            width: area.width / scale,
            height: area.height / scale,
        }))
    }

    pub fn cover(window: &mut Window, frame: Area, _: &App) -> anyhow::Result<()> {
        let Some(desktop) = desktop(window) else {
            return Ok(());
        };
        let scale = window.scale_factor();
        let pixels = |points: f32| (points * scale).round();
        desktop.cover(
            HasWindowHandle::window_handle(window)?.as_raw(),
            (pixels(frame.x) as i32, pixels(frame.y) as i32),
            (pixels(frame.width) as u32, pixels(frame.height) as u32),
        )
    }

    pub fn pointer(window: &Window) -> Option<(f32, f32)> {
        let (x, y) = desktop(window)?.pointer().ok()?;
        let scale = window.scale_factor();
        Some((x as f32 / scale, y as f32 / scale))
    }

    /// The app moves it by itself.
    pub fn moved(_: &Window) -> Option<Area> {
        None
    }
}

/// AppKit counts from the bottom of the main screen.
#[cfg(target_os = "macos")]
mod system {
    use gpui::{App, Window};
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{NSScreen, NSView, NSWindow};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use crate::dictation::hud::place::Area;

    fn native(window: &Window) -> Option<Retained<NSWindow>> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        // SAFETY: the view is GPUI's, alive while its handle is, and GPUI only
        // gives windows on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        view.window()
    }

    fn screens() -> Vec<Retained<NSScreen>> {
        let Some(main) = MainThreadMarker::new() else {
            return Vec::new();
        };
        NSScreen::screens(main).to_vec()
    }

    fn top() -> f64 {
        let first = screens().into_iter().next();
        first.map_or(0., |screen| screen.frame().size.height)
    }

    fn area(rect: NSRect, top: f64) -> Area {
        Area {
            x: rect.origin.x as f32,
            y: (top - rect.origin.y - rect.size.height) as f32,
            width: rect.size.width as f32,
            height: rect.size.height as f32,
        }
    }

    pub fn free(_: &Window, at: Option<(f32, f32)>, _: &App) -> anyhow::Result<Option<Area>> {
        let top = top();
        let screens = screens();
        let has = |screen: &&Retained<NSScreen>| {
            let area = area(screen.frame(), top);
            at.is_some_and(|(x, y)| {
                (area.x..area.x + area.width).contains(&x)
                    && (area.y..area.y + area.height).contains(&y)
            })
        };
        let screen = screens.iter().find(has).or(screens.first());
        Ok(screen.map(|screen| area(screen.visibleFrame(), top)))
    }

    pub fn cover(window: &mut Window, frame: Area, cx: &App) -> anyhow::Result<()> {
        let Some(native) = native(window) else {
            return Ok(());
        };
        let rect = NSRect::new(
            NSPoint::new(
                f64::from(frame.x),
                top() - f64::from(frame.y) - f64::from(frame.height),
            ),
            NSSize::new(f64::from(frame.width), f64::from(frame.height)),
        );
        // AppKit tells GPUI of the new size at once, which must not be in the
        // middle of something else.
        cx.spawn(async move |_| native.setFrame_display(rect, true))
            .detach();
        Ok(())
    }

    /// The system drags the window.
    pub fn pointer(_: &Window) -> Option<(f32, f32)> {
        None
    }

    pub fn moved(window: &Window) -> Option<Area> {
        Some(area(native(window)?.frame(), top()))
    }
}
