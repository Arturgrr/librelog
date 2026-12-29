use std::time::Duration;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, SharedString,
    Stateful, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use tokio::task::JoinHandle;

use super::MeetingView;
use crate::{
    i18n::tr,
    store::{self, Change, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, floating, primary_button, text_button},
        input::{InputEvent, TextInput},
        theme::theme,
    },
    views::export::folder,
};

/// "1:05", "1:02:03" or "75", in seconds that can have a part, as milliseconds.
fn parse_clock(text: &str) -> Option<u64> {
    let parts: Vec<_> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let mut seconds = 0.;
    for part in parts {
        let (whole, rest) = part.split_once('.').unwrap_or((part, "0"));
        if !digits(whole) || !digits(rest) {
            return None;
        }
        seconds = seconds * 60. + part.parse::<f64>().ok()?;
    }
    Some((seconds * 1000.).round() as u64)
}

/// As "m:ss.s", or "h:mm:ss.s" past an hour.
fn format_clock(ms: u64) -> String {
    let tenths = (ms + 50) / 100;
    let (hours, minutes) = (tenths / 36_000, tenths / 600 % 60);
    let (seconds, tenth) = (tenths % 600 / 10, tenths % 10);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}.{tenth}")
    } else {
        format!("{minutes}:{seconds:02}.{tenth}")
    }
}

#[derive(Debug, PartialEq)]
enum Wrong {
    Unreadable,
    Empty,
    Whole,
}

/// The range to keep, in milliseconds, or why it can't be kept.
fn range(start: &str, end: &str, length: u64) -> Result<(u64, u64), Wrong> {
    let (Some(start), Some(end)) = (parse_clock(start), parse_clock(end)) else {
        return Err(Wrong::Unreadable);
    };
    let end = end.min(length);
    if end <= start {
        return Err(Wrong::Empty);
    }
    // Less than a tenth of a second is nothing to cut.
    if start < 100 && end + 100 > length {
        return Err(Wrong::Whole);
    }
    Ok((start, end))
}

#[derive(Clone, Copy, PartialEq)]
enum Work {
    Trim,
    Clip,
    Other,
}

/// Cuts a recording down to one part, or saves the part as a file. The original
/// stays aside until the cut is kept or undone.
pub(super) struct Trim {
    note: String,
    view: WeakEntity<MeetingView>,
    length: u64,
    times: [Entity<TextInput>; 2],
    /// Absent until the disk says whether there is a cut to keep or undo.
    cut: Option<bool>,
    work: Option<Work>,
    clipped: bool,
    error: Option<SharedString>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for Trim {}

impl Focusable for Trim {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MeetingView {
    pub fn ask_trim(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(player) = &self.player else {
            return;
        };
        let length = player.read(cx).duration().as_millis() as u64;
        let (note, view) = (self.note.clone(), cx.entity());
        let dialog = cx.new(|cx| Trim::new(note, view, length, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }
}

impl Trim {
    fn new(note: String, view: Entity<MeetingView>, length: u64, cx: &mut Context<Self>) -> Self {
        let times = [(0, tr("Start")), (length, tr("End"))].map(|(at, label)| {
            cx.new(|cx| {
                let mut input = TextInput::new("", cx).inline().text_size(TEXT).label(label);
                input.set_text(format_clock(at), cx);
                input
            })
        });
        let mut subscriptions = vec![cx.observe(&view, Self::follow_length)];
        subscriptions.extend(times.each_ref().map(|input| {
            cx.subscribe(input, |this: &mut Self, _, event, cx| match event {
                InputEvent::Submitted => this.trim(cx),
                InputEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
                InputEvent::Rejected => {}
            })
        }));
        let (files, id) = (cx.global::<Store>().files(), note.clone());
        let cut = cx
            .global::<Store>()
            .spawn(move |_| async move { store::is_trimmed(&files, &id) });
        cx.spawn(async move |this, cx| {
            let cut = matches!(cut.await, Ok(Ok(true)));
            let _ = this.update(cx, |this, cx| {
                this.cut = Some(cut);
                cx.notify();
            });
        })
        .detach();
        Self {
            note,
            view: view.downgrade(),
            length,
            times,
            cut: None,
            work: None,
            clipped: false,
            error: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The length is only known once the recording was read, and changes with
    /// each cut.
    fn follow_length(&mut self, view: Entity<MeetingView>, cx: &mut Context<Self>) {
        let player = view.read(cx).player.as_ref();
        let length = player.map_or(Duration::ZERO, |player| player.read(cx).duration());
        let length = length.as_millis() as u64;
        if length == 0 || length == self.length {
            return;
        }
        let end = &self.times[1];
        if end.read(cx).buffer.text == format_clock(self.length) {
            end.update(cx, |end, cx| end.set_text(format_clock(length), cx));
        }
        self.length = length;
        cx.notify();
    }

    fn range(&self, cx: &App) -> Result<(u64, u64), Wrong> {
        let [start, end] = self
            .times
            .each_ref()
            .map(|input| &input.read(cx).buffer.text);
        range(start, end, self.length)
    }

    fn trim(&mut self, cx: &mut Context<Self>) {
        if self.cut == Some(false)
            && let Ok((start, end)) = self.range(cx)
        {
            self.change(Change::Trim(start, end), cx);
        }
    }

    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.work.is_some() || self.length == 0 {
            return;
        }
        // An open file can't be replaced everywhere.
        let _ = self.view.update(cx, |view, cx| view.stop_playing(cx));
        let store = cx.global::<Store>();
        let (files, waveform) = (store.files(), store.waveform(&self.note));
        let (note, locks) = (self.note.clone(), store.recording_locks());
        let work = store.spawn(move |db| async move {
            let _guard = locks.lock(&note).await;
            store::change_recording(&db, &files, &note, change).await?;
            if change != Change::Keep {
                let _ = std::fs::remove_file(waveform);
            }
            anyhow::Ok(())
        });
        let kind = match change {
            Change::Trim(..) => Work::Trim,
            _ => Work::Other,
        };
        let view = self.view.clone();
        self.wait(kind, work, cx, move |this, cx| {
            if change == Change::Keep {
                cx.emit(DismissEvent);
                return;
            }
            this.cut = Some(change != Change::Undo);
            let _ = view.update(cx, |view, cx| view.recording_changed(cx));
        });
    }

    fn save_clip(&mut self, cx: &mut Context<Self>) {
        let Ok((start, end)) = self.range(cx) else {
            return;
        };
        if self.work.is_some() {
            return;
        }
        let stamp = |ms| format_clock(ms).replace(':', "-");
        let name = format!("{} {}–{}.mp3", tr("Clip"), stamp(start), stamp(end));
        let chosen = cx.prompt_for_new_path(&folder(cx), Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(target))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let store = cx.global::<Store>();
                let (files, note) = (store.files(), this.note.clone());
                let locks = store.recording_locks();
                let work = store.spawn(move |_| async move {
                    let _guard = locks.lock(&note).await;
                    store::export_clip(&files, &note, (start, end), target).await
                });
                this.wait(Work::Clip, work, cx, |this, _| this.clipped = true);
            });
        })
        .detach();
    }

    fn wait(
        &mut self,
        kind: Work,
        work: JoinHandle<anyhow::Result<()>>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        (self.work, self.error) = (Some(kind), None);
        cx.notify();
        // The dialog can be closed meanwhile, and the note still follows.
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let outcome = work.await.map_err(anyhow::Error::from).flatten();
            this.update(cx, |this, cx| {
                this.work = None;
                match outcome {
                    Ok(()) => done(this, cx),
                    Err(error) => {
                        tracing::error!(%error, "could not cut a recording");
                        this.error = Some(error.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_position(&mut self, index: usize, cx: &mut Context<Self>) {
        let position = self.view.read_with(cx, |view, cx| {
            let player = view.player.as_ref();
            player.map_or(Duration::ZERO, |player| player.read(cx).position())
        });
        if let Ok(position) = position {
            let text = format_clock(position.as_millis() as u64);
            self.times[index].update(cx, |input, cx| input.set_text(text, cx));
            cx.notify();
        }
    }

    fn render_times(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme(window);
        let names = [
            (tr("Start"), "trim-start-here"),
            (tr("End"), "trim-end-here"),
        ];
        let fields = names.into_iter().enumerate().map(|(index, (label, id))| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .text_size(TEXT_XS)
                .child(div().text_color(colors.text_muted).child(label))
                .child(
                    field(self.times[index].clone(), None, window).debug_selector(move || {
                        if index == 0 { "trim-start" } else { "trim-end" }.into()
                    }),
                )
                .child(
                    link(id, tr("Use playback position"), window)
                        .on_click(cx.listener(move |this, _, _, cx| this.use_position(index, cx))),
                )
        });
        div().flex().gap_3().children(fields)
    }

    fn render_range(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme(window);
        let wrong = self.range(cx).err();
        let ready = self.work.is_none() && self.cut.is_some() && self.length > 0 && wrong.is_none();
        let clip = match self.work {
            Some(Work::Clip) => tr("Saving clip…"),
            _ if self.clipped => tr("Clip saved. Save another…"),
            _ => tr("Save this part as a clip…"),
        };
        let trim = match self.work {
            Some(Work::Trim) => tr("Trimming…"),
            _ => tr("Trim"),
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.render_times(window, cx))
            .children(wrong.filter(|_| self.length > 0).map(|wrong| {
                let text = match wrong {
                    Wrong::Unreadable => tr("Write times like 1:30 or 90."),
                    Wrong::Empty => tr("The end must come after the start."),
                    Wrong::Whole => tr("That is the whole recording."),
                };
                div()
                    .id("trim-wrong")
                    .debug_selector(|| "trim-wrong".into())
                    .a11y_status(text.clone(), false)
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(text)
            }))
            .child(
                div().flex().child(
                    link("trim-clip", clip, window)
                        .debug_selector(|| "trim-clip".into())
                        .when(!ready, |view| view.opacity(0.5))
                        .when(ready, |view| {
                            view.on_click(cx.listener(|this, _, _, cx| this.save_clip(cx)))
                        }),
                ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        text_button("trim-cancel", tr("Cancel"), window)
                            .flex_1()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        primary_button("trim-go", trim, window)
                            .debug_selector(|| "trim-go".into())
                            .flex_1()
                            .when(!ready, |view| view.opacity(0.5))
                            .when(ready, |view| {
                                view.on_click(cx.listener(|this, _, _, cx| this.trim(cx)))
                            }),
                    ),
            )
    }

    fn render_cut(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .gap_2()
            .when(self.work.is_some(), |view| view.opacity(0.5))
            .child(
                text_button("trim-undo", tr("Undo trim"), window)
                    .debug_selector(|| "trim-undo".into())
                    .flex_1()
                    .on_click(cx.listener(|this, _, _, cx| this.change(Change::Undo, cx))),
            )
            .child(
                primary_button("trim-keep", tr("Keep trimmed"), window)
                    .debug_selector(|| "trim-keep".into())
                    .flex_1()
                    .on_click(cx.listener(|this, _, _, cx| this.change(Change::Keep, cx))),
            )
    }
}

fn link(id: &'static str, label: SharedString, window: &Window) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .a11y_button(label.clone())
        .text_size(TEXT_XS)
        .text_color(theme(window).text_muted)
        .cursor_pointer()
        .hover(|view| view.underline())
        .child(label)
}

impl Render for Trim {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let cut = self.cut == Some(true);
        let about = if cut {
            tr(
                "The recording is trimmed and the original is kept aside. Keep the trimmed version to delete the original, or undo to bring it back. The transcript keeps its timing: transcribe again if you cut the start.",
            )
        } else {
            tr(
                "Keep only the part between these times. You can listen to the result before the original is deleted.",
            )
        };
        floating(window)
            .id("trim")
            .debug_selector(|| "trim".into())
            .a11y_dialog(tr("Trim or clip recording"))
            .track_focus(&self.focus)
            .w(px(420.))
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(tr("Trim or clip recording")),
                    )
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted)
                            .child(about),
                    ),
            )
            .child(if cut {
                self.render_cut(window, cx)
            } else {
                self.render_range(window, cx)
            })
            .children(self.error.clone().map(|error| {
                div()
                    .id("trim-error")
                    .a11y_status(error.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(error)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_and_written() {
        for (text, ms) in [
            ("1:05", Some(65_000)),
            ("1:02:03", Some(3_723_000)),
            ("75", Some(75_000)),
            (" 0:01.5 ", Some(1500)),
            ("", None),
            ("1:", None),
            ("1:2:3:4", None),
            ("-1", None),
            ("1e3", None),
            ("1.", None),
        ] {
            assert_eq!(parse_clock(text), ms, "{text}");
        }
        assert_eq!(format_clock(0), "0:00.0");
        assert_eq!(format_clock(65_449), "1:05.4");
        assert_eq!(format_clock(59_960), "1:00.0");
        assert_eq!(format_clock(3_723_000), "1:02:03.0");
    }

    #[test]
    fn a_range_must_cut_something() {
        assert_eq!(range("0:01", "0:05", 10_000), Ok((1000, 5000)));
        assert_eq!(range("0:01", "0:50", 10_000), Ok((1000, 10_000)));
        assert_eq!(range("x", "0:05", 10_000), Err(Wrong::Unreadable));
        assert_eq!(range("0:05", "0:05", 10_000), Err(Wrong::Empty));
        assert_eq!(range("0:00", "0:10", 10_000), Err(Wrong::Whole));
        assert_eq!(range("0", "9.9", 10_000), Ok((0, 9900)));
    }
}
