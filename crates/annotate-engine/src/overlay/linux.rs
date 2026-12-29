use std::path::Path;
use std::sync::Arc;

use super::windows::Checked;
use super::{Overlay, x11, x11_pointer};
use crate::audio::HostClock;
use crate::{Host, Recorder};

/// The portal's token for the chosen screen, kept in the annotations folder.
const TOKEN_FILE: &str = "screencast-token";

pub fn desktop(host: &dyn Host, root: &Path) -> std::io::Result<Overlay> {
    let token_file = root.join(TOKEN_FILE);
    let Recorder { screen, decoder } = host.recorder(&token_file)?;
    let windows = host.windows();
    let placeable = windows.placeable();
    let overlay = Overlay::new(
        screen,
        decoder,
        Arc::new(Checked::new(windows, Arc::new(x11::Server))),
        Arc::new(HostClock),
        placeable,
        token_file,
    );
    if x11_pointer::followed() {
        match x11_pointer::Server::connect() {
            Ok(server) => *overlay.mouse() = Some(Arc::new(server)),
            Err(error) => tracing::warn!(%error, "annotate: following the pointer"),
        }
    }
    Ok(overlay)
}
