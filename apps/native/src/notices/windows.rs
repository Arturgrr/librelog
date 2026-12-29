//! The window of the cards. X11, Windows and macOS let the app place it; under
//! Wayland it is a layer where the compositor has those, and otherwise a small
//! window wherever it puts it.

use gpui::{
    App, AppContext as _, Bounds, Entity, Pixels, Size, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px, size,
};

use super::{
    Cards, Notices, Place,
    card::{ROOM, WIDTH},
};
use crate::{identity::APP_ID, sharing};

const TOP: f32 = 15.;
const RIGHT: f32 = 24.;

#[derive(Default)]
pub struct Corner(Option<WindowHandle<Cards>>);

impl Corner {
    fn try_show(
        &mut self,
        notices: &Entity<Notices>,
        height: f32,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        let size = size(px(WIDTH + ROOM * 2.), px(height));
        let resized = self.0.is_some_and(|window| {
            window
                .update(cx, |_, window, _| window.resize(size))
                .is_ok()
        });
        if !resized {
            self.0 = Some(open(notices, size, cx)?);
        }
        #[cfg(target_os = "linux")]
        if let Some(window) = self.0 {
            x11::place(window, size, cx)?;
        }
        Ok(())
    }
}

impl Place for Corner {
    fn show(&mut self, notices: &Entity<Notices>, height: f32, cx: &mut App) {
        if let Err(error) = self.try_show(notices, height, cx) {
            tracing::warn!(%error, "a notification can't show");
        }
    }

    fn close(&mut self, cx: &mut App) {
        if let Some(window) = self.0.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
}

fn open(
    notices: &Entity<Notices>,
    size: Size<Pixels>,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Cards>> {
    let screen = cx
        .primary_display()
        .map(|display| display.visible_bounds())
        .unwrap_or_default();
    let at = point(
        screen.right() - size.width - px(RIGHT - ROOM),
        screen.top() + px(TOP - ROOM),
    );
    let options = |kind| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(at, size))),
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: None,
        focus: false,
        kind,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let view = |window: &Window, cx: &mut App| {
        sharing::follow(window, cx);
        cx.new(|cx| Cards::new(notices.clone(), cx))
    };
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        use gpui::layer_shell::{
            Anchor, KeyboardInteractivity, Layer, LayerShellNotSupportedError, LayerShellOptions,
        };
        let layer = WindowKind::LayerShell(LayerShellOptions {
            namespace: "librelog-notices".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::RIGHT,
            margin: Some((px(TOP - ROOM), px(RIGHT - ROOM), px(0.), px(0.))),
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

#[cfg(target_os = "linux")]
mod x11 {
    use anyhow::Context as _;
    use gpui::{App, Pixels, Size, WindowHandle};
    use raw_window_handle::HasWindowHandle;

    use super::{RIGHT, ROOM, TOP};
    use crate::{dictation::hud::system::Desktop, notices::Cards};

    /// Over the other windows, in the corner of the main screen that the panels
    /// of the desktop leave free.
    pub fn place(
        window: WindowHandle<Cards>,
        size: Size<Pixels>,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        if cx.compositor_name() == "Wayland" {
            return Ok(());
        }
        let desktop = Desktop::connect()?;
        let monitors = desktop.monitors()?;
        let monitor = monitors.iter().find(|monitor| monitor.primary);
        let free = monitor.or(monitors.first()).context("no monitor")?.free;
        window.update(cx, |_, window, _| {
            let scale = window.scale_factor();
            let pixels = |points: f32| (points * scale).round();
            let (width, height) = (
                pixels(f32::from(size.width)),
                pixels(f32::from(size.height)),
            );
            let x = free.x + free.width - width - pixels(RIGHT - ROOM);
            let y = free.y + pixels(TOP - ROOM);
            let handle = HasWindowHandle::window_handle(window)?.as_raw();
            desktop.cover(handle, (x as i32, y as i32), (width as u32, height as u32))
        })?
    }
}
