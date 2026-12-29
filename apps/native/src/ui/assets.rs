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
    "AppWindowIcon",
    "ArchiveIcon",
    "ArrowDown01Icon",
    "ArrowDown02Icon",
    "ArrowExpandIcon",
    "ArrowLeft01Icon",
    "ArrowRight01Icon",
    "ArrowShrinkIcon",
    "ArrowTurnForwardIcon",
    "ArrowUp01Icon",
    "ArrowUp02Icon",
    "ArrowUpDownIcon",
    "AudioWaveformIcon",
    "BalanceScaleIcon",
    "BankIcon",
    "BellIcon",
    "BookOpen01Icon",
    "BookOpenTextIcon",
    "BrainIcon",
    "Briefcase01Icon",
    "BrowserIcon",
    "Bug01Icon",
    "Building03Icon",
    "Calendar03Icon",
    "Camera01Icon",
    "Cancel01Icon",
    "CancelCircleIcon",
    "ChartBarBigIcon",
    "ChartLineData01Icon",
    "CheckIcon",
    "CheckmarkCircle02Icon",
    "CircleMinusIcon",
    "Clock01Icon",
    "CloudIcon",
    "CodeIcon",
    "Coffee01Icon",
    "CompassIcon",
    "CopyIcon",
    "CpuIcon",
    "CreditCardIcon",
    "CrownIcon",
    "Cursor01Icon",
    "DatabaseIcon",
    "DollarSignIcon",
    "Download01Icon",
    "EditorArrowIcon",
    "EditorCounterIcon",
    "EditorCropIcon",
    "EditorEllipseIcon",
    "EditorLineIcon",
    "EditorPixelateIcon",
    "EditorRedoIcon",
    "EditorUndoIcon",
    "Exchange01Icon",
    "ExternalLinkIcon",
    "EyeOffIcon",
    "EyeIcon",
    "File01Icon",
    "FileDownloadIcon",
    "FileSpreadsheetIcon",
    "FileTextIcon",
    "FilterIcon",
    "FireIcon",
    "Flag01Icon",
    "FloppyDiskIcon",
    "Folder01Icon",
    "FolderOpenIcon",
    "GiftIcon",
    "GitBranchIcon",
    "GitMergeIcon",
    "GithubMark",
    "GlobeIcon",
    "GraduationCapIcon",
    "GripVerticalIcon",
    "HammerIcon",
    "HandshakeIcon",
    "HardDriveIcon",
    "Heading01Icon",
    "Heading02Icon",
    "Heading03Icon",
    "HeadphonesIcon",
    "HeartIcon",
    "HighlighterIcon",
    "HistoryIcon",
    "House01Icon",
    "Image01Icon",
    "InfoIcon",
    "KanbanIcon",
    "Key01Icon",
    "KeyboardIcon",
    "Leaf01Icon",
    "LeftToRightListBulletIcon",
    "LeftToRightListNumberIcon",
    "LightbulbIcon",
    "LinkIcon",
    "Linkedin01Icon",
    "ListChecksIcon",
    "LoaderCircleIcon",
    "LockKeyIcon",
    "LockKeyholeOpenIcon",
    "LockPasswordIcon",
    "Mail01Icon",
    "MarkdownMark",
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
    "PencilIcon",
    "PencilLineIcon",
    "PhoneIcon",
    "PictureInPictureIcon",
    "PieChartIcon",
    "PinIcon",
    "PinOffIcon",
    "PlayIcon",
    "Plug01Icon",
    "PlusIcon",
    "Presentation01Icon",
    "Pulse01Icon",
    "PuzzleIcon",
    "QuotesIcon",
    "RadioButtonIcon",
    "RepeatIcon",
    "RocketIcon",
    "RotateCcwIcon",
    "ScissorIcon",
    "Search01Icon",
    "Settings02Icon",
    "Share08Icon",
    "Shield01Icon",
    "ShieldCheckIcon",
    "ShoppingBag01Icon",
    "ShuffleIcon",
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
    "TextAlignLeftIcon",
    "TextBoldIcon",
    "TextFontIcon",
    "TextIcon",
    "TextItalicIcon",
    "TextSquareIcon",
    "TextStrikethroughIcon",
    "TextUnderlineIcon",
    "TrashIcon",
    "TrendingUpIcon",
    "TriangleAlertIcon",
    "TrophyIcon",
    "Upload01Icon",
    "UserGroupIcon",
    "UserIcon",
    "UserSearch01Icon",
    "UserSwitchIcon",
    "UsersIcon",
    "Video01Icon",
    "ViewSidebarLeftIcon",
    "VolumeHighIcon",
    "VolumeXIcon",
    "Wrench01Icon",
    "XIcon",
    "ZapIcon",
    "ZoomInIcon",
];

macro_rules! marks {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("providers/", $name),
            include_bytes!(concat!("../../assets/providers/", $name)).as_slice(),
        )),*]
    };
}

/// The marks of the providers of AI.
const MARKS: &[(&str, &[u8])] = marks![
    "alebex.svg",
    "alibaba_cloud.svg",
    "amazon_bedrock.svg",
    "anthropic.svg",
    "apple_speech.svg",
    "aquavoice-dark.png",
    "aquavoice-light.png",
    "assemblyai.svg",
    "aws_transcribe.svg",
    "azure_ai.svg",
    "azure_openai.svg",
    "cartesia.svg",
    "cerebras.svg",
    "claude.svg",
    "cloudflare_workers_ai.svg",
    "cohere.svg",
    "corti.svg",
    "deepgram.svg",
    "deepseek.svg",
    "elevenlabs.svg",
    "fireworks.svg",
    "fishaudio.svg",
    "github_copilot.svg",
    "gladia.svg",
    "google_cloud.svg",
    "google_generative_ai.svg",
    "google_vertex_ai.svg",
    "gradium.svg",
    "grok.svg",
    "groq.svg",
    "inworld.png",
    "lmstudio.svg",
    "meta.svg",
    "mistral.svg",
    "modulate.png",
    "moonshot.svg",
    "nari.png",
    "nvidia.svg",
    "ollama.svg",
    "openai.svg",
    "openrouter.svg",
    "pyannote-dark.png",
    "pyannote-light.png",
    "revai.svg",
    "scaleway.svg",
    "siliconflow.svg",
    "smallestai.svg",
    "soniox-dark.png",
    "soniox-light.png",
    "speechmatics.svg",
    "together.svg",
    "unsloth.png",
    "venice.png",
    "wisprflow.png",
    "xai.svg",
    "zai.svg",
    "zoom_scribe.svg",
];

const PICTURES: &[(&str, &[u8])] = &[
    (
        "pictures/app.png",
        include_bytes!("../../assets/pictures/app.png"),
    ),
    (
        "pictures/onboarding.jpg",
        include_bytes!("../../assets/pictures/onboarding.jpg"),
    ),
];

macro_rules! call_apps {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("notification-icons/", $name),
            include_bytes!(concat!(
                "../../../desktop/src-tauri/resources/notification-icons/",
                $name
            ))
            .as_slice(),
        )),*]
    };
}

/// The apps that calls are made with, as the current app shows them.
const CALL_APPS: &[(&str, &[u8])] = call_apps![
    "discord.png",
    "kakaotalk.png",
    "line.png",
    "messenger.png",
    "microsoft-teams.svg",
    "phone.png",
    "signal.png",
    "slack.svg",
    "telegram.png",
    "webex.svg",
    "whatsapp.png",
    "zoom.svg",
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .chain(MARKS)
            .chain(PICTURES)
            .chain(CALL_APPS)
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .chain(MARKS)
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}
