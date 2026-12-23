//! Who is on a call and who is speaking, as the call app's own window shows it.
//!
//! The Slack and Google Meet adapters are ported from Hex
//! (`src/meeting/speakers/{slack,meet}.rs`, MIT, Copyright (c) 2026
//! Christopher Langton, revision f813fc6ae4ea7b87bb15c63630559a686f65324e).
//! They read the class names those apps give a participant's tile, so an
//! update of the app can leave them seeing nobody. That is all that happens
//! then: a reading is only evidence, and nothing here touches the recording.
//!
//! A platform module finds the tiles ([`CallNode`]); [`observe`] is pure.

use std::time::{Duration, Instant};

use super::MeetingPlatform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod ocr;
#[cfg(target_os = "windows")]
mod windows;

pub use ocr::{RecognizedLine, WindowTextReader, set_window_text_reader};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CallPerson {
    /// As the app shows it, not cleaned. Empty when it showed no name.
    pub name: String,
    pub is_self: bool,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CallSpeakerReading {
    /// The app's participants could be found at all.
    pub seen: bool,
    pub people: Vec<CallPerson>,
    /// Index in `people` of the one person marked as speaking.
    pub speaking: Option<u32>,
    pub elapsed_ms: u32,
}

/// One element below a participant's tile.
#[derive(Debug, Clone, Default)]
pub(super) struct CallNode {
    dom_id: Option<String>,
    classes: Vec<String>,
    label: Option<String>,
    /// Text drawn on screen.
    text: Option<String>,
    children: Vec<CallNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CallApp {
    Slack,
    Meet,
    Zoom,
}

impl CallApp {
    fn of(platform: &MeetingPlatform) -> Option<Self> {
        match platform {
            MeetingPlatform::Slack => Some(Self::Slack),
            MeetingPlatform::GoogleMeet => Some(Self::Meet),
            MeetingPlatform::Zoom => Some(Self::Zoom),
            _ => None,
        }
    }

    /// Whether an element is a participant's tile. Its children are read apart.
    fn is_tile(self, node: &CallNode) -> bool {
        match self {
            Self::Slack => {
                node.has_class(slack::TILE)
                    || node
                        .dom_id
                        .as_deref()
                        .is_some_and(|id| id.starts_with(slack::TILE_ID))
            }
            Self::Meet => node.has_class(meet::TILE) || node.has_class(meet::OWN_TILE),
            Self::Zoom => zoom_tile_name(node).is_some(),
        }
    }
}

impl CallNode {
    fn has_class(&self, class: &str) -> bool {
        self.classes.iter().any(|own| own == class)
    }

    fn any(&self, test: &impl Fn(&CallNode) -> bool) -> bool {
        test(self) || self.children.iter().any(|child| child.any(test))
    }

    fn first<T>(&self, find: &impl Fn(&CallNode) -> Option<T>) -> Option<T> {
        find(self).or_else(|| self.children.iter().find_map(|child| child.first(find)))
    }

    /// The first text drawn below the first element of `class` that has any.
    fn text_below(&self, class: &str) -> Option<String> {
        self.first(&|node| {
            node.has_class(class)
                .then(|| {
                    node.first(&|inner| inner.text.clone().filter(|text| !text.trim().is_empty()))
                })
                .flatten()
        })
    }
}

mod slack {
    pub(super) const TILE: &str = "p-huddle_peer_tile";
    pub(super) const NAME: &str = "p-huddle_peer_tile__name_overlay";
    pub(super) const SPEAKING: &str = "p-huddle_peer_tile__overlay--active_speaker";
    pub(super) const TILE_ID: &str = "huddle-grid-gridcell-";
    pub(super) const OWN_TILE_ID: &str = "huddle-grid-gridcell-self_";
}

mod meet {
    pub(super) const TILE: &str = "dkjMxf";
    pub(super) const OWN_TILE: &str = "Gt2yUd";
    pub(super) const REMOTE: &str = "iPFm3e";
    pub(super) const LOCAL: &str = "eQJ1qd";
    pub(super) const NAME: &str = "XEazBc";
    pub(super) const SPEAKING: &str = "kssMZb";
}

/// Zoom labels a tile "Video render Ada Lovelace, Computer audio unmuted".
fn zoom_tile_name(node: &CallNode) -> Option<&str> {
    let label = node.label.as_deref()?.trim();
    let shown = label.strip_prefix("Video render ")?;
    let name = shown
        .rsplit_once(", Computer audio")
        .or_else(|| shown.split_once(", "))?;
    let name = name.0.trim();
    (!name.is_empty()).then_some(name)
}

struct Seen {
    key: String,
    name: Option<String>,
    is_self: bool,
}

fn person(app: CallApp, tile: &CallNode) -> Option<Seen> {
    match app {
        CallApp::Slack => {
            let id = tile.dom_id.as_deref()?;
            let user = id
                .strip_prefix(slack::TILE_ID)
                .and_then(|rest| rest.rsplit_once('_'))
                .map(|(_, user)| user)
                .filter(|user| !user.trim().is_empty())
                .unwrap_or(id);
            let name = tile.text_below(slack::NAME).or_else(|| {
                let label = tile.label.as_deref()?.trim().strip_prefix("View ")?;
                ["'s profile", "\u{2019}s profile"]
                    .into_iter()
                    .find_map(|ending| label.strip_suffix(ending))
                    .map(str::to_owned)
            });
            Some(Seen {
                key: user.to_owned(),
                name,
                is_self: id.starts_with(slack::OWN_TILE_ID),
            })
        }
        CallApp::Meet => {
            let is_self = tile.has_class(meet::OWN_TILE) || tile.has_class(meet::LOCAL);
            let name = tile.text_below(meet::NAME);
            match (is_self, tile.has_class(meet::REMOTE)) {
                (true, false) => Some(Seen {
                    key: "\0self".into(),
                    name,
                    is_self: true,
                }),
                (false, true) => Some(Seen {
                    key: name.clone()?,
                    name,
                    is_self: false,
                }),
                _ => None,
            }
        }
        CallApp::Zoom => {
            let name = zoom_tile_name(tile)?.to_owned();
            Some(Seen {
                key: name.clone(),
                name: Some(name),
                is_self: false,
            })
        }
    }
}

/// What the tiles show. One remote person marked is the speaker, even while
/// the user's own tile is marked too; two are nobody.
fn observe(app: CallApp, tiles: &[CallNode]) -> CallSpeakerReading {
    let mut seen: Vec<(Seen, bool)> = Vec::new();
    let mut unknown_speaker = false;
    for tile in tiles {
        let marked = match app {
            CallApp::Slack => tile.any(&|node| node.has_class(slack::SPEAKING)),
            CallApp::Meet => tile.any(&|node| node.has_class(meet::SPEAKING)),
            CallApp::Zoom => false,
        };
        let Some(found) = person(app, tile) else {
            unknown_speaker |= marked;
            continue;
        };
        match seen.iter_mut().find(|(known, _)| known.key == found.key) {
            Some((known, speaking)) => {
                known.is_self |= found.is_self;
                known.name = known.name.take().or(found.name);
                *speaking |= marked;
            }
            None => seen.push((found, marked)),
        }
    }
    let marked = |own: bool| {
        seen.iter()
            .enumerate()
            .filter(|(_, (person, speaking))| *speaking && person.is_self == own)
            .map(|(index, _)| index as u32)
            .collect::<Vec<_>>()
    };
    let speaking = match (
        unknown_speaker,
        marked(false).as_slice(),
        marked(true).as_slice(),
    ) {
        (false, [only], _) | (false, [], [only]) => Some(*only),
        _ => None,
    };
    CallSpeakerReading {
        seen: !seen.is_empty(),
        people: seen
            .into_iter()
            .map(|(person, _)| CallPerson {
                name: person.name.unwrap_or_default(),
                is_self: person.is_self,
            })
            .collect(),
        speaking,
        elapsed_ms: 0,
    }
}

/// A read of tiles already found gives up after this.
const LOOK_BUDGET: Duration = Duration::from_millis(600);
/// Finding the tiles walks the whole window, so it may take longer, and is
/// repeated only now and then to catch people joining.
const FIND_BUDGET: Duration = Duration::from_millis(2_500);
const FIND_AGAIN: Duration = Duration::from_secs(10);
/// With nobody found, how long before the window is walked again.
const FIND_AFTER_NONE: Duration = Duration::from_secs(5);

/// Tiles found before, so most readings touch only them.
struct Found<T> {
    app_id: String,
    call: CallApp,
    tiles: Vec<T>,
    at: Instant,
}

/// Keeps found tiles between readings. `find` walks the window; `read` reads
/// one tile again and returns nothing once it is gone.
struct TileCache<T>(Option<Found<T>>);

impl<T> TileCache<T> {
    fn look(
        &mut self,
        app_id: &str,
        call: CallApp,
        find: impl FnOnce(Instant) -> Vec<T>,
        read: impl Fn(&T, Instant) -> Option<CallNode>,
    ) -> Vec<CallNode> {
        let started = Instant::now();
        if let Some(found) = self
            .0
            .as_ref()
            .filter(|found| found.app_id == app_id && found.call == call)
        {
            let age = found.at.elapsed();
            if found.tiles.is_empty() && age < FIND_AFTER_NONE {
                return Vec::new();
            }
            if !found.tiles.is_empty() && age < FIND_AGAIN {
                let deadline = started + LOOK_BUDGET;
                let nodes = found
                    .tiles
                    .iter()
                    .map(|tile| read(tile, deadline).filter(|node| call.is_tile(node)))
                    .collect::<Option<Vec<_>>>();
                if let Some(nodes) = nodes {
                    return nodes;
                }
                // Too slow is not a reason to walk the whole window.
                if Instant::now() >= deadline {
                    return Vec::new();
                }
            }
        }
        let tiles = find(started + FIND_BUDGET);
        let deadline = Instant::now() + LOOK_BUDGET;
        let (tiles, nodes): (Vec<_>, Vec<_>) = tiles
            .into_iter()
            .filter_map(|tile| read(&tile, deadline).map(|node| (tile, node)))
            .unzip();
        self.0 = Some(Found {
            app_id: app_id.to_owned(),
            call,
            tiles,
            at: Instant::now(),
        });
        nodes
    }
}

/// Reads who is on the call `app_id` holds and who is speaking. Bounded in
/// time and meant for a thread of its own: accessibility calls block.
pub fn read_call_speakers(app_id: &str, platform: &MeetingPlatform) -> CallSpeakerReading {
    let started = Instant::now();
    let Some(call) = CallApp::of(platform) else {
        return CallSpeakerReading::default();
    };
    #[cfg(target_os = "macos")]
    let tiles = macos::tiles(app_id, call);
    #[cfg(target_os = "windows")]
    let tiles = windows::tiles(app_id, call);
    #[cfg(target_os = "linux")]
    let tiles = linux::tiles(app_id, call);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let tiles = Vec::new();

    let mut reading = observe(call, &tiles);
    if reading.speaking.is_none() && call == CallApp::Zoom {
        ocr::add_talking(app_id, &mut reading);
    }
    reading.elapsed_ms = started.elapsed().as_millis().try_into().unwrap_or(u32::MAX);
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(classes: &[&str], children: Vec<CallNode>) -> CallNode {
        CallNode {
            classes: classes.iter().map(|class| class.to_string()).collect(),
            children,
            ..Default::default()
        }
    }

    fn text(shown: &str) -> CallNode {
        CallNode {
            text: Some(shown.into()),
            ..Default::default()
        }
    }

    fn huddle_tile(id: &str, name: &str, speaking: bool) -> CallNode {
        let mut children = vec![node(&[slack::NAME], vec![text(name)])];
        if speaking {
            children.push(node(&["other", slack::SPEAKING], vec![]));
        }
        CallNode {
            dom_id: Some(id.into()),
            ..node(&[slack::TILE], children)
        }
    }

    #[test]
    fn a_huddle_names_the_one_remote_person_marked_even_while_you_are_too() {
        let reading = observe(
            CallApp::Slack,
            &[
                huddle_tile("huddle-grid-gridcell-self_U1", "Me", true),
                huddle_tile("huddle-grid-gridcell-peer_U2", "Ana", true),
                huddle_tile("huddle-grid-gridcell-peer_U3", "Bruno", false),
            ],
        );
        assert_eq!(reading.speaking, Some(1));
        assert_eq!(
            reading
                .people
                .iter()
                .map(|person| (person.name.as_str(), person.is_self))
                .collect::<Vec<_>>(),
            [("Me", true), ("Ana", false), ("Bruno", false)]
        );
    }

    #[test]
    fn two_remote_people_or_an_unknown_tile_marked_is_nobody() {
        let ana = huddle_tile("huddle-grid-gridcell-peer_U2", "Ana", true);
        let bruno = huddle_tile("huddle-grid-gridcell-peer_U3", "Bruno", true);
        let mut unknown = huddle_tile("", "?", true);
        unknown.dom_id = None;
        assert_eq!(
            observe(CallApp::Slack, &[ana.clone(), bruno]).speaking,
            None
        );
        assert_eq!(observe(CallApp::Slack, &[ana, unknown]).speaking, None);
        assert!(!observe(CallApp::Slack, &[]).seen);
    }

    #[test]
    fn meet_joins_the_tiles_of_one_person_and_knows_your_own() {
        let tile = |kind: &str, name: &str, speaking: bool| {
            let mut children = vec![node(&[meet::NAME], vec![node(&[], vec![text(name)])])];
            if speaking {
                children.push(node(&[meet::SPEAKING], vec![]));
            }
            node(&[meet::TILE, kind], children)
        };
        let reading = observe(
            CallApp::Meet,
            &[
                tile(meet::LOCAL, "Me", false),
                tile(meet::REMOTE, "Ana", false),
                tile(meet::REMOTE, "Ana", true),
            ],
        );
        assert_eq!(reading.people.len(), 2);
        assert!(reading.people[0].is_self);
        assert_eq!(reading.speaking, Some(1));
    }

    #[test]
    fn zoom_shows_who_is_there_but_not_who_speaks() {
        let tile = CallNode {
            label: Some("Video render Lovelace, Ada, Computer audio unmuted".into()),
            ..Default::default()
        };
        assert!(CallApp::Zoom.is_tile(&tile));
        let reading = observe(CallApp::Zoom, &[tile]);
        assert_eq!(reading.people[0].name, "Lovelace, Ada");
        assert_eq!(reading.speaking, None);
    }

    #[test]
    fn found_tiles_are_read_again_without_walking_the_window() {
        let mut cache = TileCache(None);
        let walks = std::cell::Cell::new(0);
        let tile = huddle_tile("huddle-grid-gridcell-peer_U2", "Ana", false);
        let look = |cache: &mut TileCache<u8>, alive: bool| {
            cache
                .look(
                    "slack",
                    CallApp::Slack,
                    |_| {
                        walks.set(walks.get() + 1);
                        vec![1]
                    },
                    |_, _| alive.then(|| tile.clone()),
                )
                .len()
        };
        assert_eq!(look(&mut cache, true), 1);
        assert_eq!(look(&mut cache, true), 1);
        assert_eq!(walks.get(), 1);
        // The tile is gone: the window is walked again.
        assert_eq!(look(&mut cache, false), 0);
        assert_eq!(walks.get(), 2);
    }
}
