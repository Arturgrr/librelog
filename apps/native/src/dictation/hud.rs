//! What shows on the screen while dictation listens and works. macOS has its
//! own (`crates/dictation-ui-macos`); elsewhere it is a small transparent
//! window at the top or the bottom of the screen, or beside the pointer, that
//! takes neither the focus nor the clicks. It keeps its own clock, which only
//! runs while the window is there.

pub mod indicator;
mod model;
mod paint;
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) mod place;
mod scope;
pub(crate) mod spring;
#[cfg(not(target_os = "macos"))]
pub(crate) mod system;

#[cfg(target_os = "macos")]
pub use macos::{Hud, install, meter, send};
#[cfg(not(target_os = "macos"))]
pub use window::{Hud, install, meter, send};

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::Arc;

    use anlg_dictation_engine::hud::HudEvent;
    use anlg_dictation_ui_macos as ui;
    use gpui::App;

    pub struct Hud;

    impl gpui::Global for Hud {}

    /// Makes the panel, so that the first dictation never waits for it.
    pub fn install(cx: &mut App) {
        ui::prewarm_hud();
        cx.set_global(Hud);
    }

    pub fn send(event: HudEvent, cx: &mut App) {
        // The panel waits for the main thread, which never answers in a test.
        if !cx.has_global::<Hud>() {
            return;
        }
        match serde_json::to_string(&event) {
            Ok(event) if ui::hud_event(&event) => {}
            Ok(_) => tracing::warn!("the dictation indicator could not show"),
            Err(error) => tracing::warn!(%error, "could not tell the dictation indicator"),
        }
    }

    pub fn meter() -> Arc<dyn Fn(f32) + Send + Sync> {
        Arc::new(ui::hud_meter)
    }
}

#[cfg(not(target_os = "macos"))]
mod window {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        },
        time::{Duration, Instant},
    };

    use anlg_dictation_engine::hud::{HudEvent, HudPosition};
    use gpui::{
        AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, Task, Window,
        WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size,
    };
    use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle};

    use super::{
        indicator::Indicator,
        place::{Area, Placing, scale, window_size},
        system::Desktop,
    };
    use crate::identity::APP_ID;

    /// How often a shown HUD moves to the display under the pointer.
    const FOLLOW_EVERY: Duration = Duration::from_millis(250);
    /// How often a HUD beside the pointer follows it.
    const FOLLOW_POINTER_EVERY: Duration = Duration::from_millis(33);
    /// GPUI slows windows without focus down to 30 frames a second, and this
    /// one never has it.
    const FRAME: Duration = Duration::from_millis(10);
    /// A window that is not on screen gets no frames, and still has to end.
    const NO_FRAMES: Duration = Duration::from_millis(200);

    /// The newest loudness from the audio thread, as the bits of an `f32`, or
    /// `NOTHING` once it was taken.
    static LEVEL: AtomicU32 = AtomicU32::new(NOTHING);
    const NOTHING: u32 = u32::MAX;

    pub struct Hud {
        /// Kept from one dictation to the next, for it learns how loud the
        /// person speaks.
        indicator: Entity<Indicator>,
        open: Option<Open>,
        /// The compositor has no way to show it, so it is not tried again.
        impossible: bool,
    }

    impl Global for Hud {}

    struct Open {
        window: AnyWindowHandle,
        placing: Placing,
        /// None under Wayland, where the compositor places the window.
        desktop: Option<Desktop>,
        at: Option<(i32, i32)>,
        advanced: Instant,
        /// Everything has faded out, and the window is about to close.
        over: bool,
        _follow: Task<()>,
    }

    pub fn install(cx: &mut App) {
        let indicator = cx.new(|_| Indicator::default());
        cx.set_global(Hud {
            indicator,
            open: None,
            impossible: false,
        });
    }

    pub fn meter() -> Arc<dyn Fn(f32) + Send + Sync> {
        Arc::new(|rms| LEVEL.store(rms.to_bits(), Ordering::Relaxed))
    }

    pub fn send(event: HudEvent, cx: &mut App) {
        if !cx.has_global::<Hud>() {
            return;
        }
        let started = placing(&event);
        if let Some(placing) = started {
            LEVEL.store(NOTHING, Ordering::Relaxed);
            let hud = cx.global::<Hud>();
            let impossible = hud.impossible;
            if hud
                .open
                .as_ref()
                .is_some_and(|open| open.over || open.placing != placing)
            {
                close(cx);
            }
            if placing.position == HudPosition::Hidden || impossible {
                return;
            }
        } else if cx.global::<Hud>().open.is_none() {
            return;
        }
        let indicator = cx.global::<Hud>().indicator.clone();
        indicator.update(cx, |indicator, cx| indicator.tell(&event, cx));
        let Some(placing) = started else {
            return;
        };
        if cx.global::<Hud>().open.is_some() {
            follow(cx);
        } else if let Err(error) = open(placing, cx) {
            tracing::warn!(%error, "the dictation indicator can't show");
            #[cfg(target_os = "linux")]
            if error.is::<gpui::layer_shell::LayerShellNotSupportedError>() {
                cx.global_mut::<Hud>().impossible = true;
            }
        }
    }

    fn placing(event: &HudEvent) -> Option<Placing> {
        match event {
            HudEvent::Started {
                position,
                follow_pointer,
                bottom_gap,
                appearance,
            } => Some(Placing {
                position: *position,
                follow_pointer: *follow_pointer,
                bottom_gap: *bottom_gap,
                scale: scale(*appearance),
            }),
            _ => None,
        }
    }

    fn open(placing: Placing, cx: &mut App) -> anyhow::Result<()> {
        let wayland = cx.compositor_name() == "Wayland";
        let desktop = if wayland {
            None
        } else {
            let desktop = Desktop::connect();
            desktop
                .inspect_err(|error| tracing::warn!(%error, "could not ask about the desktop"))
                .ok()
        };
        let (width, height) = window_size(placing.scale);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(width), px(height)),
            ))),
            titlebar: None,
            focus: false,
            kind: if wayland {
                layer(placing)
            } else {
                WindowKind::PopUp
            },
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            inactive_frame_interval: Some(FRAME),
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some(APP_ID.into()),
            ..Default::default()
        };
        let indicator = cx.global::<Hud>().indicator.clone();
        indicator.update(cx, |indicator, cx| {
            indicator.set_bottom(placing.at_bottom(), cx);
        });
        let mut at = None;
        let window = cx.open_window(options, |window, cx| {
            // Before it is on the screen.
            window.set_input_region(Some(&[]));
            if let Some(desktop) = &desktop {
                if let Err(error) = let_clicks_through(desktop, window) {
                    tracing::warn!(%error, "the dictation indicator takes clicks");
                }
                at = put(desktop, placing, None, &indicator, window, cx);
            }
            window.on_next_frame(frame);
            indicator.clone()
        })?;
        let every = if placing.follow_pointer && desktop.is_some() {
            FOLLOW_POINTER_EVERY
        } else {
            FOLLOW_EVERY
        };
        let follow = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(every).await;
                cx.update(follow);
            }
        });
        cx.global_mut::<Hud>().open = Some(Open {
            window: window.into(),
            placing,
            desktop,
            at,
            advanced: Instant::now(),
            over: false,
            _follow: follow,
        });
        Ok(())
    }

    /// A surface over the others, on the display the compositor finds right:
    /// the one with focus.
    #[cfg(target_os = "linux")]
    fn layer(placing: Placing) -> WindowKind {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};

        let margin = px(placing.margin());
        let none = px(0.);
        let (anchor, margin) = if placing.at_bottom() {
            (Anchor::BOTTOM, (none, none, margin, none))
        } else {
            (Anchor::TOP, (margin, none, none, none))
        };
        WindowKind::LayerShell(LayerShellOptions {
            namespace: "librelog-dictation".into(),
            layer: Layer::Overlay,
            anchor,
            margin: Some(margin),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn layer(_: Placing) -> WindowKind {
        WindowKind::PopUp
    }

    fn let_clicks_through(desktop: &Desktop, window: &Window) -> anyhow::Result<()> {
        desktop.let_clicks_through(window_handle(window)?)
    }

    fn window_handle(window: &Window) -> Result<RawWindowHandle, HandleError> {
        Ok(HasWindowHandle::window_handle(window)?.as_raw())
    }

    /// Moves the window to where it goes now, and tells where that is.
    fn put(
        desktop: &Desktop,
        placing: Placing,
        before: Option<(i32, i32)>,
        indicator: &Entity<Indicator>,
        window: &Window,
        cx: &mut App,
    ) -> Option<(i32, i32)> {
        let place = || {
            let pointer = desktop.pointer()?;
            let area = desktop.work_area(pointer)?;
            let density = window.scale_factor();
            let area = Area {
                x: area.x / density,
                y: area.y / density,
                width: area.width / density,
                height: area.height / density,
            };
            let pointer = (pointer.0 as f32 / density, pointer.1 as f32 / density);
            let ((x, y), bottom) = placing.origin(area, Some(pointer));
            let at = ((x * density).round() as i32, (y * density).round() as i32);
            if before != Some(at) {
                desktop.move_to(window_handle(window)?, at.0, at.1)?;
            }
            anyhow::Ok((at, bottom))
        };
        match place() {
            Ok((at, bottom)) => {
                indicator.update(cx, |indicator, cx| indicator.set_bottom(bottom, cx));
                Some(at)
            }
            Err(error) => {
                tracing::warn!(%error, "could not place the dictation indicator");
                before
            }
        }
    }

    /// Keeps the window on the display under the pointer, or beside the pointer.
    fn follow(cx: &mut App) {
        let Some(mut open) = cx.global_mut::<Hud>().open.take() else {
            return;
        };
        let indicator = cx.global::<Hud>().indicator.clone();
        let updated = open.window.update(cx, |_, window, cx| {
            if let Some(desktop) = &open.desktop {
                open.at = put(desktop, open.placing, open.at, &indicator, window, cx);
            }
            open.advanced.elapsed() < NO_FRAMES || advance(&mut open.advanced, &indicator, cx)
        });
        // An error means the desktop closed it, as when its display is gone.
        match updated {
            Ok(shows) => {
                cx.global_mut::<Hud>().open = Some(open);
                if !shows {
                    close(cx);
                }
            }
            Err(error) => tracing::info!(%error, "the dictation indicator is gone"),
        }
    }

    fn frame(window: &mut Window, cx: &mut App) {
        let hud = cx.global::<Hud>();
        let indicator = hud.indicator.clone();
        let Some(mut advanced) = hud.open.as_ref().map(|open| open.advanced) else {
            return;
        };
        let shows = advance(&mut advanced, &indicator, cx);
        if let Some(open) = &mut cx.global_mut::<Hud>().open {
            open.advanced = advanced;
            open.over = !shows;
        }
        if shows {
            window.on_next_frame(frame);
        } else {
            // GPUI still works with the window until the end of this frame.
            cx.spawn(async |cx| {
                cx.update(|cx| {
                    if cx
                        .global::<Hud>()
                        .open
                        .as_ref()
                        .is_some_and(|open| open.over)
                    {
                        close(cx);
                    }
                });
            })
            .detach();
        }
    }

    /// Advances the picture to now. False once there is nothing left to show.
    fn advance(advanced: &mut Instant, indicator: &Entity<Indicator>, cx: &mut App) -> bool {
        let now = Instant::now();
        let time = now.duration_since(*advanced).as_secs_f64();
        *advanced = now;
        let level = LEVEL.swap(NOTHING, Ordering::Relaxed);
        indicator.update(cx, |indicator, cx| {
            if level != NOTHING {
                indicator.hear(f32::from_bits(level));
            }
            indicator.advance(time, cx)
        })
    }

    fn close(cx: &mut App) {
        if let Some(open) = cx.global_mut::<Hud>().open.take() {
            let _ = open
                .window
                .update(cx, |_, window, _| window.remove_window());
        }
    }
}
