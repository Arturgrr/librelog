//! The microphone for a laptop used with its lid closed, on an external display: the built-in
//! microphone is then muffled under the lid, so dictation records from the one the person chose
//! for that. The lid is read from IOKit's `AppleClamshellState` on macOS and from ACPI on Linux;
//! Windows reports no lid here, so the setting does nothing there.

use std::sync::Mutex;
use std::time::{Duration, Instant};

static CLAMSHELL_MICROPHONE: Mutex<Option<String>> = Mutex::new(None);
// Reading the lid spawns a process on macOS; a recording start reads it at most this often.
const LID_FRESH: Duration = Duration::from_secs(2);
static LID: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// The microphone to record from while the lid is closed; `None` or empty keeps the usual one.
pub(crate) fn set_clamshell_microphone(device: Option<String>) {
    *CLAMSHELL_MICROPHONE
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = device.filter(|name| !name.trim().is_empty());
}

/// The microphone chosen for a closed lid, while the lid is closed and it is among `listed`.
pub(crate) fn clamshell_microphone(listed: impl FnOnce() -> Vec<String>) -> Option<String> {
    let device = CLAMSHELL_MICROPHONE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()?;
    (lid_closed() && listed().contains(&device)).then_some(device)
}

fn lid_closed() -> bool {
    let mut cached = LID.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((at, closed)) = *cached
        && at.elapsed() < LID_FRESH
    {
        return closed;
    }
    let closed = read_lid_closed().unwrap_or(false);
    *cached = Some((Instant::now(), closed));
    closed
}

#[cfg(target_os = "macos")]
fn read_lid_closed() -> Option<bool> {
    let output = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-r", "-k", "AppleClamshellState", "-d", "1"])
        .output()
        .ok()?;
    clamshell_state(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(target_os = "linux")]
fn read_lid_closed() -> Option<bool> {
    let lids = std::fs::read_dir("/proc/acpi/button/lid").ok()?;
    let states: Vec<String> = lids
        .filter_map(|lid| std::fs::read_to_string(lid.ok()?.path().join("state")).ok())
        .collect();
    acpi_lid_closed(&states)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn read_lid_closed() -> Option<bool> {
    None
}

/// `"AppleClamshellState" = Yes` in `ioreg`'s output.
#[cfg(any(test, target_os = "macos"))]
fn clamshell_state(ioreg: &str) -> Option<bool> {
    ioreg.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim()
            .trim_matches('"')
            .trim_start_matches(['|', ' ', '"'])
            == "AppleClamshellState")
            .then(|| value.trim() == "Yes")
    })
}

/// Closed when an ACPI lid says `state:      closed`.
#[cfg(any(test, target_os = "linux"))]
fn acpi_lid_closed(states: &[String]) -> Option<bool> {
    if states.is_empty() {
        return None;
    }
    Some(states.iter().any(|state| {
        state
            .split_once(':')
            .is_some_and(|(_, value)| value.trim() == "closed")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_lid_from_ioreg_and_acpi() {
        let ioreg = "+-o AppleACPIPlatformExpert\n    |   \"AppleClamshellState\" = Yes\n    |   \"AppleClamshellCausesSleep\" = No\n";
        assert_eq!(clamshell_state(ioreg), Some(true));
        assert_eq!(
            clamshell_state("  \"AppleClamshellState\" = No"),
            Some(false)
        );
        assert_eq!(clamshell_state(""), None);
        assert_eq!(
            acpi_lid_closed(&["state:      closed\n".into()]),
            Some(true)
        );
        assert_eq!(acpi_lid_closed(&["state:      open\n".into()]), Some(false));
        assert_eq!(acpi_lid_closed(&[]), None);
    }
}
