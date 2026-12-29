#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use native as system;

use crate::icons;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Symbol {
    #[default]
    Default,
    Degraded,
    /// This picture of the ones that move, starting again after the last.
    Recording(usize),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Look {
    pub symbol: Symbol,
    /// Beside the icon, on macOS.
    pub title: Option<String>,
    pub tooltip: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Item {
    Action {
        id: String,
        label: String,
        enabled: bool,
    },
    Check {
        id: String,
        label: String,
        on: bool,
    },
    Menu {
        label: String,
        items: Vec<Item>,
    },
    Separator,
}

impl Item {
    pub fn action(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Action {
            id: id.into(),
            label: label.into(),
            enabled: true,
        }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        match self {
            Self::Action { id, label, .. } => Self::Action { id, label, enabled },
            other => other,
        }
    }
}

/// The icon, until it is dropped. On macOS and Windows it belongs to the main
/// thread.
pub struct Tray(system::Icon);

impl Tray {
    /// `picked` hears the id of the item that was chosen, in any thread.
    pub fn new(
        app: &str,
        look: &Look,
        menu: Vec<Item>,
        picked: impl Fn(String) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        system::Icon::new(app, look, menu, Box::new(picked)).map(Self)
    }

    pub fn show(&mut self, look: &Look) {
        self.0.show(look);
    }

    pub fn set_menu(&mut self, menu: Vec<Item>) {
        self.0.set_menu(menu);
    }
}

type Picked = Box<dyn Fn(String) + Send + Sync>;

struct Picture {
    rgba: Vec<u8>,
    width: usize,
    height: usize,
}

fn picture(symbol: Symbol) -> Result<Picture, Error> {
    let file = match symbol {
        Symbol::Default => icons::DEFAULT,
        Symbol::Degraded => icons::DEGRADED,
        Symbol::Recording(frame) => icons::RECORDING[frame % icons::RECORDING.len()],
    };
    let failed = |error: png::DecodingError| Error(error.to_string());
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(failed)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| Error("the icon is too big".into()))?;
    let mut rgba = vec![0; size];
    let info = reader.next_frame(&mut rgba).map_err(failed)?;
    if info.color_type == png::ColorType::GrayscaleAlpha {
        rgba = rgba
            .chunks_exact(2)
            .flat_map(|it| [it[0], it[0], it[0], it[1]])
            .collect();
    }
    Ok(Picture {
        rgba,
        width: info.width as usize,
        height: info.height as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_symbol_is_a_picture_with_four_channels() {
        let symbols = (0..4).map(Symbol::Recording);
        for symbol in symbols.chain([Symbol::Default, Symbol::Degraded]) {
            let it = picture(symbol).unwrap();
            assert_eq!(it.rgba.len(), it.width * it.height * 4, "{symbol:?}");
            assert!(it.rgba.chunks_exact(4).any(|pixel| pixel[3] > 200));
        }
    }
}
