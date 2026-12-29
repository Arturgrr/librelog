use std::path::Path;

use gpui::{AnyElement, App, PathPromptOptions, SharedString, div, prelude::*};

use super::super::{
    Content,
    form::{Form, chosen, set},
    index,
    keys::{Group, SHORTCUTS},
};
use super::system_keys;
use crate::{capture, i18n::tr, screen_history::screen_history, ui::components::text_button};

const LINUX: bool = cfg!(target_os = "linux");

pub fn page(form: &mut Form) -> Content {
    let title = tr("Captures");
    match form.view.part {
        Some("replay") if screen_history(form.cx).is_some() => {
            let rows = super::screen_history::replay(form);
            return Content {
                parts: parts(form),
                ..Content::new(title, rows)
            };
        }
        Some("memory") if screen_history(form.cx).is_some() => {
            let rows = super::screen_history::memory(form);
            return Content {
                parts: parts(form),
                ..Content::new(title, rows)
            };
        }
        _ => {}
    }
    if !capture::available() {
        let text = tr(
            "Screenshots and screen recordings are available in the macOS and Linux apps downloaded from the website.",
        );
        return Content {
            parts: parts(form),
            ..Content::new(title, vec![form.note(text)])
        };
    }
    let body = match form.view.part {
        Some("images") => {
            let rows = images(form);
            vec![form.section(tr("Screenshots"), None, rows)]
        }
        Some("recordings") => {
            let rows = recordings(form);
            vec![form.section(tr("Recordings"), None, rows)]
        }
        _ => general(form),
    };
    Content {
        parts: parts(form),
        ..Content::new(title, body)
    }
}

fn parts(form: &Form) -> Vec<(&'static str, SharedString)> {
    let mut parts = vec![("general", tr("General"))];
    if capture::available() {
        parts.extend([("images", tr("Images")), ("recordings", tr("Recordings"))]);
    }
    if screen_history(form.cx).is_some() {
        parts.extend([("replay", tr("Replay")), ("memory", tr("Screen memory"))]);
    }
    parts
}

fn general(form: &mut Form) -> Vec<AnyElement> {
    let replaced = form.settings.is_on("capture_replace_system_shortcuts");
    let about = if replaced {
        tr(
            "Take screenshots, record the screen as a movie or a GIF, and mark them up, with shortcuts that work in any app. Turning this off gives macOS its screenshot shortcuts back: turn it off before uninstalling Librelog.",
        )
    } else {
        tr(
            "Take screenshots, record the screen as a movie or a GIF, and mark them up, with shortcuts that work in any app.",
        )
    };
    let title = index::title("enable-screenshots");
    let mut first = vec![system_keys::captures(
        form,
        "enable-screenshots",
        title,
        about,
    )];
    if LINUX {
        first.push(form.note(tr("Your desktop asks before Librelog takes a screenshot or records the screen, in its own dialog.")));
    }
    let mut body = vec![form.rows(first)];
    if form.settings.is_on("capture_enabled") {
        let shortcuts: Vec<_> = SHORTCUTS
            .iter()
            .filter(|it| it.group == Group::Captures && it.key.starts_with("capture_"))
            .collect();
        body.push(super::shortcuts::group(form, tr("Shortcuts"), shortcuts));
        body.extend(system_keys::switch(form));
        let after = after(form);
        body.push(form.section(tr("After capturing"), None, after));
    }
    body.push(form.note(if LINUX {
        tr("Captures stay on your computer, in the folder you choose or in Librelog's data folder. Nothing leaves it until you paste or share a capture: then it goes wherever you paste it.")
    } else {
        tr("Captures stay on this Mac, in the folder you choose or in Librelog's data folder. Nothing leaves it until you paste or share a capture: then it goes wherever you paste it.")
    }));
    body
}

fn after(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![
        form.switch(
            "capture-copy",
            tr("Copy to the clipboard"),
            "capture_copy_to_clipboard",
            None,
        ),
        form.switch(
            "capture-save",
            tr("Save to a folder"),
            "capture_save_to_folder",
            Some(tr("When this is off, captures are kept in Librelog's data folder. They are listed in Captures either way.")),
        ),
    ];
    if form.settings.is_on("capture_save_to_folder") {
        rows.push(folder(form));
    }
    rows.extend([
        form.switch(
            "capture-card",
            tr("Show a card"),
            "capture_show_card",
            Some(if LINUX {
                tr("A preview in the corner of the screen to copy, save or edit the capture.")
            } else {
                tr("A preview in the corner of the screen to copy, save or edit the capture, or drag it into another app.")
            }),
        ),
        form.switch(
            "capture-editor",
            tr("Open the editor right away"),
            "capture_open_editor",
            Some(tr("For screenshots.")),
        ),
        form.toggle(
            "capture-close-after-copy",
            "capture_close_after_copy",
            Some(tr("Its card goes too. What you changed is kept as a new capture.")),
        ),
    ]);
    rows
}

fn folder(form: &mut Form) -> AnyElement {
    let own = form.settings.text("capture_folder");
    let (title, path) = if own.is_empty() {
        let downloads = dirs::download_dir().unwrap_or_default();
        (tr("Downloads"), downloads.display().to_string())
    } else {
        (tr("Folder"), own.clone())
    };
    let usual = (!own.is_empty()).then(|| {
        text_button("capture-downloads", tr("Use Downloads"), form.window)
            .on_click(|_, _, cx| set("capture_folder", "", cx))
    });
    let choose = text_button("capture-folder", tr("Choose…"), form.window).on_click(|_, _, cx| {
        choose_folder("capture_folder", tr("Choose a folder for captures"), cx)
    });
    let buttons = div().flex().gap_2().children(usual).child(choose);
    form.named_row(
        "capture-folder",
        title,
        Some(shortened(&path, dirs::home_dir().as_deref())),
        buttons,
    )
}

/// `path` with `~` for the person's folder.
pub fn shortened(path: &str, home: Option<&Path>) -> SharedString {
    match home.and_then(|home| Path::new(path).strip_prefix(home).ok()) {
        Some(rest) => Path::new("~").join(rest).display().to_string().into(),
        None => path.to_owned().into(),
    }
}

pub(super) fn choose_folder(key: &'static str, prompt: SharedString, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let Some(path) = paths.first().and_then(|path| path.to_str()) else {
            return;
        };
        cx.update(|cx| {
            if chosen(cx).text(key) != path {
                set(key, path, cx);
            }
        });
    })
    .detach();
}

fn images(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![named_choice(
        form,
        "capture_image_format",
        tr("Format"),
        Some(tr("PNG keeps every pixel; JPEG makes smaller files.")),
        vec![("png", "PNG".into()), ("jpeg", "JPEG".into())],
    )];
    if !LINUX {
        rows.extend([
            form.switch(
                "capture-adjust",
                tr("Adjust the area before capturing"),
                "capture_adjust_area",
                Some(tr("Move it, resize it or type its size, then press Return. When this is off, letting go of the mouse takes the screenshot.")),
            ),
            form.switch(
                "capture-pointer",
                tr("Include the pointer"),
                "capture_show_cursor",
                None,
            ),
        ]);
    }
    rows
}

fn recordings(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![
        number(
            form,
            "capture_record_fps",
            tr("Frame rate"),
            None,
            vec![("30", tr("30 fps")), ("60", tr("60 fps"))],
        ),
        number(
            form,
            "capture_record_scale",
            tr("Scale"),
            Some(tr("Of the screen's pixels the movie keeps.")),
            vec![
                ("1", tr("Full")),
                ("0.75", "75%".into()),
                ("0.5", "50%".into()),
            ],
        ),
        number(
            form,
            "capture_record_max_height",
            tr("Resolution"),
            Some(tr("At most; smaller screens keep their size.")),
            vec![
                ("0", tr("The screen's own")),
                ("2160", "2160p (4K)".into()),
                ("1440", "1440p".into()),
                ("1080", "1080p".into()),
                ("720", "720p".into()),
            ],
        ),
    ];
    if !LINUX {
        rows.push(named_choice(
            form,
            "capture_record_codec",
            tr("Video format"),
            Some(tr("HEVC makes smaller files at the same quality, but some players and sites cannot open it.")),
            vec![("h264", "H.264".into()), ("hevc", "HEVC (H.265)".into())],
        ));
    }
    rows.push(form.switch(
        "capture-record-pointer",
        tr("Show the pointer"),
        "capture_record_cursor",
        None,
    ));
    if LINUX {
        rows.push(form.note(tr("To stop a recording, press its shortcut again or stop sharing from your desktop's screen-sharing indicator. Recordings have no sound yet.")));
    } else {
        rows.extend(sound_and_camera(form));
    }
    rows.extend([
        number(
            form,
            "capture_gif_fps",
            tr("GIF frame rate"),
            Some(tr("Long GIFs use a lower frame rate to stay small.")),
            vec![
                ("10", tr("10 fps")),
                ("15", tr("15 fps")),
                ("20", tr("20 fps")),
            ],
        ),
        number(
            form,
            "capture_gif_max_width",
            tr("GIF width"),
            Some(tr("At most; smaller areas keep their size.")),
            vec![
                ("480", tr("480 pixels")),
                ("720", tr("720 pixels")),
                ("1080", tr("1080 pixels")),
            ],
        ),
    ]);
    rows
}

fn sound_and_camera(form: &mut Form) -> Vec<AnyElement> {
    vec![
        number(
            form,
            "capture_record_countdown",
            tr("Countdown"),
            Some(tr("Before the recording starts.")),
            vec![
                ("0", tr("Off")),
                ("3", tr("3 seconds")),
                ("5", tr("5 seconds")),
                ("10", tr("10 seconds")),
            ],
        ),
        form.switch(
            "capture-microphone",
            tr("Record the microphone"),
            "capture_record_microphone",
            None,
        ),
        form.switch(
            "capture-system-audio",
            tr("Record system audio"),
            "capture_record_system_audio",
            None,
        ),
        form.note(tr("The bar that opens with a recording has these switches too, and keeps them as you leave them. GIFs have no sound.")),
    ]
}

fn named_choice(
    form: &mut Form,
    key: &'static str,
    title: SharedString,
    description: Option<SharedString>,
    options: Vec<(&str, SharedString)>,
) -> AnyElement {
    let value = form.settings.text(key);
    let options = owned(options);
    let control = form.select(key, title.clone(), &value, options, move |value, cx| {
        set(key, value, cx);
    });
    form.named_row(key, title, description, control)
}

fn number(
    form: &mut Form,
    key: &'static str,
    title: SharedString,
    description: Option<SharedString>,
    options: Vec<(&str, SharedString)>,
) -> AnyElement {
    let value = form.settings.number(key).to_string();
    let options = owned(options);
    let control = form.select(key, title.clone(), &value, options, move |value, cx| {
        if let Ok(value) = value.parse() {
            set(key, super::super::form::number(value), cx);
        }
    });
    form.named_row(key, title, description, control)
}

fn owned(options: Vec<(&str, SharedString)>) -> Vec<(String, SharedString)> {
    options
        .into_iter()
        .map(|(value, name)| (value.to_owned(), name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_the_person_is_shown_from_their_home() {
        let home = Some(Path::new("/home/ana"));
        assert_eq!(shortened("/home/ana/Pictures", home), "~/Pictures");
        assert_eq!(shortened("/mnt/shots", home), "/mnt/shots");
    }
}
