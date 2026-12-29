//! The menu bar of macOS and the notification area of Windows.

use std::{cell::RefCell, rc::Rc};

use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::{Error, Item, Look, Picked, picture};

struct Shown {
    icon: TrayIcon,
    /// Goes in when the icon is pressed: changing an open menu frees the items
    /// that a click then reads.
    menu: Option<Vec<Item>>,
}

thread_local! {
    static SHOWN: RefCell<Option<Rc<RefCell<Shown>>>> = const { RefCell::new(None) };
}

pub struct Icon {
    shown: Rc<RefCell<Shown>>,
    look: Look,
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error(error.to_string())
}

impl Icon {
    pub fn new(app: &str, look: &Look, menu: Vec<Item>, picked: Picked) -> Result<Self, Error> {
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| picked(event.id.0)));
        TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button_state: MouseButtonState::Down,
                ..
            } = event
            {
                SHOWN.with_borrow(|shown| {
                    if let Some(shown) = shown {
                        shown.borrow_mut().put_menu_in();
                    }
                });
            }
        }));
        let icon = TrayIconBuilder::new()
            .with_id(app)
            .with_icon(image(look)?)
            .with_icon_as_template(true)
            .with_tooltip(&look.tooltip)
            .with_title(look.title.as_deref().unwrap_or_default())
            .with_menu(Box::new(build(&menu)?))
            .with_menu_on_left_click(true)
            .build()
            .map_err(failed)?;
        let shown = Rc::new(RefCell::new(Shown { icon, menu: None }));
        SHOWN.set(Some(shown.clone()));
        Ok(Self {
            shown,
            look: look.clone(),
        })
    }

    pub fn show(&mut self, look: &Look) {
        let shown = self.shown.borrow();
        if look.symbol != self.look.symbol
            && let Err(error) = image(look).and_then(|image| {
                let done = shown.icon.set_icon_with_as_template(Some(image), true);
                done.map_err(failed)
            })
        {
            tracing::warn!(%error, "the tray icon can't change");
        }
        if look.title != self.look.title {
            shown
                .icon
                .set_title(Some(look.title.as_deref().unwrap_or_default()));
        }
        if look.tooltip != self.look.tooltip
            && let Err(error) = shown.icon.set_tooltip(Some(&look.tooltip))
        {
            tracing::warn!(%error, "the tray icon can't say what it does");
        }
        self.look = look.clone();
    }

    pub fn set_menu(&mut self, menu: Vec<Item>) {
        let mut shown = self.shown.borrow_mut();
        shown.menu = Some(menu);
        if cfg!(not(target_os = "macos")) {
            shown.put_menu_in();
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        SHOWN.set(None);
    }
}

impl Shown {
    fn put_menu_in(&mut self) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        match build(&menu) {
            Ok(menu) => self.icon.set_menu(Some(Box::new(menu))),
            Err(error) => tracing::warn!(%error, "the tray menu can't change"),
        }
    }
}

fn image(look: &Look) -> Result<tray_icon::Icon, Error> {
    let picture = picture(look.symbol)?;
    tray_icon::Icon::from_rgba(picture.rgba, picture.width as u32, picture.height as u32)
        .map_err(failed)
}

fn build(items: &[Item]) -> Result<Menu, Error> {
    let menu = Menu::new();
    for item in items {
        with(item, |item| menu.append(item))?;
    }
    Ok(menu)
}

fn with(
    item: &Item,
    add: impl FnOnce(&dyn muda::IsMenuItem) -> muda::Result<()>,
) -> Result<(), Error> {
    // One & marks a key.
    let literal = |label: &str| label.replace('&', "&&");
    let added = match item {
        Item::Action { id, label, enabled } => {
            add(&MenuItem::with_id(id, literal(label), *enabled, None))
        }
        Item::Check { id, label, on } => {
            add(&CheckMenuItem::with_id(id, literal(label), true, *on, None))
        }
        Item::Menu { label, items } => {
            let menu = Submenu::new(literal(label), true);
            for item in items {
                with(item, |item| menu.append(item))?;
            }
            add(&menu)
        }
        Item::Separator => add(&PredefinedMenuItem::separator()),
    };
    added.map_err(failed)
}
