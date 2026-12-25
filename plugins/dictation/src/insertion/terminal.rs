//! The Windows terminals a dictation is pasted into, by executable, and the
//! keys each pastes with: a terminal reads Control + V as a literal next
//! character or exposes no editable field to type into, as Linux's terminals
//! do (`linux/route.rs`). Also the remote desktops typed into as keys.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteKeys {
    ControlV,
    ControlShiftV,
    /// mintty (Git Bash, MSYS2, Cygwin) pastes with Control + Shift + V only
    /// when set to.
    ShiftInsert,
}

impl PasteKeys {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ControlV => "control-v",
            Self::ControlShiftV => "control-shift-v",
            Self::ShiftInsert => "shift-insert",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [Self::ControlV, Self::ControlShiftV, Self::ShiftInsert]
            .into_iter()
            .find(|keys| keys.name() == name)
    }
}

const CONTROL_SHIFT_V: &[&str] = &[
    "alacritty.exe",
    "hyper.exe",
    "rio.exe",
    "tabby.exe",
    "warp.exe",
    "wezterm-gui.exe",
    "windowsterminal.exe",
];
/// The console host, with Control key shortcuts on as they are by default;
/// Windows names the program in it for its window.
const CONTROL_V: &[&str] = &[
    "bash.exe",
    "cmd.exe",
    "conhost.exe",
    "openconsole.exe",
    "powershell.exe",
    "pwsh.exe",
    "wsl.exe",
];
const SHIFT_INSERT: &[&str] = &["mintty.exe"];

/// Omnissa Horizon Client and its session window, and those of the VMware Horizon Client it was
/// before. They pass on the keys they get, but not a clipboard they have not synced yet, and expose
/// no field.
const REMOTE_DESKTOPS: &[&str] = &[
    "horizon-client.exe",
    "horizon-protocol.exe",
    "vmware-remotemks.exe",
    "vmware-view.exe",
];

/// Whether the app whose window runs `executable` shows a remote desktop, typed into as keys.
pub(crate) fn is_remote_desktop(executable: &str) -> bool {
    REMOTE_DESKTOPS.contains(&executable.to_ascii_lowercase().as_str())
}

/// How the terminal whose window runs `executable` (a file name such as
/// `WindowsTerminal.exe`) pastes, or `None` for an app that isn't one.
pub(crate) fn paste_keys(executable: &str) -> Option<PasteKeys> {
    let executable = executable.to_ascii_lowercase();
    [
        (CONTROL_SHIFT_V, PasteKeys::ControlShiftV),
        (CONTROL_V, PasteKeys::ControlV),
        (SHIFT_INSERT, PasteKeys::ShiftInsert),
    ]
    .into_iter()
    .find(|(names, _)| names.contains(&executable.as_str()))
    .map(|(_, keys)| keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows Terminal took Control + V as a literal and exposed no editable
    /// field, so dictation failed there; other apps keep their own insertion.
    #[test]
    fn windows_terminals_paste_with_their_own_keys() {
        assert_eq!(
            paste_keys("WindowsTerminal.exe"),
            Some(PasteKeys::ControlShiftV)
        );
        assert_eq!(
            paste_keys("wezterm-gui.exe"),
            Some(PasteKeys::ControlShiftV)
        );
        assert_eq!(paste_keys("conhost.exe"), Some(PasteKeys::ControlV));
        assert_eq!(paste_keys("mintty.exe"), Some(PasteKeys::ShiftInsert));
        assert_eq!(paste_keys("Code.exe"), None);
        assert_eq!(paste_keys("notepad.exe"), None);
        assert!(is_remote_desktop("Horizon-Protocol.exe"));
        assert!(!is_remote_desktop("notepad.exe"));
        for keys in [
            PasteKeys::ControlV,
            PasteKeys::ControlShiftV,
            PasteKeys::ShiftInsert,
        ] {
            assert_eq!(PasteKeys::from_name(keys.name()), Some(keys));
        }
    }
}
