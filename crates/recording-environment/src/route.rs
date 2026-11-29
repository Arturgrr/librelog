//! Whether the default output plays through speakers or headphones, for
//! "Only when using speakers": through headphones other audio cannot reach
//! the microphone, so it is left alone. Anything that can't be classified
//! counts as speakers, so the setting then applies as before. Adapted from
//! Hex's output route.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OutputRoute {
    /// Built-in or external speakers, a display, AirPlay, or anything that
    /// can't be told apart from them.
    Speakers,
    /// Wired, USB or Bluetooth headphones or a headset.
    Headphones,
    /// The default output could not be read at all.
    Unknown,
}

/// CoreAudio's transport types (`kAudioDeviceTransportType*`) and a built-in
/// output's headphone-jack data source (`kAudioDevicePropertyDataSource`),
/// spelled out so the classification is testable off macOS.
#[cfg(any(target_os = "macos", test))]
mod core_audio {
    pub(crate) const BUILT_IN: u32 = u32::from_be_bytes(*b"bltn");
    pub(crate) const BLUETOOTH: u32 = u32::from_be_bytes(*b"blue");
    pub(crate) const BLUETOOTH_LE: u32 = u32::from_be_bytes(*b"blea");
    pub(crate) const HEADPHONES_JACK: u32 = u32::from_be_bytes(*b"hdpn");
}

/// A CoreAudio output from its transport type, selected data source and UID:
/// Bluetooth is headphones; a built-in device is headphones while its jack
/// is selected, or when it is Apple silicon's separate headphone device.
/// Everything else is speakers, USB and Thunderbolt included, since a USB
/// headset can't be told from a USB interface driving monitors.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn classify_core_audio(
    transport: u32,
    data_source: Option<u32>,
    uid: Option<&str>,
) -> OutputRoute {
    use core_audio::*;

    if transport == BLUETOOTH || transport == BLUETOOTH_LE {
        return OutputRoute::Headphones;
    }
    if transport == BUILT_IN && data_source == Some(HEADPHONES_JACK) {
        return OutputRoute::Headphones;
    }
    if uid.is_some_and(|uid| uid.contains("BuiltInHeadphoneOutputDevice")) {
        return OutputRoute::Headphones;
    }
    OutputRoute::Speakers
}

/// A sound server sink, as `pactl -f json list sinks` describes it.
#[cfg(any(target_os = "linux", test))]
#[derive(serde::Deserialize)]
pub(crate) struct Sink {
    name: String,
    // A value of another type must not hide the rest, so values stay JSON
    // and only strings are read.
    #[serde(default)]
    properties: std::collections::HashMap<String, serde_json::Value>,
    #[serde(default)]
    active_port: Option<String>,
}

/// The default sink's route, as `pactl` lists it. A default the sound
/// server doesn't list is unknown.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn classify_sink(default: &str, sinks: &[Sink]) -> OutputRoute {
    let Some(sink) = sinks.iter().find(|sink| sink.name == default) else {
        return OutputRoute::Unknown;
    };
    classify_node(
        |key| sink.properties.get(key).and_then(serde_json::Value::as_str),
        sink.active_port.as_deref(),
    )
}

/// The default sink's route from `wpctl inspect @DEFAULT_AUDIO_SINK@`, where
/// `pactl` is missing. PipeWire keeps the active port on the device, not the
/// sink, so a headphone jack reads as speakers here.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn classify_wpctl_inspect(output: &str) -> OutputRoute {
    let properties: std::collections::HashMap<&str, &str> = output
        .lines()
        .filter_map(|line| {
            let (key, value) = line
                .trim()
                .trim_start_matches('*')
                .trim()
                .split_once(" = ")?;
            Some((key, value.trim_matches('"')))
        })
        .collect();
    if !properties.contains_key("media.class") {
        return OutputRoute::Unknown;
    }
    let bluetooth = properties.keys().any(|key| key.starts_with("api.bluez5."));
    classify_node(
        |key| match key {
            "device.api" if bluetooth => Some("bluez5"),
            _ => properties
                .get(key)
                .or_else(|| properties.get(key.replace('_', "-").as_str()))
                .copied(),
        },
        None,
    )
}

/// Headphones while the active port or the form factor names headphones or
/// a headset, and a Bluetooth sink unless it says it is a speaker.
#[cfg(any(target_os = "linux", test))]
fn classify_node<'a>(
    property: impl Fn(&str) -> Option<&'a str>,
    active_port: Option<&str>,
) -> OutputRoute {
    let port_is_headphones = active_port.is_some_and(|port| {
        let port = port.to_ascii_lowercase();
        port.contains("headphone") || port.contains("headset")
    });
    let form_factor = property("device.form_factor");
    if port_is_headphones
        || matches!(form_factor, Some("headphone" | "headphones" | "headset"))
        || (property("device.api") == Some("bluez5") && form_factor != Some("speaker"))
    {
        OutputRoute::Headphones
    } else {
        OutputRoute::Speakers
    }
}

/// A Windows endpoint from its `PKEY_AudioEndpoint_FormFactor`
/// (`EndpointFormFactor`): headphones, a headset and a handset are
/// headphones; speakers, line out, S/PDIF, HDMI displays and the rest are
/// speakers.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn classify_form_factor(form_factor: u32) -> OutputRoute {
    const HEADPHONES: u32 = 3;
    const HEADSET: u32 = 5;
    const HANDSET: u32 = 6;
    match form_factor {
        HEADPHONES | HEADSET | HANDSET => OutputRoute::Headphones,
        _ => OutputRoute::Speakers,
    }
}

#[cfg(test)]
mod tests {
    use super::core_audio::*;
    use super::*;

    const USB: u32 = u32::from_be_bytes(*b"usb ");
    const AIRPLAY: u32 = u32::from_be_bytes(*b"airp");
    const DISPLAY_PORT: u32 = u32::from_be_bytes(*b"dprt");

    #[test]
    fn core_audio_outputs_are_headphones_only_on_bluetooth_or_the_headphone_jack() {
        let speaker = Some(u32::from_be_bytes(*b"ispk"));
        let cases = [
            (BLUETOOTH, None, Some("AirPods"), OutputRoute::Headphones),
            (BLUETOOTH_LE, None, None, OutputRoute::Headphones),
            (
                BUILT_IN,
                Some(HEADPHONES_JACK),
                None,
                OutputRoute::Headphones,
            ),
            (
                BUILT_IN,
                None,
                Some("BuiltInHeadphoneOutputDevice"),
                OutputRoute::Headphones,
            ),
            (
                BUILT_IN,
                speaker,
                Some("BuiltInSpeakerDevice"),
                OutputRoute::Speakers,
            ),
            // A data source that can't be read counts as speakers.
            (BUILT_IN, None, None, OutputRoute::Speakers),
            (USB, Some(HEADPHONES_JACK), None, OutputRoute::Speakers),
            (AIRPLAY, None, None, OutputRoute::Speakers),
            (DISPLAY_PORT, None, None, OutputRoute::Speakers),
        ];
        for (transport, data_source, uid, route) in cases {
            assert_eq!(
                classify_core_audio(transport, data_source, uid),
                route,
                "{:?} {data_source:?} {uid:?}",
                transport.to_be_bytes().map(char::from)
            );
        }
    }

    #[test]
    fn sinks_are_headphones_by_their_active_port_form_factor_or_bluetooth() {
        let sinks: Vec<Sink> = serde_json::from_str(
            r#"[
              {"name": "laptop", "properties": {"device.api": "alsa", "device.bus": "pci"},
               "active_port": "analog-output-speaker"},
              {"name": "jack", "properties": {"device.api": "alsa", "device.bus": "pci"},
               "active_port": "analog-output-headphones"},
              {"name": "usb-headset", "properties": {"device.api": "alsa", "device.form_factor": "headset", "device.bus": "usb"},
               "active_port": "analog-output"},
              {"name": "hdmi", "properties": {"device.api": "alsa", "card.profile.device": 3},
               "active_port": "hdmi-output-0"},
              {"name": "buds", "properties": {"device.api": "bluez5", "device.form_factor": "headset"},
               "active_port": null},
              {"name": "bt-speaker", "properties": {"device.api": "bluez5", "device.form_factor": "speaker"}}
            ]"#,
        )
        .unwrap();
        let cases = [
            ("laptop", OutputRoute::Speakers),
            ("jack", OutputRoute::Headphones),
            ("usb-headset", OutputRoute::Headphones),
            ("hdmi", OutputRoute::Speakers),
            ("buds", OutputRoute::Headphones),
            ("bt-speaker", OutputRoute::Speakers),
            ("gone", OutputRoute::Unknown),
        ];
        for (default, route) in cases {
            assert_eq!(classify_sink(default, &sinks), route, "{default}");
        }
    }

    #[test]
    fn wpctl_sinks_are_headphones_on_bluetooth_or_by_their_form_factor() {
        let buds = r#"id 74, type PipeWire:Interface:Node
    api.bluez5.address = "AA:BB:CC:DD:EE:FF"
    api.bluez5.profile = "a2dp-sink"
  * device.id = "73"
  * media.class = "Audio/Sink"
  * node.name = "bluez_output.AA_BB_CC_DD_EE_FF.1""#;
        let laptop = r#"id 52, type PipeWire:Interface:Node
    alsa.card = "0"
    device.api = "alsa"
  * media.class = "Audio/Sink"
  * node.name = "alsa_output.pci-0000_00_1f.3.analog-stereo""#;
        let headset = r#"id 60, type PipeWire:Interface:Node
    device.api = "alsa"
    device.form-factor = "headset"
  * media.class = "Audio/Sink""#;
        assert_eq!(classify_wpctl_inspect(buds), OutputRoute::Headphones);
        assert_eq!(classify_wpctl_inspect(laptop), OutputRoute::Speakers);
        assert_eq!(classify_wpctl_inspect(headset), OutputRoute::Headphones);
        assert_eq!(classify_wpctl_inspect(""), OutputRoute::Unknown);
    }

    #[test]
    fn windows_endpoints_are_headphones_by_their_form_factor() {
        let cases = [
            (1, OutputRoute::Speakers),
            (2, OutputRoute::Speakers),
            (3, OutputRoute::Headphones),
            (5, OutputRoute::Headphones),
            (6, OutputRoute::Headphones),
            (9, OutputRoute::Speakers),
            (10, OutputRoute::Speakers),
        ];
        for (form_factor, route) in cases {
            assert_eq!(classify_form_factor(form_factor), route, "{form_factor}");
        }
    }
}
