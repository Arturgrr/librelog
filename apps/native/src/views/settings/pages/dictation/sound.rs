use anlg_dictation_sounds::SoundSet;
use gpui::{AnyElement, App, PathPromptOptions, SharedString, div, prelude::*, px, rgb};
use serde_json::Value;

use super::{LINUX, MAC, Rows, seconds};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, icon_button, text_button},
        controls::Scale,
        theme::{MEDIUM, radius, theme},
    },
    views::settings::{
        computer::ThisComputer,
        form::{FieldLook, Form, chosen, set},
        index,
        level::level,
        pages::{
            known_voices,
            notes::{microphone, microphones},
        },
    },
};

const COLORS: [&str; 7] = [
    "#2563eb", "#7c3aed", "#db2777", "#dc2626", "#ea580c", "#16a34a", "#0d9488",
];

pub fn sound(form: &mut Form) -> Rows {
    let mut mic = vec![microphone(form, "dictation-microphone")];
    mic.extend(input_channel(form));
    mic.extend(level(form));
    if !LINUX {
        mic.push(form.toggle(
            "avoid-bluetooth-microphone",
            "dictation_avoid_bluetooth_microphone",
            Some(tr("When your default microphone is a Bluetooth headset, dictate and narrate annotations with your computer's built-in or wired microphone instead, so what plays in the headset doesn't drop to call quality. A microphone you choose above is always used.")),
        ));
    }
    mic.push(lid_closed(form));
    mic.push(if MAC {
        form.toggle(
            "voice-isolation",
            "dictation_voice_isolation",
            Some(tr("Record dictation through Apple's voice processing, so you can turn on Voice Isolation in Control Center's Mic Mode and cut background noise. macOS may lower other audio while the microphone is open. If it can't start, dictation records as usual.")),
        )
    } else {
        form.toggle(
            "noise-reduction",
            "dictation_noise_reduction",
            Some(tr("Cut steady background noise, such as fans, hum and traffic, from your voice before dictation is transcribed. Meetings record as usual.")),
        )
    });
    mic.extend(known_voices::own_voice(
        form,
        "own-voice-only",
        "dictation_own_voice_only",
        tr("Compares what the microphone hears with your voiceprint and silences stretches where someone else talks. People talking over you stay, and so does anything it isn't sure about. Runs on this device."),
    ));
    mic.push(form.toggle(
        "keep-microphone-ready",
        "dictation_warm_microphone",
        Some(tr("Keeps the microphone open while dictation is on, so each dictation also catches the moment before you press the shortcut. Your system's microphone indicator stays on the whole time. No audio is kept unless you dictate.")),
    ));
    if !form.settings.is_on("dictation_warm_microphone") {
        let mut options = [0., 5., 10., 30.].map(|it| (it, seconds(it))).to_vec();
        options.push((60., tr("1 minute")));
        mic.push(form.number_choice(
            "keep-microphone-open",
            "dictation_keep_microphone_open_seconds",
            Some(tr("Leaves the microphone open for a moment after each dictation, so the next one starts at once. Your system's microphone indicator turns off when the time is up.")),
            options,
        ));
    }
    mic.extend(detector(form));
    let mut cues = sounds(form);
    cues.extend(indicator(form));
    cues.extend(other_sound(form));
    vec![
        form.section(tr("Microphone"), None, mic),
        form.section(tr("Sounds and indicator"), None, cues),
    ]
}

fn object(form: &Form, key: &str) -> serde_json::Map<String, Value> {
    serde_json::from_str(&form.settings.text(key)).unwrap_or_default()
}

fn input_channel(form: &mut Form) -> Option<AnyElement> {
    let (device, count) = form.view.look_around(form.cx)?.opened?;
    if count < 2 {
        return None;
    }
    let stored = object(form, "microphone_input_channels");
    let value = stored
        .get(&device)
        .and_then(Value::as_u64)
        .filter(|input| (1..=u64::from(count)).contains(input))
        .map_or_else(|| "all".to_owned(), |input| input.to_string());
    let mut options = vec![("all".to_owned(), tr("All inputs, mixed"))];
    options.extend((1..=count).map(|input| {
        let input = input.to_string();
        let name = fill(tr("Input {0}"), "0", &input);
        (input, name)
    }));
    let text = fill(
        tr(
            "{0} has {1} inputs. Mixed, the one with your voice counts most. Pick one to record nothing from the others.",
        ),
        "0",
        &device,
    );
    let text = fill(text, "1", &count.to_string());
    let control = form.select(
        "microphone-input-channel",
        index::title("microphone-input-channel"),
        &value,
        options,
        move |input, cx| {
            let mut channels: serde_json::Map<String, Value> =
                serde_json::from_str(&chosen(cx).text("microphone_input_channels"))
                    .unwrap_or_default();
            channels.remove(&device);
            if let Ok(input) = input.parse::<u16>() {
                channels.insert(device.clone(), input.into());
            }
            set(
                "microphone_input_channels",
                Value::Object(channels).to_string(),
                cx,
            );
        },
    );
    Some(form.row("microphone-input-channel", Some(text), control))
}

fn lid_closed(form: &mut Form) -> AnyElement {
    let value = form.settings.text("dictation_clamshell_microphone");
    let mut options = vec![(String::new(), tr("Same as above"))];
    options.extend(microphones(form, &value));
    let control = form.select(
        "clamshell-microphone",
        index::title("clamshell-microphone"),
        &value,
        options,
        |name, cx| set("dictation_clamshell_microphone", name, cx),
    );
    form.row(
        "clamshell-microphone",
        Some(tr("When your laptop's lid is closed, as with an external display, dictate with this microphone instead of the one muffled under the lid.")),
        control,
    )
}

fn detector(form: &mut Form) -> Rows {
    let quiet = [300., 600., 1000., 1500., 2000.].map(|ms: f64| {
        let name = if ms == 600. {
            tr("{option} ms (default)")
        } else {
            tr("{option} ms")
        };
        (ms, fill(name, "option", &ms.to_string()))
    });
    vec![
        form.number_choice(
            "speech-detection-sensitivity",
            "dictation_vad_threshold",
            Some(tr("Advanced. How readily dictation counts sound as speech. More sensitive hears quiet or distant voices, but may take noise for speech; less sensitive ignores more background noise.")),
            vec![
                (0.3, tr("Most sensitive")),
                (0.4, tr("More sensitive")),
                (0.5, tr("Default")),
                (0.6, tr("Less sensitive")),
                (0.7, tr("Least sensitive")),
            ],
        ),
        form.number_choice(
            "speech-detection-silence",
            "dictation_vad_min_silence_ms",
            Some(tr("Advanced. How long a pause must last before the speech detector treats it as the end of what you said. Longer keeps slow speakers together; shorter drops pauses sooner.")),
            quiet.into(),
        ),
    ]
}

/// The sets of sounds, by the name that the settings have for each.
fn sound_sets() -> [(&'static str, SharedString, SharedString); 9] {
    [
        (
            "librelog",
            tr("Librelog"),
            tr("The start and stop sounds Librelog has always played"),
        ),
        (
            "classic",
            tr("Classic keys"),
            tr("Two clicks to start, a swish to stop"),
        ),
        (
            "kalimba",
            tr("Kalimba"),
            tr("A kalimba motif that rises and comes home"),
        ),
        ("click", tr("Click"), tr("Mechanical key clicks")),
        ("soft", tr("Soft tone"), tr("Warm, rounded blips")),
        (
            "wood",
            tr("Wood"),
            tr("Soft marimba and hollow wood blocks"),
        ),
        ("analog", tr("Warm synth"), tr("A mellow analog synth")),
        (
            "riseFall",
            tr("Rise and fall"),
            tr("Two soft tones that rise to start and fall to stop"),
        ),
        (
            "custom",
            tr("Your own sounds"),
            tr("Sound files you choose below, one for each moment"),
        ),
    ]
}

fn hear(set: &str, cx: &App) {
    let volume = chosen(cx).number("dictation_sound_volume").min(100.) / 100.;
    let set: SoundSet = serde_json::from_value(set.into()).unwrap_or(SoundSet::Librelog);
    if let Some(computer) = cx.try_global::<ThisComputer>() {
        computer.0.preview(set, volume as f32);
    }
}

fn sounds(form: &mut Form) -> Rows {
    let mut rows = vec![form.toggle(
        "dictation-sounds",
        "dictation_sounds",
        Some(tr("Play a short sound when dictation starts and stops, and with most sets when it is inserted, fails, or is cancelled. Muted while Librelog records a meeting.")),
    )];
    if !form.settings.is_on("dictation_sounds") {
        return rows;
    }
    let volume = form.settings.number("dictation_sound_volume");
    let control = form.slider(
        "sound-volume",
        tr("Sound volume"),
        volume,
        Scale {
            min: 0.,
            max: 100.,
            step: 5.,
        },
        format!("{volume}%").into(),
        |to, cx| set("dictation_sound_volume", to as i64, cx),
    );
    rows.push(form.named_row(
        "sound-volume",
        tr("Sound volume"),
        Some(tr("Of each sound's own level.")),
        control,
    ));
    let stored = form.settings.text("dictation_sound_set");
    let sets = sound_sets();
    let current = if sets.iter().any(|(set, ..)| *set == stored) {
        stored
    } else {
        "librelog".into()
    };
    let colors = theme(form.window);
    let mut list = div().flex().flex_col().child(
        div()
            .mb_1()
            .text_size(px(14.))
            .font_weight(MEDIUM)
            .child(tr("Sound set")),
    );
    for (name, title, text) in sets {
        let is_chosen = name == current;
        list = list.child(
            div()
                .id(SharedString::from(format!("sound-{name}")))
                .a11y_radio(title.clone(), is_chosen)
                .px_2()
                .py(px(6.))
                .flex()
                .items_center()
                .gap_3()
                .rounded(radius::MD)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
                .on_click(move |_, _, cx| {
                    set("dictation_sound_set", name, cx);
                    hear(name, cx);
                })
                .child(
                    div()
                        .size(px(14.))
                        .flex_shrink_0()
                        .rounded(radius::FULL)
                        .map(|view| {
                            if is_chosen {
                                view.border_4().border_color(colors.bg_contrast)
                            } else {
                                view.border_1().border_color(colors.border_base)
                            }
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(div().text_size(TEXT).child(title.clone()))
                        .child(div().text_color(colors.text_muted).child(text)),
                )
                .child(
                    icon_button(
                        SharedString::from(format!("hear-{name}")),
                        fill(tr("Play {name}"), "name", &title),
                        "PlayIcon",
                        form.window,
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        hear(name, cx);
                    }),
                ),
        );
    }
    rows.push(list.into_any_element());
    if current == "custom" {
        rows.push(own_sounds(form));
    }
    let output = form.settings.text("dictation_sound_output");
    let speakers = form.view.look_around(form.cx).unwrap_or_default().speakers;
    let mut options = vec![(String::new(), tr("System default"))];
    if !output.is_empty() && !speakers.contains(&output) {
        options.push((output.clone(), output.clone().into()));
    }
    options.extend(speakers.into_iter().map(|name| (name.clone(), name.into())));
    let control = form.select(
        "dictation-sound-output",
        index::title("dictation-sound-output"),
        &output,
        options,
        |name, cx| set("dictation_sound_output", name, cx),
    );
    rows.push(form.row(
        "dictation-sound-output",
        Some(tr("The speaker or headphones dictation's sounds play on, like your headphones instead of the room's speakers.")),
        control,
    ));
    rows
}

fn change_sounds(edit: impl FnOnce(&mut serde_json::Map<String, Value>), cx: &mut App) {
    let mut sounds =
        serde_json::from_str(&chosen(cx).text("dictation_custom_sounds")).unwrap_or_default();
    edit(&mut sounds);
    set(
        "dictation_custom_sounds",
        Value::Object(sounds).to_string(),
        cx,
    );
}

fn own_sounds(form: &mut Form) -> AnyElement {
    let sounds = object(form, "dictation_custom_sounds");
    let cues = [
        ("start", tr("Start")),
        ("stop", tr("Stop")),
        ("done", tr("Inserted")),
        ("error", tr("Failed")),
        ("cancel", tr("Cancelled")),
    ];
    let mut list = div().flex().flex_col().gap_2();
    for (cue, label) in cues {
        let file = sounds.get(cue).and_then(Value::as_str);
        let name = file.and_then(|file| std::path::Path::new(file).file_name());
        let choose = text_button(
            SharedString::from(format!("choose-{cue}")),
            tr("Choose…"),
            form.window,
        )
        .on_click(move |_, _, cx| {
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            });
            cx.spawn(async move |cx| {
                if let Ok(Ok(Some(paths))) = picked.await
                    && let Some(path) = paths.first()
                {
                    let path = path.display().to_string();
                    cx.update(|cx| {
                        change_sounds(|sounds| drop(sounds.insert(cue.into(), path.into())), cx);
                    });
                }
            })
            .detach();
        });
        let remove = file.map(|_| {
            text_button(
                SharedString::from(format!("no-{cue}")),
                tr("Remove"),
                form.window,
            )
            .on_click(move |_, _, cx| change_sounds(|sounds| drop(sounds.remove(cue)), cx))
        });
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(TEXT)
                .child(div().w(px(96.)).child(label))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_color(theme(form.window).text_muted)
                        .child(name.map_or_else(
                            || tr("No sound"),
                            |name| name.to_string_lossy().into_owned().into(),
                        )),
                )
                .child(choose)
                .children(remove),
        );
    }
    form.under(list)
}

fn indicator(form: &mut Form) -> Rows {
    let stored = form.settings.text("dictation_hud_position");
    let mut options = vec![
        ("top".to_owned(), tr("Top")),
        ("bottom".to_owned(), tr("Bottom")),
        ("hidden".to_owned(), tr("Hidden")),
    ];
    if MAC {
        options.push(("notch".to_owned(), tr("Notch")));
    }
    let position = if options.iter().any(|(option, _)| *option == stored) {
        stored
    } else {
        "bottom".into()
    };
    let text = match &*position {
        "notch" => tr(
            "On a MacBook with a notch the indicator grows out of the notch; on other displays it sits at the top.",
        ),
        "hidden" => tr("Nothing is shown; the start and stop sounds, if on, are the only cue."),
        _ => tr("Where the indicator shows while you dictate."),
    };
    let control = form.select(
        "dictation-indicator",
        index::title("dictation-indicator"),
        &position,
        options,
        |value, cx| set("dictation_hud_position", value, cx),
    );
    let mut rows = vec![form.row("dictation-indicator", Some(text), control)];
    if position == "hidden" {
        return rows;
    }
    rows.push(form.toggle(
        "indicator-follows-pointer",
        "dictation_hud_follow_pointer",
        Some(tr("Show the indicator just below the mouse pointer, on whichever display it is, instead of at the top or bottom of the screen.")),
    ));
    if position == "bottom" && !form.settings.is_on("dictation_hud_follow_pointer") {
        rows.push(form.slide(
            "indicator-height",
            "dictation_hud_bottom_gap",
            Some(if MAC {
                tr("How far above the Dock the indicator sits.")
            } else {
                tr("How far above the taskbar or the bottom of the screen the indicator sits.")
            }),
            Scale {
                min: 0.,
                max: 400.,
                step: 4.,
            },
            |gap| fill(tr("{bottomGap} pt"), "bottomGap", &gap.to_string()),
        ));
    }
    if !MAC {
        rows.push(form.number_choice(
            "dictation-hud-size",
            "dictation_hud_scale",
            None,
            vec![(80., tr("Small")), (100., tr("Usual")), (125., tr("Large"))],
        ));
    }
    rows.push(form.slide(
        "dictation-hud-opacity",
        "dictation_hud_opacity",
        None,
        Scale {
            min: 30.,
            max: 100.,
            step: 5.,
        },
        |opacity| format!("{opacity}%").into(),
    ));
    if !MAC {
        rows.push(indicator_color(form));
    }
    rows.push(form.toggle(
        "dictation-hud-still",
        "dictation_hud_reduce_motion",
        Some(tr(
            "Shows the indicator without its animations, as when your system reduces motion.",
        )),
    ));
    rows
}

fn indicator_color(form: &mut Form) -> AnyElement {
    let value = form.settings.text("dictation_hud_color").to_lowercase();
    let colors = theme(form.window);
    let hex = |text: &str| {
        let digits = text.strip_prefix('#').filter(|it| it.len() == 6)?;
        u32::from_str_radix(digits, 16).ok()
    };
    let mut swatches = div().flex().gap_1();
    for color in COLORS {
        swatches = swatches.child(
            div()
                .id(color)
                .a11y_radio(color, value == color)
                .p(px(1.))
                .rounded(radius::FULL)
                .border_2()
                .border_color(if value == color {
                    colors.text_base
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| set("dictation_hud_color", color, cx))
                .child(
                    div()
                        .size_4()
                        .rounded(radius::FULL)
                        .bg(rgb(hex(color).unwrap_or_default())),
                ),
        );
    }
    let field = form.text(
        "indicator-color",
        &value,
        FieldLook::new(index::title("dictation-hud-color"), "#161616"),
        move |text, cx| {
            let text = text.trim();
            if text.is_empty() || hex(text).is_some() {
                set("dictation_hud_color", text, cx);
                Ok(())
            } else {
                Err(tr("Use a color such as #2563eb."))
            }
        },
    );
    let back = (!value.is_empty()).then(|| {
        text_button("system-color", tr("System"), form.window)
            .on_click(|_, _, cx| set("dictation_hud_color", "", cx))
    });
    let control = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(swatches)
        .child(div().flex().gap_2().child(field.flex_1()).children(back));
    form.row(
        "dictation-hud-color",
        Some(tr("The color of the line that follows your voice.")),
        control,
    )
}

fn other_sound(form: &mut Form) -> Rows {
    let stored = form.settings.text("dictation_audio_behavior");
    let behavior = match &*stored {
        "mute" | "duck" | "pause" => stored,
        _ => "nothing".into(),
    };
    let text = match &*behavior {
        "mute" => tr("Mutes your computer's sound until dictation ends."),
        "duck" => {
            tr("Smoothly lowers your computer's sound, then brings it back when dictation ends.")
        }
        "pause" if MAC => tr(
            "Pauses Music, Spotify, and VLC if they are playing, and resumes them when dictation ends.",
        ),
        "pause" => tr(
            "Pauses apps and browser tabs that are playing, and resumes them when dictation ends.",
        ),
        _ => tr("Other audio keeps playing while you dictate."),
    };
    let control = form.select(
        "while-dictating",
        index::title("while-dictating"),
        &behavior,
        vec![
            ("nothing".into(), tr("Do nothing")),
            ("mute".into(), tr("Mute")),
            ("duck".into(), tr("Lower audio")),
            ("pause".into(), tr("Pause media")),
        ],
        |value, cx| set("dictation_audio_behavior", value, cx),
    );
    let mut rows = vec![form.row("while-dictating", Some(text), control)];
    if behavior == "duck" {
        let volume = form.settings.number("dictation_audio_duck_volume");
        let options = (0..10)
            .map(|step| (step * 10).to_string())
            .map(|value| (value.clone(), format!("{value}%").into()))
            .collect();
        let control = form.select_shown(
            "duck-volume",
            tr("Lower to"),
            format!("{volume}%").into(),
            &volume.to_string(),
            options,
            |value, cx| {
                if let Ok(volume) = value.parse::<i64>() {
                    set("dictation_audio_duck_volume", volume, cx);
                }
            },
        );
        rows.push(form.named_row(
            "duck-volume",
            tr("Lower to"),
            Some(tr(
                "Of the volume your computer had when dictation started.",
            )),
            control,
        ));
    }
    if behavior == "pause" && MAC {
        rows.push(form.switch(
            "pause-browser",
            tr("Also pause the browser"),
            "dictation_audio_pause_browser",
            Some(tr("Pauses a browser tab that is playing sound, and plays it again only if the pause worked. Needs the System Audio Recording permission.")),
        ));
    }
    if behavior != "nothing" {
        rows.push(form.switch(
            "only-on-speakers",
            tr("Only when using speakers"),
            "dictation_audio_speakers_only",
            Some(tr("Leaves other audio alone while you listen on headphones, wired or Bluetooth, since the microphone can't hear them. An output Librelog can't identify counts as speakers.")),
        ));
    }
    rows
}
