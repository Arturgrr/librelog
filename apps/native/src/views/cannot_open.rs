//! What is shown in place of the app when the folder of the current app can't
//! be opened. Nothing was written in it.

use std::path::PathBuf;

use gpui::{
    App, Bounds, Context, Render, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};

use crate::{
    bridge::Problem,
    i18n::{language_code, set_language, tr},
    identity::{APP_ID, NAME},
    launch,
    ui::{
        a11y::Accessible,
        components::{TEXT, primary_button, text_button},
        theme::{SANS, load_fonts, theme},
    },
};

/// Each version of the app stays there, the last one of the current app too.
const RELEASES: &str = "https://github.com/Arturgrr/librelog/releases";

pub struct CannotOpen {
    profile: PathBuf,
    problems: Vec<Problem>,
    trying: Option<Task<()>>,
}

pub fn show(profile: PathBuf, problems: Vec<Problem>, cx: &mut App) {
    // The settings, with the language in them, are what was not opened.
    if let Some(locale) = sys_locale::get_locale() {
        set_language(language_code(&locale));
    }
    for problem in &problems {
        tracing::error!(?problem, "the data of the app was not opened");
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(520.), px(400.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(NAME.into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let shown = load_fonts(cx).and_then(|()| {
        cx.open_window(options, |window, cx| {
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            cx.new(|_| CannotOpen::new(profile, problems))
        })
    });
    if let Err(error) = shown {
        tracing::error!(%error, "could not open the window");
        cx.quit();
        return;
    }
    cx.activate(true);
}

impl CannotOpen {
    pub fn new(profile: PathBuf, problems: Vec<Problem>) -> Self {
        Self {
            profile,
            problems,
            trying: None,
        }
    }

    fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.trying.is_some() {
            return;
        }
        let profile = self.profile.clone();
        let checked = cx
            .background_executor()
            .spawn(async move { launch::check(&profile) });
        self.trying = Some(cx.spawn_in(window, async move |this, cx| {
            let checked = checked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.trying = None;
                match checked {
                    Ok(guard) => {
                        let profile = this.profile.clone();
                        window.remove_window();
                        cx.defer(move |cx| launch::begin(&profile, guard, cx));
                    }
                    Err(problems) => this.problems = problems,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for CannotOpen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let title = tr("Librelog can't open your notes");
        let trying = self.trying.is_some();
        let again = if trying {
            tr("Checking…")
        } else {
            tr("Try again")
        };
        div()
            .size_full()
            .p_8()
            .flex()
            .flex_col()
            .gap_4()
            .bg(colors.bg_page)
            .text_color(colors.text_base)
            .font_family(SANS)
            .text_size(TEXT)
            .line_height(px(18.))
            .child(
                div()
                    .id("cannot-open")
                    .a11y_heading(title.clone(), 1)
                    .text_size(px(18.))
                    .line_height(px(28.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_color(colors.text_muted)
                    .child(tr("Nothing was changed. Your notes are as you left them.")),
            )
            .child(
                div()
                    .id("problems")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(self.problems.iter().enumerate().map(|(at, problem)| {
                        let text = problem.text();
                        div()
                            .id(("problem", at))
                            .a11y_status(text.clone(), true)
                            .child(text)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        text_button("cannot-open-quit", tr("Quit"), window)
                            .on_click(|_, _, cx| cx.quit()),
                    )
                    .child(
                        text_button("cannot-open-releases", tr("Get another version"), window)
                            .on_click(|_, _, cx| cx.open_url(RELEASES)),
                    )
                    .child(
                        primary_button("cannot-open-again", again, window)
                            .debug_selector(|| "cannot-open-again".into())
                            .when(trying, |view| view.opacity(0.5))
                            .when(!trying, |view| {
                                view.on_click(cx.listener(|this, _, window, cx| {
                                    this.try_again(window, cx);
                                }))
                            }),
                    ),
            )
    }
}
