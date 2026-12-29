//! The ink and the capsule as windows over the recorded monitor, placed through
//! X11 or XWayland. The engine asks for them from its own threads, and all of
//! it is done on the main one.

use std::{
    rc::Rc,
    sync::{Arc, OnceLock, mpsc},
    time::Duration,
};

use anlg_annotate_engine::{
    AnnotateSurface,
    overlay::{Built, CAPSULE, Monitor, Moved, Opened, Overlay, Pane, Taking, Windows},
};
use anyhow::Context as _;
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Pixels, Render, Size, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::protocol::xproto::Rectangle;

use super::{
    capsule::Capsule,
    ink::{Ink, Tell},
};
use crate::{
    dictation::hud::system::{Desktop, id},
    identity::APP_ID,
};

/// A main thread this busy gets the windows closed instead.
const MAIN_WITHIN: Duration = Duration::from_secs(5);
/// GPUI slows windows without focus down to 30 frames a second, and these never
/// have it.
const FRAME: Duration = Duration::from_millis(10);
/// A window is on the screen from the start, and waits beyond its edge.
const AWAY: f32 = -20_000.;

type Work = Box<dyn FnOnce(&mut Panes, &mut App) + Send>;

/// The windows as the engine sees them.
pub struct AppWindows {
    main: UnboundedSender<Work>,
    placeable: bool,
    overlay: Arc<OnceLock<Arc<Overlay>>>,
}

/// The windows on the main thread.
struct Panes {
    desktop: anyhow::Result<Desktop>,
    tell: Tell,
    overlay: Arc<OnceLock<Arc<Overlay>>>,
    ink: Option<Open<Ink>>,
    capsule: Option<Open<Capsule>>,
}

struct Open<V> {
    window: AnyWindowHandle,
    view: Entity<V>,
}

impl AppWindows {
    pub fn new(cx: &App) -> Self {
        let overlay = Arc::<OnceLock<Arc<Overlay>>>::default();
        // The overlay waits for the main thread, so that one never calls it.
        let (acts, asked) = mpsc::channel::<Box<dyn FnOnce(&Overlay) + Send>>();
        let of = overlay.clone();
        let told = std::thread::Builder::new()
            .name("librelog-ink".into())
            .spawn(move || {
                for act in asked {
                    if let Some(overlay) = of.get() {
                        act(overlay);
                    }
                }
            });
        if let Err(error) = told {
            tracing::error!(%error, "annotations can't be drawn on");
        }
        let placeable = cx.compositor_name() != "Wayland";
        let mut panes = Panes {
            desktop: if placeable {
                Desktop::connect()
            } else {
                Err(anyhow::anyhow!("not an X11 app"))
            },
            tell: Rc::new(move |act| {
                let _ = acts.send(act);
            }),
            overlay: overlay.clone(),
            ink: None,
            capsule: None,
        };
        let (main, mut works) = unbounded::<Work>();
        cx.spawn(async move |cx| {
            while let Some(work) = works.next().await {
                cx.update(|cx| work(&mut panes, cx));
            }
        })
        .detach();
        Self {
            main,
            placeable,
            overlay,
        }
    }

    /// The overlay that draws in these windows, which is made after them.
    pub fn draw(&self, overlay: Arc<Overlay>) {
        let _ = self.overlay.set(overlay);
    }

    /// None when it did not run in time. It may still run later.
    fn on_main<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Panes, &mut App) -> T + Send + 'static,
    ) -> Option<T> {
        let (done, answer) = mpsc::sync_channel(1);
        self.tell(move |panes, cx| {
            let _ = done.send(work(panes, cx));
        });
        answer.recv_timeout(MAIN_WITHIN).ok()
    }

    fn tell(&self, work: impl FnOnce(&mut Panes, &mut App) + Send + 'static) {
        let _ = self.main.unbounded_send(Box::new(work));
    }
}

fn text(error: anyhow::Error) -> String {
    format!("{error:#}")
}

fn handle(window: &Window) -> anyhow::Result<RawWindowHandle> {
    Ok(HasWindowHandle::window_handle(window)?.as_raw())
}

/// A window that is seen through, over the others, and never has the focus.
fn open<V: Render>(
    size: Size<Pixels>,
    view: impl FnOnce(&mut App) -> Entity<V>,
    desktop: &Desktop,
    cx: &mut App,
) -> anyhow::Result<(Open<V>, u32)> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(AWAY), px(0.)),
            size,
        ))),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        inactive_frame_interval: Some(FRAME),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, |_, cx| view(cx))?;
    let made = opened.update(cx, |_, window, cx| {
        let handle = handle(window)?;
        desktop.let_clicks_through(handle)?;
        let open = Open {
            window: opened.into(),
            view: cx.entity(),
        };
        anyhow::Ok((open, id(handle)?))
    });
    let made = made.flatten();
    if made.is_err() {
        let _ = opened.update(cx, |_, window, _| window.remove_window());
    }
    made
}

fn close<V>(open: &mut Option<Open<V>>, cx: &mut App) {
    if let Some(open) = open.take() {
        let _ = open
            .window
            .update(cx, |_, window, _| window.remove_window());
    }
}

/// Where the overlay takes the pointer, in the screen's pixels: all around the
/// hole of the capsule.
fn around(((width, height), (x, y, w, h)): Taking, scale: f32) -> Vec<Rectangle> {
    let (left, right) = (x.clamp(0, width), (x + w).clamp(0, width));
    let (top, bottom) = (y.clamp(0, height), (y + h).clamp(0, height));
    let pixels = |value: i32| (value as f32 * scale).round() as i32;
    [
        (0, 0, width, top),
        (0, bottom, width, height),
        (0, top, left, bottom),
        (right, top, width, bottom),
    ]
    .into_iter()
    .filter(|(x, y, to_x, to_y)| x < to_x && y < to_y)
    .map(|(x, y, to_x, to_y)| Rectangle {
        x: pixels(x) as i16,
        y: pixels(y) as i16,
        width: (pixels(to_x) - pixels(x)) as u16,
        height: (pixels(to_y) - pixels(y)) as u16,
    })
    .collect()
}

impl Panes {
    fn desktop(&self) -> anyhow::Result<&Desktop> {
        self.desktop
            .as_ref()
            .map_err(|error| anyhow::anyhow!("no X server: {error:#}"))
    }

    fn monitors(&self, cx: &App) -> anyhow::Result<Vec<Monitor>> {
        let desktop = self.desktop()?;
        let display = cx.primary_display().context("no display")?;
        let scale = f64::from(desktop.width()?) / f64::from(display.bounds().size.width);
        let monitors = desktop.monitors()?.into_iter().map(|monitor| Monitor {
            x: monitor.whole.x as i32,
            y: monitor.whole.y as i32,
            width: monitor.whole.width as u32,
            height: monitor.whole.height as u32,
            scale,
            work: (
                monitor.free.x as i32,
                monitor.free.y as i32,
                monitor.free.width as u32,
                monitor.free.height as u32,
            ),
        });
        Ok(monitors.collect())
    }

    fn build_ink(&mut self, at: Monitor, cx: &mut App) -> anyhow::Result<u32> {
        let (width, height) = at.overlay();
        let points = |pixels: u32| px((f64::from(pixels) / at.scale()) as f32);
        let tell = self.tell.clone();
        let (ink, id) = open(
            size(points(width), points(height)),
            |cx| cx.new(|_| Ink::new(tell)),
            self.desktop()?,
            cx,
        )?;
        self.ink = Some(ink);
        self.loaded(Pane::Ink);
        Ok(id)
    }

    fn build_capsule(&mut self, cx: &mut App) -> anyhow::Result<()> {
        let tell = self.tell.clone();
        let (capsule, _) = open(
            size(px(CAPSULE.0 as f32), px(CAPSULE.1 as f32)),
            |cx| cx.new(|cx| Capsule::new(tell, cx)),
            self.desktop()?,
            cx,
        )?;
        self.capsule = Some(capsule);
        self.loaded(Pane::Capsule);
        Ok(())
    }

    /// Both draw themselves from their first frame on, which they already had.
    fn loaded(&self, pane: Pane) {
        if let Some(overlay) = self.overlay.get() {
            overlay.loaded(pane);
        }
    }

    fn show_ink(&self, at: Monitor, moved: Moved, cx: &mut App) -> anyhow::Result<()> {
        let (ink, desktop) = (self.ink.as_ref().context("no ink")?, self.desktop()?);
        ink.window.update(cx, |_, window, _| {
            let handle = handle(window)?;
            desktop.let_clicks_through(handle)?;
            desktop.cover(handle, (at.x, at.y), at.overlay())
        })??;
        moved(at.x, at.y);
        Ok(())
    }

    fn show_capsule(&self, at: (i32, i32), cx: &mut App) -> anyhow::Result<()> {
        let (capsule, desktop) = (
            self.capsule.as_ref().context("no capsule")?,
            self.desktop()?,
        );
        capsule.window.update(cx, |_, window, _| {
            let handle = handle(window)?;
            let scale = window.scale_factor();
            let pixels = |points: f64| (points as f32 * scale).round() as u32;
            let (width, height) = (pixels(CAPSULE.0), pixels(CAPSULE.1));
            desktop.cover(handle, at, (width, height))?;
            desktop.take_clicks(
                handle,
                &[Rectangle {
                    x: 0,
                    y: 0,
                    width: width as u16,
                    height: height as u16,
                }],
            )
        })??;
        capsule.view.update(cx, |capsule, cx| capsule.appear(cx));
        Ok(())
    }

    fn takes_pointer(&self, taking: Option<Taking>, cx: &mut App) -> anyhow::Result<()> {
        let (ink, desktop) = (self.ink.as_ref().context("no ink")?, self.desktop()?);
        ink.window.update(cx, |_, window, _| {
            let scale = window.scale_factor();
            let places = taking.map(|taking| around(taking, scale));
            desktop.take_clicks(handle(window)?, &places.unwrap_or_default())
        })?
    }
}

impl Windows for AppWindows {
    fn placeable(&self) -> bool {
        self.placeable
    }

    fn monitors(&self) -> Vec<Monitor> {
        let monitors = self.on_main(|panes, cx| panes.monitors(cx));
        monitors
            .unwrap_or_else(|| Err(anyhow::anyhow!("the app is busy")))
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "could not tell the monitors");
                Vec::new()
            })
    }

    fn build(&self, monitor: &Monitor) -> Option<Built> {
        let at = *monitor;
        self.on_main(move |panes, cx| {
            close(&mut panes.ink, cx);
            close(&mut panes.capsule, cx);
            Built {
                ink: panes.build_ink(at, cx).map_err(text),
                capsule: panes.build_capsule(cx).map_err(text),
            }
        })
    }

    fn show(&self, ink: Option<(Monitor, Moved)>, capsule: Option<(i32, i32)>) -> Option<Opened> {
        self.on_main(move |panes, cx| {
            let ink = match ink {
                Some((at, moved)) => panes.show_ink(at, moved, cx),
                None => {
                    close(&mut panes.ink, cx);
                    Ok(())
                }
            };
            if ink.is_err() {
                close(&mut panes.ink, cx);
            }
            // The capsule second, so it starts above the overlay.
            let capsule = match capsule {
                Some(at) => panes.show_capsule(at, cx),
                None => {
                    close(&mut panes.capsule, cx);
                    Ok(())
                }
            };
            if capsule.is_err() {
                close(&mut panes.capsule, cx);
            }
            Opened {
                ink: ink.map_err(text),
                capsule: capsule.map_err(text),
            }
        })
    }

    fn takes_pointer(&self, taking: Option<Taking>) -> Option<Result<(), String>> {
        self.on_main(move |panes, cx| panes.takes_pointer(taking, cx).map_err(text))
    }

    fn close(&self, close_these: &'static [Pane]) -> Option<()> {
        self.on_main(move |panes, cx| {
            for pane in close_these {
                match pane {
                    Pane::Ink => close(&mut panes.ink, cx),
                    Pane::Capsule => close(&mut panes.capsule, cx),
                }
            }
        })
    }

    fn publish(&self, surface: &AnnotateSurface) {
        let surface = surface.clone();
        self.tell(move |panes, cx| {
            if let Some(ink) = &panes.ink {
                ink.view.update(cx, |ink, cx| ink.follow(&surface, cx));
            }
            if let Some(capsule) = &panes.capsule {
                let view = &capsule.view;
                view.update(cx, |capsule, cx| capsule.follow(&surface, cx));
            }
        });
    }

    fn level(&self, level: f32) {
        self.tell(move |panes, cx| {
            if let Some(capsule) = &panes.capsule {
                capsule
                    .view
                    .update(cx, |capsule, cx| capsule.hear(level, cx));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_takes_the_pointer_everywhere_but_at_the_capsule() {
        let taken = around(((1_000, 500), (400, -4, 200, 50)), 2.);
        let takes = |x: i32, y: i32| {
            taken.iter().any(|it| {
                (i32::from(it.x)..i32::from(it.x) + i32::from(it.width)).contains(&x)
                    && (i32::from(it.y)..i32::from(it.y) + i32::from(it.height)).contains(&y)
            })
        };
        assert!(!takes(1_000, 40));
        assert!(!takes(800, 0) && takes(799, 0));
        assert!(!takes(1_199, 91) && takes(1_200, 91));
        assert!(takes(1_000, 92) && takes(1_999, 999) && takes(0, 0));
    }
}
