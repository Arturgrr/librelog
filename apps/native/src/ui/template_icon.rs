use std::collections::HashMap;

use gpui::{AnyElement, App, Global, Hsla, Pixels, Window, div, prelude::*};

use super::{components::icon, theme::theme};
use crate::store::TemplateIcon;

/// The names templates are stored with, and the icons they show. They are the
/// ones of `apps/desktop/src/templates/template-icon.tsx`.
pub const TEMPLATE_ICONS: &[(&str, &str)] = &[
    ("activity", "Pulse01Icon"),
    ("bar-chart", "ChartBarBigIcon"),
    ("bell", "BellIcon"),
    ("book-open", "BookOpen01Icon"),
    ("brain", "BrainIcon"),
    ("briefcase", "Briefcase01Icon"),
    ("bug", "Bug01Icon"),
    ("building", "Building03Icon"),
    ("calendar", "Calendar03Icon"),
    ("camera", "Camera01Icon"),
    ("chart", "ChartLineData01Icon"),
    ("alert", "AlertCircleIcon"),
    ("clipboard-check", "Task01Icon"),
    ("clock", "Clock01Icon"),
    ("cloud", "CloudIcon"),
    ("code", "CodeIcon"),
    ("coffee", "Coffee01Icon"),
    ("compass", "CompassIcon"),
    ("credit-card", "CreditCardIcon"),
    ("crown", "CrownIcon"),
    ("database", "DatabaseIcon"),
    ("dollar", "DollarSignIcon"),
    ("file-text", "FileTextIcon"),
    ("flag", "Flag01Icon"),
    ("flame", "FireIcon"),
    ("folder", "Folder01Icon"),
    ("globe", "GlobeIcon"),
    ("graduation", "GraduationCapIcon"),
    ("hammer", "HammerIcon"),
    ("handshake", "HandshakeIcon"),
    ("headphones", "HeadphonesIcon"),
    ("heart", "HeartIcon"),
    ("home", "House01Icon"),
    ("image", "Image01Icon"),
    ("key", "Key01Icon"),
    ("landmark", "BankIcon"),
    ("leaf", "Leaf01Icon"),
    ("lightbulb", "LightbulbIcon"),
    ("link", "LinkIcon"),
    ("list-checks", "ListChecksIcon"),
    ("lock", "LockPasswordIcon"),
    ("mail", "Mail01Icon"),
    ("map", "MapIcon"),
    ("megaphone", "Megaphone01Icon"),
    ("message", "MessageCircleIcon"),
    ("messages", "MessageMultiple01Icon"),
    ("mic", "Mic01Icon"),
    ("milestone", "SignpostIcon"),
    ("moon", "MoonIcon"),
    ("music", "MusicNote01Icon"),
    ("notebook-tabs", "NotebookIcon"),
    ("package", "PackageIcon"),
    ("palette", "PaletteIcon"),
    ("paperclip", "PaperclipIcon"),
    ("pen", "PencilLineIcon"),
    ("phone", "PhoneIcon"),
    ("pie-chart", "PieChartIcon"),
    ("plane", "Airplane01Icon"),
    ("presentation", "Presentation01Icon"),
    ("puzzle", "PuzzleIcon"),
    ("rocket", "RocketIcon"),
    ("scale", "BalanceScaleIcon"),
    ("search", "Search01Icon"),
    ("settings", "Settings02Icon"),
    ("shield", "ShieldCheckIcon"),
    ("shopping", "ShoppingBag01Icon"),
    ("sparkles", "SparkleIcon"),
    ("kanban", "KanbanIcon"),
    ("star", "StarIcon"),
    ("stethoscope", "StethoscopeIcon"),
    ("sun", "Sun01Icon"),
    ("target", "Target01Icon"),
    ("trending", "TrendingUpIcon"),
    ("trophy", "TrophyIcon"),
    ("user-search", "UserSearch01Icon"),
    ("users", "UsersIcon"),
    ("video", "Video01Icon"),
    ("wrench", "Wrench01Icon"),
    ("zap", "ZapIcon"),
];

pub fn template_icon(template: &TemplateIcon, size: Pixels, window: &Window) -> AnyElement {
    match template {
        TemplateIcon::Emoji { value: emoji } => div()
            .flex_shrink_0()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .text_size(size * 0.9)
            .child(emoji.clone())
            .into_any_element(),
        TemplateIcon::Icon { value: name, color } => {
            let color = color_of(color).unwrap_or(theme(window).icon_muted);
            icon(asset(name), size, color).into_any_element()
        }
    }
}

/// The icons that were chosen for folders, by their paths. The library sets it.
#[derive(Default)]
pub struct FolderIcons(pub HashMap<String, TemplateIcon>);

impl Global for FolderIcons {}

/// The icon that was chosen for a folder, or the usual one in `color`.
#[derive(IntoElement)]
pub struct FolderIcon {
    path: String,
    size: Pixels,
    color: Hsla,
}

pub fn folder_icon(path: impl Into<String>, size: Pixels, color: Hsla) -> FolderIcon {
    FolderIcon {
        path: path.into(),
        size,
        color,
    }
}

impl RenderOnce for FolderIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let chosen = cx
            .try_global::<FolderIcons>()
            .and_then(|icons| icons.0.get(&self.path));
        match chosen {
            Some(chosen) => template_icon(chosen, self.size, window),
            None => icon("Folder01Icon", self.size, self.color).into_any_element(),
        }
    }
}

pub fn asset(name: &str) -> &'static str {
    TEMPLATE_ICONS
        .iter()
        .find(|(known, _)| *known == name)
        .map_or("NotebookIcon", |(_, asset)| asset)
}

/// `#808080`, the only form templates keep.
pub fn color_of(text: &str) -> Option<Hsla> {
    let digits = text.strip_prefix('#').filter(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some(gpui::rgb(value).into())
}
