//! Draws the main screens to `LIBRELOG_SCREENS_DIR`, in dark and in light. Does
//! nothing without it. Needs a graphics driver; a software one is enough.

use std::{path::Path, sync::Arc, time::Duration};

use gpui::{
    AnyWindowHandle, AppContext as _, HeadlessAppContext, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, WindowHandle, point, px, size,
};
use librelog_native::{
    i18n, launch,
    store::Store,
    ui::{
        assets::Assets,
        theme::{Appearance, set_appearance},
    },
    views::Shell,
};

const SEED: &str = include_str!("screens.sql");

fn main() {
    let Some(out) = std::env::var_os("LIBRELOG_SCREENS_DIR") else {
        return;
    };
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let store = Store::open(&profile.path().join("app.db")).unwrap();
    store
        .block_on(|db| async move { sqlx::raw_sql(SEED).execute(db.pool()).await })
        .unwrap();

    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.allow_parking();
    cx.update(|cx| launch::prepare(store, cx)).unwrap();
    i18n::set_language(&std::env::var("LIBRELOG_SCREENS_LANG").unwrap_or("en".into()));
    let window = cx
        .open_window(size(px(1200.), px(760.)), |window, cx| {
            cx.new(|cx| Shell::new(window, cx))
        })
        .unwrap();
    settle(&mut cx);
    for appearance in [Appearance::Dark, Appearance::Light] {
        cx.update(|cx| set_appearance(appearance, cx));
        let picture = |cx: &mut HeadlessAppContext, name: &str| {
            settle(cx);
            capture(
                cx,
                window,
                &out.join(format!("{name}-{}.png", appearance.name())),
            );
        };
        click(&mut cx, window, 80., 121.);
        picture(&mut cx, "tasks");
        click(&mut cx, window, 80., 151.);
        click(&mut cx, window, 340., 150.);
        picture(&mut cx, "note");
        click(&mut cx, window, 505., 24.);
        settle(&mut cx);
        click(&mut cx, window, 800., 300.);
        press(&mut cx, window, "end enter /");
        picture(&mut cx, "commands");
        press(&mut cx, window, "escape backspace backspace");
        click(&mut cx, window, 80., 216.);
        picture(&mut cx, "folder");
    }
}

fn settle(cx: &mut HeadlessAppContext) {
    for _ in 0..20 {
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn capture(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, path: &Path) {
    let window: AnyWindowHandle = window.into();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.capture_screenshot(window).unwrap().save(path).unwrap();
}

fn click(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, x: f32, y: f32) {
    let position = point(px(x), px(y));
    let modifiers = Modifiers::default();
    let button = MouseButton::Left;
    for input in [
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }),
    ] {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_event(input, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    settle(cx);
}

fn press(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, keys: &'static str) {
    for key in keys.split(' ') {
        let stroke = Keystroke::parse(key).unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(stroke, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}
