//! The screen memory and the parts of the settings that are about it.

use std::path::Path;

use gpui::{App, Global, HeadlessAppContext, WindowHandle};
use image::{ImageFormat, Rgb, RgbImage};
use librelog_native::{
    preferences::preferences,
    screen_history::{self, Moment, Recap, testing::FakeOutside},
    ui::theme::Appearance,
    views::{
        Shell,
        settings::{Page, open_part},
    },
};

use super::{capture, click, settle, wheel};

struct History(FakeOutside);

impl Global for History {}

pub fn install(cx: &mut App) {
    let history = FakeOutside::default();
    screen_history::install(|_, messages| history.listen(messages), cx).unwrap();
    cx.set_global(History(history));
}

fn turn(cx: &mut HeadlessAppContext, on: bool) {
    cx.update(|cx| {
        preferences(cx).update(cx, |it, cx| {
            it.set(
                [
                    ("screen_memory_enabled", on.into()),
                    ("replay_enabled", on.into()),
                ],
                cx,
            )
        });
    });
}

pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let name = format!("{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    };
    let history = cx.update(|cx| cx.global::<History>().0.clone());
    *history.desk() = {
        let mut desk = std::mem::take(&mut *history.desk());
        desk.moments.clear();
        desk.recaps.clear();
        desk
    };
    turn(cx, false);
    click(cx, window, 80., ROW);
    picture(cx, "memory-off");

    let mut jpeg = std::io::Cursor::new(Vec::new());
    RgbImage::from_fn(960, 480, |x, y| Rgb([(x / 6) as u8, (y / 3) as u8, 120]))
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    let now = chrono::Local::now();
    let text = "Aluguel 4.200\nInternet 180\nRevisar os números do trimestre antes de sexta e mandar para a Ana com as dúvidas sobre o contrato novo do escritório";
    let moment = |id: i64, app: &str, title: &str, site: &str| Moment {
        id,
        started_at: now.timestamp_millis() - id * 1000,
        ended_at: now.timestamp_millis(),
        app: app.into(),
        title: title.into(),
        site: site.into(),
        text: text.into(),
        has_picture: true,
    };
    {
        let mut desk = history.desk();
        desk.picture = Some(jpeg.into_inner());
        desk.moments = vec![
            moment(1, "Planilhas", "Orçamento 2027", ""),
            moment(2, "Firefox", "Contrato", "docs.example"),
        ];
        desk.recaps = vec![Recap {
            day: now.format("%Y-%m-%d").to_string(),
            text: "## Orçamento\n\n- Revisou o **aluguel** e a internet.\n- Falta mandar os números para a Ana.".into(),
            model: "custom/tiny".into(),
            created_at: 0,
        }];
    }
    turn(cx, true);
    click(cx, window, 80., 151.);
    click(cx, window, 80., ROW);
    picture(cx, "memory");
    click(cx, window, 700., 250.);
    picture(cx, "memory-open");
    cx.update(|cx| open_part(Page::Captures, "replay", cx));
    picture(cx, "settings-replay");
    cx.update(|cx| open_part(Page::Captures, "memory", cx));
    picture(cx, "settings-memory");
    wheel(cx, window, -560.);
    picture(cx, "settings-memory-more");
    wheel(cx, window, -900.);
    picture(cx, "settings-memory-end");
    turn(cx, false);
}

/// Where its row is in the sidebar.
const ROW: f32 = 587.;
