//! White on transparent: macOS tints them, and Linux paints them for its panel.

pub const DEFAULT: &[u8] = include_bytes!("../icons/tray_default.png");
pub const DEGRADED: &[u8] = include_bytes!("../icons/tray_degraded.png");
pub const UPDATE: &[u8] = include_bytes!("../icons/tray_update.png");
pub const RECORDING: &[&[u8]] = &[
    include_bytes!("../icons/tray_recording_0.png"),
    include_bytes!("../icons/tray_recording_1.png"),
    include_bytes!("../icons/tray_recording_2.png"),
];
