use std::rc::Rc;

use anlg_fs_sync_core::audio;
use gpui::{Context, SharedString, Window, prelude::*};

use super::{
    export::{ExportDialog, folder},
    meeting::MeetingView,
    menu::MenuItem,
    note::{NoteView, NoteViewEvent, is_wide},
    note_info::{NoteInfo, NoteInfoEvent},
    transcribe_options::{Source, TranscribeOptions, upload_transcript},
};
use crate::{
    coding_agent::{self, Draft},
    float,
    i18n::tr,
    preferences::preferences,
    recorder::{Phase, recorder},
    store::{self, Store},
    transcriber::transcriber,
};

impl NoteView {
    /// What can be done with the whole note.
    pub(super) fn open_more(&self, cx: &mut Context<Self>) {
        let idle = !recorder(cx).read(cx).holds(self.id())
            && transcriber(cx).read(cx).progress(self.id()).is_none();
        let item =
            |icon, label: SharedString, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let view = cx.weak_entity();
                MenuItem::new(icon, label, move |window, cx| {
                    let _ = view.update(cx, |view, cx| run(view, window, cx));
                })
            };
        let meeting =
            |label, icon, run: fn(&mut MeetingView, &mut Window, &mut Context<MeetingView>)| {
                let view = self.meeting_view().map(|view| view.downgrade());
                MenuItem::new(icon, label, move |window, cx| {
                    if let Some(view) = &view {
                        let _ = view.update(cx, |view, cx| run(view, window, cx));
                    }
                })
            };
        let mut items = Vec::new();
        let (recorded, voices) = self.meeting_view().map_or((false, false), |view| {
            let view = view.read(cx);
            (view.has_recording(), view.has_voices())
        });
        if recorded && idle {
            items.push(item(
                "RotateCcwIcon",
                tr("Re-transcribe…"),
                |view, window, cx| view.ask_how_to_transcribe(Source::Kept, window, cx),
            ));
        }
        let written = self
            .meeting_view()
            .is_some_and(|view| !view.read(cx).transcript().turns.is_empty());
        if !recorded && !written && idle {
            items.push(item(
                "AudioWaveformIcon",
                tr("Upload audio…"),
                |view, window, cx| view.ask_how_to_transcribe(Source::File, window, cx),
            ));
            items.push(item(
                "FileTextIcon",
                tr("Upload transcript"),
                |view, _, cx| {
                    upload_transcript(view.id().to_owned(), view.overlays.clone(), cx);
                },
            ));
        }
        if recorded {
            let label = if cfg!(target_os = "macos") {
                tr("Show Audio in Finder")
            } else if cfg!(windows) {
                tr("Show Audio in Explorer")
            } else {
                tr("Show Audio in Folder")
            };
            items.push(item("Folder01Icon", label, |view, _, cx| {
                view.show_audio(cx)
            }));
            items.push(item(
                "AudioWaveformIcon",
                tr("Export Audio as One Track…"),
                |view, _, cx| view.export_audio(cx),
            ));
        }
        if recorded && idle {
            items.push(meeting(
                tr("Trim or Clip Recording…"),
                "AudioWaveformIcon",
                |view, window, cx| view.ask_trim(window, cx),
            ));
        }
        if voices && idle {
            items.push(meeting(
                tr("Assign speakers…"),
                "UserGroupIcon",
                |view, window, cx| view.assign_speakers(window, cx),
            ));
        }
        let code = item("CodeIcon", tr("Open in Coding Agent…"), |view, _, cx| {
            let title = view.title.read(cx).buffer.text.clone();
            let draft = Draft {
                note: Some((view.id().to_owned(), title.into())),
                ..Draft::default()
            };
            coding_agent::prepare(draft, cx);
        });
        let export = item("FileDownloadIcon", tr("Export"), |view, window, cx| {
            view.ask_export(window, cx);
        });
        items.push(export.apart());
        let info = item("Calendar03Icon", tr("Meeting info"), |view, window, cx| {
            view.open_info(window, cx);
        });
        // An agent is given no sensitive note.
        items.push(code.off(self.sensitive));
        let first = items.remove(0).apart();
        items.splice(0..0, [info, first]);
        let of = recorder(cx).read(cx);
        if of.phase() == Phase::Recording && of.holds(self.id()) {
            let on = preferences(cx).read(cx).settings().is_on(float::SHOWN);
            let label = if on {
                tr("Hide floating bar")
            } else {
                tr("Show floating bar")
            };
            items.push(MenuItem::new("PictureInPictureIcon", label, |_, cx| {
                float::toggle(cx);
            }));
        }
        let wide = is_wide(cx);
        let (image, label) = if wide {
            ("ArrowShrinkIcon", tr("Center note text"))
        } else {
            ("ArrowExpandIcon", tr("Use full width"))
        };
        items.push(MenuItem::new(image, label, move |_, cx| {
            preferences(cx).update(cx, |preferences, cx| {
                preferences.set([("note_full_width", (!wide).into())], cx);
            });
        }));
        let position = self.more_anchor.below();
        cx.emit(NoteViewEvent::More(items, position));
    }

    /// When it was, its type and who was there.
    fn open_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (note, overlays) = (self.id().to_owned(), self.overlays.clone());
        let info = cx.new(|cx| NoteInfo::new(note, overlays, cx));
        cx.subscribe(&info, |_, _, event, cx| match event {
            NoteInfoEvent::OpenContact(contact) => {
                cx.emit(NoteViewEvent::OpenContact(contact.clone()));
            }
        })
        .detach();
        let position = self.more_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, info, window, cx);
        });
    }

    fn ask_how_to_transcribe(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = self.id().to_owned();
        let dialog = cx.new(|cx| TranscribeOptions::new(note, source, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn ask_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let transcript = self
            .meeting_view()
            .map_or_else(Rc::default, |meeting| meeting.read(cx).transcript());
        let (note, summary) = (self.id().to_owned(), self.summary_page());
        // What was just written goes in the file.
        self.save(cx).detach();
        let dialog = cx.new(|cx| ExportDialog::new(note, summary, transcript, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn show_audio(&self, cx: &mut Context<Self>) {
        match store::recording(&cx.global::<Store>().files(), self.id()) {
            Ok(Some(path)) => cx.reveal_path(&path),
            _ => self.overlays.update(cx, |overlays, cx| {
                overlays.say_failed(tr("Recording not found. It may have been deleted."), cx);
            }),
        }
    }

    /// The note keeps the two sides of the call apart, so the mix is a copy.
    fn export_audio(&self, cx: &mut Context<Self>) {
        let name = match self.title_text(cx).trim() {
            "" => tr("Recording").to_string(),
            title => store::file_name(title),
        };
        let chosen = cx.prompt_for_new_path(&folder(cx), Some(&format!("{name}.mp3")));
        let store = cx.global::<Store>().clone();
        let (files, note, overlays) = (store.files(), self.id().to_owned(), self.overlays.clone());
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(target))) = chosen.await else {
                return;
            };
            let work = store.spawn(move |_| async move {
                let path = store::recording(&files, &note)?
                    .ok_or_else(|| anyhow::anyhow!("there is no recording"))?;
                tokio::task::spawn_blocking(move || audio::export_single_track(&path, &target))
                    .await??;
                anyhow::Ok(())
            });
            overlays.update(cx, |overlays, cx| {
                overlays.watch(work, tr("The audio could not be exported"), cx);
            });
        })
        .detach();
    }
}
