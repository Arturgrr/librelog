//! The windows of captures on Linux: the cards in the corner of the screen and
//! the selector over a whole one. X11 lets the app place them; under Wayland
//! they are layers where the compositor has those, and otherwise the selector is
//! a window in full screen and the cards a small one wherever it puts it. The
//! engine asks for them from its own threads, and all of it is done on the main
//! one.

use std::{
    path::Path,
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use anlg_capture_editor::Rect;
use anlg_capture_engine::{CaptureCards, Screens, Session, recorder::Monitor};
use anyhow::Context as _;
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Pixels, Render, RenderImage, Size,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    layer_shell::{
        Anchor, KeyboardInteractivity, Layer, LayerShellNotSupportedError, LayerShellOptions,
    },
    point, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{
    area::{Area, Frame},
    cards::{Act, Cards, Tell, WIDTH, stack_height},
};
use crate::{dictation::hud::system::Desktop, identity::APP_ID};

/// How far the cards are from the edges of the screen.
const INSET: f32 = 16.;
/// How long the main thread may take with a window.
const MAIN_WITHIN: Duration = Duration::from_secs(10);
/// How long the compositor takes a closed window off the screen.
const GONE_WITHIN: Duration = Duration::from_millis(150);
/// A window is on the screen from the start, and waits beyond its edge.
const AWAY: f32 = -20_000.;

type Work = Box<dyn FnOnce(&mut Panes, &mut App) + Send>;
type OnceSession = Arc<OnceLock<Arc<Session>>>;

/// The windows as the engine sees them.
pub struct AppWindows {
    main: UnboundedSender<Work>,
    selects: Arc<AtomicBool>,
    session: OnceSession,
}

/// The windows on the main thread.
struct Panes {
    /// None under Wayland, where the compositor places them.
    desktop: Option<Desktop>,
    /// The compositor has layers, as far as is known.
    layers: bool,
    session: OnceSession,
    selects: Arc<AtomicBool>,
    cards: Option<(AnyWindowHandle, Entity<Cards>)>,
    selector: Option<Selector>,
}

struct Selector {
    window: WindowHandle<Area>,
    /// Where it was put.
    monitor: Option<Monitor>,
    /// The window that had the keys, which this one took.
    before: Option<u32>,
}

impl AppWindows {
    pub fn new(cx: &App) -> Self {
        let (session, selects) = (OnceSession::default(), Arc::<AtomicBool>::default());
        let desktop = (cx.compositor_name() != "Wayland")
            .then(Desktop::connect)
            .and_then(|desktop| {
                desktop
                    .inspect_err(|error| tracing::warn!(%error, "could not ask about the desktop"))
                    .ok()
            });
        let mut panes = Panes {
            layers: cx.compositor_name() == "Wayland",
            desktop,
            session: session.clone(),
            selects: selects.clone(),
            cards: None,
            selector: None,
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
            selects,
            session,
        }
    }

    /// The session these windows are for, which is made after them.
    pub fn draw(&self, session: Arc<Session>) {
        let _ = self.session.set(session);
    }

    fn tell(&self, work: impl FnOnce(&mut Panes, &mut App) + Send + 'static) {
        let _ = self.main.unbounded_send(Box::new(work));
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

    pub fn show_cards(&self, cards: CaptureCards) {
        self.tell(move |panes, cx| {
            if let Err(error) = panes.show_cards(cards, cx) {
                tracing::warn!(%error, "the cards of the captures can't show");
                panes.close_cards(cx);
            }
        });
    }

    pub fn settle_cards(&self) {
        if self.on_main(|panes, cx| panes.close_cards(cx)).is_some() {
            std::thread::sleep(GONE_WITHIN);
        }
    }

    pub fn open_selector(&self) -> Result<(), String> {
        self.on_main(|panes, cx| {
            panes
                .open_selector(cx)
                .map_err(|error| format!("{error:#}"))
        })
        .unwrap_or_else(|| Err("the window did not open in time".into()))
    }

    pub fn selector_open(&self) -> bool {
        self.selects.load(Ordering::Relaxed)
    }

    pub fn close_selector(&self) {
        self.tell(Panes::close_selector);
    }

    pub fn selector_screens(&self) -> Screens {
        self.on_main(|panes, cx| panes.screens(cx))
            .unwrap_or(Screens {
                all: Vec::new(),
                current: None,
            })
    }
}

fn handle(window: &Window) -> anyhow::Result<RawWindowHandle> {
    Ok(HasWindowHandle::window_handle(window)?.as_raw())
}

fn options(size: Size<Pixels>, x: f32, kind: WindowKind) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(x), px(0.)),
            size,
        ))),
        titlebar: None,
        focus: false,
        kind,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    }
}

fn layer(anchor: Anchor, inset: f32, takes_keys: bool) -> WindowKind {
    WindowKind::LayerShell(LayerShellOptions {
        namespace: "librelog-captures".into(),
        layer: Layer::Overlay,
        anchor,
        // The selector also covers the panels of the desktop.
        exclusive_zone: takes_keys.then_some(px(-1.)),
        margin: Some((px(inset), px(inset), px(inset), px(inset))),
        keyboard_interactivity: if takes_keys {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        },
        ..Default::default()
    })
}

impl Panes {
    /// Opens a layer, or a window of the other kind where there are no layers.
    fn open<V: Render>(
        &mut self,
        layered: WindowOptions,
        other: WindowOptions,
        cx: &mut App,
        view: impl Fn(&mut Window, &mut App) -> Entity<V>,
    ) -> anyhow::Result<WindowHandle<V>> {
        if self.layers {
            match cx.open_window(layered, &view) {
                Err(error) if error.is::<LayerShellNotSupportedError>() => self.layers = false,
                opened => return opened,
            }
        }
        cx.open_window(other, &view)
    }

    fn show_cards(&mut self, stack: CaptureCards, cx: &mut App) -> anyhow::Result<()> {
        let count = stack.cards.len();
        if count == 0 {
            self.close_cards(cx);
            return Ok(());
        }
        let size = size(px(WIDTH), px(stack_height(count)));
        let open = match &self.cards {
            Some((window, view)) => {
                let shown = window.update(cx, |_, window, cx| {
                    view.update(cx, |cards, cx| cards.follow(stack.clone(), cx));
                    window.resize(size);
                });
                shown.is_ok()
            }
            None => false,
        };
        if !open {
            let transparent = |options: WindowOptions| WindowOptions {
                window_background: WindowBackgroundAppearance::Transparent,
                ..options
            };
            let corner = Anchor::BOTTOM | Anchor::RIGHT;
            let layered = transparent(options(size, 0., layer(corner, INSET, false)));
            let other = transparent(options(size, AWAY, WindowKind::PopUp));
            let tell = self.tell();
            let window = self.open(layered, other, cx, |_, cx| {
                cx.new(|cx| Cards::new(stack.clone(), tell.clone(), cx))
            })?;
            let view = window.entity(cx)?;
            self.cards = Some((window.into(), view));
        }
        self.place_cards(size, cx)
    }

    /// In the corner of the main screen, over the desktop's panels.
    fn place_cards(&self, size: Size<Pixels>, cx: &mut App) -> anyhow::Result<()> {
        let (Some(desktop), Some((window, _))) = (&self.desktop, &self.cards) else {
            return Ok(());
        };
        let monitors = desktop.monitors()?;
        let monitor = monitors
            .iter()
            .find(|monitor| monitor.primary)
            .or_else(|| monitors.first())
            .context("no monitor")?;
        let free = monitor.free;
        window.update(cx, |_, window, _| {
            let scale = window.scale_factor();
            let pixels = |points: f32| (points * scale).round();
            let (width, height) = (
                pixels(f32::from(size.width)),
                pixels(f32::from(size.height)),
            );
            let x = free.x + free.width - width - pixels(INSET);
            let y = free.y + free.height - height - pixels(INSET);
            desktop.cover(
                handle(window)?,
                (x as i32, y as i32),
                (width as u32, height as u32),
            )
        })?
    }

    fn tell(&self) -> Tell {
        let session = self.session.clone();
        Rc::new(move |act| {
            let Some(overlays) = session.get().and_then(|session| session.overlays()) else {
                return;
            };
            match act {
                Act::Press(id, action) => {
                    overlays.press(&id, action);
                }
                Act::Hover(id, over) => overlays.hover(&id, over),
            }
        })
    }

    fn close_cards(&mut self, cx: &mut App) {
        if let Some((window, _)) = self.cards.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn open_selector(&mut self, cx: &mut App) -> anyhow::Result<()> {
        if self.selector.is_some() {
            return Ok(());
        }
        let session = self.session.clone();
        let monitor = self.monitor_under_pointer(cx);
        let first = size(px(800.), px(600.));
        let all = Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT;
        let layered = options(size(px(0.), px(0.)), 0., layer(all, 0., true));
        let other = if self.desktop.is_some() {
            options(first, AWAY, WindowKind::PopUp)
        } else {
            WindowOptions {
                window_bounds: Some(WindowBounds::Fullscreen(Bounds::new(
                    point(px(0.), px(0.)),
                    first,
                ))),
                focus: true,
                is_resizable: true,
                ..options(first, 0., WindowKind::Normal)
            }
        };
        let window = self.open(layered, other, cx, |window, cx| {
            let session = session.clone();
            let answer = move |choice| {
                if let Some(overlays) = session.get().and_then(|session| session.overlays()) {
                    overlays.choose_area(choice);
                }
            };
            cx.new(|cx| Area::new(Rc::new(answer), window, cx))
        })?;
        let mut before = None;
        if let (Some(desktop), Some(at)) = (&self.desktop, monitor) {
            before = desktop.focused().ok();
            let placed = window.update(cx, |_, window, _| {
                let handle = handle(window)?;
                desktop.cover(handle, (at.x, at.y), (at.width, at.height))?;
                desktop.focus(handle)
            });
            placed??;
        }
        self.selects.store(true, Ordering::Relaxed);
        self.selector = Some(Selector {
            window,
            monitor,
            before,
        });
        let selects = self.selects.clone();
        let closed = window.window_id();
        cx.on_window_closed(move |_, id| {
            if id == closed {
                selects.store(false, Ordering::Relaxed);
            }
        })
        .detach();
        self.freeze(window, cx);
        Ok(())
    }

    /// Gives the selector the frozen screen, which is read on another thread for
    /// the engine asks this one where the selector is.
    fn freeze(&self, window: WindowHandle<Area>, cx: &mut App) {
        let session = self.session.clone();
        let (done, read) = futures::channel::oneshot::channel();
        let reads = std::thread::Builder::new()
            .name("librelog-area".into())
            .spawn(move || {
                let _ = done.send(frozen(&session));
            });
        if let Err(error) = reads {
            tracing::error!(%error, "the frozen screen can't be read");
        }
        cx.spawn(async move |cx| {
            let frame = read
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("nothing read it")))
                .inspect_err(|error| tracing::warn!(%error, "no frozen screen"))
                .ok();
            let _ = window.update(cx, |area, _, cx| area.show(frame, cx));
        })
        .detach();
    }

    fn close_selector(&mut self, cx: &mut App) {
        let Some(selector) = self.selector.take() else {
            return;
        };
        let _ = selector
            .window
            .update(cx, |_, window, _| window.remove_window());
        self.selects.store(false, Ordering::Relaxed);
        if let (Some(desktop), Some(before)) = (&self.desktop, selector.before)
            && let Err(error) = desktop.focus_again(before)
        {
            tracing::debug!(%error, "the window from before the selector is gone");
        }
    }

    fn monitor_under_pointer(&self, cx: &App) -> Option<Monitor> {
        let (x, y) = self.desktop.as_ref()?.pointer().ok()?;
        let all = self.monitors(cx);
        let has = |monitor: &&Monitor| {
            (monitor.x..monitor.x + monitor.width as i32).contains(&x)
                && (monitor.y..monitor.y + monitor.height as i32).contains(&y)
        };
        all.iter().find(has).or(all.first()).copied()
    }

    fn monitors(&self, cx: &App) -> Vec<Monitor> {
        if let Some(desktop) = &self.desktop {
            let scale = self.scale(cx);
            let monitors = desktop.monitors().unwrap_or_default().into_iter();
            return monitors
                .map(|monitor| Monitor {
                    x: monitor.whole.x as i32,
                    y: monitor.whole.y as i32,
                    width: monitor.whole.width as u32,
                    height: monitor.whole.height as u32,
                    scale,
                })
                .collect();
        }
        let displays = cx.displays().into_iter();
        displays
            .map(|display| in_points(display.bounds()))
            .collect()
    }

    /// The pixels of a point, which all the monitors of an X11 screen share.
    fn scale(&self, cx: &App) -> f64 {
        let width = self.desktop.as_ref().and_then(|it| it.width().ok());
        let points = cx
            .primary_display()
            .map(|display| f64::from(f32::from(display.bounds().size.width)));
        match (width, points) {
            (Some(width), Some(points)) if points > 0. => f64::from(width) / points,
            _ => 1.,
        }
    }

    fn screens(&self, cx: &mut App) -> Screens {
        let current = self.selector.as_ref().and_then(|selector| {
            selector.monitor.or_else(|| {
                let display = selector.window.update(cx, |_, window, cx| {
                    window.activate_window();
                    window.display(cx)
                });
                Some(in_points(display.ok()??.bounds()))
            })
        });
        Screens {
            all: self.monitors(cx),
            current,
        }
    }
}

/// A display of Wayland, whose pixels GPUI doesn't tell.
fn in_points(bounds: Bounds<Pixels>) -> Monitor {
    let whole = |value: Pixels| f32::from(value).round();
    Monitor {
        x: whole(bounds.origin.x) as i32,
        y: whole(bounds.origin.y) as i32,
        width: whole(bounds.size.width) as u32,
        height: whole(bounds.size.height) as u32,
        scale: 1.,
    }
}

/// The part of the frozen screen under the selector. Takes a while, and asks the
/// main thread.
fn frozen(session: &OnceSession) -> anyhow::Result<Frame> {
    let overlays = session.get().and_then(|session| session.overlays());
    let frame = overlays
        .and_then(|overlays| overlays.area_frame())
        .context("no selector is up")?;
    let picture = image::ImageReader::open(Path::new(&frame.image_path))?.decode()?;
    let region = frame.region;
    let mut picture = picture
        .crop_imm(region.x, region.y, region.width, region.height)
        .into_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Frame {
        picture: Arc::new(RenderImage::new(vec![image::Frame::new(picture)])),
        region: Rect::new(
            region.x.into(),
            region.y.into(),
            region.width.into(),
            region.height.into(),
        ),
        hint: frame.hint.into(),
    })
}
