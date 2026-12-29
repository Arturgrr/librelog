use gpui::{AnyElement, div, prelude::*, px, rgb};

use super::super::{
    Content,
    ai::Picks,
    form::{Form, set},
    keys::{Group, SHORTCUTS},
};
use crate::{
    annotate,
    i18n::tr,
    models::For,
    store::Store,
    ui::{
        a11y::Accessible,
        components::text_button,
        theme::{radius, theme},
    },
};

pub fn page(form: &mut Form) -> Content {
    let title = tr("Show");
    if !annotate::available() {
        let text = tr("Show is available in the apps downloaded from the website.");
        return Content::new(title, vec![form.note(text)]);
    }
    let linux = cfg!(target_os = "linux");
    let mut first = vec![form.toggle(
        "enable-annotate",
        "annotate_enabled",
        Some(tr(
            "Keep Librelog running to use the Show shortcuts in other apps.",
        )),
    )];
    if linux {
        first.push(form.note(tr("Your desktop asks which screen to share when you start an annotation, and remembers it where it can. The capsule and your marks are part of the recording.")));
    }
    first.push(form.model("annotate-speech", Picks::Speech(For::Annotate)));
    let shortcuts: Vec<_> = SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.group == Group::Annotate)
        .collect();
    let recording = vec![target(form), ink(form), clicks(form), pointing(form)];
    let keeping = keeping(form);
    let body = vec![
        form.rows(first),
        super::shortcuts::group(form, tr("Shortcuts"), shortcuts),
        form.section(tr("Recording"), None, recording),
        form.section(tr("Keeping"), None, keeping),
    ];
    Content::new(title, body).lead(tr("Experimental. Record your screen while you draw on it, click, point and talk, then paste the result into a coding agent such as Claude Code: numbered key frames with your marks and clicks, and what you said at each one."))
}

fn target(form: &mut Form) -> AnyElement {
    let value = form.settings.text("annotate_target");
    let value = if ["area", "window"].contains(&&*value) {
        value
    } else {
        "screen".into()
    };
    let description = if value == "screen" {
        tr("The screen under the pointer.")
    } else if cfg!(target_os = "linux") && value == "window" {
        tr(
            "Your desktop asks which window to record each time. A window records without your marks.",
        )
    } else {
        tr(
            "Choose it on screen when you start: drag for an area, click a window, press Space to switch, Return for the whole screen. Only that part is recorded, and you draw only there.",
        )
    };
    let control = form.select(
        "annotate-target",
        tr("Record"),
        &value,
        vec![
            ("screen".into(), tr("Whole screen")),
            ("area".into(), tr("An area")),
            ("window".into(), tr("A window")),
        ],
        |value, cx| set("annotate_target", value, cx),
    );
    form.named_row("annotate-target", tr("Record"), Some(description), control)
}

fn ink(form: &mut Form) -> AnyElement {
    let inks = [
        ("#ff3b30", 0xff3b30, tr("Red")),
        ("#ff9500", 0xff9500, tr("Orange")),
        ("#ffd60a", 0xffd60a, tr("Yellow")),
        ("#34c759", 0x34c759, tr("Green")),
        ("#bf5af2", 0xbf5af2, tr("Purple")),
        ("#ffffff", 0xffffff, tr("White")),
    ];
    let colors = theme(form.window);
    let value = form.settings.text("annotate_ink_color").to_lowercase();
    let is_known = inks.iter().any(|(ink, ..)| *ink == value);
    let mut row = div().flex().gap(px(6.));
    for (index, (ink, color, name)) in inks.into_iter().enumerate() {
        let is_chosen = value == ink || (index == 0 && !is_known);
        row = row.child(
            div()
                .id(ink)
                .debug_selector(|| format!("ink-{ink}"))
                .a11y_radio(name, is_chosen)
                .p(px(2.))
                .rounded(radius::FULL)
                .border_2()
                .border_color(if is_chosen {
                    colors.text_base
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| set("annotate_ink_color", ink, cx))
                .child(
                    div()
                        .size_5()
                        .rounded(radius::FULL)
                        .border_1()
                        .border_color(colors.border_base)
                        .bg(rgb(color)),
                ),
        );
    }
    form.row(
        "annotate-ink-color",
        Some(tr(
            "What you draw with. Clicks and pointing are always blue.",
        )),
        row,
    )
}

fn clicks(form: &mut Form) -> AnyElement {
    let text = if cfg!(target_os = "linux") {
        tr(
            "Each click gets a numbered blue ring and its own key frame. On Wayland your desktop doesn't tell Librelog where you click, so they aren't marked there.",
        )
    } else {
        tr(
            "Each click gets a numbered blue ring, its own key frame and the name of the button or link you clicked. Names need the Accessibility permission; what you type is never read.",
        )
    };
    form.toggle("annotate-clicks", "annotate_clicks", Some(text))
}

fn pointing(form: &mut Form) -> AnyElement {
    let text = if cfg!(target_os = "linux") {
        tr(
            "While recording, hold Control by itself to point at something without drawing on it. Shortcuts with Control keep working. Not available on Wayland.",
        )
    } else {
        tr(
            "While recording, hold Control by itself to point at something without drawing on it: a halo follows the pointer, and clicks still reach the app. Shortcuts with Control keep working.",
        )
    };
    form.toggle("annotate-pointing", "annotate_pointing", Some(text))
}

fn keeping(form: &mut Form) -> Vec<AnyElement> {
    let value = form.settings.text("annotate_retention");
    let description = match &*value {
        "forever" => tr("Nothing is deleted automatically."),
        "month" => {
            tr("Video and audio are deleted after 30 days, the rest of each annotation after 90.")
        }
        _ => tr("Video and audio are deleted after 7 days, the rest of each annotation after 30."),
    };
    let title = tr("Keep annotations for");
    let control = form.select(
        "annotate-retention",
        title.clone(),
        &value,
        vec![
            ("week".into(), tr("Week")),
            ("month".into(), tr("Month")),
            ("forever".into(), tr("Forever")),
        ],
        |value, cx| set("annotate_retention", value, cx),
    );
    let folder = text_button(
        "annotations-folder",
        tr("Show annotations folder"),
        form.window,
    )
    .on_click(|_, _, cx| {
        let folder = annotate::folder(cx.global::<Store>());
        if let Err(error) = std::fs::create_dir_all(&folder) {
            tracing::warn!(%error, "could not make the folder of the annotations");
        }
        cx.open_with_system(&folder);
    });
    let what = if cfg!(target_os = "linux") {
        tr(
            "A recording holds everything shown on the screen you share, what your microphone hears, your marks and where you click and point. Each one is a folder on this computer, in Librelog's data folder under annotations, with the video, the audio, the key frames, a contact sheet and a summary. Your narration is transcribed by your transcription provider. Nothing else leaves this computer until you paste it somewhere: then it goes to that app and its provider.",
        )
    } else {
        tr(
            "A recording holds everything shown on the display under the pointer, what your microphone hears, your marks, where you click and point with the names of those buttons and links, and the name and title of the app in front. Each one is a folder on this computer, in Librelog's data folder under annotations, with the video, the audio, the key frames, a contact sheet and a summary. Your narration is transcribed by your transcription provider. Nothing else leaves this computer until you paste it somewhere: then it goes to that app and its provider.",
        )
    };
    vec![
        form.named_row("annotate-retention", title, Some(description), control),
        div().flex().child(folder).into_any_element(),
        form.note(what),
    ]
}
