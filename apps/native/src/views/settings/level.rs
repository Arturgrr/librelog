//! The level of the microphone that a dictation would use, while it is seen.

use std::time::{Duration, Instant};

use futures::{StreamExt as _, channel::mpsc};
use gpui::{
    AnyElement, Context, Entity, Render, Role, SharedString, Task, Window, div, prelude::*, px,
};

use super::form::Form;
use crate::{
    dictation::{Gauge, Gauged, dictation, is_installed},
    i18n::tr,
    permissions::{Permission, PermissionStatus, permissions},
    recorder::{Phase, recorder},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, text_button},
        theme::{radius, theme},
    },
};

/// Nobody sees a meter that was not drawn for this long.
const UNSEEN: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, PartialEq)]
enum State {
    Off,
    Measures,
    InUse,
    Failed,
    Ended,
}

pub struct Level {
    state: State,
    peak: f32,
    drawn: Instant,
    gauge: Option<Gauge>,
    follow: Task<()>,
    /// The microphone that the settings had.
    of: String,
}

/// How full the meter is, over the 60 dB under the loudest.
fn share(peak: f32) -> f32 {
    if peak <= 0. {
        return 0.;
    }
    ((20. * peak.log10() + 60.) / 60.).clamp(0., 1.)
}

impl Level {
    fn new() -> Self {
        Self {
            state: State::Off,
            peak: 0.,
            drawn: Instant::now(),
            gauge: None,
            follow: Task::ready(()),
            of: String::new(),
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let (sender, mut told) = mpsc::unbounded();
        // The one before ends first.
        self.gauge = None;
        let gauge = dictation(cx).read(cx).gauge(move |gauged| {
            let _ = sender.unbounded_send(gauged);
        });
        self.gauge = Some(gauge);
        self.state = State::Measures;
        self.peak = 0.;
        self.follow = cx.spawn(async move |this, cx| {
            while let Some(gauged) = told.next().await {
                if this.update(cx, |this, cx| this.told(gauged, cx)).is_err() {
                    return;
                }
            }
        });
    }

    fn told(&mut self, gauged: Gauged, cx: &mut Context<Self>) {
        if self.drawn.elapsed() > UNSEEN {
            self.stop();
            return;
        }
        self.state = match gauged {
            Gauged::Level(peak) => {
                self.peak = peak;
                State::Measures
            }
            Gauged::InUse => State::InUse,
            Gauged::Failed => State::Failed,
            Gauged::Ended if self.state == State::InUse => State::InUse,
            Gauged::Ended => State::Ended,
        };
        cx.notify();
    }

    /// It starts again when it is seen.
    fn stop(&mut self) {
        self.gauge = None;
        self.state = State::Off;
        self.follow = Task::ready(());
    }

    fn line(text: SharedString, buttons: Vec<AnyElement>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .id("microphone-level")
                    .a11y_status(text.clone(), false)
                    .child(text),
            )
            .child(div().flex_none().flex().gap_2().children(buttons))
    }
}

impl Render for Level {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = Instant::now();
        let colors = theme(window);
        let view = div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(colors.text_muted);
        if cfg!(target_os = "macos") {
            let known = permissions(cx).read(cx).get(Permission::Microphone);
            if !known.is_given() {
                self.stop();
                if known.status.is_none() {
                    return view;
                }
                let denied = known.status == Some(PermissionStatus::Denied);
                let allow = text_button("allow-microphone", tr("Allow access"), window)
                    .on_click(move |_, _, cx| {
                        permissions(cx).update(cx, |it, cx| {
                            if denied {
                                it.open(Permission::Microphone, cx);
                            } else {
                                it.request(Permission::Microphone, cx);
                            }
                        });
                    })
                    .into_any_element();
                let text = tr("Allow microphone access to check its level here.");
                return view.child(Self::line(text, vec![allow]));
            }
        }
        if recorder(cx).read(cx).phase() != Phase::Idle {
            self.stop();
            let text = tr("The microphone level shows once your meeting ends.");
            return view.child(Self::line(text, Vec::new()));
        }
        if self.state == State::Off {
            self.start(cx);
        }
        let text = match self.state {
            State::Off | State::Measures => {
                let share = share(self.peak);
                return view.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(tr("Input level"))
                        .child(
                            div()
                                .id("microphone-level")
                                .debug_selector(|| "microphone-level".into())
                                .role(Role::Meter)
                                .aria_label(tr("Input level"))
                                .aria_numeric_value(f64::from((share * 100.).round()))
                                .aria_min_numeric_value(0.)
                                .aria_max_numeric_value(100.)
                                .h(px(6.))
                                .flex_1()
                                .overflow_hidden()
                                .rounded(radius::FULL)
                                .bg(colors.layer_4)
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(share))
                                        .rounded(radius::FULL)
                                        .bg(colors.bg_contrast),
                                ),
                        ),
                );
            }
            State::InUse => tr("Dictation is using the microphone."),
            State::Failed => tr("The microphone could not be opened."),
            State::Ended => tr("The microphone level stopped."),
        };
        let again = text_button("check-level-again", tr("Check again"), window)
            .on_click(cx.listener(|this, _, _, cx| {
                this.start(cx);
                cx.notify();
            }))
            .into_any_element();
        view.child(Self::line(text, vec![again]))
    }
}

/// Under the row of the microphone.
pub fn level(form: &mut Form) -> Option<AnyElement> {
    if !is_installed(form.cx) {
        return None;
    }
    if cfg!(target_os = "macos") && form.view.kept.permissions.is_none() {
        let shown = permissions(form.cx).update(form.cx, |it, cx| {
            it.show(&[Permission::Microphone], false, cx)
        });
        form.view.kept.permissions = Some(shown);
    }
    let of = format!(
        "{}:{}",
        form.settings.text("microphone_device"),
        form.settings.is_on("dictation_avoid_bluetooth_microphone")
    );
    let level: Entity<Level> = match &form.view.kept.level {
        Some(level) => level.clone(),
        None => {
            let level = form.cx.new(|_| Level::new());
            form.view.kept.level.insert(level).clone()
        }
    };
    level.update(form.cx, |level, _| {
        if level.of != of {
            level.of = of;
            level.stop();
        }
    });
    Some(level.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn the_meter_covers_sixty_decibels() {
        assert_eq!(share(0.), 0.);
        assert_eq!(share(1.), 1.);
        assert_eq!(share(0.0001), 0.);
        assert!((share(0.0316) - 0.5).abs() < 0.01);
    }
}
