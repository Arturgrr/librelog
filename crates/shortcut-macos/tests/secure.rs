use shortcut_macos::{
    HotKey, Modifier, Modifiers, Options, Output, TapEvent, Trigger, TriggerSet,
    secure::{MODIFIER_KEYS, ModifierWatch},
};

fn down(codes: &[u16]) -> [bool; MODIFIER_KEYS.len()] {
    MODIFIER_KEYS.map(|(code, _)| codes.contains(&code))
}

/// A held right Command starts and stops dictation from the keyboard's state
/// alone, once per change, and not when it is another app's shortcut.
#[test]
fn right_command_works_while_secure_input_mutes_the_tap() {
    let mut set = TriggerSet::new(&[Trigger::HotKey {
        hotkey: HotKey::modifier_only(Modifiers::from([Modifier::RightCommand])),
        options: Options {
            double_tap_lock_enabled: false,
            ..Default::default()
        },
    }]);
    let mut watch = ModifierWatch::default();
    let mut read = |codes: &[u16], presses| -> Vec<Output> {
        watch
            .read(down(codes), presses)
            .into_iter()
            .flat_map(|event| set.process(TapEvent::Key(event), false).0)
            .map(|(_, output)| output)
            .collect()
    };
    assert_eq!(read(&[], 7), []);
    assert_eq!(read(&[0x36], 7), []);
    assert_eq!(read(&[0x36], 7), [Output::StartRecording]);
    assert_eq!(read(&[0x36], 7), []);
    assert_eq!(read(&[], 7), []);
    assert_eq!(read(&[], 7), [Output::StopRecording]);

    read(&[0x36], 7);
    assert_eq!(read(&[0x36], 7), [Output::StartRecording]);
    assert_eq!(read(&[0x36], 8), [Output::Discard]);
}

#[test]
fn a_change_the_tap_heard_is_not_reported_again() {
    let mut watch = ModifierWatch::default();
    assert!(watch.read(down(&[0x3F]), 0).is_empty());
    assert!(watch.heard(0x3F, true));
    assert!(watch.read(down(&[0x3F]), 0).is_empty());
    assert_eq!(watch.read(down(&[]), 0), []);
    assert_eq!(watch.read(down(&[]), 0).len(), 1);
    assert!(!watch.heard(0x3F, false));
}
