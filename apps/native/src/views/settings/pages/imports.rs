use gpui::{
    AnyElement, Context, Entity, PathPromptOptions, SharedString, Task, div, prelude::*, px,
};

use super::super::{
    SettingsView,
    form::{FieldLook, Form, set, set_all},
};
use super::captures::shortened;
use crate::{
    i18n::tr,
    importer::{importer, is_recording},
    library::Live,
    store::folder_paths,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, text_button},
        theme::theme,
    },
};

const LINK: &str = "import-link";

/// What the imports keep while their page is open.
#[derive(Default)]
pub struct Imports {
    folders: Option<Entity<Live<Vec<String>>>>,
    /// Where the imported notes go.
    folder: String,
    download: Option<Task<()>>,
    trouble: Option<SharedString>,
}

/// The folders that notes can go in, and none.
fn destinations(form: &mut Form) -> Vec<(String, SharedString)> {
    let folders = match &form.view.kept.imports.folders {
        Some(folders) => folders.clone(),
        None => {
            let live = Live::new(
                &["folders", "sessions"],
                |db| Box::pin(async move { folder_paths(&db).await }),
                form.cx,
            );
            form.cx.observe(&live, |_, _, cx| cx.notify()).detach();
            form.view.kept.imports.folders.insert(live).clone()
        }
    };
    let mut options = vec![(String::new(), tr("No folder"))];
    let folders = folders.read(form.cx).value();
    options.extend(
        folders
            .iter()
            .map(|path| (path.clone(), path.clone().into())),
    );
    options
}

pub fn watched(form: &mut Form) -> Vec<AnyElement> {
    let path = form.settings.text("watched_folder_path");
    let on = form.settings.is_on("watched_folder_enabled") && !path.is_empty();
    let known = !path.is_empty();
    let mut rows = vec![form.switch_row(
        "watched-folder",
        tr("Transcribe audio from a folder"),
        Some(tr("Audio files that land in the folder, such as voice memos synced from your phone, become new notes with a transcript and summary. Each file is imported once, after it stops changing.")),
        on,
        true,
        move |on, cx| {
            if on && !known {
                choose(cx);
            } else {
                set("watched_folder_enabled", on, cx);
            }
        },
    )];
    if known {
        let button = text_button("watched-folder-choose", tr("Choose folder"), form.window)
            .on_click(|_, _, cx| choose(cx));
        rows.push(form.named_row(
            "watched-folder-path",
            tr("Folder"),
            Some(shortened(&path, dirs::home_dir().as_deref())),
            button,
        ));
    }
    if !on {
        return rows;
    }
    let types = form.settings.text("watched_folder_extensions");
    let field = form.text(
        "watched-folder-types",
        &types,
        FieldLook::new(tr("File types"), ""),
        |typed, cx| {
            set("watched_folder_extensions", typed, cx);
            Ok(())
        },
    );
    rows.push(form.named_row(
        "watched-folder-types",
        tr("File types"),
        Some(tr("Extensions to import, separated by commas: m4a, mp3, wav, ogg, flac, webm, aac or mp4. Leave empty for all of them.")),
        field,
    ));
    let options = destinations(form);
    let value = form.settings.text("watched_folder_destination");
    let control = form.select(
        "watched-folder-destination",
        tr("Save notes in"),
        &value,
        options,
        |path, cx| set("watched_folder_destination", path, cx),
    );
    rows.push(form.named_row(
        "watched-folder-destination",
        tr("Save notes in"),
        Some(tr("The folder the new notes are filed in.")),
        control,
    ));
    if let Some(trouble) = importer(form.cx).read(form.cx).folder_trouble() {
        let text = format!("{} {trouble}", tr("Could not import from the folder:"));
        rows.push(failed("watched-folder-trouble", text.into(), form));
    }
    rows
}

pub(super) fn failed(id: &'static str, text: SharedString, form: &Form) -> AnyElement {
    div()
        .id(id)
        .a11y_status(text.clone(), true)
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(form.window).danger)
        .child(text)
        .into_any_element()
}

fn choose(cx: &mut gpui::App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("Choose the folder to watch")),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        if let Some(path) = paths.first().and_then(|path| path.to_str()) {
            let values = [
                ("watched_folder_path", path.into()),
                ("watched_folder_enabled", true.into()),
            ];
            cx.update(|cx| set_all(values, cx));
        }
    })
    .detach();
}

fn destination(view: &SettingsView) -> Option<String> {
    let folder = view.kept.imports.folder.clone();
    (!folder.is_empty()).then_some(folder)
}

fn import_files(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let folder = destination(view);
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(tr("Import recordings")),
    });
    cx.spawn(async move |_, cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let paths: Vec<_> = paths
            .into_iter()
            .filter(|path| is_recording(path))
            .collect();
        if !paths.is_empty() {
            cx.update(|cx| {
                importer(cx).update(cx, |importer, cx| importer.import(paths, folder, cx));
            });
        }
    })
    .detach();
}

fn import_link(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let url = view.typed_in(LINK, cx);
    if url.is_empty() || view.kept.imports.download.is_some() {
        return;
    }
    let folder = destination(view);
    let work = importer(cx).update(cx, |importer, cx| importer.import_link(url, folder, cx));
    view.kept.imports.trouble = None;
    view.kept.imports.download = Some(cx.spawn(async move |view, cx| {
        let outcome = work.await;
        let _ = view.update(cx, |view, cx| {
            view.kept.imports.download = None;
            match outcome {
                Ok(()) => view.empty_field(LINK, cx),
                Err(error) => view.kept.imports.trouble = Some(error.into()),
            }
            cx.notify();
        });
    }));
    cx.notify();
}

pub fn import(form: &mut Form) -> Vec<AnyElement> {
    let files = text_button("import-files", tr("Choose files…"), form.window)
        .on_click(form.cx.listener(|view, _, _, cx| import_files(view, cx)));
    let mut rows = vec![form.row(
        "import-recordings",
        Some(tr("Choose as many audio or video files as you like. Each one becomes its own note, transcribed and summarized in turn in the background.")),
        files,
    )];
    let busy = form.view.kept.imports.download.is_some();
    let look = FieldLook::new(tr("Import from a link"), "https://");
    let field = form.entry(LINK, "", look, import_link);
    let button = text_button(
        "import-link-go",
        if busy {
            tr("Downloading…")
        } else {
            tr("Import")
        },
        form.window,
    )
    .when(busy, |view| view.opacity(0.4))
    .on_click(form.cx.listener(|view, _, _, cx| import_link(view, cx)));
    let link = div()
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .child(field.flex_1().min_w_0())
        .child(button.flex_shrink_0());
    rows.push(form.named_row(
        "import-link",
        tr("Import from a link"),
        Some(tr("A link to an audio or video file is downloaded. YouTube, Vimeo and Loom links need yt-dlp installed on this computer.")),
        link,
    ));
    let options = destinations(form);
    let value = form.view.kept.imports.folder.clone();
    let view = form.cx.weak_entity();
    let control = form.select(
        "import-folder",
        tr("File imports in"),
        &value,
        options,
        move |path, cx| {
            let _ = view.update(cx, |view, cx| {
                view.kept.imports.folder = path.to_owned();
                cx.notify();
            });
        },
    );
    rows.push(form.named_row(
        "import-folder",
        tr("File imports in"),
        Some(tr("The folder the imported notes go to.")),
        control,
    ));
    if let Some(trouble) = form.view.kept.imports.trouble.clone() {
        rows.push(failed("import-trouble", trouble, form));
    }
    rows
}
