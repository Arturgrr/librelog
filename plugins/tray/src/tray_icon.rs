use anlg_tray::icons;
use tauri::{Result, image::Image};

pub enum TrayIconState {
    Default,
    Degraded,
    UpdateAvailable,
}

impl TrayIconState {
    pub fn to_image(&self) -> Result<Image<'static>> {
        let bytes: &[u8] = match self {
            TrayIconState::Default => icons::DEFAULT,
            TrayIconState::Degraded => icons::DEGRADED,
            TrayIconState::UpdateAvailable => icons::UPDATE,
        };
        image(bytes)
    }
}

/// An icon in the colour that shows on this desktop's panel.
pub fn image(bytes: &[u8]) -> Result<Image<'static>> {
    let image = Image::from_bytes(bytes)?;
    #[cfg(target_os = "linux")]
    {
        let glyph = anlg_tray::linux_theme::glyph();
        if glyph != anlg_tray::linux_theme::Glyph::Light {
            let (width, height) = (image.width(), image.height());
            let mut rgba = image.rgba().to_vec();
            anlg_tray::linux_theme::paint(&mut rgba, width as usize, height as usize, glyph);
            return Ok(Image::new_owned(rgba, width, height));
        }
    }
    Ok(image)
}
