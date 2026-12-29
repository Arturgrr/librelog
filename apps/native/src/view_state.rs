//! What the window remembers of itself, in the `webview-state.json` that the
//! current app keeps, by the same keys and written the same way, so that either
//! app finds what the other left. See `docs/design/native-upgrade.mdx`.

use std::{
    collections::{BTreeMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{App, Global, Pixels, Task, px};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const FILE: &str = "webview-state.json";
/// Of the files that this app reads. A newer one is left as it is.
const VERSION: u32 = 1;
const SAVE_AFTER: Duration = Duration::from_millis(500);

const COLLAPSED: &str = "librelog:collapsed-folders";
const EXPANDED: &str = "librelog:sidebar-expanded";
const LIST_WIDTH: &str = "librelog:list-width";
const LAST_SCREEN: &str = "librelog.last-screen";
/// Of this app only: the current one keeps it where only itself can read.
const CHAT_SHARE: &str = "librelog:chat-panel-share";
const EMOJIS: &str = "librelog.template-picker.recent-emojis";

const LIST_WIDTHS: std::ops::RangeInclusive<f32> = 200.0..=360.0;
const USUAL_LIST_WIDTH: f32 = 252.;
pub const CHAT_SHARES: (f32, f32) = (0.2, 0.5);
const USUAL_CHAT_SHARE: f32 = 0.3;
const MOST_EMOJIS: usize = 24;

type Values = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
struct Kept {
    version: u32,
    values: Values,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{FILE} is of version {0}, a newer one")]
    Newer(u32),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Nothing when there is none, or when it is damaged, which writes it again.
pub fn read(profile: &Path) -> Result<Values, Error> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let bytes = match std::fs::read(profile.join(FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Values::new()),
        Err(error) => return Err(error.into()),
    };
    if let Ok(Version { version }) = serde_json::from_slice(&bytes)
        && version > VERSION
    {
        return Err(Error::Newer(version));
    }
    Ok(serde_json::from_slice::<Kept>(&bytes)
        .map(|kept| kept.values)
        .unwrap_or_default())
}

fn write(profile: &Path, values: &Values) -> Result<(), Error> {
    if read(profile)? == *values {
        return Ok(());
    }
    let kept = Kept {
        version: VERSION,
        values: values.clone(),
    };
    let text = serde_json::to_string_pretty(&kept).map_err(io::Error::from)?;
    Ok(anlg_storage::fs::atomic_write(&profile.join(FILE), &text)?)
}

/// Takes what `from` remembers and this profile doesn't.
pub fn take_from(from: &Path, profile: &Path) -> Result<(), Error> {
    let mut values = read(from)?;
    values.extend(read(profile)?);
    write(profile, &values)
}

/// Where the app was: a screen by the name of the current app's tab, with the
/// note, person or organization that was open.
#[derive(Clone, Debug, PartialEq)]
pub struct LastScreen {
    pub kind: String,
    pub id: Option<String>,
}

pub struct ViewState {
    profile: PathBuf,
    values: Values,
    saving: Option<Task<()>>,
}

impl Global for ViewState {}

pub fn install(profile: &Path, cx: &mut App) {
    let values = read(profile).unwrap_or_else(|error| {
        tracing::warn!(%error, "the window starts as if it was the first time");
        Values::new()
    });
    cx.set_global(ViewState {
        profile: profile.to_owned(),
        values,
        saving: None,
    });
    cx.on_app_quit(|cx| {
        cx.global_mut::<ViewState>().save();
        async {}
    })
    .detach();
}

impl ViewState {
    fn save(&mut self) {
        if self.saving.take().is_none() {
            return;
        }
        if let Err(error) = write(&self.profile, &self.values) {
            tracing::warn!(%error, "could not keep how the window is");
        }
    }

    fn list(&self, key: &str) -> Vec<String> {
        self.values
            .get(key)
            .and_then(|text| serde_json::from_str::<Vec<Value>>(text).ok())
            .into_iter()
            .flatten()
            .filter_map(|item| Some(item.as_str()?.to_owned()))
            .collect()
    }
}

fn state(cx: &App) -> Option<&ViewState> {
    cx.try_global::<ViewState>()
}

fn set(key: &str, value: String, cx: &mut App) {
    if state(cx).is_none_or(|state| state.values.get(key) == Some(&value)) {
        return;
    }
    let saving = cx.spawn(async move |cx| {
        cx.background_executor().timer(SAVE_AFTER).await;
        cx.update(|cx| cx.global_mut::<ViewState>().save());
    });
    let state = cx.global_mut::<ViewState>();
    state.values.insert(key.to_owned(), value);
    state.saving = Some(saving);
}

/// The folders shown closed in the sidebar.
pub fn closed_folders(cx: &App) -> HashSet<String> {
    let paths = state(cx).map(|state| state.list(COLLAPSED));
    paths.into_iter().flatten().collect()
}

pub fn set_closed_folders(paths: &HashSet<String>, cx: &mut App) {
    let mut paths: Vec<_> = paths.iter().collect();
    paths.sort();
    set(COLLAPSED, json!(paths).to_string(), cx);
}

/// Whether the sidebar shows names, and not only icons.
pub fn is_sidebar_wide(cx: &App) -> bool {
    state(cx).is_none_or(|state| state.values.get(EXPANDED).is_none_or(|it| it != "false"))
}

pub fn set_sidebar_wide(wide: bool, cx: &mut App) {
    set(EXPANDED, wide.to_string(), cx);
}

/// The width of the second column.
pub fn list_width(cx: &App) -> Pixels {
    let kept = state(cx).and_then(|state| state.values.get(LIST_WIDTH)?.parse().ok());
    px(kept
        .filter(|width| LIST_WIDTHS.contains(width))
        .unwrap_or(USUAL_LIST_WIDTH))
}

pub fn set_list_width(width: Pixels, cx: &mut App) {
    let width = f32::from(width)
        .clamp(*LIST_WIDTHS.start(), *LIST_WIDTHS.end())
        .round();
    set(LIST_WIDTH, width.to_string(), cx);
}

pub fn last_screen(cx: &App) -> Option<LastScreen> {
    let tab: Value = serde_json::from_str(state(cx)?.values.get(LAST_SCREEN)?).ok()?;
    Some(LastScreen {
        kind: tab["type"].as_str()?.to_owned(),
        id: tab["id"].as_str().map(str::to_owned),
    })
}

pub fn set_last_screen(screen: LastScreen, cx: &mut App) {
    // The rest of what the current app keeps of the same place, such as the tab
    // of a note, stays.
    if last_screen(cx).as_ref() == Some(&screen) {
        return;
    }
    let mut tab = json!({ "type": screen.kind });
    if let Some(id) = screen.id {
        tab["id"] = id.into();
    }
    set(LAST_SCREEN, tab.to_string(), cx);
}

/// The part of the window that the chat takes when it is beside the page.
pub fn chat_share(cx: &App) -> f32 {
    let kept = state(cx).and_then(|state| state.values.get(CHAT_SHARE)?.parse().ok());
    kept.filter(|share| (CHAT_SHARES.0..=CHAT_SHARES.1).contains(share))
        .unwrap_or(USUAL_CHAT_SHARE)
}

pub fn set_chat_share(share: f32, cx: &mut App) {
    set(CHAT_SHARE, format!("{share:.3}"), cx);
}

/// The emojis picked last, by their short codes.
pub fn recent_emojis(cx: &App) -> Vec<String> {
    state(cx).map_or_else(Vec::new, |state| state.list(EMOJIS))
}

pub fn picked_emoji(code: &str, cx: &mut App) {
    let mut codes = recent_emojis(cx);
    codes.retain(|other| other != code);
    codes.insert(0, code.to_owned());
    codes.truncate(MOST_EMOJIS);
    set(EMOJIS, json!(codes).to_string(), cx);
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    const LEFT: &str = r#"{"version":1,"values":{
        "librelog:collapsed-folders":"[\"Work/Old\",\"Home\"]",
        "librelog:sidebar-expanded":"false",
        "librelog:list-width":"300",
        "librelog.last-screen":"{\"type\":\"sessions\",\"id\":\"n1\",\"state\":{\"view\":null}}",
        "librelog.template-picker.recent-emojis":"[\"rocket\",\"thinking_face\"]",
        "librelog:agent-notices-seen":"12"}}"#;

    #[gpui::test]
    fn what_the_current_app_left_is_shown_and_kept_up_to_date(cx: &mut TestAppContext) {
        let profile = tempfile::tempdir().unwrap();
        std::fs::write(profile.path().join(FILE), LEFT).unwrap();
        cx.update(|cx| {
            install(profile.path(), cx);
            assert_eq!(
                closed_folders(cx),
                HashSet::from(["Work/Old".into(), "Home".into()])
            );
            assert!(!is_sidebar_wide(cx));
            assert_eq!(list_width(cx), px(300.));
            let note = LastScreen {
                kind: "sessions".into(),
                id: Some("n1".into()),
            };
            assert_eq!(last_screen(cx), Some(note.clone()));
            assert_eq!(recent_emojis(cx), ["rocket", "thinking_face"]);

            set_last_screen(note, cx);
            set_list_width(px(900.), cx);
            picked_emoji("thinking_face", cx);
        });
        cx.executor().advance_clock(SAVE_AFTER * 2);
        cx.run_until_parked();

        let values = read(profile.path()).unwrap();
        assert_eq!(values[LIST_WIDTH], "360");
        assert_eq!(values[EMOJIS], r#"["thinking_face","rocket"]"#);
        assert_eq!(values["librelog:agent-notices-seen"], "12");
        assert!(values[LAST_SCREEN].contains("state"));
        assert_eq!(values[EXPANDED], "false");
    }

    #[gpui::test]
    fn a_newer_file_is_left_alone_and_a_damaged_one_written_again(cx: &mut TestAppContext) {
        for (left, kept) in [
            (r#"{"version":2,"views":{}}"#, true),
            ("{\"version\":1,", false),
        ] {
            let profile = tempfile::tempdir().unwrap();
            let file = profile.path().join(FILE);
            std::fs::write(&file, left).unwrap();
            cx.update(|cx| {
                install(profile.path(), cx);
                assert_eq!(list_width(cx), px(USUAL_LIST_WIDTH));
                set_list_width(px(210.), cx);
                assert_eq!(list_width(cx), px(210.));
            });
            cx.executor().advance_clock(SAVE_AFTER * 2);
            cx.run_until_parked();
            assert_eq!(std::fs::read_to_string(&file).unwrap() == left, kept);
        }
    }

    #[test]
    fn a_copy_takes_only_what_the_profile_does_not_remember() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(from.path().join(FILE), LEFT).unwrap();
        write(to.path(), &[(LIST_WIDTH.into(), "220".into())].into()).unwrap();
        take_from(from.path(), to.path()).unwrap();
        let values = read(to.path()).unwrap();
        assert_eq!(values[LIST_WIDTH], "220");
        assert_eq!(values[EXPANDED], "false");
    }
}
