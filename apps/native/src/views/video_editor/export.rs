use std::{path::Path, time::Duration};

use anlg_capture_engine::{RecordingOutput, VideoCodec, VideoExport};
use gpui::{AnyElement, Context, Role, SharedString, Task, Window, div, prelude::*, px, relative};

use super::{
    VideoEditor,
    layout::{edited_duration, output_size},
    panels::hint,
    timeline::clock,
};
use crate::{
    capture::{CaptureEntry, captures, show_in_files},
    i18n::tr,
    store::CaptureChoices,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, primary_button, text_button},
        controls::{select_button, switch},
        theme::{MEDIUM, radius, theme},
    },
    views::{capture_editor::panel::section, menu::MenuItem, overlays::Anchor},
};

const ASK_AGAIN: Duration = Duration::from_millis(250);

/// How the recording is exported, and the export that goes on.
pub struct Export {
    output: RecordingOutput,
    lines: Option<u32>,
    fps: u32,
    codec: VideoCodec,
    copy: bool,
    gif_fps: u32,
    gif_max_width: u32,
    close_after_copy: bool,
    anchors: [Anchor; 4],
    running: Option<[Task<()>; 2]>,
    /// None while it finishes.
    progress: Option<f64>,
    cancelling: bool,
    made: Option<CaptureEntry>,
    error: Option<SharedString>,
}

impl Export {
    /// As recordings are made, to begin with.
    pub fn new(choices: Option<&CaptureChoices>) -> Self {
        let settings = choices.map(|choices| &choices.settings);
        let hevc = settings.is_some_and(|it| it.record_codec == "hevc");
        Self {
            output: RecordingOutput::Mp4,
            lines: None,
            fps: match settings {
                Some(settings) if settings.record_fps == 60 => 60,
                _ => 30,
            },
            codec: if hevc {
                VideoCodec::Hevc
            } else {
                VideoCodec::H264
            },
            copy: false,
            gif_fps: settings.map_or(12, |it| it.gif_fps),
            gif_max_width: settings.map_or(960, |it| it.gif_max_width),
            close_after_copy: choices.is_some_and(|choices| choices.close_after_copy),
            anchors: Default::default(),
            running: None,
            progress: None,
            cancelling: false,
            made: None,
            error: None,
        }
    }
}

type Change = fn(&mut Export);
type Choice = (SharedString, bool, Change);

impl VideoEditor {
    fn export_request(&self) -> VideoExport {
        let state = &self.state;
        let edit = (**state.kept()).clone();
        let it = &self.export;
        let (width, height) = output_size(state.size(), &edit.aspect, it.lines);
        VideoExport {
            edit,
            output: it.output,
            width,
            height,
            fps: if it.output == RecordingOutput::Gif {
                30
            } else {
                it.fps
            },
            codec: it.codec,
            gif_fps: it.gif_fps,
            gif_max_width: it.gif_max_width,
            copy: it.copy,
        }
    }

    fn start_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export.running.is_some() {
            return;
        }
        self.pause(cx);
        let request = self.export_request();
        let id = self.state.project.entry.id.clone();
        let made = captures(cx).update(cx, |captures, cx| captures.export_video(id, request, cx));
        let copy = self.export.copy;
        let running = cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Its other task ends with it.
                this.export.running = None;
                cx.notify();
                match made {
                    Ok(made) => this.export.made = made,
                    Err(why) => this.export.error = Some(why),
                }
                if copy && this.export.made.is_some() {
                    this.copied(window, cx);
                }
            });
        });
        let watching = cx.spawn(async move |this, cx| {
            loop {
                let Ok(asked) = this.update(cx, |_, cx| {
                    let captures = captures(cx);
                    captures.read(cx).export_progress(cx)
                }) else {
                    return;
                };
                let progress = asked.await.ok().flatten();
                let _ = this.update(cx, |this, cx| {
                    this.export.progress = progress;
                    cx.notify();
                });
                cx.background_executor().timer(ASK_AGAIN).await;
            }
        });
        let export = &mut self.export;
        export.running = Some([running, watching]);
        export.progress = Some(0.);
        export.cancelling = false;
        export.made = None;
        export.error = None;
        cx.notify();
    }

    /// The export is on the clipboard: the window goes, if the person has it so.
    fn copied(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.save(cx);
        if !self.export.close_after_copy {
            saved.detach();
            return;
        }
        let id = self.state.project.entry.id.clone();
        cx.spawn_in(window, async move |_, cx| {
            if saved.await {
                let _ = cx.update(|window, cx| {
                    captures(cx).read(cx).close_card(id);
                    window.remove_window();
                });
            }
        })
        .detach();
    }

    fn cancel_export(&mut self, cx: &mut Context<Self>) {
        self.export.cancelling = true;
        cx.notify();
        let cancelled = captures(cx).read(cx).cancel_export(cx);
        cx.spawn(async move |this, cx| {
            if let Err(why) = cancelled.await {
                let _ = this.update(cx, |this, cx| {
                    this.export.cancelling = false;
                    this.export.error = Some(why);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn choice(
        &self,
        at: usize,
        id: &'static str,
        label: SharedString,
        choices: Vec<Choice>,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let chosen = choices.iter().find(|(_, on, _)| *on);
        let value = chosen.map(|(label, ..)| label.clone()).unwrap_or_default();
        let anchor = self.export.anchors[at].clone();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .child(label.clone()),
            )
            .child(
                select_button(id, label, value, false, window)
                    .w(px(144.))
                    .tab_index(0)
                    .child(anchor.track())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let editor = cx.weak_entity();
                        let items = choices.iter().map(|(label, on, change)| {
                            let (editor, change) = (editor.clone(), *change);
                            MenuItem::choice(label.clone(), *on, move |_, cx| {
                                let _ = editor.update(cx, |this, cx| {
                                    change(&mut this.export);
                                    cx.notify();
                                });
                            })
                        });
                        let (items, position) = (items.collect(), anchor.below());
                        this.overlays.update(cx, |overlays, cx| {
                            overlays.open_menu(items, position, window, cx);
                        });
                    })),
            )
    }

    pub(super) fn render_export(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.export.running.is_some() {
            return self.render_running(window, cx).into_any_element();
        }
        let colors = theme(window);
        let it = &self.export;
        let gif = it.output == RecordingOutput::Gif;
        let format = vec![
            (
                "MP4".into(),
                !gif,
                (|it| it.output = RecordingOutput::Mp4) as Change,
            ),
            ("GIF".into(), gif, |it| it.output = RecordingOutput::Gif),
        ];
        let lines = |lines| it.lines == lines;
        let resolution = vec![
            (
                tr("Original"),
                lines(None),
                (|it| it.lines = None) as Change,
            ),
            ("4K".into(), lines(Some(2160)), |it| it.lines = Some(2160)),
            ("1440p".into(), lines(Some(1440)), |it| {
                it.lines = Some(1440)
            }),
            ("1080p".into(), lines(Some(1080)), |it| {
                it.lines = Some(1080)
            }),
            ("720p".into(), lines(Some(720)), |it| it.lines = Some(720)),
        ];
        let rate = vec![
            (tr("30 fps"), it.fps == 30, (|it| it.fps = 30) as Change),
            (tr("60 fps"), it.fps == 60, |it| it.fps = 60),
        ];
        let hevc = it.codec == VideoCodec::Hevc;
        let compression = vec![
            (
                "H.264".into(),
                !hevc,
                (|it| it.codec = VideoCodec::H264) as Change,
            ),
            ("HEVC (H.265)".into(), hevc, |it| {
                it.codec = VideoCodec::Hevc
            }),
        ];
        let edit = self.state.edit();
        let (width, height) = output_size(self.state.size(), &edit.aspect, it.lines);
        let pixels = if gif {
            let wide = it.gif_max_width.min(width);
            let tall = f64::from(wide) * f64::from(height) / f64::from(width);
            format!("{wide} × {}", tall.round())
        } else {
            format!("{width} × {height}")
        };
        let time = clock(edited_duration(&edit.clips));
        let choice = |at, id, label, choices| self.choice(at, id, label, choices, window, cx);
        let copy = tr("Copy to the clipboard");
        let file = section(tr("File"), window)
            .child(choice(0, "export-format", tr("Format"), format))
            .when(!gif, |view| {
                view.child(choice(1, "export-resolution", tr("Resolution"), resolution))
                    .child(choice(2, "export-rate", tr("Frame rate"), rate))
                    .child(choice(3, "export-codec", tr("Compression"), compression))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .child(copy.clone())
                    .child(switch("export-copy", copy, it.copy, true, window).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.export.copy = !this.export.copy;
                            cx.notify();
                        }),
                    )),
            );
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(file)
            .child(hint(format!("{pixels} · {time}").into(), window))
            .child(
                primary_button("export", tr("Export"), window)
                    .gap(px(6.))
                    .flex_row_reverse()
                    .child(icon("Download01Icon", px(16.), colors.text_contrast))
                    .on_click(cx.listener(|this, _, window, cx| this.start_export(window, cx))),
            )
            .child(hint(
                tr("The export is a new file beside the recording, which stays as it is."),
                window,
            ))
            .children(it.error.clone().map(|why| {
                div()
                    .id("export-failed")
                    .debug_selector(|| "export-failed".into())
                    .a11y_status(why.clone(), true)
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .text_color(colors.danger)
                    .child(why)
            }))
            .children(it.made.as_ref().map(|made| {
                let name = Path::new(&made.path).file_name().unwrap_or_default();
                let name: SharedString = name.to_string_lossy().into_owned().into();
                let path = made.path.clone();
                div()
                    .id("exported")
                    .debug_selector(|| "exported".into())
                    .a11y_status(tr("Exported"), false)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .child(div().font_weight(MEDIUM).child(tr("Exported")))
                    .child(div().text_color(colors.muted_foreground).child(name))
                    .child(
                        text_button("export-reveal", show_in_files(), window).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let shown = captures(cx).read(cx).reveal(Path::new(&path), cx);
                                if let Err(why) = shown {
                                    this.overlays
                                        .update(cx, |overlays, cx| overlays.say_failed(why, cx));
                                }
                            }),
                        ),
                    )
            }))
            .into_any_element()
    }

    fn render_running(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let done = self.export.progress;
        let text = if done.is_some() {
            tr("Exporting…")
        } else {
            tr("Finishing…")
        };
        let may_cancel = done.is_some() && !self.export.cancelling;
        div()
            .debug_selector(|| "exporting".into())
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(MEDIUM).child(text))
            .child(
                div()
                    .id("export-progress")
                    .role(Role::ProgressIndicator)
                    .aria_label(tr("Export"))
                    .when_some(done, |view, done| {
                        view.aria_numeric_value((done * 100.).round())
                            .aria_min_numeric_value(0.)
                            .aria_max_numeric_value(100.)
                    })
                    .h(px(6.))
                    .overflow_hidden()
                    .rounded(radius::FULL)
                    .bg(colors.layer_3)
                    .child(
                        div()
                            .h_full()
                            .w(relative(done.unwrap_or(1.).clamp(0., 1.) as f32))
                            .rounded(radius::FULL)
                            .bg(colors.bg_contrast),
                    ),
            )
            .child(
                text_button("export-cancel", tr("Cancel"), window).map(|view| {
                    if may_cancel {
                        view.on_click(cx.listener(|this, _, _, cx| this.cancel_export(cx)))
                    } else {
                        view.opacity(0.5).cursor_default().a11y_disabled(true)
                    }
                }),
            )
    }
}
