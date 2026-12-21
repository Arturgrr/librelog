//! The display that has focus under Wayland, where an app can't read the pointer: asked of the
//! compositors that tell it (Hyprland, Sway and other wlroots compositors with `swaymsg`, and
//! niri). GNOME and KDE don't, so the HUD stays on the primary display there.

use std::process::Command;
use std::time::Duration;

const ASK_TIMEOUT: Duration = Duration::from_millis(300);

/// The focused output's connector name ("DP-1"), when the compositor says.
pub(crate) fn focused_output_name() -> Option<String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return ask("hyprctl", &["-j", "monitors"]).and_then(|json| focused_in(&json));
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        return ask("swaymsg", &["-t", "get_outputs", "-r"]).and_then(|json| focused_in(&json));
    }
    if std::env::var_os("NIRI_SOCKET").is_some() {
        return ask("niri", &["msg", "-j", "focused-output"]).and_then(|json| niri(&json));
    }
    None
}

fn ask(program: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => break,
            Some(_) => return None,
            None if started.elapsed() > ASK_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let mut output = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut output).ok()?;
    Some(output)
}

#[derive(serde::Deserialize)]
struct Output {
    name: String,
    #[serde(default)]
    focused: bool,
}

/// The focused one of Hyprland's monitors or Sway's outputs, which both list `focused`.
fn focused_in(json: &str) -> Option<String> {
    serde_json::from_str::<Vec<Output>>(json)
        .ok()?
        .into_iter()
        .find(|output| output.focused)
        .map(|output| output.name)
}

fn niri(json: &str) -> Option<String> {
    serde_json::from_str::<Option<Output>>(json)
        .ok()
        .flatten()
        .map(|output| output.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_focused_output_of_each_compositor() {
        let list = r#"[{"name":"eDP-1","focused":false,"id":0},{"name":"DP-2","focused":true}]"#;
        assert_eq!(focused_in(list).as_deref(), Some("DP-2"));
        assert_eq!(focused_in(r#"[{"name":"HDMI-A-1"}]"#), None);
        assert_eq!(
            niri(r#"{"name":"DP-1","make":"Dell"}"#).as_deref(),
            Some("DP-1")
        );
        assert_eq!(niri("null"), None);
        assert_eq!(focused_in("not json"), None);
    }
}
