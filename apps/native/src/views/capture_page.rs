use std::{path::Path, rc::Rc};

use gpui::{
    AnyElement, App, Context, Div, Entity, ObjectFit, Render, SharedString, Stateful, Subscription,
    Task, WeakEntity, Window, div, img, prelude::*, px,
};

use super::{
    captures::{Folders, date_of, item_id, say_if_failed, title_of, type_of},
    dialog::Dialog,
    overlays::{Anchor, Overlays},
    page::{Page, page_title},
    picker::{FolderChoices, Picker, folder_choices},
    task_list::folder_chip,
    template_page::add_chip,
    video::{PaneEvent, VideoPane},
};
use crate::{
    annotate::{self, annotate},
    capture::{CaptureEntry, CaptureKind, Item, Listed, captures, show_in_files},
    i18n::{day, fill, tr},
    library::{Library, Live},
    store::{self, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, icon, icon_button},
        input::TextInput,
        pictures::{Pictures, Shown},
        theme::{radius, theme},
    },
};

/// The longest side of a video on the page, on the denser screens.
const LARGEST: u32 = 1920;

/// A capture or an annotation, with what can be done with it.
pub struct CapturePage {
    item: Item,
    folders: Entity<Live<Folders>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    pictures: Entity<Pictures>,
    /// What was said, which can be selected.
    narration: Entity<TextInput>,
    folder_anchor: Anchor,
    /// Playing, instead of its still.
    playing: Option<(Entity<VideoPane>, Subscription)>,
    _subscriptions: [Subscription; 3],
}

impl CapturePage {
    pub fn new(
        item: Item,
        folders: Entity<Live<Folders>>,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        pictures: Entity<Pictures>,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let narration = cx.new(|cx| {
                let mut input = TextInput::new("", cx)
                    .inline()
                    .multiline()
                    .text_size(TEXT)
                    .label(tr("Annotation"));
                input.set_read_only(true, cx);
                input
            });
            let subscriptions = [
                cx.observe(&folders, |_, _, cx| cx.notify()),
                cx.observe(&pictures, |_, _, cx| cx.notify()),
                cx.observe(&annotate(cx), |_, _, cx| cx.notify()),
            ];
            let mut page = Self {
                item: item.clone(),
                folders,
                library,
                overlays,
                pictures,
                narration,
                folder_anchor: Anchor::default(),
                playing: None,
                _subscriptions: subscriptions,
            };
            page.show(item, cx);
            page
        })
    }

    pub fn id(&self) -> &str {
        item_id(&self.item)
    }

    /// The same one, as it is now.
    pub fn show(&mut self, item: Item, cx: &mut Context<Self>) {
        if let Item::Annotation(annotation) = &item
            && self.narration.read(cx).buffer.text != annotation.narration
        {
            let text = annotation.narration.clone();
            self.narration
                .update(cx, |input, cx| input.set_text(text, cx));
        }
        let before = std::mem::replace(&mut self.item, item);
        if video_of(&before) != video_of(&self.item) {
            self.playing = None;
        }
        let shown = [Some(self.picture()), self.still()];
        let shown = shown.map(|path| path.map(Path::new).map(Path::to_owned));
        self.pictures.update(cx, |pictures, cx| {
            pictures.keep(|other| shown.iter().flatten().any(|path| path == other), cx);
        });
        cx.notify();
    }

    /// The file that is drawn. A video shows a still until it plays.
    fn picture(&self) -> &str {
        match &self.item {
            Item::Annotation(annotation) => &annotation.contact_sheet,
            Item::Capture(capture) if capture.kind == CaptureKind::Video => &capture.thumbnail_path,
            Item::Capture(capture) => &capture.path,
        }
    }

    /// What stands for the video of an annotation.
    fn still(&self) -> Option<&str> {
        match &self.item {
            Item::Annotation(annotation) => {
                let first = annotation
                    .video
                    .is_some()
                    .then(|| annotation.frames.first());
                first.flatten().map(String::as_str)
            }
            Item::Capture(_) => None,
        }
    }

    /// Says `done` when it ends well, and why not otherwise.
    fn say_after(
        &self,
        work: Task<Result<(), SharedString>>,
        done: SharedString,
        cx: &mut Context<Self>,
    ) {
        let overlays = self.overlays.downgrade();
        cx.spawn(async move |_, cx| {
            let worked = work.await;
            let _ = overlays.update(cx, |overlays, cx| match worked {
                Ok(()) => overlays.say(done, None, cx),
                Err(why) => overlays.say_failed(why, cx),
            });
        })
        .detach();
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let captures = captures(cx);
        match &self.item {
            Item::Capture(capture) => {
                let copied = captures.read(cx).copy(capture.id.clone(), cx);
                self.say_after(copied, tr("Capture copied"), cx);
            }
            Item::Annotation(annotation) => {
                let copied = captures.read(cx).copy_text(words_of(annotation).into(), cx);
                let copied = cx.background_spawn(async move {
                    copied
                        .await
                        .map_err(|_| tr("Could not copy the annotation."))
                });
                self.say_after(copied, tr("Annotation copied"), cx);
            }
        }
    }

    fn say_failed(&self, why: SharedString, cx: &mut Context<Self>) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say_failed(why, cx));
    }

    fn edit(&self, entry: CaptureEntry, cx: &mut Context<Self>) {
        let opened = captures(cx).update(cx, |captures, cx| captures.edit(entry, cx));
        if let Err(error) = opened {
            tracing::error!(%error, "could not open the editor of a capture");
            self.say_failed(crate::capture::in_language(&error.to_string()), cx);
        }
    }

    fn annotate(&self, entry: &CaptureEntry, cx: &mut Context<Self>) {
        let begun = captures(cx).update(cx, |captures, cx| captures.annotate_video(entry, cx));
        say_if_failed(begun, &self.overlays, cx);
    }

    fn reveal(&self, cx: &mut Context<Self>) {
        let shown = match &self.item {
            Item::Capture(capture) => captures(cx).read(cx).reveal(Path::new(&capture.path), cx),
            Item::Annotation(annotation) => captures(cx)
                .read(cx)
                .reveal(Path::new(&annotation.contact_sheet), cx)
                .map_err(|_| tr("Could not open the annotation's folder.")),
        };
        if let Err(why) = shown {
            self.say_failed(why, cx);
        }
    }

    fn play(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let file = Path::new(path);
        if !file.exists() {
            self.say_failed(tr("The file is no longer available."), cx);
            return;
        }
        let label = type_of(&self.item);
        let pane = cx.new(|cx| VideoPane::new(file, label, LARGEST, window, cx));
        let path = path.to_owned();
        let heard = cx.subscribe(&pane, move |this, _, event, cx| {
            let PaneEvent::Failed(why) = event;
            this.playing = None;
            match captures(cx).read(cx).open(Path::new(&path), cx) {
                Ok(()) => this
                    .overlays
                    .update(cx, |overlays, cx| overlays.say(why.clone(), None, cx)),
                Err(why) => this.say_failed(why, cx),
            }
            cx.notify();
        });
        self.playing = Some((pane, heard));
        cx.notify();
    }

    fn ask_delete(&self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id().to_owned();
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            captures(cx).update(cx, |captures, cx| captures.delete(id.clone(), cx))
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                tr("Delete this capture?"),
                tr("Its file is deleted from this computer. This cannot be undone."),
                tr("Delete"),
                Rc::new(run),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn folders(&self, cx: &App) -> Vec<String> {
        let folders = self.folders.read(cx).value();
        folders.get(self.id()).cloned().unwrap_or_default()
    }

    fn file_in(&self, path: String, inside: bool, cx: &mut Context<Self>) {
        let id = self.id().to_owned();
        let work = cx.global::<Store>().spawn(move |db| async move {
            if inside {
                store::add_capture_folder(&db, &id, &path).await
            } else {
                store::remove_capture_folder(&db, &id, &path).await
            }
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not save the changes. Try again."), cx);
        });
    }

    fn choose_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (library, chosen, page) = (self.library.clone(), cx.weak_entity(), cx.weak_entity());
        let folders = |page: &WeakEntity<Self>, cx: &App| {
            page.upgrade()
                .map(|page| page.read(cx).folders(cx))
                .unwrap_or_default()
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find or create a folder..."),
                tr("No folders yet."),
                move |query, cx| {
                    let options = FolderChoices {
                        chosen: &folders(&chosen, cx),
                        can_create: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    let leave = folders(&page, cx).iter().any(|folder| folder == path);
                    let _ = page.update(cx, |page, cx| page.file_in(path.to_owned(), !leave, cx));
                },
                cx,
            )
            .several()
        });
        let position = self.folder_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn render_actions(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let copy = button("capture-copy", tr("Copy"), "CopyIcon", window)
            .debug_selector(|| "capture-copy".into())
            .flex_shrink_0();
        let reveal = |label| {
            icon_button("capture-reveal", label, "FolderOpenIcon", window)
                .on_click(cx.listener(|this, _, _, cx| this.reveal(cx)))
        };
        let entry = match &self.item {
            Item::Annotation(annotation) => {
                let copy = usable(copy, !words_of(annotation).is_empty(), |view| {
                    view.on_click(cx.listener(|this, _, _, cx| this.copy(cx)))
                });
                return vec![
                    copy.into_any_element(),
                    reveal(tr("Show in folder")).into_any_element(),
                ];
            }
            Item::Capture(entry) => entry,
        };
        let mut actions = vec![
            copy.on_click(cx.listener(|this, _, _, cx| this.copy(cx)))
                .into_any_element(),
        ];
        if captures(cx).read(cx).may_edit(entry.kind) {
            let entry = entry.clone();
            actions.push(
                button("capture-edit", tr("Edit"), "PencilEdit01Icon", window)
                    .debug_selector(|| "capture-edit".into())
                    .flex_shrink_0()
                    .on_click(cx.listener(move |this, _, _, cx| this.edit(entry.clone(), cx)))
                    .into_any_element(),
            );
        }
        let annotations = annotate(cx).read(cx);
        if entry.kind == CaptureKind::Video && annotate::available() && annotations.is_on() {
            let entry = entry.clone();
            let turn = icon_button(
                "capture-annotate",
                tr("Turn into an annotation"),
                "HighlighterIcon",
                window,
            );
            let free = annotations.phase() == annotate::Phase::Idle;
            let turn = usable(turn, free, |view| {
                view.on_click(cx.listener(move |this, _, _, cx| this.annotate(&entry, cx)))
            });
            actions.push(turn.into_any_element());
        }
        actions.push(reveal(show_in_files()).into_any_element());
        actions.push(
            icon_button("capture-delete", tr("Delete capture"), "TrashIcon", window)
                .on_click(cx.listener(|this, _, window, cx| this.ask_delete(window, cx)))
                .into_any_element(),
        );
        actions
    }

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let kind = type_of(&self.item);
        let date = date_of(&self.item);
        let date = format!("{} {}", day(date.date_naive(), false), date.format("%H:%M"));
        let (title, seconds) = match &self.item {
            Item::Annotation(annotation) => {
                let seconds = (annotation.duration_ms / 1000.).round().max(1.);
                let seconds = fill(tr("{seconds} s"), "seconds", &seconds.to_string());
                (kind.clone(), format!(" · {seconds}"))
            }
            Item::Capture(_) => (title_of(&self.item), String::new()),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().min_w_0().flex_1().child(page_title(title)).child(
                    div()
                        .mt(px(2.))
                        .text_size(TEXT_XS)
                        .line_height(px(17.))
                        .text_color(colors.text_muted)
                        .child(format!("{kind} · {date}{seconds}")),
                ),
            )
            .children(self.render_actions(window, cx))
    }

    fn render_folders(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let chips: Vec<_> = self
            .folders(cx)
            .into_iter()
            .map(|path| {
                let remove = fill(tr("Remove {path}"), "path", &path);
                let left = path.clone();
                let leave =
                    cx.listener(move |this, _, _, cx| this.file_in(left.clone(), false, cx));
                folder_chip(&path, remove, false, window, leave)
                    .debug_selector(|| format!("capture-chip-{path}"))
            })
            .collect();
        div()
            .id("capture-folders")
            .a11y_group(gpui::Role::Group, tr("Folders of the capture"))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(chips)
            .child(
                add_chip("capture-add-folder", tr("Add folder"), window)
                    .relative()
                    .child(self.folder_anchor.track())
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folders(window, cx))),
            )
    }

    /// The video of an annotation, under what was made of it.
    fn render_video(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Item::Annotation(annotation) = &self.item else {
            return None;
        };
        let video = annotation.video.clone()?;
        let still = self.still().unwrap_or_default().to_owned();
        Some(self.render_frame(&still, Some(video), window, cx))
    }

    fn render_picture(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let video = match &self.item {
            Item::Capture(_) => video_of(&self.item).map(str::to_owned),
            Item::Annotation(_) => None,
        };
        self.render_frame(self.picture(), video, window, cx)
    }

    fn render_frame(
        &self,
        path: &str,
        video: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let path = Path::new(path);
        let shown = self
            .pictures
            .update(cx, |pictures, cx| pictures.get(path, cx));
        let highest = window.viewport_size().height * 0.7;
        let frame = div()
            .w_full()
            .flex_shrink_0()
            .relative()
            .flex()
            .justify_center()
            .overflow_hidden()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border_base)
            .bg(colors.layer_2);
        if video.is_some()
            && let Some((pane, _)) = &self.playing
        {
            let still = shown.picture().map(|picture| picture.size(0));
            let still = still.map(|size| size.width.0 as f32 / size.height.0 as f32);
            let shape = pane.read(cx).shape(cx).or(still).unwrap_or(16. / 9.);
            return frame
                .child(
                    div()
                        .w_full()
                        .max_h(highest)
                        .aspect_ratio(shape)
                        .child(pane.clone()),
                )
                .into_any_element();
        }
        let frame = match shown {
            Shown::Picture(picture) => {
                let size = picture.size(0);
                let ratio = size.width.0 as f32 / size.height.0 as f32;
                let picture = img(picture)
                    .id("capture-picture")
                    .debug_selector(|| "capture-picture".into())
                    .role(gpui::Role::Image)
                    .aria_label(match &self.item {
                        Item::Annotation(_) => tr("Frames of the annotation"),
                        Item::Capture(_) => title_of(&self.item),
                    })
                    .size_full()
                    .rounded(radius::LG)
                    .object_fit(ObjectFit::Contain);
                frame.child(
                    div()
                        .w_full()
                        .max_h(highest)
                        .aspect_ratio(ratio)
                        .child(picture),
                )
            }
            Shown::Reading => frame.h(px(240.)),
            // The video may be there without its still.
            Shown::Missing if video.is_some() => frame.h(px(240.)),
            Shown::Missing => {
                return div()
                    .id("capture-missing")
                    .debug_selector(|| "capture-missing".into())
                    .a11y_status(tr("The file is no longer available."), false)
                    .px_4()
                    .py_10()
                    .rounded(radius::LG)
                    .bg(colors.layer_2)
                    .text_center()
                    .text_size(TEXT)
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .child(tr("The file is no longer available."))
                    .into_any_element();
            }
        };
        frame
            .when_some(video, |view, path| {
                view.child(play_button("capture-play").on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.play(&path, window, cx);
                    },
                )))
            })
            .into_any_element()
    }
}

fn video_of(item: &Item) -> Option<&str> {
    match item {
        Item::Annotation(annotation) => annotation.video.as_deref(),
        Item::Capture(capture) => {
            (capture.kind == CaptureKind::Video).then_some(capture.path.as_str())
        }
    }
}

/// What an annotation copies.
fn words_of(annotation: &Listed) -> &str {
    if annotation.summary.is_empty() {
        &annotation.narration
    } else {
        &annotation.summary
    }
}

/// Fades a button that does nothing now.
pub fn usable(
    view: Stateful<Div>,
    usable: bool,
    act: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Stateful<Div> {
    if usable {
        act(view)
    } else {
        view.opacity(0.5).cursor_default().a11y_disabled(true)
    }
}

/// Over the middle of the still of a video.
pub fn play_button(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(tr("Play"))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .child(
            div()
                .size_12()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::FULL)
                .bg(gpui::black().opacity(0.6))
                .child(icon("PlayIcon", px(20.), gpui::white())),
        )
}

impl Render for CapturePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let narration = match &self.item {
            Item::Capture(_) => None,
            Item::Annotation(annotation) if annotation.narration.is_empty() => Some(
                div()
                    .text_size(TEXT)
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .child(tr("Recorded without narration"))
                    .into_any_element(),
            ),
            Item::Annotation(_) => Some(self.narration.clone().into_any_element()),
        };
        Page::new("capture-page")
            .wide()
            .child(self.render_header(window, cx))
            .when(captures(cx).read(cx).has_folders(), |view| {
                view.child(self.render_folders(window, cx))
            })
            .child(self.render_picture(window, cx))
            .children(self.render_video(window, cx))
            .children(narration)
    }
}
