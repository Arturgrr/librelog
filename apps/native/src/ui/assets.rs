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
    "Airplane01Icon",
    "AlertCircleIcon",
    "ArrowDown01Icon",
    "ArrowDown02Icon",
    "ArrowLeft01Icon",
    "ArrowRight01Icon",
    "ArrowUp02Icon",
    "ArrowUpDownIcon",
    "AudioWaveformIcon",
    "BalanceScaleIcon",
    "BankIcon",
    "BellIcon",
    "BookOpen01Icon",
    "BrainIcon",
    "Briefcase01Icon",
    "Bug01Icon",
    "Building03Icon",
    "Calendar03Icon",
    "Camera01Icon",
    "Cancel01Icon",
    "ChartBarBigIcon",
    "ChartLineData01Icon",
    "CheckIcon",
    "CircleMinusIcon",
    "Clock01Icon",
    "CloudIcon",
    "CodeIcon",
    "Coffee01Icon",
    "CompassIcon",
    "CopyIcon",
    "CreditCardIcon",
    "CrownIcon",
    "DatabaseIcon",
    "DollarSignIcon",
    "Download01Icon",
    "ExternalLinkIcon",
    "File01Icon",
    "FileSpreadsheetIcon",
    "FileTextIcon",
    "FilterIcon",
    "FireIcon",
    "Flag01Icon",
    "Folder01Icon",
    "GlobeIcon",
    "GraduationCapIcon",
    "GripVerticalIcon",
    "HammerIcon",
    "HandshakeIcon",
    "Heading01Icon",
    "Heading02Icon",
    "Heading03Icon",
    "HeadphonesIcon",
    "HeartIcon",
    "HighlighterIcon",
    "House01Icon",
    "Image01Icon",
    "KanbanIcon",
    "Key01Icon",
    "Leaf01Icon",
    "LeftToRightListBulletIcon",
    "LeftToRightListNumberIcon",
    "LightbulbIcon",
    "LinkIcon",
    "Linkedin01Icon",
    "ListChecksIcon",
    "LockKeyholeOpenIcon",
    "LockPasswordIcon",
    "Mail01Icon",
    "MapIcon",
    "Megaphone01Icon",
    "MessageCircleIcon",
    "MessageMultiple01Icon",
    "Mic01Icon",
    "MicOff01Icon",
    "MinusIcon",
    "MoonIcon",
    "MoreHorizontalIcon",
    "MusicNote01Icon",
    "NoteEditIcon",
    "NoteIcon",
    "NotebookIcon",
    "PackageIcon",
    "PaletteIcon",
    "PaperclipIcon",
    "PauseIcon",
    "PencilEdit01Icon",
    "PencilLineIcon",
    "PhoneIcon",
    "PieChartIcon",
    "PinIcon",
    "PlayIcon",
    "PlusIcon",
    "Presentation01Icon",
    "Pulse01Icon",
    "PuzzleIcon",
    "QuotesIcon",
    "RocketIcon",
    "RotateCcwIcon",
    "Search01Icon",
    "Settings02Icon",
    "ShieldCheckIcon",
    "ShoppingBag01Icon",
    "SidebarLeftIcon",
    "SignpostIcon",
    "SparkleIcon",
    "SquareIcon",
    "StarIcon",
    "StethoscopeIcon",
    "Sun01Icon",
    "TableIcon",
    "Target01Icon",
    "Task01Icon",
    "TaskCheck",
    "TextBoldIcon",
    "TextIcon",
    "TextItalicIcon",
    "TextStrikethroughIcon",
    "TextUnderlineIcon",
    "TrashIcon",
    "TrendingUpIcon",
    "TrophyIcon",
    "Upload01Icon",
    "UserIcon",
    "UserSearch01Icon",
    "UsersIcon",
    "Video01Icon",
    "ViewSidebarLeftIcon",
    "Wrench01Icon",
    "XIcon",
    "ZapIcon",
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
