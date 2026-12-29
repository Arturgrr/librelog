use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, KeyDownEvent, MouseButton, Role, SharedString, Stateful, Window, div,
    prelude::*, px,
};

use super::{
    SIDE, Tab, VideoEditor, drawn,
    state::State,
    tracks::{
        CameraShape, LARGEST, SMALLEST, SoundTrack, camera_at, camera_shape, reshape_camera,
        resize_camera, set_volume, sound_tracks, volume_of,
    },
};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT, TEXT_XS, icon},
        controls::{Scale, SliderState, switch, toned_slider},
        theme::{radius, theme},
    },
    views::capture_editor::{
        controls::{IconButton, ghost, small_raised},
        panel::section,
    },
};

fn percent(value: f64) -> String {
    format!("{}%", (value * 100.).round())
}

pub fn hint(text: SharedString, window: &Window) -> Div {
    div()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(window).muted_foreground)
        .child(text)
}

/// A slider with its name and what it says.
struct Range<'a> {
    id: &'static str,
    label: SharedString,
    text: String,
    value: f64,
    scale: Scale,
    state: &'a SliderState,
}

impl VideoEditor {
    fn range(
        range: Range,
        changed: impl Fn(&mut State, f64) + 'static,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let Range {
            id,
            label,
            text,
            value,
            scale,
            state,
        } = range;
        let changed = Rc::new(changed);
        let (entity, moved) = (cx.weak_entity(), changed.clone());
        let line = toned_slider(
            id,
            label.clone(),
            value,
            scale,
            state.clone(),
            move |value, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.change(cx, |state| moved(state, value));
                });
            },
            (colors.border_strong, colors.foreground),
        );
        let settle = |this: &mut Self, cx: &mut Context<Self>| this.change(cx, State::settle);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .child(
                div().flex().justify_between().child(label).child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(text.clone()),
                ),
            )
            .child(
                div().flex().child(
                    line.aria_value(text)
                        .tab_index(0)
                        .rounded(radius::SM)
                        .focus_visible(|view| view.bg(colors.overlay_hover))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| settle(this, cx)),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| settle(this, cx)),
                        )
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                            let jump = (scale.max - scale.min) / 10.;
                            let to = match event.keystroke.key.as_str() {
                                "left" | "down" => value - scale.step,
                                "right" | "up" => value + scale.step,
                                "pageup" => value + jump,
                                "pagedown" => value - jump,
                                "home" => scale.min,
                                "end" => scale.max,
                                _ => return,
                            };
                            let to = to.clamp(scale.min, scale.max);
                            this.change(cx, |state| changed(state, to));
                            cx.stop_propagation();
                        }))
                        .on_key_up(cx.listener(move |this, _, _, cx| settle(this, cx))),
                ),
            )
    }

    fn toggle_row(
        id: &'static str,
        label: SharedString,
        on: bool,
        enabled: bool,
        run: fn(&mut State),
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(label.clone())
            .child(
                switch(id, label, on, enabled, window).when(enabled, |view| {
                    view.on_click(cx.listener(move |this, _, _, cx| this.change(cx, run)))
                }),
            )
    }

    pub(super) fn render_side(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let tabs = [
            (Tab::Background, "tab-background", tr("Background")),
            (Tab::Zoom, "tab-zoom", tr("Zoom")),
            (Tab::Tracks, "tab-tracks", tr("Tracks")),
            (Tab::Export, "tab-export", tr("Export")),
        ];
        let tabs = tabs.map(|(tab, id, label)| {
            let on = self.tab == tab;
            ghost(id, label.clone(), true, window)
                .a11y_tab(label.clone(), on)
                .h_6()
                .flex_auto()
                .px_1()
                .when(on, |view| view.bg(colors.overlay_pressed))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
                .child(label)
        });
        let shown = match self.tab {
            Tab::Background => {
                let edit = self.state.edit();
                let backdrop = drawn(&edit.backdrop);
                let aspect = edit.aspect.clone();
                self.panel
                    .update(cx, |panel, _| panel.show(&backdrop, &aspect));
                self.panel.clone().into_any_element()
            }
            Tab::Zoom => self.render_zooms(window, cx),
            Tab::Tracks => self.render_tracks(window, cx),
            Tab::Export => self.render_export(window, cx),
        };
        div()
            .w(px(SIDE))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.layer_1)
            .child(
                div()
                    .id("video-tabs")
                    .a11y_group(Role::TabList, tr("Video editor"))
                    .flex()
                    .flex_shrink_0()
                    .gap_1()
                    .p_2()
                    .border_b_1()
                    .border_color(colors.border)
                    .children(tabs),
            )
            .child(
                div()
                    .id("video-side")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(shown),
            )
            .children(self.save_error.clone().map(|why| {
                div()
                    .id("video-not-saved")
                    .debug_selector(|| "video-not-saved".into())
                    .a11y_status(why.clone(), true)
                    .p_4()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .text_color(colors.danger)
                    .child(why)
            }))
    }

    fn render_zooms(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let state = &self.state;
        let clicks = !state.project.clicks.is_empty();
        let press = |button: Stateful<Div>, enabled: bool, run: fn(&mut State)| {
            button.when(enabled, |view| {
                view.on_click(cx.listener(move |this, _, _, cx| this.change(cx, run)))
            })
        };
        let wide = |id, label: SharedString, enabled| {
            small_raised(id, label.clone(), enabled, window)
                .h_7()
                .rounded(radius::MD)
                .child(label)
        };
        let chosen = state.selected_zoom().map(|zoom| {
            let size = Range {
                id: "zoom-size",
                label: tr("Size"),
                text: format!("{:.1}×", zoom.scale),
                value: zoom.scale,
                scale: Scale {
                    min: 1.1,
                    max: 5.,
                    step: 0.1,
                },
                state: &self.sliders.zoom,
            };
            let resize = |state: &mut State, scale| state.change_zoom(|zoom| zoom.scale = scale);
            section(tr("Selected zoom"), window)
                .child(Self::range(size, resize, window, cx))
                .child(hint(
                    tr(
                        "Click the picture to choose where it closes in. Drag its edges on the timeline to change how long it lasts.",
                    ),
                    window,
                ))
                .child(press(
                    small_raised("delete-zoom", tr("Delete zoom"), true, window)
                        .child(icon("TrashIcon", px(14.), colors.text_base))
                        .child(tr("Delete zoom")),
                    true,
                    State::remove,
                ))
        });
        let about = if clicks {
            tr(
                "Closes in where you clicked while recording. It replaces the zooms on the timeline.",
            )
        } else {
            tr("This recording has no clicks to zoom on.")
        };
        let may = state.can_zoom_here();
        div()
            .flex()
            .flex_col()
            .gap_5()
            .children(chosen)
            .child(
                section(tr("Zooms"), window)
                    .child(press(
                        wide("add-zoom", tr("Zoom here"), may),
                        may,
                        State::zoom_here,
                    ))
                    .child(press(
                        wide("zoom-clicks", tr("Zoom on my clicks"), clicks),
                        clicks,
                        State::zoom_on_clicks,
                    ))
                    .child(hint(about, window)),
            )
            .into_any_element()
    }

    /// The sounds, the camera and the clicks and shortcuts drawn on the movie.
    fn render_tracks(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let project = &self.state.project;
        let edit = self.state.edit();
        let tracks = sound_tracks(&project.parts);
        let sounds = tracks
            .iter()
            .zip(&self.sliders.sounds)
            .map(|(track, slider)| {
                let track = *track;
                let (id, mute, name) = match track {
                    SoundTrack::Sound => ("volume-sound", "mute-sound", tr("Sound")),
                    SoundTrack::Microphone => {
                        ("volume-microphone", "mute-microphone", tr("Microphone"))
                    }
                    SoundTrack::System => ("volume-system", "mute-system", tr("System sound")),
                };
                let volume = volume_of(edit, track);
                let range = Range {
                    id,
                    label: name.clone(),
                    text: percent(volume),
                    value: volume,
                    scale: Scale {
                        min: 0.,
                        max: 1.,
                        step: 0.01,
                    },
                    state: slider,
                };
                let turn = move |state: &mut State, volume| {
                    state.preview(|edit| set_volume(edit, track, volume));
                };
                let speaker = if volume == 0. {
                    "VolumeXIcon"
                } else {
                    "VolumeHighIcon"
                };
                let other = if volume == 0. { 1. } else { 0. };
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(Self::range(range, turn, window, cx).flex_1().min_w_0())
                    .child(
                        IconButton::new(mute, fill(tr("Mute {name}"), "name", &name), speaker)
                            .on(volume == 0.)
                            .build(window)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(cx, |state| {
                                    state.apply(|edit| set_volume(edit, track, other));
                                });
                            })),
                    )
            });
        let sounds = section(tr("Sound"), window).children(sounds);
        let marks = section(tr("Clicks and shortcuts"), window)
            .child(Self::toggle_row(
                "show-clicks",
                tr("Show clicks"),
                edit.show_clicks,
                !project.clicks.is_empty(),
                |state| state.apply(|edit| edit.show_clicks = !edit.show_clicks),
                window,
                cx,
            ))
            .child(Self::toggle_row(
                "show-keys",
                tr("Show shortcuts"),
                edit.show_keys,
                !project.keys.is_empty(),
                |state| state.apply(|edit| edit.show_keys = !edit.show_keys),
                window,
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .gap_5()
            .text_size(TEXT)
            .child(sounds.when(tracks.len() == 1, |view| {
                view.child(hint(
                    tr(
                        "Recordings with both the microphone and the system sound have a control for each.",
                    ),
                    window,
                ))
            }))
            .when(self.camera.is_some(), |view| {
                view.child(self.render_camera_section(window, cx))
            })
            .child(marks.when(project.keys.is_empty(), |view| {
                view.child(hint(
                    tr(
                        "This recording has no shortcuts. Turn on Keep the shortcuts I use in Settings › Captures before recording.",
                    ),
                    window,
                ))
            }))
            .into_any_element()
    }

    fn render_camera_section(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let state = &self.state;
        let edit = state.edit();
        let picture = state.size();
        let place = camera_at(&state.project.camera_moves, edit.camera, state.time);
        let section = section(tr("Camera"), window).child(Self::toggle_row(
            "show-camera",
            tr("Show the camera"),
            !edit.camera_hidden,
            true,
            |state| state.apply(|edit| edit.camera_hidden = !edit.camera_hidden),
            window,
            cx,
        ));
        let Some(place) = place.filter(|_| !edit.camera_hidden) else {
            return section;
        };
        let size = Range {
            id: "camera-size",
            label: tr("Size"),
            text: percent(place.height),
            value: place.height,
            scale: Scale {
                min: SMALLEST,
                max: LARGEST,
                step: 0.01,
            },
            state: &self.sliders.camera,
        };
        let resize = move |state: &mut State, height| {
            state.preview(|edit| edit.camera = Some(resize_camera(place, picture, height)));
        };
        let shapes = [
            (CameraShape::Circle, "camera-circle", tr("Circle")),
            (CameraShape::Rounded, "camera-rounded", tr("Rounded")),
            (CameraShape::Square, "camera-square", tr("Square")),
            (CameraShape::Wide, "camera-wide", tr("Wide")),
        ];
        let shapes = shapes.map(|(shape, id, label)| {
            let on = camera_shape(place, picture) == shape;
            ghost(id, label.clone(), true, window)
                .h_6()
                .aria_toggled(toggled(on))
                .when(on, |view| view.bg(colors.overlay_pressed))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let place = reshape_camera(place, picture, shape);
                    this.change(cx, |state| state.apply(|edit| edit.camera = Some(place)));
                }))
                .child(label)
        });
        let moved = edit.camera.is_some();
        section
            .child(Self::range(size, resize, window, cx))
            .child(
                div()
                    .id("camera-shapes")
                    .a11y_group(Role::Group, tr("Camera shape"))
                    .grid()
                    .grid_cols(2)
                    .gap_1()
                    .children(shapes),
            )
            .child(hint(
                tr(
                    "Drag the camera on the picture to move it. It then stays there for the whole recording.",
                ),
                window,
            ))
            .child(
                small_raised(
                    "camera-back",
                    tr("Back to how it was recorded"),
                    moved,
                    window,
                )
                .when(moved, |view| {
                    view.on_click(cx.listener(|this, _, _, cx| {
                        this.change(cx, |state| state.apply(|edit| edit.camera = None));
                    }))
                })
                .child(tr("Back to how it was recorded")),
            )
    }
}
