//! The apps that carry a call, with the names and the icons people know.

use std::collections::HashSet;

use anlg_meeting_detect::detect::{InstalledApp, MeetingAccessibilityInspection, MeetingPlatform};
use gpui::SharedString;

use crate::i18n::{fill, plural, tr};

const BROWSERS: &[&str] = &[
    "at.studio.AsideBrowser",
    "app.zen-browser.zen",
    "ai.perplexity.comet",
    "com.apple.Safari",
    "com.apple.SafariTechnologyPreview",
    "com.browseros.BrowserOS",
    "com.brave.Browser",
    "com.brave.Browser.beta",
    "com.brave.Browser.nightly",
    "com.brave.Browser.origin",
    // Windows names a browser on the microphone after its executable.
    "brave",
    "com.duckduckgo.macos.browser",
    "chrome",
    "comet",
    "chromium",
    "chromium-browser",
    "com.google.Chrome",
    "com.google.Chrome.canary",
    "firefox",
    "google-chrome",
    "google-chrome-beta",
    "google-chrome-stable",
    "microsoft-edge",
    "msedge",
    "helium",
    "com.kagi.kagimacOS",
    "com.kagi.kagimacOS.RC",
    "com.microsoft.edgemac",
    "com.microsoft.edgemac.Beta",
    "com.microsoft.edgemac.Canary",
    "com.microsoft.edgemac.Dev",
    "com.operasoftware.Opera",
    "com.operasoftware.OperaDeveloper",
    "com.operasoftware.OperaGX",
    "com.operasoftware.OperaNext",
    "opera",
    "com.nousresearch.hermes",
    "com.sigmaos.sigmaos.macos",
    "com.vivaldi.Vivaldi",
    "vivaldi",
    "company.thebrowser.Browser",
    "company.thebrowser.dia",
    "net.imput.helium",
    "net.mullvad.mullvadbrowser",
    "net.waterfox.waterfox",
    "org.chromium.Chromium",
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "org.mozilla.librewolf",
    "org.mozilla.nightly",
    "org.torproject.torbrowser",
    "zen",
];

struct Known {
    ids: &'static [&'static str],
    names: &'static [&'static str],
    name: &'static str,
    /// The file of its icon.
    icon: Option<&'static str>,
    /// It is the name of a service for meetings.
    is_platform: bool,
}

const KNOWN: &[Known] = &[
    Known {
        ids: &[
            "/usr/libexec/avconferenced",
            "com.apple.avconferenced",
            "com.apple.TelephonyUtilities",
            "com.apple.TelephonyUtilities.callservicesd",
            // macOS 26 answers calls from the FaceTime alert in the Phone app.
            "com.apple.mobilephone",
        ],
        names: &[
            "av capture",
            "avcapture",
            "avconferenced",
            "iphone call",
            "phone",
        ],
        name: "iPhone Call",
        icon: Some("phone.png"),
        is_platform: false,
    },
    Known {
        ids: &["com.apple.FaceTime"],
        names: &["facetime"],
        name: "FaceTime",
        icon: None,
        is_platform: false,
    },
    Known {
        ids: &["us.zoom.xos", "zoom", "Zoom.exe"],
        names: &["zoom", "zoom helper", "zoom workplace"],
        name: "Zoom",
        icon: Some("zoom.svg"),
        is_platform: true,
    },
    Known {
        ids: &[
            "com.microsoft.teams",
            "com.microsoft.teams2",
            "com.microsoft.teams2.helper",
            "com.microsoft.teams.helper",
            "ms-teams",
            "teams",
            "teams-for-linux",
        ],
        names: &[
            "microsoft teams",
            "microsoft teams helper",
            "microsoft teams (work or school)",
            "microsoft teams (work or school) helper",
            "msteams",
            "teams",
            "teams helper",
        ],
        name: "Microsoft Teams",
        icon: Some("microsoft-teams.svg"),
        is_platform: true,
    },
    Known {
        ids: &[
            "Cisco-Systems.Spark",
            "com.cisco.webex",
            "com.cisco.webexmeetingsapp",
            // Windows: the Webex app's media host and Webex Meetings' process.
            "ciscocollabhost",
            "atmgr",
        ],
        names: &["cisco webex", "webex", "webex helper", "webex meetings"],
        name: "Webex",
        icon: Some("webex.svg"),
        is_platform: true,
    },
    Known {
        ids: &[
            "com.slack.Slack",
            "com.tinyspeck.slackmacgap",
            "slack",
            "slack-desktop",
            "Slack.exe",
        ],
        names: &["slack", "slack helper"],
        name: "Slack",
        icon: Some("slack.svg"),
        is_platform: true,
    },
    Known {
        ids: &["com.kakao.KakaoTalkMac"],
        names: &["kakaotalk", "kakaotalk helper"],
        name: "KakaoTalk",
        icon: Some("kakaotalk.png"),
        is_platform: true,
    },
    Known {
        ids: &["net.whatsapp.WhatsApp", "whatsapp.root"],
        names: &["whatsapp", "whatsapp helper"],
        name: "WhatsApp",
        icon: Some("whatsapp.png"),
        is_platform: true,
    },
    Known {
        ids: &["com.hnc.Discord", "com.discordapp.Discord"],
        names: &["discord", "discord helper"],
        name: "Discord",
        icon: Some("discord.png"),
        is_platform: true,
    },
    Known {
        ids: &["org.whispersystems.signal-desktop"],
        names: &["signal", "signal helper"],
        name: "Signal",
        icon: Some("signal.png"),
        is_platform: true,
    },
    Known {
        ids: &["ru.keepcoder.Telegram", "ru.keepcoder.TelegramLite"],
        names: &["telegram", "telegram helper", "telegram lite"],
        name: "Telegram",
        icon: Some("telegram.png"),
        is_platform: true,
    },
    Known {
        ids: &["jp.naver.line.mac"],
        names: &["line", "line helper"],
        name: "LINE",
        icon: Some("line.png"),
        is_platform: true,
    },
    Known {
        ids: &["com.facebook.archon"],
        names: &["messenger", "messenger helper"],
        name: "Messenger",
        icon: Some("messenger.png"),
        is_platform: true,
    },
];

/// The apps whose calls can be recorded without asking: the key that is stored
/// and the name.
pub const RECORDED: &[(&str, &str)] = &[
    ("zoom", "Zoom"),
    ("googleMeet", "Google Meet"),
    ("microsoftTeams", "Microsoft Teams"),
    ("slack", "Slack"),
    ("webex", "Webex"),
    ("discord", "Discord"),
    ("facetime", "FaceTime"),
];

fn known(app: &InstalledApp) -> Option<&'static Known> {
    let name = app.name.trim().to_lowercase();
    KNOWN
        .iter()
        .find(|known| known.names.contains(&&*name))
        .or_else(|| KNOWN.iter().find(|known| known.ids.contains(&&*app.id)))
}

pub fn is_browser(id: &str) -> bool {
    BROWSERS.contains(&id)
}

pub fn carries_calls(app: &InstalledApp) -> bool {
    is_browser(&app.id) || known(app).is_some()
}

pub fn name_of(app: &InstalledApp) -> &str {
    known(app).map_or(&app.name, |known| known.name)
}

/// The meeting service an app belongs to.
pub fn platform_of(app: &InstalledApp) -> Option<&'static str> {
    known(app)
        .filter(|known| known.is_platform)
        .map(|known| known.name)
}

pub fn icon_of(app: &InstalledApp) -> Option<SharedString> {
    let file = known(app)?.icon?;
    Some(format!("notification-icons/{file}").into())
}

/// Those that can be told apart from others, once each.
pub fn told_apart(apps: Vec<InstalledApp>) -> Vec<InstalledApp> {
    let mut seen = HashSet::new();
    let mut apps = apps;
    apps.retain(|app| {
        !app.id.is_empty() && !app.id.starts_with("pid:") && seen.insert(app.id.clone())
    });
    apps
}

/// Asks whether to forget about these apps.
pub fn ignore_text(apps: &[InstalledApp]) -> SharedString {
    let name = |at: usize| apps.get(at).map_or("", |app| name_of(app).trim());
    let (first, second) = (name(0), name(1));
    if first.is_empty() {
        return if apps.len() == 1 {
            tr("Ignore this app?")
        } else {
            tr("Ignore these apps?")
        };
    }
    match apps.len() {
        1 => fill(tr("Ignore {firstName}?"), "firstName", first),
        2 if !second.is_empty() => {
            let text = fill(
                tr("Ignore {firstName} and {secondName}?"),
                "firstName",
                first,
            );
            fill(text, "secondName", second)
        }
        many => {
            let text = tr(
                "{otherAppCount, plural, one {Ignore {firstName} and # other app?} other {Ignore {firstName} and # other apps?}}",
            );
            plural(fill(text, "firstName", first), many - 1)
        }
    }
}

fn web_key(platform: &MeetingPlatform) -> Option<&'static str> {
    Some(match platform {
        MeetingPlatform::Zoom => "zoom",
        MeetingPlatform::GoogleMeet => "googleMeet",
        MeetingPlatform::MicrosoftTeams => "microsoftTeams",
        MeetingPlatform::Slack => "slack",
        MeetingPlatform::Webex => "webex",
        MeetingPlatform::Discord => "discord",
        MeetingPlatform::Unknown => return None,
    })
}

/// Whether the windows show a call, and leave no doubt about it.
pub fn shows_call(inspection: &MeetingAccessibilityInspection) -> bool {
    inspection.active_call
        && inspection.accessibility_trusted
        && inspection.platform != MeetingPlatform::Unknown
        && inspection
            .window_title
            .as_deref()
            .is_some_and(|title| !title.trim().is_empty())
        && !inspection.warnings.iter().any(|warning| {
            let warning = warning.to_lowercase();
            ["ambiguous", "incomplete", "no uniquely validated"]
                .iter()
                .any(|doubt| warning.contains(doubt))
        })
}

/// The windows are looked at only when a browser could hold a chosen call.
pub fn needs_a_look(apps: &[InstalledApp], chosen: &[String]) -> bool {
    chosen.iter().any(|key| key != "facetime") && apps.iter().any(|app| is_browser(&app.id))
}

/// The first app with a call the person chose to always record, and its name. A
/// browser counts only when one of its windows shows that call, so a voice memo
/// or a dictation site never starts a recording.
pub fn to_record<'a>(
    apps: &'a [InstalledApp],
    chosen: &[String],
    inspections: &[MeetingAccessibilityInspection],
) -> Option<(&'a InstalledApp, &'static str)> {
    let is_chosen = |key: &str| chosen.iter().any(|it| it == key);
    apps.iter().find_map(|app| {
        let entry = if is_browser(&app.id) {
            let key = inspections
                .iter()
                .filter(|it| it.app.id == app.id && shows_call(it))
                .find_map(|it| web_key(&it.platform).filter(|key| is_chosen(key)))?;
            RECORDED.iter().find(|(it, _)| *it == key)
        } else {
            let name = name_of(app);
            RECORDED
                .iter()
                .find(|(key, it)| *it == name && is_chosen(key))
        };
        entry.map(|(_, name)| (app, *name))
    })
}
