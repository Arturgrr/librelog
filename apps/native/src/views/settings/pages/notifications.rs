use gpui::{AnyElement, SharedString, div, prelude::*, px};
use serde_json::json;

use super::{
    super::{
        Content,
        form::{Form, chosen, set, set_all},
        index,
    },
    notes::strings,
};
use crate::{
    calls::left_out_apps,
    chime,
    i18n::{fill, tr},
    ui::components::text_button,
};

pub fn page(form: &mut Form) -> Content {
    let off = form.settings.is_on("notification_disabled");
    let mut rows = vec![
        form.toggle(
            "disable-notifications",
            "notification_disabled",
            Some(tr(
                "Hide all notification panels, Dock alerts, and completion sounds.",
            )),
        ),
        told(
            form,
            "summary-notification",
            index::title("summary-notification"),
            "notification_summary_complete",
            tr("Show when a summary is ready."),
        ),
        told(
            form,
            "recording-prompts",
            tr("Recording status prompts"),
            "notification_recording",
            tr(
                "Ask before stopping when a meeting may have ended. When alerts are off, Librelog keeps listening.",
            ),
        ),
        sound(form),
    ];
    if !cfg!(target_os = "macos") || form.settings.is_on("show_app_in_dock") {
        rows.push(told(
            form,
            "bounce",
            tr("Bounce app icon"),
            "notification_bounce",
            tr("Get your attention when a summary is ready in the background."),
        ));
    }
    if !cfg!(target_os = "macos") {
        rows.push(told(
            form,
            "camera-detection",
            index::title("camera-detection"),
            "camera_meeting_detect",
            tr("Offer to record when an app turns your camera on, as in a video call. Works on Windows and Linux."),
        ));
    }
    let detection = told(
        form,
        "microphone-detection",
        index::title("microphone-detection"),
        "notification_detect",
        tr("Detect meetings from microphone activity."),
    );
    let detects = !off && form.settings.is_on("notification_detect");
    let details = detects.then(|| {
        let delay = delay(form);
        let left_out = left_out(form);
        let details = form.rows(vec![delay, left_out]);
        form.under(details)
    });
    rows.push(with(detection, details));
    if cfg!(target_os = "macos") {
        let on = form.settings.is_on("respect_dnd");
        let title = index::title("do-not-disturb");
        let text = tr("Pause alerts while Do Not Disturb is on.");
        rows.push(form.switch_row(
            "do-not-disturb",
            title,
            Some(text),
            on,
            detects,
            |on, cx| set("respect_dnd", on, cx),
        ));
    }
    let rows = form.rows(rows);
    Content::new(tr("Notifications"), vec![rows])
}

/// A row that does nothing while everything is off.
fn told(
    form: &mut Form,
    id: &'static str,
    title: SharedString,
    key: &'static str,
    text: SharedString,
) -> AnyElement {
    let on = form.settings.is_on(key);
    let enabled = !form.settings.is_on("notification_disabled");
    form.switch_row(id, title, Some(text), on, enabled, move |on, cx| {
        set(key, on, cx)
    })
}

fn with(row: AnyElement, details: Option<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(row)
        .children(details)
        .into_any_element()
}

fn sound(form: &mut Form) -> AnyElement {
    let key = "notification_completion_sound";
    let row = told(
        form,
        "completion-sound",
        index::title("completion-sound"),
        key,
        tr("Play a sound when transcription, summaries, or cloud sync finish."),
    );
    let details = form.settings.is_on(key).then(|| {
        let title = tr("Sound");
        let options = vec![
            ("ready".to_owned(), tr("Ready")),
            ("success".to_owned(), tr("Success")),
            ("chime".to_owned(), tr("Chime")),
            ("sparkle".to_owned(), tr("Sparkle")),
            ("bloom".to_owned(), tr("Bloom")),
        ];
        let value = chime::known(&form.settings.text("notification_completion_sound_name"));
        let list = form.select("sound", title.clone(), value, options, |name, cx| {
            set("notification_completion_sound_name", name, cx);
            chime::play(name, cx);
        });
        let hear = text_button("hear-sound", tr("Preview"), form.window)
            .on_click(move |_, _, cx| chime::play(value, cx));
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().min_w_0().flex_1().child(list))
            .child(hear);
        let row = form.named_row(
            "sound",
            title,
            Some(tr("Choose from five completion sounds.")),
            control,
        );
        form.under(row)
    });
    with(row, details)
}

fn delay(form: &mut Form) -> AnyElement {
    let title = tr("Detection delay");
    let value = form.settings.number("mic_active_threshold").to_string();
    let options = [5, 10, 15, 30, 60, 120]
        .map(|seconds| {
            let name = if seconds < 60 {
                fill(tr("{seconds} sec"), "seconds", &seconds.to_string())
            } else {
                fill(tr("{minutes} min"), "minutes", &(seconds / 60).to_string())
            };
            (seconds.to_string(), name)
        })
        .to_vec();
    let control = form.select("delay", title.clone(), &value, options, |value, cx| {
        if let Ok(value) = value.parse::<i64>() {
            set("mic_active_threshold", value, cx);
        }
    });
    form.named_row(
        "delay",
        title,
        Some(tr("Wait before treating microphone activity as a meeting.")),
        control,
    )
}

fn left_out(form: &mut Form) -> AnyElement {
    let installed = form.view.installed_apps(form.cx);
    let defaults = left_out_apps();
    let lists = Lists {
        ignored: strings(form, "ignored_platforms"),
        included: strings(form, "included_platforms"),
    };
    let mut out = lists.ignored.clone();
    out.extend(
        defaults
            .iter()
            .filter(|id| installed.iter().any(|app| app.id == **id))
            .filter(|id| !lists.ignored.contains(id) && lists.leaves_out(id, &defaults))
            .cloned(),
    );
    let out: Vec<_> = out
        .into_iter()
        .map(|id| {
            let app = installed.iter().find(|app| app.id == id);
            let name = app.map_or(&id, |app| &app.name);
            let name = if defaults.contains(&id) {
                format!("{name} {}", tr("(default)")).into()
            } else {
                name.clone().into()
            };
            (id, name)
        })
        .collect();
    let chips = form.chips("left-out", &out, turn);
    let others = installed
        .iter()
        .filter(|app| !lists.leaves_out(&app.id, &defaults))
        .map(|app| (app.id.clone(), app.name.clone().into()))
        .collect::<Vec<_>>();
    let search = tr("Search installed apps...");
    let list = (!others.is_empty())
        .then(|| form.select_shown("leave-out", search.clone(), search, "", others, turn));
    let row = form.named_row(
        "leave-out",
        tr("Exclude apps from detection"),
        Some(tr(
            "Prevent selected apps from triggering meeting detection.",
        )),
        div().children(list.map(|list| div().w(px(192.)).child(list))),
    );
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(row)
        .children(chips)
        .into_any_element()
}

/// Leaves an app out of the detection, or lets it count again.
fn turn(app: &str, cx: &mut gpui::App) {
    let settings = chosen(cx);
    let list = |key: &str| {
        let list = settings.list(key).into_iter();
        list.filter_map(|it| Some(it.as_str()?.to_owned()))
            .collect()
    };
    let mut lists = Lists {
        ignored: list("ignored_platforms"),
        included: list("included_platforms"),
    };
    lists.turn(app, &left_out_apps());
    set_all(
        [
            ("ignored_platforms", json!(lists.ignored).to_string().into()),
            (
                "included_platforms",
                json!(lists.included).to_string().into(),
            ),
        ],
        cx,
    );
}

/// The apps the person left out, and those left out by default that they let
/// count.
struct Lists {
    ignored: Vec<String>,
    included: Vec<String>,
}

impl Lists {
    fn leaves_out(&self, id: &str, defaults: &[String]) -> bool {
        let has = |list: &[String]| list.iter().any(|it| it == id);
        has(&self.ignored) || has(defaults) && !has(&self.included)
    }

    fn turn(&mut self, id: &str, defaults: &[String]) {
        let is_out = self.leaves_out(id, defaults);
        let is_default = defaults.iter().any(|it| it == id);
        self.ignored.retain(|it| it != id);
        self.included.retain(|it| it != id);
        match (is_out, is_default) {
            (true, true) => self.included.push(id.to_owned()),
            (false, false) => self.ignored.push(id.to_owned()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_left_out_and_let_in() {
        let defaults = ["obs".to_owned()];
        let mut lists = Lists {
            ignored: Vec::new(),
            included: Vec::new(),
        };
        lists.turn("zoom", &defaults);
        lists.turn("obs", &defaults);
        assert!(lists.leaves_out("zoom", &defaults));
        assert!(!lists.leaves_out("obs", &defaults));
        assert_eq!(
            (&*lists.ignored, &*lists.included),
            (&["zoom".to_owned()][..], &defaults[..])
        );
        lists.turn("zoom", &defaults);
        lists.turn("obs", &defaults);
        assert!(!lists.leaves_out("zoom", &defaults));
        assert!(lists.leaves_out("obs", &defaults));
        assert!(lists.ignored.is_empty() && lists.included.is_empty());
    }
}
