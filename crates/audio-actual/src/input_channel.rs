//! Which input of a multi-channel microphone Librelog records, by device
//! name. An audio interface carries a different source on each input (a
//! microphone on one, an instrument on another), and the mix of all of them
//! would bury the voice; a device left out records the mix, which leans on the
//! channel with the voice (`channel_mix`).

use std::collections::HashMap;
use std::sync::RwLock;

static CHOSEN: RwLock<Option<HashMap<String, u16>>> = RwLock::new(None);

/// Replaces every choice: device name to its input, counted from 1.
pub fn set_input_channels(channels: HashMap<String, u16>) {
    *CHOSEN.write().unwrap_or_else(|error| error.into_inner()) = Some(channels);
}

/// The 0-based channel `device` records, if one was chosen and it has
/// `channels` of them; `None` records the mix.
pub(crate) fn picked(device: &str, channels: usize) -> Option<usize> {
    let chosen = CHOSEN.read().unwrap_or_else(|error| error.into_inner());
    let input = *chosen.as_ref()?.get(device)?;
    pick(input, channels)
}

fn pick(input: u16, channels: usize) -> Option<usize> {
    let index = usize::from(input).checked_sub(1)?;
    (channels > 1 && index < channels).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_counts_from_one() {
        assert_eq!(pick(1, 2), Some(0));
        assert_eq!(pick(4, 4), Some(3));
    }

    #[test]
    fn the_mix_records_when_the_input_is_missing_or_the_device_is_mono() {
        assert_eq!(pick(0, 2), None);
        assert_eq!(pick(3, 2), None);
        assert_eq!(pick(1, 1), None);
    }

    #[test]
    fn only_the_chosen_device_records_one_input() {
        set_input_channels(HashMap::from([("Scarlett 2i2".to_string(), 2)]));
        assert_eq!(picked("Scarlett 2i2", 2), Some(1));
        assert_eq!(picked("MacBook Pro Microphone", 2), None);
    }
}
