use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, EventEmitter, Render, SharedString,
    Stateful, Subscription, Task, WeakEntity, Window, div, prelude::*, px,
};

use super::{
    dictation_audio::DictationAudio,
    diff::{Diff, render_diff},
    menu::MenuItem,
    model_names::model_name,
    overlays::{Anchor, Overlays},
    page::{Page, page_title},
    picker::{FolderChoices, Picker, folder_choices},
    settings::ai::select_button,
    task_list::folder_chip,
    template_page::add_chip,
    transcribe_options::{Source, TranscribeOptions},
};
use crate::{
    dictation::{dictation, is_installed},
    i18n::{day, fill, time_text, tr},
    library::{Library, Live},
    preferences::preferences,
    store::{self, Dictation, DictationVersion, Dictations, Prompt, SpeechChoice, Store},
    transcriber::{Again, TranscriberEvent, transcriber},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, icon, icon_button, segment, segments, text_button},
        input::TextInput,
        theme::{MEDIUM, radius, theme},
    },
};

pub enum DictationPageEvent {
    OpenNote(String),
    Delete,
}

/// One of the texts of a dictation.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Text {
    Final,
    Heard,
    Version(usize),
}

impl Text {
    fn of(self, entry: &Dictation) -> Option<&str> {
        let text = match self {
            Self::Final => &entry.text.final_text,
            Self::Heard => &entry.text.raw_text,
            Self::Version(index) => &entry.versions.get(index)?.final_text,
        };
        (!text.is_empty()).then_some(text)
    }

    fn label(self) -> SharedString {
        match self {
            Self::Final => tr("Final text"),
            Self::Heard => tr("Transcript"),
            Self::Version(index) => fill(
                tr("Earlier version {number}"),
                "number",
                &(index + 1).to_string(),
            ),
        }
    }
}

/// The texts that can be compared, the newest first.
fn texts(entry: &Dictation) -> Vec<Text> {
    [Text::Final, Text::Heard]
        .into_iter()
        .chain((0..entry.versions.len()).map(Text::Version))
        .filter(|text| text.of(entry).is_some())
        .collect()
}

/// Cleaning up the words once more, and what that gave.
#[derive(Default)]
struct Cleaning {
    /// One of the person's prompts to write it with.
    prompt: Option<String>,
    working: Option<Task<()>>,
    done: Option<Cleaned>,
    wrong: Option<SharedString>,
}

struct Cleaned {
    text: String,
    /// Why no model did it.
    note: Option<SharedString>,
    diff: Diff,
}

/// One dictation, with all that can be done with it again.
pub struct DictationPage {
    id: String,
    history: Entity<Live<Dictations>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    entry: Option<Rc<Dictation>>,
    /// The text, which can be selected.
    text: Entity<TextInput>,
    /// Shows what was heard instead of the final text.
    heard: bool,
    /// The two texts to compare, as they were chosen.
    compared: [Text; 2],
    diff: Rc<Diff>,
    audio: Option<Entity<DictationAudio>>,
    /// Copies the text that a failed dictation gets.
    recovering: bool,
    folder_anchor: Anchor,
    compare_anchors: [Anchor; 2],
    cleaning: Cleaning,
    prompt_anchor: Anchor,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<DictationPageEvent> for DictationPage {}

impl DictationPage {
    pub fn new(
        id: String,
        history: Entity<Live<Dictations>>,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .inline()
                .multiline()
                .text_size(TEXT)
                .label(tr("Final text"));
            input.set_read_only(true, cx);
            input
        });
        let transcriber = transcriber(cx);
        let subscriptions = [
            cx.observe(&history, |this, _, cx| this.follow(cx)),
            cx.observe(&transcriber, |_, _, cx| cx.notify()),
            cx.subscribe(&transcriber, |this, _, event, cx| {
                if let TranscriberEvent::Dictated { id, text } = event
                    && *id == this.id
                    && std::mem::take(&mut this.recovering)
                {
                    this.copy(text.clone(), cx);
                }
            }),
        ];
        let mut page = Self {
            id,
            history,
            library,
            overlays,
            entry: None,
            text,
            heard: false,
            compared: [Text::Heard, Text::Final],
            diff: Rc::default(),
            audio: None,
            recovering: false,
            folder_anchor: Anchor::default(),
            compare_anchors: Default::default(),
            cleaning: Cleaning::default(),
            prompt_anchor: Anchor::default(),
            _subscriptions: subscriptions,
        };
        page.follow(cx);
        page
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    #[cfg(test)]
    pub(super) fn audio(&self) -> Option<&Entity<DictationAudio>> {
        self.audio.as_ref()
    }

    /// Whether the history had it.
    pub fn is_shown(&self) -> bool {
        self.entry.is_some()
    }

    /// Takes what the history says of the dictation now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let history = self.history.read(cx).value();
        let entry = history
            .list
            .iter()
            .chain(&history.opened)
            .find(|entry| entry.id == self.id);
        // Its folders may have changed.
        cx.notify();
        let Some(entry) = entry.filter(|entry| self.entry.as_deref() != Some(*entry)) else {
            return;
        };
        let audio = |entry: &Dictation| entry.audio.clone();
        if self.entry.as_deref().and_then(audio) != entry.audio {
            let folder = cx.global::<Store>().profile().to_owned();
            let path = entry
                .audio
                .as_ref()
                .and_then(|name| store::dictation_audio(&folder, name).ok());
            let overlays = self.overlays.clone();
            self.audio = path.map(|path| cx.new(|cx| DictationAudio::new(path, overlays, cx)));
        }
        self.entry = Some(Rc::new(entry.clone()));
        self.arrange(cx);
    }

    /// Puts the chosen texts in their places.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        let text = self.shown_text(&entry);
        if self.text.read(cx).buffer.text != text {
            let text = text.to_owned();
            self.text.update(cx, |input, cx| input.set_text(text, cx));
        }
        let [before, after] = self
            .compared(&entry)
            .map(|text| text.of(&entry).unwrap_or_default());
        self.diff = Rc::new(Diff::new(before, after));
        cx.notify();
    }

    fn shown_text<'a>(&self, entry: &'a Dictation) -> &'a str {
        if self.heard && has_two_texts(entry) {
            &entry.text.raw_text
        } else {
            entry.shown_text()
        }
    }

    /// The chosen texts to compare, or others when it doesn't have them.
    fn compared(&self, entry: &Dictation) -> [Text; 2] {
        let texts = texts(entry);
        let other = |at: usize| texts.get(at).copied().unwrap_or(Text::Final);
        let [before, after] = self.compared;
        [
            if texts.contains(&before) {
                before
            } else {
                other(1)
            },
            if texts.contains(&after) {
                after
            } else {
                other(0)
            },
        ]
    }

    fn say(&self, text: SharedString, cx: &mut Context<Self>) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say(text, None, cx));
    }

    fn copy(&self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.say(tr("Dictation copied"), cx);
    }

    fn write<F>(
        &self,
        work: impl FnOnce(std::sync::Arc<anlg_db_core::Db>) -> F,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let work = cx.global::<Store>().spawn(work);
        self.overlays
            .update(cx, |overlays, cx| overlays.watch(work, failed, cx));
    }

    fn pin(&self, pinned: bool, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.write(
            move |db| async move { store::pin_dictation(&db, &id, pinned).await },
            tr("Could not save the changes. Try again."),
            cx,
        );
    }

    fn restore(&self, version: DictationVersion, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.write(
            move |db| async move { store::restore_dictation(&db, &id, &version).await },
            tr("This version is no longer available."),
            cx,
        );
    }

    fn save_as_note(&self, text: String, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::dictation_note(&db, &text).await });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Ok(id)) => cx.emit(DictationPageEvent::OpenNote(id)),
                failed => {
                    tracing::error!(?failed, "could not create a note");
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not create the note."), cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Puts the recording on the clipboard as a file.
    fn copy_audio(&self, name: String, cx: &mut Context<Self>) {
        let folder = cx.global::<Store>().profile().to_owned();
        let work = cx.background_spawn(async move {
            let path = store::dictation_audio(&folder, &name)?;
            anlg_dictation_engine::insertion::copy_file(&path).map_err(anyhow::Error::msg)
        });
        cx.spawn(async move |this, cx| {
            let copied = work.await;
            let _ = this.update(cx, |this, cx| match copied {
                Ok(()) => this.say(tr("Audio copied"), cx),
                Err(error) => {
                    tracing::error!(%error, "could not copy the audio of a dictation");
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not copy the audio of this dictation."), cx);
                    });
                }
            });
        })
        .detach();
    }

    fn transcribe(&mut self, cx: &mut Context<Self>) {
        self.recovering = self.entry.as_ref().is_some_and(|entry| entry.failed());
        let id = self.id.clone();
        transcriber(cx).update(cx, |transcriber, cx| {
            transcriber.transcribe_dictation(id, SpeechChoice::default(), cx);
        });
    }

    fn ask_how_to_transcribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let dialog = cx.new(|cx| TranscribeOptions::new(id, Source::Dictation, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn prompts(cx: &App) -> Vec<Prompt> {
        let mut prompts = store::dictation_prompts(&preferences(cx).read(cx).settings());
        prompts.retain(|prompt| !prompt.text().is_empty());
        prompts
    }

    fn choose_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let item = |label: SharedString, id: Option<String>, chosen: bool| {
            let page = page.clone();
            MenuItem::choice(label, chosen, move |_, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.cleaning.prompt = id.clone();
                    cx.notify();
                });
            })
        };
        let chosen = &self.cleaning.prompt;
        let mut items = vec![item(tr("Cleanup"), None, chosen.is_none())];
        items.extend(Self::prompts(cx).into_iter().map(|prompt| {
            let is_chosen = chosen.as_ref() == Some(&prompt.id);
            item(prompt.name(), Some(prompt.id), is_chosen)
        }));
        let position = self.prompt_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn clean_again(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        let prompt = Self::prompts(cx)
            .into_iter()
            .find(|prompt| Some(&prompt.id) == self.cleaning.prompt.as_ref())
            .map(|prompt| prompt.text().to_owned());
        let heard = entry.text.raw_text.clone();
        let work = dictation(cx).update(cx, |it, cx| it.clean_again(heard, prompt, cx));
        (self.cleaning.done, self.cleaning.wrong) = (None, None);
        self.cleaning.working = Some(cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                this.cleaning.working = None;
                match done {
                    Ok((text, note)) => {
                        let diff = Diff::new(&entry.text.final_text, &text);
                        this.cleaning.done = Some(Cleaned { text, note, diff });
                    }
                    Err(wrong) => this.cleaning.wrong = Some(wrong),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn keep(&self, text: String, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.write(
            move |db| async move { store::keep_dictation_text(&db, &id, text).await },
            tr("Could not save the changes. Try again."),
            cx,
        );
    }

    fn render_cleaning(
        &self,
        entry: &Dictation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if entry.text.raw_text.trim().is_empty() || !is_installed(cx) {
            return None;
        }
        let colors = theme(window);
        let prompts = Self::prompts(cx);
        let prompt = prompts
            .iter()
            .find(|prompt| Some(&prompt.id) == self.cleaning.prompt.as_ref());
        let choice = (!prompts.is_empty()).then(|| {
            let value = prompt.map_or_else(|| tr("Cleanup"), Prompt::name);
            div().w(px(192.)).child(
                select_button("dictation-process", tr("Process with"), value, window)
                    .child(self.prompt_anchor.track())
                    .on_click(cx.listener(|this, _, window, cx| this.choose_prompt(window, cx))),
            )
        });
        let label = if prompt.is_some() {
            tr("Rewrite again")
        } else {
            tr("Clean up again")
        };
        let go = if self.cleaning.working.is_some() {
            div()
                .id("dictation-cleaning")
                .a11y_status(tr("Working…"), false)
                .text_size(TEXT)
                .text_color(colors.text_muted)
                .child(tr("Working…"))
                .into_any_element()
        } else {
            button("dictation-clean", label, "RotateCcwIcon", window)
                .debug_selector(|| "dictation-clean".into())
                .on_click(cx.listener(|this, _, _, cx| this.clean_again(cx)))
                .into_any_element()
        };
        let line = |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .a11y_status(text.clone(), true)
                .text_size(TEXT_XS)
                .text_color(colors.danger)
                .child(text)
        };
        let done = self.cleaning.done.as_ref().map(|done| {
            let is_kept = done.text == entry.text.final_text;
            let (copied, kept) = (done.text.clone(), done.text.clone());
            let keep = if is_kept {
                div()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(tr("Kept as final text"))
                    .into_any_element()
            } else {
                button(
                    "dictation-keep",
                    tr("Keep as final text"),
                    "CheckIcon",
                    window,
                )
                .debug_selector(|| "dictation-keep".into())
                .on_click(cx.listener(move |this, _, _, cx| this.keep(kept.clone(), cx)))
                .into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(done.note.clone().map(|note| line("cleaning-note", note)))
                .child(render_diff(&done.diff, window))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            button(
                                "dictation-copy-result",
                                tr("Copy result"),
                                "CopyIcon",
                                window,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.copy(copied.clone(), cx);
                                },
                            )),
                        )
                        .child(keep),
                )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .children(choice)
                        .child(go),
                )
                .children(
                    self.cleaning
                        .wrong
                        .clone()
                        .map(|text| line("cleaning-wrong", text)),
                )
                .children(done),
        )
    }

    fn file_in(&self, path: String, inside: bool, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.write(
            move |db| async move {
                if inside {
                    store::add_dictation_folder(&db, &id, &path).await
                } else {
                    store::remove_dictation_folder(&db, &id, &path).await
                }
            },
            tr("Could not save the changes. Try again."),
            cx,
        );
    }

    fn folders(&self, cx: &App) -> Vec<String> {
        let history = self.history.read(cx).value();
        history.folders.get(&self.id).cloned().unwrap_or_default()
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

    /// Chooses one of the two texts to compare.
    fn choose_compared(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        let chosen = self.compared(&entry)[side];
        let page = cx.weak_entity();
        let items = texts(&entry)
            .into_iter()
            .map(|text| {
                let page = page.clone();
                MenuItem::choice(text.label(), text == chosen, move |_, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.compared[side] = text;
                        page.arrange(cx);
                    });
                })
            })
            .collect();
        let position = self.compare_anchors[side].below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn render_header(
        &self,
        entry: &Dictation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let failed = entry.failed();
        let took = |message, time: Option<i64>| {
            time.map(|time| fill(message, "0", &duration(time)).to_string())
        };
        let details: Vec<_> = [
            Some(written_date(&entry.created_at)),
            entry
                .text
                .model
                .as_deref()
                .filter(|model| !model.is_empty())
                .map(|model| model_name(model).to_owned()),
            entry.raw.then(|| tr("Without processing").to_string()),
            took(tr("Transcribed in {0}"), entry.transcribe_ms),
            took(tr("Processed in {0}"), entry.refine_ms),
            (!entry.inserted && !failed).then(|| tr("Not inserted").to_string()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let pinned = entry.pinned;
        let pin = if pinned {
            tr("Unpin dictation")
        } else {
            tr("Pin dictation")
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(page_title(app_name(entry)))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(TEXT_XS)
                            .line_height(px(17.))
                            .text_color(colors.text_muted)
                            .child(details.join(" · ")),
                    ),
            )
            .when(!failed, |view| {
                view.child(
                    button("dictation-copy", tr("Copy"), "CopyIcon", window)
                        .debug_selector(|| "dictation-copy".into())
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(entry) = this.entry.clone() {
                                this.copy(this.shown_text(&entry).to_owned(), cx);
                            }
                        })),
                )
            })
            .child(
                icon_button("dictation-pin", pin, "PinIcon", window)
                    .aria_toggled(crate::ui::a11y::toggled(pinned))
                    .when(pinned, |view| view.bg(colors.layer_2))
                    .on_click(cx.listener(move |this, _, _, cx| this.pin(!pinned, cx))),
            )
            .child(
                icon_button(
                    "dictation-delete",
                    tr("Delete dictation"),
                    "TrashIcon",
                    window,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DictationPageEvent::Delete))),
            )
    }

    fn render_folders(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let folders = self.folders(cx);
        let chips = folders.iter().map(|path| {
            let left = path.clone();
            folder_chip(
                path,
                fill(tr("Remove {path}"), "path", path),
                false,
                window,
                cx.listener(move |this, _, _, cx| this.file_in(left.clone(), false, cx)),
            )
        });
        let chips: Vec<_> = chips.collect();
        div()
            .id("dictation-folders")
            .a11y_group(gpui::Role::Group, tr("Folders of the dictation"))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(chips)
            .child(
                add_chip("dictation-add-folder", tr("Add folder"), window)
                    .relative()
                    .child(self.folder_anchor.track())
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folders(window, cx))),
            )
    }

    /// Why there is no text, with the way to get it.
    fn render_failed(
        &self,
        entry: &Dictation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let why = if entry.cancelled {
            tr("You cancelled this dictation. Transcribe it within 24 hours, before it is deleted.")
        } else {
            tr(
                "This dictation could not be transcribed. Retry it within 24 hours, before it is deleted.",
            )
        };
        div()
            .id("dictation-failed")
            .debug_selector(|| "dictation-failed".into())
            .a11y_status(why.clone(), true)
            .px(px(14.))
            .py(px(10.))
            .flex()
            .items_center()
            .gap_3()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.danger_border)
            .bg(colors.danger_bg)
            .text_size(TEXT)
            .line_height(px(20.))
            .child(icon("AlertCircleIcon", px(16.), colors.danger))
            .child(div().min_w_0().flex_1().child(why))
            .child(
                self.render_again(tr("Retry"), window, cx)
                    .flex_shrink_0()
                    .max_w(px(224.)),
            )
    }

    /// Transcribes the recording again, and says how that goes.
    fn render_again(&self, label: SharedString, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let again = transcriber(cx).read(cx).again(&self.id).cloned();
        let view = div().flex().flex_col().items_start().gap_1();
        match again {
            Some(Again::Working) => view.child(
                div()
                    .id("dictation-working")
                    .debug_selector(|| "dictation-working".into())
                    .a11y_status(tr("Transcribing…"), false)
                    .h_7()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(TEXT)
                    .text_color(colors.text_muted)
                    .child(tr("Transcribing…"))
                    .child(
                        icon_button(
                            "dictation-stop",
                            tr("Stop transcription"),
                            "SquareIcon",
                            window,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let id = this.id.clone();
                            transcriber(cx).update(cx, |transcriber, cx| {
                                transcriber.stop_dictation(&id, cx);
                            });
                        })),
                    ),
            ),
            again => view
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            button("dictation-again", label, "RotateCcwIcon", window)
                                .debug_selector(|| "dictation-again".into())
                                .on_click(cx.listener(|this, _, _, cx| this.transcribe(cx))),
                        )
                        .child(
                            icon_button(
                                "dictation-again-with",
                                tr("Model to transcribe with"),
                                "Settings02Icon",
                                window,
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| this.ask_how_to_transcribe(window, cx),
                            )),
                        ),
                )
                .children(again.and_then(|again| {
                    match again {
                        Again::Failed(why) => Some(
                            div()
                                .id("dictation-again-failed")
                                .debug_selector(|| "dictation-again-failed".into())
                                .a11y_status(why.clone(), true)
                                .text_size(TEXT_XS)
                                .line_height(px(17.))
                                .text_color(colors.danger)
                                .child(why),
                        ),
                        Again::Working => None,
                    }
                })),
        }
    }

    fn render_text(
        &self,
        entry: &Dictation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let choices = has_two_texts(entry).then(|| {
            let choice = |id: &'static str, label, heard: bool| {
                segment(id, label, self.heard == heard, window)
                    .debug_selector(|| id.into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.heard = heard;
                        this.arrange(cx);
                    }))
            };
            div().flex().child(
                segments(tr("Version"), window)
                    .child(choice("dictation-final", tr("Final text"), false))
                    .child(choice("dictation-heard", tr("As it was heard"), true)),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap_6()
            .children(choices)
            .child(self.text.clone())
    }

    fn render_compare(
        &self,
        entry: &Dictation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if texts(entry).len() < 2 {
            return None;
        }
        let colors = theme(window);
        let [before, after] = self.compared(entry);
        let choice = |side: usize, id: &'static str, label, text: Text| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .a11y_button(label)
                .aria_value(text.label())
                .relative()
                .h_7()
                .w(px(176.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::MD)
                .border_1()
                .border_color(colors.border_base)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_compared(side, window, cx);
                }))
                .child(div().min_w_0().flex_1().truncate().child(text.label()))
                .child(icon("ArrowDown01Icon", px(12.), colors.icon_muted))
                .child(self.compare_anchors[side].track())
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .text_size(TEXT_XS)
                        .child(section_title("compare", tr("Compare")))
                        .child(choice(0, "compare-from", tr("Compare from"), before))
                        .child(div().text_color(colors.text_muted).child(tr("with")))
                        .child(choice(1, "compare-with", tr("Compare with"), after)),
                )
                .child(render_diff(&self.diff, window)),
        )
    }

    fn render_versions(
        &self,
        entry: &Dictation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if entry.versions.is_empty() {
            return None;
        }
        let colors = theme(window);
        let versions = entry.versions.iter().enumerate().map(|(index, version)| {
            let restored = version.clone();
            let model = match version.model.as_deref() {
                Some(model) if !model.is_empty() => model_name(model).to_owned().into(),
                _ => tr("Unknown model"),
            };
            div()
                .p_2()
                .flex()
                .items_start()
                .gap_2()
                .rounded(radius::MD)
                .bg(colors.layer_2.opacity(0.6))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x_3()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(model)
                                .child(written_date(&version.created_at)),
                        )
                        .child(
                            div()
                                .text_size(TEXT)
                                .line_height(px(20.))
                                .child(version.final_text.clone()),
                        ),
                )
                .child(
                    text_button(
                        SharedString::from(format!("restore-{index}")),
                        tr("Restore"),
                        window,
                    )
                    .flex_shrink_0()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.restore(restored.clone(), cx);
                    })),
                )
        });
        let versions: Vec<_> = versions.collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title("versions", tr("Earlier versions")).text_size(TEXT_XS))
                .children(versions),
        )
    }
}

fn section_title(id: &'static str, title: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .a11y_heading(title.clone(), 2)
        .font_weight(MEDIUM)
        .child(title)
}

fn has_two_texts(entry: &Dictation) -> bool {
    !entry.text.final_text.is_empty() && entry.text.final_text != entry.text.raw_text
}

pub fn app_name(entry: &Dictation) -> SharedString {
    match &entry.app {
        Some(app) => app.clone().into(),
        None => tr("Unknown app"),
    }
}

pub fn date_of(date: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(date)
        .ok()
        .map(|date| date.with_timezone(&Local))
}

pub(crate) fn written_date(text: &str) -> String {
    match date_of(text) {
        Some(date) => format!(
            "{} {}",
            day(date.date_naive(), false),
            time_text(date.time())
        ),
        None => text.to_owned(),
    }
}

fn duration(ms: i64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.)
    }
}

impl Render for DictationPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let page = Page::new("dictation-page");
        let Some(entry) = self.entry.clone() else {
            return page;
        };
        let failed = entry.failed();
        let audio = entry.audio.is_some().then(|| match &self.audio {
            Some(audio) => audio.clone().into_any_element(),
            None => div()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(tr("The audio of this dictation is no longer available."))
                .into_any_element(),
        });
        let body: AnyElement = if failed {
            self.render_failed(&entry, window, cx).into_any_element()
        } else {
            self.render_text(&entry, window, cx).into_any_element()
        };
        let text = entry.shown_text().to_owned();
        let actions =
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .when(!failed, |view| {
                    view.child(
                        button("dictation-note", tr("Save as note"), "NoteEditIcon", window)
                            .debug_selector(|| "dictation-note".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.save_as_note(text.clone(), cx);
                            })),
                    )
                })
                .children(
                    entry
                        .audio
                        .clone()
                        .filter(|_| self.audio.is_some())
                        .map(|name| {
                            button("dictation-copy-audio", tr("Copy audio"), "CopyIcon", window)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.copy_audio(name.clone(), cx)
                                }))
                        }),
                );
        let compare = if failed {
            None
        } else {
            self.render_compare(&entry, window, cx)
        };
        let cleaning = if failed {
            None
        } else {
            self.render_cleaning(&entry, window, cx)
        };
        let again = (!failed && self.audio.is_some())
            .then(|| self.render_again(tr("Transcribe again"), window, cx));
        let shows_folders = self.history.read(cx).value().shows_folders;
        page.child(self.render_header(&entry, window, cx))
            .when(shows_folders, |view| {
                view.child(self.render_folders(window, cx))
            })
            .child(body)
            .children(audio)
            .child(actions)
            .children(compare)
            .children(cleaning)
            .children(again)
            .children(self.render_versions(&entry, window, cx))
    }
}
