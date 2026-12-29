use std::{path::Path, sync::Arc};

use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{
    providers::{self, testing::FakeVault},
    subscriptions::{
        self, Standing,
        testing::{FakePrograms, serve_sign_in},
    },
    ui::theme::Appearance,
    views::{
        Shell,
        settings::{Page, open_settings},
    },
};

use super::{capture, click, press, scroll, settle};

/// The pages of the models with what signs in.
pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let path = out.join(format!("{name}-{}.png", appearance.name()));
        capture(cx, window, &path);
    };
    let sign_in = serve_sign_in().unwrap();
    cx.update(|cx| {
        let programs = FakePrograms::new(Standing::SignedOut);
        subscriptions::install(sign_in.world(programs), cx);
        providers::install(Arc::new(FakeVault::default()), cx);
        open_settings(Page::Intelligence, None, cx);
    });
    picture(cx, "models");
    // Only the subscriptions, with the device code of Copilot.
    click(cx, window, 745., 360.);
    settle(cx);
    click(cx, window, 700., 585.);
    settle(cx);
    scroll(cx, window, 800., 600., -3000.);
    picture(cx, "models-plans");
    click(cx, window, 584., 606.);
    picture(cx, "models-connect");
    press(cx, window, "escape");
    click(cx, window, 700., 448.);
    settle(cx);
    scroll(cx, window, 800., 600., -3000.);
    picture(cx, "models-antigravity");
}
