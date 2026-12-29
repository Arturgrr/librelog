use gpui::{Context, Div, SharedString, Window, div, prelude::*, px, relative};

use super::IntelligencePage;
use crate::{
    i18n::{fill, tr},
    providers::Pull,
    ui::{
        components::{TEXT_XS, field, text_button},
        theme::{MONO, radius, theme},
    },
    views::settings::ai::kit,
};

/// Models that Ollama lists with tools, which notes and chat need, from small to
/// large.
const SUGGESTED: &[&str] = &[
    "qwen3:4b",
    "llama3.2:3b",
    "qwen3:8b",
    "llama3.1:8b",
    "gpt-oss:20b",
];

impl IntelligencePage {
    pub(super) fn pull(&mut self, model: &str, cx: &mut Context<Self>) {
        let model = model.trim().to_owned();
        if !model.is_empty() {
            self.providers.update(cx, |it, cx| it.pull(model, cx));
        }
    }

    /// Downloads a model into Ollama.
    pub(super) fn render_pull(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let pull = self.providers.read(cx).pulled();
        let going = pull.filter(|pull| pull.ended.is_none());
        let button = if going.is_some() {
            text_button("cancel-pull", tr("Cancel download"), window).on_click(
                cx.listener(|this, _, _, cx| this.providers.update(cx, |it, cx| it.stop_pull(cx))),
            )
        } else {
            text_button("pull", tr("Download"), window).on_click(cx.listener(|this, _, _, cx| {
                let typed = this.pulling.read(cx).buffer.text.clone();
                this.pull(&typed, cx);
            }))
        };
        let form = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                field(self.pulling.clone(), None, window)
                    .debug_selector(|| "pull-model".into())
                    .flex_1()
                    .when(going.is_some(), |view| view.opacity(0.5)),
            )
            .child(button);
        let below = match going {
            Some(pull) => progress(pull, window),
            None => {
                let models = SUGGESTED.iter().map(|&model| {
                    kit::small_button(
                        SharedString::from(format!("pull-{model}")),
                        model.into(),
                        window,
                    )
                    .bg(gpui::transparent_black())
                    .shadow_none()
                    .font_family(MONO)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pulling
                            .update(cx, |input, cx| input.set_text(model.into(), cx));
                        this.pull(model, cx);
                    }))
                });
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(kit::small(tr("Suggested:"), window))
                    .children(models)
            }
        };
        let ended = pull.and_then(|pull| Some((pull, pull.ended.as_ref()?)));
        let said = ended.map(|(pull, ended)| match ended {
            Ok(()) => {
                let text = fill(tr("{0} is ready. Choose it below."), "0", &pull.model);
                kit::status("pulled", text, window)
            }
            Err(why) => kit::trouble("not-pulled", why.clone(), window),
        });
        kit::section(tr("Download a model"), None, window)
            .child(form)
            .child(below)
            .children(said)
    }
}

fn progress(pull: &Pull, window: &Window) -> Div {
    let colors = theme(window);
    let text = if pull.percent > 0 {
        let percent = format!("{}%", pull.percent);
        fill(
            tr("Downloading · {progressLabel}"),
            "progressLabel",
            &percent,
        )
    } else {
        let said = pull.status.clone();
        said.unwrap_or_else(|| tr("Starting download…"))
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .id("pull-progress")
                .debug_selector(|| "pull-progress".into())
                .role(gpui::Role::ProgressIndicator)
                .aria_label(fill(tr("Downloading {0}"), "0", &pull.model))
                .aria_numeric_value(f64::from(pull.percent))
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .w_full()
                .h(px(4.))
                .rounded(radius::FULL)
                .bg(colors.layer_2)
                .child(
                    div()
                        .h_full()
                        .w(relative(f32::from(pull.percent) / 100.))
                        .rounded(radius::FULL)
                        .bg(colors.text_base),
                ),
        )
        .child(
            div()
                .text_size(TEXT_XS)
                .font_family(MONO)
                .text_color(colors.text_faint)
                .child(text),
        )
}
