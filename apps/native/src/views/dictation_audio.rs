use std::{cell::Cell, path::PathBuf, rc::Rc};

use gpui::{
    Bounds, Context, Entity, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Subscription, Window, div, prelude::*, px,
};

use super::{
    meeting::{JUMP, WAVE, clock, open_rates, rate_button, wave},
    overlays::{Anchor, Overlays},
};
use crate::{
    audio::{Player, PlayerEvent, State},
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{icon_button, mono},
        theme::{radius, theme},
    },
};

/// Plays the kept recording of a dictation.
pub struct DictationAudio {
    player: Entity<Player>,
    wave: Rc<Cell<Bounds<Pixels>>>,
    /// The part of the recording the pointer holds, before it is let go.
    held: Option<f32>,
    focus: FocusHandle,
    rates: Anchor,
    overlays: Entity<Overlays>,
    _player: [Subscription; 2],
}

impl DictationAudio {
    pub fn new(path: PathBuf, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        // Its shape is not kept, so that nothing of it outlives the recording.
        let player = cx.new(|cx| Player::new(path, None, cx));
        let subscriptions = [
            cx.observe(&player, |_, _, cx| cx.notify()),
            cx.subscribe(&player, |this, _, event, cx| match event {
                PlayerEvent::Failed => this.overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not play the recording."), cx);
                }),
            }),
        ];
        Self {
            player,
            wave: Rc::default(),
            held: None,
            focus: cx.focus_handle(),
            rates: Anchor::default(),
            overlays,
            _player: subscriptions,
        }
    }

    #[cfg(test)]
    pub(super) fn player(&self) -> &Entity<Player> {
        &self.player
    }

    fn part_at(&self, position: Point<Pixels>) -> f32 {
        let wave = self.wave.get();
        ((position.x - wave.left()) / wave.size.width.max(px(1.))).clamp(0., 1.)
    }

    fn let_go(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(part) = self.held.take() {
            self.player.update(cx, |player, cx| {
                player.seek(player.duration().mul_f32(part), cx);
            });
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let place = self.player.read(cx).position();
        let place = match event.keystroke.key.as_str() {
            "space" => None,
            "left" => Some(place.saturating_sub(JUMP)),
            "right" => Some(place + JUMP),
            _ => return,
        };
        self.player.update(cx, |player, cx| match place {
            Some(place) => player.seek(place, cx),
            None => player.toggle(cx),
        });
        cx.stop_propagation();
    }
}

impl Render for DictationAudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let player = self.player.read(cx);
        let total = player.duration();
        let position = match self.held {
            Some(part) => total.mul_f32(part),
            None => player.position(),
        };
        let part = if total.is_zero() {
            0.
        } else {
            position.as_secs_f32() / total.as_secs_f32()
        };
        let (sign, action) = if player.state() == State::Playing {
            ("PauseIcon", tr("Pause"))
        } else {
            ("PlayIcon", tr("Play"))
        };
        div()
            .id("dictation-audio")
            .a11y_group(gpui::Role::Group, tr("Dictation audio"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w_full()
            .max_w(px(448.))
            .py(px(6.))
            .pl(px(6.))
            .pr_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::LG)
            .border(px(0.5))
            .border_color(colors.border_base)
            .bg(colors.card)
            .child(
                icon_button("dictation-play", action, sign, window).on_click(cx.listener(
                    |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.player.update(cx, Player::toggle);
                    },
                )),
            )
            .child(
                mono(format!("{}/{}", clock(position), clock(total)))
                    .flex_shrink_0()
                    .text_color(colors.text_muted),
            )
            .child(
                rate_button(player.rate(), &self.rates, window).on_click(cx.listener(
                    |this, _, window, cx| {
                        open_rates(&this.player, &this.rates, &this.overlays, window, cx);
                    },
                )),
            )
            .child(
                div()
                    .id("dictation-wave")
                    .role(gpui::Role::Slider)
                    .aria_label(tr("Playback"))
                    .aria_value(clock(position))
                    .flex_1()
                    .min_w_0()
                    .h(px(WAVE))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.held = Some(this.part_at(event.position));
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if this.held.is_some() && event.pressed_button == Some(MouseButton::Left) {
                            this.held = Some(this.part_at(event.position));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::let_go))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::let_go))
                    .child(
                        wave(player.peaks().cloned(), part, self.wave.clone(), colors).size_full(),
                    ),
            )
    }
}
