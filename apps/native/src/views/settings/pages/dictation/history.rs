use gpui::{div, prelude::*};

use super::{Rows, apps};
use crate::{
    i18n::{fill, tr},
    views::settings::{
        form::{Form, set},
        index,
    },
};

pub fn history(form: &mut Form) -> Rows {
    let stored = form.settings.text("dictation_history_retention");
    let off = stored == "off";
    let mut rows = vec![
        form.note(tr("Each dictation is saved on this computer with its date, the app it went to, the model that transcribed it, and its text. Your history never leaves this computer.")),
        form.note(tr("A dictation that could not be transcribed is kept with its audio for 24 hours, so you can retry it.")),
        form.choice(
            "dictation-retention",
            "dictation_history_retention",
            Some(if off {
                tr("New dictations are not saved. Dictations already saved stay until you delete them.")
            } else {
                tr("Older dictations and their audio are deleted automatically.")
            }),
            vec![
                ("off", tr("Off")),
                ("day", tr("1 day")),
                ("week", tr("7 days")),
                ("month", tr("30 days")),
                ("forever", tr("Forever")),
            ],
        ),
    ];
    if !off {
        let counts = [0., 100., 500., 1000., 5000.].map(|count: f64| {
            let name = if count == 0. {
                tr("No limit")
            } else {
                fill(tr("{option} dictations"), "option", &count.to_string())
            };
            (count, name)
        });
        rows.push(form.number_choice(
            "dictation-history-max-count",
            "dictation_history_max_count",
            Some(tr("When the history grows past this many dictations, the oldest are deleted. Pinned dictations are always kept.")),
            counts.into(),
        ));
    }
    let keeps_audio = form.settings.is_on("dictation_history_keep_audio");
    let kept = [
        (
            "keep-audio",
            "dictation_history_keep_audio",
            tr(
                "Also save each dictation's recording on this computer, so you can transcribe it again with another model. Audio is deleted with its dictation. Turning this off stops saving audio; audio already saved stays until its dictation is deleted or expires.",
            ),
        ),
        (
            "keep-cancelled-dictations",
            "dictation_history_keep_cancelled",
            tr(
                "Save the recording of a dictation you cancel while it records here for 24 hours, so you can still transcribe it. One you cancel after that, while it is transcribed, is always saved.",
            ),
        ),
    ];
    for (id, key, text) in kept {
        let on = form.settings.is_on(key);
        rows.push(
            form.switch_row(id, index::title(id), Some(text), on, !off, move |on, cx| {
                set(key, on, cx);
            }),
        );
        if id == "keep-audio" && keeps_audio && !off {
            rows.push(form.choice(
                "dictation-audio-retention",
                "dictation_audio_retention",
                Some(tr(
                    "Deletes the recordings sooner than their text. Pinned dictations keep theirs.",
                )),
                vec![
                    ("history", tr("As long as the dictation")),
                    ("day", tr("1 day")),
                    ("week", tr("1 week")),
                    ("month", tr("30 days")),
                ],
            ));
            let sizes = [0., 0.5, 1., 2., 5., 10.].map(|gb: f64| {
                let name = if gb == 0. {
                    tr("No limit")
                } else {
                    fill(tr("{gb} GB"), "gb", &gb.to_string())
                };
                (gb, name)
            });
            rows.push(form.number_choice(
                "dictation-audio-max-size",
                "dictation_audio_max_gb",
                Some(tr(
                    "Past this size, the oldest recordings are deleted first. Their text stays.",
                )),
                sizes.into(),
            ));
        }
    }
    let never = apps(
        form,
        "dictation_history_excluded_apps",
        tr("Never save dictations from"),
        tr("One app per line, like 1Password or Bitwarden"),
        None,
    );
    let about = form.note(tr("Dictations into these apps, such as your password manager, are inserted as usual but never saved to your history, with or without their audio."));
    let view = div().flex().flex_col().gap_2().child(never).child(about);
    rows.push(form.found("history-excluded-apps", view));
    vec![form.section(
        tr("History"),
        Some(tr("Dictation uses your microphone, transcription provider, languages, and dictionary. Your history keeps dictations on this computer for as long as you choose, and their recordings only if you turn on Keep dictation audio; otherwise each recording is deleted after transcription. With history off, only your last dictation is kept, in memory, until dictation is turned off or Librelog closes.")),
        rows,
    )]
}
