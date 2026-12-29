use gpui::{ClipboardItem, Context, Pixels, Point, SharedString, Window};

use super::{MeetingView, written};
use crate::{
    i18n::tr,
    recorder::recorder,
    store::{self, HIDE_HESITATIONS, SHOW_DOUBTS, Store},
    transcriber::transcriber,
    views::{menu::MenuItem, record},
};

impl MeetingView {
    /// What can be done with the whole transcript.
    pub fn open_menu(&self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let item =
            |icon, label: SharedString, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let view = cx.weak_entity();
                MenuItem::new(icon, label, move |window, cx| {
                    let _ = view.update(cx, |view, cx| run(view, window, cx));
                })
            };
        let said = !self.transcript.turns.is_empty();
        let idle = !recorder(cx).read(cx).holds(&self.note)
            && transcriber(cx).read(cx).progress(&self.note).is_none();
        let mut items = Vec::new();
        if said {
            items.push(item("CopyIcon", tr("Copy"), |view, _, cx| {
                view.copy_all(cx)
            }));
        }
        items.push(item(
            "TextFontIcon",
            if self.transcript.hides_hesitations {
                tr("Show hesitations (literal transcript)")
            } else {
                tr("Hide hesitations like “um”")
            },
            |view, _, cx| {
                view.set(HIDE_HESITATIONS, !view.transcript.hides_hesitations, cx);
            },
        ));
        items.push(item(
            "TextSquareIcon",
            if self.transcript.shows_doubts {
                tr("Hide where the model was unsure")
            } else {
                tr("Show where the model was unsure")
            },
            |view, _, cx| view.set(SHOW_DOUBTS, !view.transcript.shows_doubts, cx),
        ));
        if idle {
            items.push(item("Mic01Icon", tr("Resume listening"), |view, _, cx| {
                record::start(view.note.clone(), &view.overlays, cx);
            }));
        }
        if idle && self.player.is_some() {
            items.push(item("RotateCcwIcon", tr("Re-transcribe"), |view, _, cx| {
                view.transcribe(cx);
            }));
        }
        if let Some(only) = self.transcript.only.clone()
            && idle
            && self.player.is_some()
        {
            let note = self.note.clone();
            items.push(MenuItem::new(
                "UserGroupIcon",
                tr("Separate speakers"),
                move |_, cx| {
                    let (note, only) = (note.clone(), only.clone());
                    transcriber(cx)
                        .update(cx, |transcriber, cx| transcriber.separate(note, only, cx));
                },
            ));
        }
        if idle && self.has_voices() {
            items.push(item(
                "UserGroupIcon",
                tr("Assign speakers…"),
                |view, window, cx| view.assign_speakers(window, cx),
            ));
        }
        if idle && !self.transcript.versions.is_empty() {
            items.push(item(
                "HistoryIcon",
                tr("Transcript versions…"),
                |view, window, cx| view.show_versions(window, cx),
            ));
        }
        if self.player.is_some() {
            let delete = item("TrashIcon", tr("Delete recording"), |view, window, cx| {
                view.ask_delete(window, cx);
            });
            items.push(delete.danger().apart());
        }
        if idle && said {
            let clear = item(
                "TrashIcon",
                tr("Clear transcript…"),
                |view, window, cx| {
                    view.ask_clear(window, cx);
                },
            );
            items.push(clear.danger());
        }
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    pub(super) fn copy_all(&self, cx: &mut Context<Self>) {
        let turns: Vec<_> = self.transcript.turns.iter().map(written).collect();
        cx.write_to_clipboard(ClipboardItem::new_string(turns.join("\n\n")));
        self.overlays.update(cx, |overlays, cx| {
            overlays.say(tr("Transcript copied to clipboard"), None, cx);
        });
    }

    fn set(&self, key: &'static str, on: bool, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::set_setting(&db, key, on.into()).await });
        self.watch(work, cx);
    }
}
