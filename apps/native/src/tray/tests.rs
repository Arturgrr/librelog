use super::*;

fn labels(menu: &[Item]) -> Vec<&str> {
    menu.iter()
        .filter_map(|item| match item {
            Item::Action { label, .. } | Item::Check { label, .. } | Item::Menu { label, .. } => {
                Some(&**label)
            }
            Item::Separator => None,
        })
        .collect()
}

#[test]
fn the_menu_follows_what_the_app_does() {
    let quiet = menu(&Facts::default());
    let labels_of_quiet = labels(&quiet);
    assert!(labels_of_quiet.starts_with(&["Open Librelog", "Start a new meeting"]));
    assert!(!labels_of_quiet.contains(&"Capture Area"));
    assert!(labels_of_quiet.contains(&"Pause Shortcuts"));
    assert!(!labels_of_quiet.contains(&"Check for Updates"));

    let busy = menu(&Facts {
        recording: Some(Recording::default()),
        captures: Some(Vec::new()),
        dictations: Some(vec![("1".into(), "Hello".into())]),
        locked: true,
        presets: Some((
            vec!["English · Base".into(), "Português · Small".into()],
            Some(1),
        )),
        pastes_last: true,
        wake_word: true,
        shortcuts_paused: true,
        private: true,
        update: Update::Restart,
        replay: true,
        memory: Some(Memory {
            is_on: false,
            paused: true,
        }),
    });
    for label in [
        "Pause Meeting",
        "Capture Area",
        "Paste last dictation",
        "Dictation preset",
        "Listening for Wake Word",
        "Save the Last 15 Seconds",
        "Resume Screen Memory",
        "Resume Shortcuts",
        "Restart to Apply Update",
    ] {
        assert!(labels(&busy).contains(&label), "{label}");
    }
    assert!(busy.contains(&Item::action("start", "Start a new meeting").enabled(false)));
    let inside: Vec<_> = busy
        .iter()
        .filter_map(|item| match item {
            Item::Menu { items, .. } => Some(items[0].clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        inside,
        [
            Item::action("dictation:1", "Hello"),
            Item::action("nothing", "Unlock Librelog to see your captures").enabled(false),
            Item::Check {
                id: "preset:0".into(),
                label: "English · Base".into(),
                on: false,
            },
        ]
    );
}

#[test]
fn the_icon_tells_the_time_of_a_recording() {
    assert_eq!(
        look(&Facts::default(), Duration::ZERO, 0).tooltip,
        "Librelog"
    );
    let memory = Facts {
        replay: true,
        memory: Some(Memory {
            is_on: true,
            paused: false,
        }),
        ..Facts::default()
    };
    assert_eq!(
        look(&memory, Duration::ZERO, 0).tooltip,
        "Librelog · Screen memory is on"
    );
    let facts = Facts {
        recording: Some(Recording {
            title: Some("Weekly".into()),
            ..Recording::default()
        }),
        ..Facts::default()
    };
    let look = look(&facts, Duration::from_secs(65), 2);
    assert_eq!(look.symbol, Symbol::Recording(2));
    assert_eq!(look.title.as_deref(), Some("1:05 · Weekly"));
    assert_eq!(look.tooltip, "Recording 1:05 · Weekly");
}

#[test]
fn a_dictation_is_shown_in_one_short_line() {
    assert_eq!(preview("one\n two"), "one two");
    let long = preview(&"word ".repeat(20));
    assert!(
        long.chars().count() <= PREVIEW && long.ends_with('…'),
        "{long}"
    );
}
