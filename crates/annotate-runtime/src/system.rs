/// The ink's colours; blue is what clicks and pointing are shown in.
pub const INK_COLORS: [&str; 6] = [
    "#ff3b30", "#ff9500", "#ffd60a", "#34c759", "#bf5af2", "#ffffff",
];

/// The movies an annotation can be made of here.
pub const VIDEO_EXTENSIONS: &[&str] = if cfg!(target_os = "linux") {
    &["mp4", "mov", "m4v", "webm", "mkv"]
} else {
    &["mp4", "mov", "m4v"]
};

/// What an annotation records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Screen,
    Area,
    Window,
}

impl Target {
    /// From the setting; anything else is the screen.
    pub fn of(setting: &str) -> Self {
        match setting {
            "area" => Self::Area,
            "window" => Self::Window,
            _ => Self::Screen,
        }
    }

    /// For [`crate::Options::picks_first`].
    pub fn picks_first(self) -> bool {
        self != Self::Screen
    }
}

/// The ink's colour from the setting; anything else is red.
pub fn ink_color(setting: &str) -> &'static str {
    INK_COLORS
        .into_iter()
        .find(|color| *color == setting)
        .unwrap_or(INK_COLORS[0])
}

/// Whether annotations can be made on `os`, one of [`std::env::consts::OS`].
pub fn supported(os: &str, app_store: bool) -> bool {
    matches!(os, "macos" | "windows" | "linux") && !app_store
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotations_are_made_on_every_desktop_outside_the_app_store() {
        assert!(supported("macos", false));
        assert!(!supported("macos", true));
        assert!(supported("linux", false));
        assert!(supported("windows", false));
        assert!(!supported("freebsd", false));
    }

    #[test]
    fn settings_nobody_knows_are_the_screen_and_red() {
        assert_eq!(Target::of("area"), Target::Area);
        assert_eq!(Target::of("?"), Target::Screen);
        assert_eq!(ink_color("#34c759"), "#34c759");
        assert_eq!(ink_color("?"), "#ff3b30");
    }
}
