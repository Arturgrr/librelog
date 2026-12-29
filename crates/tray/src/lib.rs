//! The icon in the menu bar or the tray: what it draws and, with the `own`
//! feature, an icon that doesn't need Tauri.

pub mod icons;
#[cfg(target_os = "linux")]
pub mod linux_theme;
#[cfg(feature = "own")]
mod own;
pub mod title;

#[cfg(feature = "own")]
pub use own::*;
