use anlg_recording_environment::request_media_control;
use gpui::{AnyElement, AppContext as _, SharedString, div, prelude::*, px};
use serde_json::json;

use super::super::{
    Content, SettingsEvent,
    ai::Picks,
    form::{Form, chosen, set, set_all},
    index,
    keys::{Group, SHORTCUTS},
};
use super::{imports, known_voices, outside};
use crate::{
    calls::RECORDED,
    chapters, float,
    i18n::{fill, tr},
    library::Live,
    models::For,
    providers::Writes,
    recorder::HoldsComputer,
    store::{folders, folders_with_defaults, load_templates},
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, checkbox, folder_line, icon_button, text_button, title_or_untitled,
        },
        theme::{radius, theme},
    },
    views::meeting_audio::source_choices,
};

pub fn page(form: &mut Form) -> Content {
    let parts = vec![
        ("models", tr("Models and summary")),
        ("folders", tr("Folders")),
        ("recording", tr("Recording")),
        ("start-and-stop", tr("Start and stop")),
        ("voices", tr("Voices")),
        ("files", tr("Files")),
    ];
    let body = match form.view.part {
        Some("folders") => folders(form),
        Some("recording") => recording(form),
        Some("start-and-stop") => start_and_stop(form),
        Some("voices") => voices(form),
        Some("files") => files(form),
        _ => summary(form),
    };
    Content {
        parts,
        ..Content::new(tr("AI notes"), body)
            .lead(tr("From the recording to the summary, folders and tasks."))
    }
}

fn summary(form: &mut Form) -> Vec<AnyElement> {
    let rows = vec![
        form.toggle(
            "auto-summary",
            "auto_summary",
            Some(tr("Write the summary as soon as a meeting ends or a recording is transcribed. When off, choose Generate summary in the note's Summary tab.")),
        ),
        template(form),
        form.toggle(
            "live-chapters",
            chapters::SETTING,
            Some(tr("Split the transcript into topics while you record, using your Intelligence model. Sends new transcript to it about every three minutes.")),
        ),
    ];
    let text = vec![form.toggle(
        "note-full-width",
        "note_full_width",
        Some(tr("Let the text fill the window. When off, wide windows center it at a comfortable reading width.")),
    )];
    let models = vec![
        form.model("notes-speech", Picks::Speech(For::Notes)),
        form.model("notes-summary", Picks::Text(Writes::Notes)),
        form.model("notes-fallback", Picks::Text(Writes::Fallback)),
    ];
    vec![
        form.section(tr("Models"), None, models),
        form.section(tr("Summary"), None, rows),
        form.section(tr("Note text"), None, text),
    ]
}

fn template(form: &mut Form) -> AnyElement {
    let templates = match &form.view.kept.templates {
        Some(templates) => templates.clone(),
        None => {
            let live = Live::new(
                &["templates", "app_settings", "synced_preferences"],
                |db| Box::pin(async move { load_templates(&db).await }),
                form.cx,
            );
            form.cx.observe(&live, |_, _, cx| cx.notify()).detach();
            form.view.kept.templates.insert(live).clone()
        }
    };
    let templates = templates.read(form.cx).value();
    let mut options = vec![(String::new(), tr("Automatic"))];
    options.extend(
        templates
            .list
            .iter()
            .map(|template| (template.id.clone(), title_or_untitled(&template.text.title))),
    );
    let value = form.settings.text("selected_template_id");
    let value = if options.iter().any(|(id, _)| *id == value) {
        value
    } else {
        String::new()
    };
    let title = tr("Default template");
    let control = form.select(
        "default-template",
        title.clone(),
        &value,
        options,
        |id, cx| set("selected_template_id", id, cx),
    );
    let row = form.named_row(
        "default-template",
        title,
        Some(tr(
            "A folder can ask for another one, and you can change it in each note.",
        )),
        control,
    );
    let all = text_button("all-templates", tr("See all templates"), form.window).on_click(
        form.cx
            .listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenTemplates)),
    );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(row)
        .child(div().flex().child(all))
        .into_any_element()
}

fn folders(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![form.toggle(
        "suggest-folders",
        "summary_suggest_tags",
        Some(tr("After the summary, your Intelligence model picks folders that fit. You accept or dismiss each one.")),
    )];
    if form.settings.is_on("summary_suggest_tags") {
        rows.push(form.toggle(
            "suggest-new-folders",
            "summary_suggest_new_tags",
            Some(tr("When off, only folders you already have are suggested.")),
        ));
        rows.push(form.toggle(
            "accept-suggested-folders",
            "summary_accept_tags",
            Some(tr(
                "Skips asking you. You can still take the note out of them.",
            )),
        ));
    }
    rows.push(form.toggle(
        "folders-of-captures-and-dictations",
        "tag_captures_and_dictations",
        Some(tr(
            "Put them in folders too, so a folder gathers everything about a subject.",
        )),
    ));
    let given = starting_folders(form);
    vec![form.section(
        tr("Folders of each note"),
        Some(tr("A note can be in several. Write # in it or use the row under its title. A slash makes a subfolder, as in project/checkout.")),
        rows,
    ), given]
}

/// The folders whose notes start in others too.
fn starting_folders(form: &mut Form) -> AnyElement {
    let given = form.view.kept.folders_given.get_or_insert_with(|| {
        let given = Live::new(
            &["folders"],
            |db| Box::pin(async move { folders_with_defaults(&db).await }),
            form.cx,
        );
        form.cx.observe(&given, |_, _, cx| cx.notify()).detach();
        given
    });
    let given = given.read(form.cx).value();
    let colors = theme(form.window);
    let rows = given
        .iter()
        .filter(|folder| !folder.folders.is_empty())
        .enumerate()
        .map(|(at, folder)| {
            let path = folder.path.clone();
            div()
                .id(SharedString::from(format!("starts-{path}")))
                .debug_selector(|| format!("starts-{path}"))
                .a11y_button(path.clone())
                .when(at > 0, |view| {
                    view.border_t_1().border_color(colors.border_muted)
                })
                .px(px(14.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap_3()
                .text_size(TEXT)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
                .on_click(form.cx.listener(move |_, _, _, cx| {
                    cx.emit(SettingsEvent::EditFolder(path.clone()));
                }))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(folders::name(&folder.path).to_owned()),
                )
                .children(folder_line(&folder.folders, colors))
        })
        .collect::<Vec<_>>();
    let rows = (!rows.is_empty()).then(|| {
        div()
            .rounded(radius::LG)
            .overflow_hidden()
            .border_1()
            .border_color(colors.border_base)
            .children(rows)
            .into_any_element()
    });
    form.section(
        tr("Notes that start in other folders"),
        Some(tr(
            "A new note in one of these starts in the folders on the right too. Choose them when you edit a folder.",
        )),
        rows.into_iter().collect(),
    )
}

fn recording(form: &mut Form) -> Vec<AnyElement> {
    let own_voice = known_voices::own_voice(
        form,
        "meeting-own-voice-only",
        "meeting_own_voice_only",
        tr(
            "Leaves people talking near you out of the transcript. The recording keeps them. Leave it off when several people share your microphone.",
        ),
    );
    let mut audio = vec![microphone(form, "microphone"), priority(form), source(form)];
    if cfg!(target_os = "macos") {
        audio.push(system_audio(form));
    }
    audio.extend([
        pause_media(form),
        form.toggle(
            "meeting-exclude-dictation",
            "meeting_exclude_dictation",
            Some(tr("While you dictate into another app, your microphone is left out of the meeting recording. The call audio keeps recording.")),
        ),
        form.toggle(
            "meeting-noise-cleanup",
            "meeting_noise_cleanup",
            Some(tr("Cuts steady noise, such as a fan or an air conditioner, from what the transcription hears. The recording keeps the original sound. Leave it off in a quiet room, where it can take away quiet words.")),
        ),
    ]);
    audio.extend(own_voice);
    let bar = form.toggle(
        "floating-bar",
        float::SHOWN,
        Some(tr("Control listening without reopening Librelog.")),
    );
    vec![
        form.section(tr("Audio"), None, audio),
        form.section(tr("While recording"), None, vec![bar]),
        super::shortcuts::group(
            form,
            tr("Shortcuts"),
            SHORTCUTS
                .iter()
                .filter(|shortcut| shortcut.group == Group::Meetings)
                .collect(),
        ),
    ]
}

fn start_and_stop(form: &mut Form) -> Vec<AnyElement> {
    let after = |unit: SharedString, name: &str, many: u32| fill(unit, name, &many.to_string());
    let start = vec![
        always_record(form),
        form.toggle(
            "forgot-to-record",
            "forgot_to_record_autostart",
            Some(tr("When a call starts while a note that was never recorded is open, start recording it after 5 seconds, with a button to cancel.")),
        ),
    ];
    let mut silence = vec![(0., tr("Never"))];
    silence.extend([10, 20, 30].map(|it| {
        (
            it.into(),
            after(tr("After {minutes} minutes"), "minutes", it),
        )
    }));
    silence.push((60., tr("After 1 hour")));
    let mut length = vec![(0., tr("At 12 hours")), (1., tr("After 1 hour"))];
    length.extend(
        [2, 3, 4, 6, 8].map(|it| (it.into(), after(tr("After {option} hours"), "option", it))),
    );
    let stop = vec![
        form.toggle(
            "stop-when-meeting-ends",
            "auto_stop_meetings",
            Some(tr("Stop listening when your call ends. Recordings you started yourself ask first.")),
        ),
        form.number_choice(
            "meeting-silence-stop",
            "meeting_silence_stop_minutes",
            Some(tr("Stop recording when nothing has been heard on your microphone or your computer's audio for this long. You get a minute to keep recording first.")),
            silence,
        ),
        form.number_choice(
            "meeting-max-duration",
            "meeting_max_duration_hours",
            Some(tr("Stop recording a meeting that has run this long. You get a minute to keep recording first. Every recording stops at 12 hours.")),
            length,
        ),
    ];
    vec![
        form.section(tr("Start"), None, start),
        form.section(tr("Stop"), None, stop),
    ]
}

fn always_record(form: &mut Form) -> AnyElement {
    let key = "auto_record_meeting_apps";
    let row = form.row(
        "always-record-apps",
        Some(tr("Start recording as soon as a call starts in these apps, instead of asking. Calls in a browser need Accessibility to be recognized.")),
        div(),
    );
    let chosen = strings(form, key);
    let boxes = RECORDED.iter().map(|&(app, name)| {
        let on = chosen.iter().any(|it| it == app);
        let mut others = chosen.clone();
        others.retain(|it| it != app);
        div()
            .id(SharedString::from(format!("label-{app}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(TEXT_XS)
            .cursor_pointer()
            .child(checkbox(
                SharedString::from(format!("record-{app}")),
                name.into(),
                on,
                form.window,
            ))
            .child(name)
            .on_click(move |_, _, cx| {
                let mut apps = others.clone();
                if !on {
                    apps.push(app.to_owned());
                }
                set(key, json!(apps).to_string(), cx);
            })
    });
    let boxes = div()
        .flex()
        .flex_wrap()
        .gap_x_4()
        .gap_y_2()
        .children(boxes)
        .into_any_element();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(row)
        .child(boxes)
        .into_any_element()
}

fn voices(form: &mut Form) -> Vec<AnyElement> {
    let rows = vec![
        form.toggle(
        "meeting-live-diarization",
        "meeting_live_diarization",
        Some(tr("While a meeting records with an on-device model, tell apart the people in the call, or around your microphone when there is no call, as they speak. Uses more of your computer, and stops on its own if it can't keep up.")),
        ),
        #[cfg(target_os = "macos")]
        form.toggle(
            "participants-from-contacts",
            crate::views::note_info::FROM_CONTACTS,
            Some(tr("While you add a meeting's participants, also suggest people from the Contacts app, with their email, company and job title. macOS asks for access to your contacts the first time. They are only read on this Mac.")),
        ),
        form.toggle(
            "remember-speakers",
            "remember_speakers",
            Some(tr("Build voiceprints from meeting audio so speakers you name in a transcript are recognized in later meetings. Voiceprints never leave this device, and unnamed ones are deleted after 45 days.")),
        ),
    ];
    let mut sections = vec![form.section(tr("Who said what"), None, rows)];
    sections.extend(known_voices::list(form));
    sections
}

fn source(form: &mut Form) -> AnyElement {
    let value = form.settings.text("meeting_audio_source");
    let found = form.view.look_around(form.cx).unwrap_or_default().sources;
    let options = source_choices(&found, &value)
        .into_iter()
        .map(|(key, name, _)| (key, name))
        .collect();
    let id = "meeting-audio-source";
    let control = form.select(id, index::title(id), &value, options, |source, cx| {
        set("meeting_audio_source", source, cx);
    });
    form.row(
        id,
        Some(tr("What a meeting records from your computer besides your microphone. Pick one app or output to leave music and other sounds out. An app must be playing to be listed. You can also pick it for one meeting, next to Record.")),
        control,
    )
}

fn system_audio(form: &mut Form) -> AnyElement {
    let value = form.settings.text("macos_system_audio");
    let options = vec![
        ("core-audio".to_owned(), tr("Core Audio")),
        ("screen-capture-kit".to_owned(), "ScreenCaptureKit".into()),
    ];
    let id = "macos-system-audio";
    let control = form.select(id, index::title(id), &value, options, |backend, cx| {
        set("macos_system_audio", backend, cx);
    });
    form.row(
        id,
        Some(tr("How Librelog hears your Mac. If meetings come out without the other side's audio, try ScreenCaptureKit. It needs the Screen Recording permission, and one output device is always recorded through Core Audio.")),
        control,
    )
}

fn pause_media(form: &mut Form) -> AnyElement {
    let about = if cfg!(target_os = "macos") {
        tr(
            "Pauses Music, Spotify, and VLC when a meeting starts recording, and resumes them when it stops.",
        )
    } else {
        tr(
            "Pauses apps and browser tabs that are playing when a meeting starts recording, and resumes them when it stops.",
        )
    };
    let (id, key) = ("meeting-pause-media", "meeting_pause_media");
    let on = form.settings.is_on(key);
    form.switch_row(
        id,
        index::title(id),
        Some(about),
        on,
        true,
        move |on, cx| {
            set(key, on, cx);
            // macOS asks once for each player, and a meeting that starts can't wait.
            if on && cx.has_global::<HoldsComputer>() {
                cx.background_spawn(async { request_media_control() })
                    .detach();
            }
        },
    )
}

fn files(form: &mut Form) -> Vec<AnyElement> {
    let (watched, import) = (imports::watched(form), imports::import(form));
    let outside = outside::rows(form);
    let title = index::title("audio-retention");
    // Before the choice of how long, recordings were kept or not.
    let never_chosen = form.settings.chosen("audio_retention").is_none();
    let kept = form.settings.chosen("save_recordings") != Some(false.into());
    let value = if never_chosen && !kept {
        "none".into()
    } else {
        form.settings.text("audio_retention")
    };
    let options = [
        ("none", tr("Don't save")),
        ("oneDay", tr("1 day")),
        ("threeDays", tr("3 days")),
        ("oneWeek", tr("1 week")),
        ("oneMonth", tr("1 month")),
        ("forever", tr("Forever")),
    ];
    let options = options.map(|(value, name)| (value.to_owned(), name));
    let control = form.select(
        "audio-retention",
        title,
        &value,
        options.to_vec(),
        |value, cx| {
            set_all(
                [
                    ("audio_retention", value.into()),
                    ("save_recordings", (value != "none").into()),
                ],
                cx,
            );
        },
    );
    let rows = vec![
        form.row(
            "audio-retention",
            Some(tr("Choose how long recordings stay on this device.")),
            control,
        ),
        form.choice(
            "transcript-retention",
            "transcript_retention",
            Some(tr("Delete a meeting's transcript for good once the meeting is this old. Notes, summaries and recordings stay.")),
            vec![
                ("oneWeek", tr("1 week")),
                ("oneMonth", tr("1 month")),
                ("threeMonths", tr("3 months")),
                ("oneYear", tr("1 year")),
                ("forever", tr("Forever")),
            ],
        ),
    ];
    vec![
        form.rows(watched),
        form.rows(import),
        form.rows(outside),
        form.section(tr("Storage"), None, rows),
    ]
}

/// The microphones that are connected, and the chosen one even when it isn't.
pub fn microphones(form: &mut Form, value: &str) -> Vec<(String, SharedString)> {
    let found = form.view.look_around(form.cx);
    let is_known = found.is_some();
    let connected = found.unwrap_or_default().microphones;
    let mut options = Vec::new();
    if !value.is_empty() && !connected.iter().any(|it| it == value) {
        let name = if is_known {
            format!("{value} {}", tr("(Unavailable — using current default)"))
        } else {
            value.to_owned()
        };
        options.push((value.to_owned(), name.into()));
    }
    options.extend(
        connected
            .into_iter()
            .map(|name| (name.clone(), name.into())),
    );
    options
}

pub fn microphone(form: &mut Form, id: &'static str) -> AnyElement {
    let value = form.settings.text("microphone_device");
    let mut options = vec![(String::new(), tr("Current default"))];
    options.extend(microphones(form, &value));
    let title = tr("Microphone");
    let control = form.select(id, title.clone(), &value, options, |name, cx| {
        set("microphone_device", name, cx);
    });
    form.named_row(
        id,
        title,
        Some(tr("Choose the microphone that captures your voice.")),
        control,
    )
}

fn priority(form: &mut Form) -> AnyElement {
    let order: Vec<String> = strings(form, "microphone_priority");
    let found = form.view.look_around(form.cx);
    let connected = found.clone().unwrap_or_default().microphones;
    let left = connected
        .iter()
        .filter(|name| !order.contains(name))
        .map(|name| (name.clone(), name.clone().into()))
        .collect::<Vec<_>>();
    let change = |edit: &dyn Fn(&mut Vec<String>), cx: &mut gpui::App| {
        let mut order: Vec<String> = chosen(cx)
            .list("microphone_priority")
            .into_iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        edit(&mut order);
        set("microphone_priority", json!(order).to_string(), cx);
    };
    let control = form.select_shown(
        "microphone-priority",
        index::title("microphone-priority"),
        tr("Add microphone"),
        "",
        left,
        move |name, cx| change(&|order| order.push(name.to_owned()), cx),
    );
    let row = form.row(
        "microphone-priority",
        Some(tr("Dictation and meetings record from the first microphone in this list that is connected, ahead of the one chosen above. A meeting moves to the next one if its microphone disconnects; one that comes back is used from the next recording.")),
        control,
    );
    let colors = theme(form.window);
    let last = order.len().saturating_sub(1);
    let mut list = div().flex().flex_col().gap_1();
    for (at, name) in order.iter().enumerate() {
        let button = |label, icon, enabled: bool, edit: fn(&mut Vec<String>, usize)| {
            icon_button(
                SharedString::from(format!("{icon}-{at}")),
                label,
                icon,
                form.window,
            )
            .when(!enabled, |view| view.opacity(0.4).cursor_default())
            .when(enabled, |view| {
                view.on_click(move |_, _, cx| change(&|order| edit(order, at), cx))
            })
        };
        list = list.child(
            div()
                .h_8()
                .flex()
                .items_center()
                .gap_2()
                .text_size(TEXT)
                .child(
                    div()
                        .w(px(16.))
                        .text_size(TEXT_XS)
                        .text_color(colors.text_faint)
                        .child((at + 1).to_string()),
                )
                .child(div().min_w_0().flex_1().truncate().child(name.clone()))
                .when(found.is_some() && !connected.contains(name), |view| {
                    view.child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(tr("Not connected")),
                    )
                })
                .child(button(
                    fill(tr("Move {device} up"), "device", name),
                    "ArrowUp02Icon",
                    at > 0,
                    |order, at| order.swap(at, at - 1),
                ))
                .child(button(
                    fill(tr("Move {device} down"), "device", name),
                    "ArrowDown02Icon",
                    at < last,
                    |order, at| order.swap(at, at + 1),
                ))
                .child(button(
                    fill(tr("Remove {device}"), "device", name),
                    "XIcon",
                    true,
                    |order, at| {
                        order.remove(at);
                    },
                )),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(row)
        .when(!order.is_empty(), |view| view.child(list))
        .into_any_element()
}

pub fn strings(form: &Form, key: &str) -> Vec<String> {
    form.settings
        .list(key)
        .into_iter()
        .filter_map(|value| Some(value.as_str()?.to_owned()))
        .collect()
}
