//! A StatusNotifierItem. Its thread talks to the bus, for the one that draws
//! the app can't wait for it.

use std::sync::{
    Arc,
    mpsc::{Receiver, Sender, channel},
};

use ksni::{
    ToolTip,
    blocking::TrayMethods as _,
    menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu},
};

use super::{Error, Item, Look, Picked, picture};
use crate::linux_theme;

enum Change {
    Look(Look),
    Menu(Vec<Item>),
}

pub struct Icon(Sender<Change>);

impl Icon {
    pub fn new(app: &str, look: &Look, menu: Vec<Item>, picked: Picked) -> Result<Self, Error> {
        let (sender, changes) = channel();
        let notifier = Notifier {
            app: app.to_owned(),
            look: look.clone(),
            menu,
            picked: Arc::from(picked),
        };
        std::thread::Builder::new()
            .name("librelog-tray".into())
            .spawn(move || serve(notifier, &changes))
            .map_err(|error| Error(error.to_string()))?;
        Ok(Self(sender))
    }

    pub fn show(&mut self, look: &Look) {
        let _ = self.0.send(Change::Look(look.clone()));
    }

    pub fn set_menu(&mut self, menu: Vec<Item>) {
        let _ = self.0.send(Change::Menu(menu));
    }
}

fn serve(notifier: Notifier, changes: &Receiver<Change>) {
    // The desktop may start showing icons later.
    let handle = match notifier.assume_sni_available(true).spawn() {
        Ok(handle) => handle,
        Err(error) => {
            tracing::warn!(%error, "the tray icon can't show");
            return;
        }
    };
    while let Ok(change) = changes.recv() {
        let known = handle.update(|notifier| match change {
            Change::Look(look) => notifier.look = look,
            Change::Menu(menu) => notifier.menu = menu,
        });
        if known.is_none() {
            return;
        }
    }
    handle.shutdown().wait();
}

struct Notifier {
    app: String,
    look: Look,
    menu: Vec<Item>,
    picked: Arc<dyn Fn(String) + Send + Sync>,
}

impl ksni::Tray for Notifier {
    // A click opens the menu, as in the other systems.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        self.app.clone()
    }

    fn title(&self) -> String {
        self.look.tooltip.clone()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        match picture(self.look.symbol) {
            Ok(mut icon) => {
                linux_theme::paint(
                    &mut icon.rgba,
                    icon.width,
                    icon.height,
                    linux_theme::glyph(),
                );
                vec![ksni::Icon {
                    width: icon.width as i32 / 2,
                    height: icon.height as i32 / 2,
                    data: halved(&icon.rgba, icon.width),
                }]
            }
            Err(error) => {
                tracing::error!(%error, "the tray has no icon");
                Vec::new()
            }
        }
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.look.tooltip.clone(),
            ..ToolTip::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        items(&self.menu)
    }
}

fn items(menu: &[Item]) -> Vec<MenuItem<Notifier>> {
    // One underscore marks a key.
    let literal = |label: &str| label.replace('_', "__");
    menu.iter()
        .map(|item| match item {
            Item::Action { id, label, enabled } => {
                let id = id.clone();
                StandardItem {
                    label: literal(label),
                    enabled: *enabled,
                    activate: Box::new(move |it: &mut Notifier| (it.picked)(id.clone())),
                    ..StandardItem::default()
                }
                .into()
            }
            Item::Check { id, label, on } => {
                let id = id.clone();
                CheckmarkItem {
                    label: literal(label),
                    checked: *on,
                    activate: Box::new(move |it: &mut Notifier| (it.picked)(id.clone())),
                    ..CheckmarkItem::default()
                }
                .into()
            }
            Item::Menu {
                label,
                items: inner,
            } => SubMenu {
                label: literal(label),
                submenu: items(inner),
                ..SubMenu::default()
            }
            .into(),
            Item::Separator => MenuItem::Separator,
        })
        .collect()
}

/// Half as wide and as high, in the order of channels the bus wants.
fn halved(rgba: &[u8], width: usize) -> Vec<u8> {
    let row = width * 4;
    rgba.chunks_exact(row * 2)
        .flat_map(|rows| (0..width / 2).map(move |x| (rows, x * 8)))
        .flat_map(|(rows, x)| {
            let four = [x, x + 4, row + x, row + x + 4];
            let alpha: u32 = four.iter().map(|at| u32::from(rows[at + 3])).sum();
            let channel = |of: usize| {
                let sum: u32 = four
                    .iter()
                    .map(|at| u32::from(rows[at + of]) * u32::from(rows[at + 3]))
                    .sum();
                sum.checked_div(alpha).unwrap_or(0) as u8
            };
            [(alpha / 4) as u8, channel(0), channel(1), channel(2)]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_halved_without_dark_edges() {
        let white = [255, 255, 255, 255];
        let clear = [0; 4];
        let icon = [white, clear, white, white, clear, clear, white, white].concat();
        assert_eq!(halved(&icon, 4), [63, 255, 255, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn the_menu_has_what_it_was_given() {
        let menu = vec![
            Item::action("a", "One_two").enabled(false),
            Item::Menu {
                label: "More".into(),
                items: vec![Item::Separator],
            },
        ];
        let built = items(&menu);
        let MenuItem::Standard(one) = &built[0] else {
            panic!("not an item");
        };
        assert_eq!((&*one.label, one.enabled), ("One__two", false));
        assert!(matches!(&built[1], MenuItem::SubMenu(it) if it.submenu.len() == 1));
    }
}
