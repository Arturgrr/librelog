use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../../assets/icons/", $name, ".svg")).as_slice(),
        )),*]
    };
}

const ICONS: &[(&str, &[u8])] = icons![
    "ArrowDown01Icon",
    "ArrowLeft01Icon",
    "ArrowRight01Icon",
    "Building03Icon",
    "Calendar03Icon",
    "CheckIcon",
    "CodeIcon",
    "Folder01Icon",
    "Heading01Icon",
    "Heading02Icon",
    "Heading03Icon",
    "HighlighterIcon",
    "LeftToRightListBulletIcon",
    "LeftToRightListNumberIcon",
    "LinkIcon",
    "ListChecksIcon",
    "LockPasswordIcon",
    "MinusIcon",
    "MoonIcon",
    "MoreHorizontalIcon",
    "NoteEditIcon",
    "NoteIcon",
    "PencilEdit01Icon",
    "PlusIcon",
    "QuotesIcon",
    "Search01Icon",
    "SidebarLeftIcon",
    "Sun01Icon",
    "TableIcon",
    "TaskCheck",
    "TextBoldIcon",
    "TextIcon",
    "TextItalicIcon",
    "TextStrikethroughIcon",
    "TextUnderlineIcon",
    "TrashIcon",
    "UserIcon",
    "ViewSidebarLeftIcon",
    "XIcon",
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}
