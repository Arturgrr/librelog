//! Reads text aloud on Linux, whose webview has no voices. macOS and Windows
//! speak from the webview.

/// Whether [`speak`] has a voice here.
pub fn can_speak() -> bool {
    cfg!(target_os = "linux") && anlg_read_aloud::can_speak()
}

/// Reads `text` aloud in `language` (such as `pt` or `en`), instead of
/// anything being read; returns once it ends or is stopped.
pub async fn speak(text: &str, language: &str) -> Result<(), String> {
    if cfg!(target_os = "linux") {
        anlg_read_aloud::speak(text, language).await
    } else {
        Err("The app window reads aloud here.".into())
    }
}

pub fn stop() {
    anlg_read_aloud::stop();
}
