use std::path::PathBuf;

use anlg_note_library::captures::{CaptureKind, MeetingCapture};
use gpui::{
    AnyElement, Context, Entity, ObjectFit, Render, SharedString, Subscription, Window, div, img,
    prelude::*, px,
};

use super::{
    capture_page::{play_button, usable},
    captures::say_if_failed,
    dictation_page::date_of,
    overlays::Overlays,
    video::{PaneEvent, VideoPane},
};
use crate::{
    capture::captures,
    i18n::{time_text, tr},
    library::Live,
    store::{self, NoteFiles, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon_button},
        pictures::Pictures,
        theme::{MEDIUM, radius, theme},
    },
};

/// The largest a picture is drawn, on the denser screens.
const LARGEST: u32 = 768;

/// What was attached to a meeting from the cards of its captures.
pub struct MeetingCaptures {
    note: String,
    attached: Entity<Live<(Vec<MeetingCapture>, NoteFiles)>>,
    pictures: Entity<Pictures>,
    overlays: Entity<Overlays>,
    /// Being taken off.
    removing: Vec<String>,
    /// The one that plays.
    playing: Option<Playing>,
    _subscriptions: [Subscription; 2],
}

struct Playing {
    id: String,
    pane: Entity<VideoPane>,
    _heard: Subscription,
}

fn label_of(kind: CaptureKind) -> SharedString {
    match kind {
        CaptureKind::Screenshot => tr("Screenshot"),
        CaptureKind::Video => tr("Video"),
        CaptureKind::Gif => tr("GIF"),
        CaptureKind::Annotation => tr("Annotation"),
    }
}

impl MeetingCaptures {
    pub fn new(note: String, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let files = cx.global::<Store>().files();
        let id = note.clone();
        let attached = Live::new(
            &["session_documents", "session_attachments"],
            move |db| {
                let (files, id) = (files.clone(), id.clone());
                Box::pin(async move { store::meeting_captures(&db, &files, &id).await })
            },
            cx,
        );
        let pictures = cx.new(|_| Pictures::new(LARGEST));
        let subscriptions = [
            cx.observe(&attached, |this, attached, cx| {
                let attached = attached.read(cx).value();
                let (list, files) = &*attached;
                this.removing
                    .retain(|id| list.iter().any(|capture| capture.id == *id));
                this.playing = this
                    .playing
                    .take()
                    .filter(|playing| list.iter().any(|capture| capture.id == playing.id));
                this.pictures.update(cx, |pictures, cx| {
                    pictures.keep(|path| files.values().any(|file| file == path), cx);
                });
                cx.notify();
            }),
            cx.observe(&pictures, |_, _, cx| cx.notify()),
        ];
        Self {
            note,
            attached,
            pictures,
            overlays,
            removing: Vec::new(),
            playing: None,
            _subscriptions: subscriptions,
        }
    }

    fn open(&self, path: &std::path::Path, cx: &mut Context<Self>) {
        let opened = captures(cx).read(cx).open(path, cx);
        self.say(opened, cx);
    }

    /// Plays a video in its tile, or stops the one that plays there.
    fn play(
        &mut self,
        id: String,
        label: SharedString,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.playing.take().is_some_and(|playing| playing.id == id) {
            cx.notify();
            return;
        }
        let pane = cx.new(|cx| VideoPane::new(path, label, 2 * LARGEST, window, cx));
        let path = path.to_owned();
        let heard = cx.subscribe(&pane, move |this, _, event, cx| {
            let PaneEvent::Failed(why) = event;
            this.playing = None;
            match captures(cx).read(cx).open(&path, cx) {
                Ok(()) => this
                    .overlays
                    .update(cx, |overlays, cx| overlays.say(why.clone(), None, cx)),
                Err(why) => this.say(Err(why), cx),
            }
            cx.notify();
        });
        self.playing = Some(Playing {
            id,
            pane,
            _heard: heard,
        });
        cx.notify();
    }

    fn reveal(&self, path: &std::path::Path, cx: &mut Context<Self>) {
        let shown = captures(cx).read(cx).reveal(path, cx);
        self.say(shown, cx);
    }

    fn say(&self, done: Result<(), SharedString>, cx: &mut Context<Self>) {
        if let Err(why) = done {
            self.overlays
                .update(cx, |overlays, cx| overlays.say_failed(why, cx));
        }
    }

    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        self.removing.push(id.clone());
        cx.notify();
        let store = cx.global::<Store>();
        let (files, note, asked) = (store.files(), self.note.clone(), id.clone());
        let work = store.spawn(move |db| async move {
            store::remove_meeting_capture(&db, &files, &note, &asked).await
        });
        let removed = cx.spawn(async move |this, cx| {
            let removed = work.await.map_err(anyhow::Error::from).flatten();
            let _ = this.update(cx, |this, cx| {
                this.removing.retain(|other| *other != id);
                if let Ok(Some(capture)) = &removed {
                    captures(cx).read(cx).detached(capture.capture_id.clone());
                }
                cx.notify();
            });
            removed
                .map(|_| ())
                .map_err(|error| crate::capture::in_language(&error.to_string()))
        });
        say_if_failed(removed, &self.overlays, cx);
    }

    fn render_tile(
        &self,
        at: usize,
        capture: &MeetingCapture,
        files: &NoteFiles,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let label = label_of(capture.kind);
        let caption = match date_of(&capture.captured_at) {
            Some(date) => format!("{label} · {}", time_text(date.time())),
            None => label.to_string(),
        };
        let path: Option<PathBuf> = files.get(&capture.attachment_id).cloned();
        let video = capture.kind == CaptureKind::Video;
        let still = if video {
            capture.thumbnail_id.as_ref().and_then(|id| files.get(id))
        } else {
            path.as_ref()
        };
        let shown = still.and_then(|still| {
            self.pictures
                .update(cx, |pictures, cx| pictures.get(still, cx))
                .picture()
        });
        let group = SharedString::from(format!("meeting-capture-{at}"));
        let action = |name: &str, label, icon| {
            icon_button(
                SharedString::from(format!("meeting-capture-{name}-{at}")),
                label,
                icon,
                window,
            )
        };
        let has_file = path.is_some();
        let pane = self.playing.as_ref();
        let pane = pane.filter(|playing| playing.id == capture.id);
        let pane = pane.map(|playing| playing.pane.clone());
        let film = if video {
            path.clone()
        } else {
            let kept = capture.video_id.as_ref();
            kept.and_then(|id| files.get(id)).cloned()
        };
        let (opened, revealed) = (path.clone(), path);
        let (id, name) = (capture.id.clone(), label.clone());
        let mut play = film.map(|film| {
            cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                this.play(id.clone(), name.clone(), &film, window, cx);
            })
        });
        let over = if video { play.take() } else { None };
        // An annotation shows what was made of its video.
        let beside = play.map(|play| {
            let (label, icon) = if pane.is_some() {
                (tr("Close"), "Cancel01Icon")
            } else {
                (tr("Play"), "PlayIcon")
            };
            action("play", label, icon).on_click(play)
        });
        let open = usable(
            action("open", tr("Open"), "ExternalLinkIcon"),
            has_file,
            |view| {
                view.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(path) = &opened {
                        this.open(path, cx);
                    }
                }))
            },
        );
        let reveal = usable(
            action("reveal", tr("Show in folder"), "FolderOpenIcon"),
            has_file,
            |view| {
                view.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(path) = &revealed {
                        this.reveal(path, cx);
                    }
                }))
            },
        );
        let id = capture.id.clone();
        let remove = usable(
            action("remove", tr("Remove from the meeting"), "TrashIcon"),
            !self.removing.contains(&id),
            |view| view.on_click(cx.listener(move |this, _, _, cx| this.remove(id.clone(), cx))),
        );
        div()
            .id(group.clone())
            .debug_selector(|| format!("meeting-capture-{at}"))
            .group(group.clone())
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .relative()
                    .w_full()
                    .aspect_ratio(16. / 9.)
                    .overflow_hidden()
                    .rounded(radius::MD)
                    .bg(colors.muted)
                    .when_some(shown.filter(|_| pane.is_none()), |view, picture| {
                        view.child(
                            img(picture)
                                .id(SharedString::from(format!("meeting-picture-{at}")))
                                .role(gpui::Role::Image)
                                .aria_label(caption.clone())
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .map(|view| match (pane, over) {
                        (Some(pane), _) => view.child(pane),
                        (None, Some(play)) => view.child(
                            play_button(SharedString::from(format!("meeting-capture-play-{at}")))
                                .on_click(play),
                        ),
                        (None, None) => view,
                    }),
            )
            .child(
                div()
                    .min_h_7()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .text_color(colors.muted_foreground)
                    .child(div().min_w_0().flex_1().truncate().child(caption))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .opacity(0.)
                            .group_hover(group, |view| view.opacity(1.))
                            .children(beside)
                            .child(open)
                            .child(reveal)
                            .child(remove),
                    ),
            )
            .children(
                capture
                    .narration
                    .clone()
                    .filter(|text| !text.is_empty())
                    .map(|text| {
                        div()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .line_clamp(4)
                            .text_color(colors.foreground)
                            .child(text)
                    }),
            )
            .into_any_element()
    }
}

impl Render for MeetingCaptures {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let attached = self.attached.read(cx).value();
        let (list, files) = &*attached;
        let view = div().w_full().px_3().flex().justify_center();
        if list.is_empty() {
            return view;
        }
        let mut tiles = list
            .iter()
            .enumerate()
            .map(|(at, capture)| self.render_tile(at, capture, files, window, cx))
            .collect::<Vec<_>>()
            .into_iter();
        let mut rows = Vec::new();
        while let Some(left) = tiles.next() {
            let right = tiles
                .next()
                .unwrap_or_else(|| div().flex_1().into_any_element());
            rows.push(div().flex().gap_3().child(left).child(right));
        }
        view.child(
            div()
                .id("meeting-captures")
                .debug_selector(|| "meeting-captures".into())
                .a11y_group(gpui::Role::Region, tr("Captures"))
                // What is pressed here is not in the text around it.
                .occlude()
                .cursor_default()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .mt_4()
                .mb_6()
                .w_full()
                .max_w(px(704.))
                .px_3()
                .py(px(10.))
                .flex()
                .flex_col()
                .gap_3()
                .rounded(radius::XL)
                .border_1()
                .border_color(colors.border.opacity(0.7))
                .bg(colors.muted.opacity(0.3))
                .child(
                    div()
                        .id("meeting-captures-title")
                        .a11y_heading(tr("Captures"), 2)
                        .mb(px(-4.))
                        .text_size(TEXT_XS)
                        .line_height(px(16.))
                        .font_weight(MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(tr("Captures")),
                )
                .children(rows),
        )
    }
}
