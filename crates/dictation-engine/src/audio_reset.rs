//! Restarting macOS's audio service, coreaudiod, when a microphone will not
//! open or switch because it stopped answering: launchd starts it again at
//! once, which otherwise takes a restart of the Mac. It needs an
//! administrator's password, so it only runs when the person asks.

/// What came of asking to restart the audio service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AudioReset {
    Restarted,
    /// The person dismissed the password prompt.
    Cancelled,
}

#[cfg(target_os = "macos")]
const SCRIPT: &str =
    r#"do shell script "/usr/bin/killall coreaudiod" with administrator privileges"#;

/// Asks for an administrator's password and restarts coreaudiod.
#[cfg(target_os = "macos")]
pub fn restart_core_audio() -> Result<AudioReset, String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT])
        .output()
        .map_err(|error| error.to_string())?;
    outcome(
        output.status.success(),
        &String::from_utf8_lossy(&output.stderr),
    )
}

#[cfg(not(target_os = "macos"))]
pub fn restart_core_audio() -> Result<AudioReset, String> {
    Err(crate::error::Error::Unsupported.to_string())
}

#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn outcome(success: bool, stderr: &str) -> Result<AudioReset, String> {
    if success {
        Ok(AudioReset::Restarted)
    } else if stderr.contains("(-128)") {
        // AppleScript's "User canceled." from the password prompt.
        Ok(AudioReset::Cancelled)
    } else {
        Err(stderr.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dismissed_password_prompt_is_a_cancel_not_an_error() {
        assert_eq!(
            outcome(false, "0:94: execution error: User canceled. (-128)\n"),
            Ok(AudioReset::Cancelled)
        );
    }

    #[test]
    fn other_failures_carry_osascript_s_reason() {
        assert_eq!(
            outcome(
                false,
                "execution error: No user interaction allowed. (-1713)\n"
            ),
            Err("execution error: No user interaction allowed. (-1713)".into())
        );
        assert_eq!(outcome(true, ""), Ok(AudioReset::Restarted));
    }
}
