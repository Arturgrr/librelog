//! Every insertion, a dictation's or paste-last's, reads the focus and
//! inserts at it inside one lane, one at a time, in the order they asked.
//!
//! Reading the focus is not free of side effects everywhere. On macOS it
//! replaces the one pending insertion token, so a read while another
//! insertion waits (for the shortcut's keys to be released, up to two
//! seconds) makes that insertion fail. Windows and Linux identify the focused
//! field and refuse one that changed since it was read, so a target read
//! when a dictation started fails once you move on. Two Linux insertions at
//! once would also read the same caret. So a target is read right before its
//! own insertion, inside the lane, and the check when a capture starts runs
//! only while the lane is idle: it never waits for an insertion, so the
//! microphone opens at once, and never disturbs one.

pub mod field;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac_live;
mod output;
mod screen;
#[cfg(target_os = "linux")]
pub use linux::{copy_file, finish_live_typing, set_data_dir, type_live};
#[cfg(target_os = "linux")]
pub(crate) use linux::{focused_field, x11_activate, x11_active_window, x11_session};
#[cfg(target_os = "macos")]
pub use mac_live::{finish as finish_live_typing, update as type_live};
pub use output::{InsertMethod, InsertionOptions, set as set_options};
#[cfg(any(test, target_os = "windows"))]
mod terminal;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(crate) use windows::{foreground_page_url, foreground_title};

use std::future::Future;
use std::time::Duration;

use tokio::sync::Mutex;

use anlg_dictation_core::modes::app_key;

use crate::return_to_app::ReturnTarget;

static LANE: Mutex<()> = Mutex::const_new(());

/// Everything Librelog inserts or erases but what it types live into a canvas editor, such as an
/// earlier dictation, which changes the text typed live as much as the person would.
#[cfg(any(target_os = "linux", target_os = "macos"))]
static OTHER_INSERTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn note_insertion() {
    OTHER_INSERTIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn other_insertions() -> u64 {
    OTHER_INSERTIONS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Whether live typing's `held` token is of a page that was reloaded since: a token names its page,
/// then the dictation. Nothing will finish that dictation any more.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn page_is_gone(held: &str, token: &str) -> bool {
    let page = |token: &str| token.split_once('/').map(|(page, _)| page.to_owned());
    matches!((page(held), page(token)), (Some(held), Some(now)) if held != now)
}

/// How a dictation's live typing ended.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LiveTypingEnd {
    /// The field holds the finished text, so it needs no other insertion.
    pub placed: bool,
    /// Otherwise, how much of it still has to be inserted: all of it, or what follows the words
    /// left in the field because someone typed or moved on meanwhile.
    pub rest: Option<String>,
}

impl LiveTypingEnd {
    /// How keys typed into a canvas editor for `text` ended.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn typed(ended: anlg_dictation_core::live_canvas::Ended, text: Option<&str>) -> Self {
        use anlg_dictation_core::live_canvas::Ended;
        match ended {
            Ended::Placed => Self {
                placed: true,
                rest: None,
            },
            Ended::Rest(rest) => Self {
                placed: false,
                rest: text.map(|_| rest),
            },
        }
    }

    /// Nothing of `text` is in the field.
    pub fn untouched(text: Option<String>) -> Self {
        Self {
            placed: false,
            rest: text,
        }
    }
}

/// A macOS paste puts the text on the clipboard and posts Command-V, and the
/// app reads the clipboard a moment later; an insertion holds the lane until
/// then so the next one never replaces the text first, but no longer than
/// this, for an app that ignores the paste. It returns only afterwards, so a
/// dictation that waits for a capture to end checks right before its own
/// turn. Linux pastes the same way when AT-SPI cannot set the text, and
/// restores the clipboard before its insertion returns. Elsewhere text is
/// typed or set in place, in order.
const PASTE_READ_TIMEOUT: Duration = Duration::from_secs(3);

/// The most a dictation or paste-last inserts: hours of speech, well within what a paste or an
/// Accessibility edit takes at once.
const MAX_INSERT_BYTES: usize = 2_000_000;

/// Refuses text no insertion should be asked for.
pub fn insertable(text: &str) -> Result<(), String> {
    if text.contains('\0') {
        return Err("Dictation text contains an unsupported NUL character".into());
    }
    if text.is_empty() {
        return Err("Dictation text is empty".into());
    }
    if text.len() > MAX_INSERT_BYTES {
        return Err(
            "This dictation is too long to insert. Copy your last dictation from Settings > Dictation."
                .into(),
        );
    }
    Ok(())
}

/// Fails when text could not go where the focus is now; passes without
/// looking while an insertion is in flight.
pub async fn check() -> Result<(), String> {
    check_in(&LANE, &Native).await
}

/// Inserts `text` where the focus is when its turn comes.
pub async fn insert(text: String) -> Result<(), String> {
    insert_in(&LANE, &Native, text).await
}

/// Inserts `text` into `return_to`'s app, brought back to the front first if another took it.
pub async fn insert_into(text: String, return_to: ReturnTarget) -> Result<(), String> {
    let turn = Turn {
        send: None,
        return_to: Some(&return_to),
        needs_field: false,
    };
    prepared_insert_in(&LANE, &Native, turn, std::future::ready(Ok(text)))
        .await
        .map(drop)
}

/// How long after a dictation lands Return waits, so an app that reads a paste a moment later
/// (Electron, browsers) does not see Return first and send an empty message.
const SEND_SETTLE: Duration = Duration::from_millis(150);

/// Pressing Return once a dictation is in, so a chat or a coding agent sends it.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SendAfterInsert {
    /// App names or bundle ids (executables on Windows and Linux) where it sends, matched
    /// case-insensitively; empty sends in every app.
    pub apps: Vec<String>,
    /// How long Return waits once the text is in, so [`cancel_send`] can still keep it from
    /// going, as after a spoken send phrase; none presses it as soon as the app read the text.
    #[serde(default)]
    pub delay_ms: u32,
    /// The key that sends: Return, or Command+Return on macOS and Control+Return elsewhere for
    /// apps where Return only adds a line.
    #[serde(default)]
    pub key: SendKey,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum SendKey {
    #[default]
    Return,
    ModifiedReturn,
}

/// The Returns delayed sends will press, from the moment their insertion asks for its turn, so
/// a cancel that comes before the text is even in still counts.
static PENDING_SENDS: std::sync::Mutex<Vec<tokio_util::sync::CancellationToken>> =
    std::sync::Mutex::new(Vec::new());

fn pending_sends() -> std::sync::MutexGuard<'static, Vec<tokio_util::sync::CancellationToken>> {
    PENDING_SENDS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// Keeps every delayed send not yet pressed from pressing Return; the text stays in.
pub fn cancel_send() {
    for pending in pending_sends().drain(..) {
        pending.cancel();
    }
}

/// A delayed send's Return, listed for [`cancel_send`] until its insertion ends.
struct PendingSend(tokio_util::sync::CancellationToken);

impl PendingSend {
    fn new() -> Self {
        let token = tokio_util::sync::CancellationToken::new();
        pending_sends().push(token.clone());
        Self(token)
    }

    /// Waits `delay`; false when the send was cancelled before or meanwhile.
    async fn wait(&self, delay: Duration) -> bool {
        tokio::select! {
            biased;
            _ = self.0.cancelled() => false,
            _ = tokio::time::sleep(delay) => true,
        }
    }
}

impl Drop for PendingSend {
    fn drop(&mut self) {
        self.0.cancel();
        pending_sends().retain(|pending| !pending.is_cancelled());
    }
}

impl SendAfterInsert {
    /// Whether a dictation into `app` sends. With apps listed, an app that can't be told never
    /// does, and Librelog's own windows, `own`, never do: Return there could send a chat
    /// message or submit a form nobody meant to.
    fn allows(&self, app: Option<&crate::target_app::TargetApp>, own: Option<&str>) -> bool {
        if let (Some(app), Some(own)) = (app, own)
            && app
                .id
                .as_deref()
                .is_some_and(|id| app_key(id) == app_key(own))
        {
            return false;
        }
        if self.apps.is_empty() {
            return true;
        }
        let Some(app) = app else {
            return false;
        };
        let names = [Some(app.name.as_str()), app.id.as_deref()];
        self.apps
            .iter()
            .map(|listed| app_key(listed))
            .any(|listed| {
                !listed.is_empty() && names.iter().flatten().any(|name| app_key(name) == listed)
            })
    }
}

/// How a dictation's text goes into the focused field.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InsertMode {
    /// Typed at the caret, spaced and cased for the text before it where that may be read.
    Fit,
    /// Typed over the selection a voice edit rewrote, only while the field still reads as it
    /// did then.
    ReplaceSelection { fingerprint: String },
}

/// Where a dictation went.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationInsertion {
    /// What was typed; the text as it was when nothing was.
    pub text: String,
    /// Nothing that takes text had focus, so nothing was typed: only with
    /// [`InsertionOptions::copy_without_field`], for text the caller then copies.
    pub no_field: bool,
}

/// Inserts a dictation where the focus is when its turn comes; returns what was typed. `send`
/// presses Return after it, never after a voice edit. `return_to`, the app it started in, comes
/// back to the front first when another one took it.
pub async fn insert_dictation(
    text: String,
    mode: InsertMode,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
    send: Option<SendAfterInsert>,
    return_to: Option<ReturnTarget>,
) -> Result<DictationInsertion, String> {
    let target = DictationTarget { send, return_to };
    dictation_in(
        &LANE,
        &Native,
        caret_source(exclusions.clone()),
        text,
        mode,
        exclusions,
        target,
    )
    .await
}

#[derive(Default)]
struct DictationTarget {
    send: Option<SendAfterInsert>,
    return_to: Option<ReturnTarget>,
}

async fn dictation_in(
    lane: &Mutex<()>,
    focus: &impl Focus,
    source: impl Future<Output = impl field::FieldSource>,
    text: String,
    mode: InsertMode,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
    target: DictationTarget,
) -> Result<DictationInsertion, String> {
    // A voice edit rewrote a selection: the person reads it before anything is sent.
    let send = target.send.filter(|_| matches!(mode, InsertMode::Fit));
    let turn = Turn {
        send: send.as_ref(),
        return_to: target.return_to.as_ref(),
        needs_field: matches!(mode, InsertMode::Fit) && output::current().copy_without_field,
    };
    let unfitted = text.clone();
    let typed = prepared_insert_in(lane, focus, turn, async move {
        let source = source.await;
        match mode {
            InsertMode::Fit => Ok(field::fit(&source, &text, exclusions.as_ref()).await),
            InsertMode::ReplaceSelection { fingerprint } => {
                field::check_selection(&source, &fingerprint).await?;
                Ok(text)
            }
        }
    })
    .await?;
    Ok(DictationInsertion {
        no_field: typed.is_none(),
        text: typed.unwrap_or(unfitted),
    })
}

/// A key pressed for the person: Backspace to take an undone dictation out, and the keys spoken
/// commands press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    Backspace,
    PageDown,
    PageUp,
    /// Back in browsers and file managers: Alt+Left, or Command+[ on macOS.
    Back,
}

pub const UNDO_CHANGED: &str =
    "The text before the cursor is no longer your last dictation, so nothing was erased.";
pub const UNDO_UNREADABLE: &str =
    "Librelog can't read this field, so it can't check what it would erase.";

/// Erases `inserted`, the last dictation typed, from the focused field, in the insertion lane,
/// only while it still sits right before the caret with nothing selected.
pub async fn undo(
    inserted: String,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> Result<(), String> {
    use field::FieldSource as _;
    let _turn = LANE.lock().await;
    let source = caret_source(exclusions.clone()).await;
    let facts = source.facts().await.ok_or(UNDO_UNREADABLE)?;
    if !anlg_dictation_core::context::may_read_for_fitting(&facts, exclusions.as_ref()) {
        return Err(UNDO_UNREADABLE.into());
    }
    let read = source.read(true).await.ok_or(UNDO_UNREADABLE)?;
    let count = anlg_dictation_core::undo::undo_backspaces(&read.before, &read.selected, &inserted)
        .ok_or(UNDO_CHANGED)?;
    press_edit_key(EditKey::Backspace, count).await
}

/// Presses `key` `count` times where focus is now.
pub async fn press_edit_key(key: EditKey, count: usize) -> Result<(), String> {
    native_edit_key(key, count).await
}

#[cfg(target_os = "macos")]
async fn native_edit_key(key: EditKey, count: usize) -> Result<(), String> {
    // Virtual key codes from Carbon's Events.h.
    let (code, command) = match key {
        EditKey::Backspace => (51, false),
        EditKey::PageDown => (121, false),
        EditKey::PageUp => (116, false),
        EditKey::Back => (33, true),
    };
    note_insertion();
    tokio::task::spawn_blocking(move || anlg_dictation_ui_macos::press_key(code, command, count))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
async fn native_edit_key(key: EditKey, count: usize) -> Result<(), String> {
    note_insertion();
    linux::press_edit_key(key, count).await
}

#[cfg(target_os = "windows")]
async fn native_edit_key(key: EditKey, count: usize) -> Result<(), String> {
    windows::press_edit_key(key, count).await
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn native_edit_key(_key: EditKey, _count: usize) -> Result<(), String> {
    Err("Keys can't be pressed on this system.".into())
}

/// Puts `path` on the clipboard as a file.
#[cfg(not(target_os = "linux"))]
pub fn copy_file(path: &std::path::Path) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set().file_list(&[path]))
        .map_err(|error| error.to_string())
}

/// The focused field as a dictation starts, read only as far as `request` and the privacy
/// decision allow.
pub async fn read_field(request: field::FieldRequest) -> field::DictationField {
    field::read(&source().await, &screen::Front, &request).await
}

#[cfg(target_os = "macos")]
async fn source() -> impl field::FieldSource {
    MacField
}

#[cfg(target_os = "macos")]
pub(crate) fn mac_field() -> impl field::FieldSource {
    MacField
}

#[cfg(target_os = "linux")]
async fn source() -> impl field::FieldSource {
    linux::focused_field().await
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
async fn source() -> impl field::FieldSource {
    field::Unreadable
}

/// The focused field for autocomplete, which reads it over and over.
#[cfg(target_os = "macos")]
pub async fn typed_source(
    _exclusions: &anlg_dictation_core::context::ContextExclusions,
) -> impl field::FieldSource {
    MacField
}

#[cfg(target_os = "linux")]
pub async fn typed_source(
    _exclusions: &anlg_dictation_core::context::ContextExclusions,
) -> impl field::FieldSource {
    linux::followed_field().await
}

#[cfg(target_os = "windows")]
pub async fn typed_source(
    exclusions: &anlg_dictation_core::context::ContextExclusions,
) -> impl field::FieldSource {
    windows::FocusedField::new(Some(exclusions.clone()))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub async fn typed_source(
    _exclusions: &anlg_dictation_core::context::ContextExclusions,
) -> impl field::FieldSource {
    field::Unreadable
}

/// Where the caret is on screen, in physical pixels from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaretBox {
    pub x: i32,
    pub y: i32,
    pub height: i32,
}

/// `None` where the field doesn't say. macOS finds it where it draws the suggestion.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub async fn caret_box() -> Option<CaretBox> {
    #[cfg(target_os = "linux")]
    return linux::caret_box().await;
    #[cfg(target_os = "windows")]
    return windows::caret_box().await;
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    None
}

/// What a dictation is fitted to. Windows reads only the text around the caret, for fitting, and
/// nothing for context, learning or voice edits.
#[cfg(target_os = "windows")]
async fn caret_source(
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> impl field::FieldSource {
    windows::FocusedField::new(exclusions)
}

#[cfg(not(target_os = "windows"))]
async fn caret_source(
    _exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> impl field::FieldSource {
    source().await
}

#[cfg(target_os = "macos")]
struct MacField;

#[cfg(target_os = "macos")]
impl field::FieldSource for MacField {
    async fn facts(&self) -> Option<anlg_dictation_core::context::WindowFacts> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Facts {
            bundle_id: Option<String>,
            app_name: Option<String>,
            title: Option<String>,
            secure: bool,
        }
        let facts = tokio::task::spawn_blocking(anlg_dictation_ui_macos::field_facts)
            .await
            .ok()??;
        let facts: Facts = serde_json::from_str(&facts).ok()?;
        let browser = facts
            .bundle_id
            .as_deref()
            .is_some_and(anlg_dictation_core::context::is_browser);
        Some(anlg_dictation_core::context::WindowFacts {
            bundle_id: facts.bundle_id,
            app_name: facts.app_name,
            title: facts.title,
            secure_field: Some(facts.secure),
            // Accessibility can't tell a private browser window from another, so a browser's
            // is unknown, which denies the read; other apps have no private windows.
            private_window: (!browser).then_some(false),
            browser_host: None,
        })
    }

    async fn read(&self, deep: bool) -> Option<field::FieldRead> {
        let read = tokio::task::spawn_blocking(move || {
            anlg_dictation_ui_macos::field_read(field::FIELD_WINDOW, deep)
        })
        .await
        .ok()??;
        serde_json::from_str(&read).ok()
    }

    async fn window_text(&self, max_chars: usize) -> Option<String> {
        tokio::task::spawn_blocking(move || anlg_dictation_ui_macos::window_text(max_chars))
            .await
            .ok()
            .flatten()
    }
}

trait Focus {
    /// Whether what has focus surely takes no text, such as a button or a file list. False when
    /// that can't be told.
    fn no_text_field(&self) -> impl Future<Output = bool> + Send;
    /// Reads where text would go and checks it can; returns that target.
    fn capture(&self) -> impl Future<Output = Result<String, String>> + Send;
    fn insert(
        &self,
        target: String,
        text: String,
    ) -> impl Future<Output = Result<(), String>> + Send;
    /// Resolves once the app has read what the last insertion pasted, at
    /// once when it pasted nothing; false when it never did.
    fn paste_read(&self) -> impl Future<Output = bool> + Send;
    /// The app that has keyboard focus now, for the apps a dictation sends in.
    fn app(&self) -> impl Future<Output = Option<crate::target_app::TargetApp>> + Send;
    /// Presses Return where `target`'s insertion went, only while that field (or, where fields
    /// can't be told apart, that app) still has focus and is not a password field.
    fn press_return(&self, target: String) -> impl Future<Output = Result<(), String>> + Send;
    /// Presses Command+Return (macOS) or Control+Return as [`Focus::press_return`] presses
    /// Return.
    fn press_modified_return(
        &self,
        target: String,
    ) -> impl Future<Output = Result<(), String>> + Send;
    /// Presses Shift+Return as [`Focus::press_return`] presses Return: a line break in a chat.
    fn press_shift_return(&self, target: String)
    -> impl Future<Output = Result<(), String>> + Send;
    /// Brings the app a dictation started in back to the front when another one took it.
    fn return_to(&self, start: &ReturnTarget) -> impl Future<Output = ()> + Send {
        async move {
            crate::return_to_app::bring_back(&crate::return_to_app::Native, start).await;
        }
    }
}

async fn check_in(lane: &Mutex<()>, focus: &impl Focus) -> Result<(), String> {
    let Ok(_turn) = lane.try_lock() else {
        return Ok(());
    };
    // The dictation can still go to the clipboard, or into a field focused by then.
    if output::current().copy_without_field && focus.no_text_field().await {
        return Ok(());
    }
    focus.capture().await.map(drop)
}

async fn insert_in(lane: &Mutex<()>, focus: &impl Focus, text: String) -> Result<(), String> {
    prepared_insert_in(lane, focus, Turn::default(), std::future::ready(Ok(text)))
        .await
        .map(drop)
}

#[derive(Default)]
struct Turn<'a> {
    send: Option<&'a SendAfterInsert>,
    return_to: Option<&'a ReturnTarget>,
    /// Inserts nothing where no text field has focus.
    needs_field: bool,
}

/// Inserts what `prepare` settles on once the focus is read, inside the insertion's turn, so it
/// reads the field the text goes into; returns that text, or none when it needed a text field and
/// none had focus. With `return_to`, the app the dictation
/// started in comes back to the front first where it can; otherwise the text goes where focus
/// is. With `send`, Return follows
/// a whole insertion the app took, in its turn, so the next insertion never lands before it. A
/// Return that can't go is only logged: the text is in.
async fn prepared_insert_in(
    lane: &Mutex<()>,
    focus: &impl Focus,
    Turn {
        send,
        return_to,
        needs_field,
    }: Turn<'_>,
    prepare: impl Future<Output = Result<String, String>>,
) -> Result<Option<String>, String> {
    let pending = send
        .filter(|send| send.delay_ms > 0)
        .map(|_| PendingSend::new());
    let _turn = lane.lock().await;
    if let Some(start) = return_to {
        focus.return_to(start).await;
    }
    if needs_field && focus.no_text_field().await {
        return Ok(None);
    }
    let target = focus.capture().await?;
    let text = prepare.await?;
    if text.is_empty() {
        return Ok(Some(text));
    }
    let sends = match send {
        Some(send) => send.allows(focus.app().await.as_ref(), crate::target_app::own_id()),
        None => false,
    };
    let shift_enter = output::shift_enter_in(focus, &text).await;
    let target = output::insert_text(focus, target, &text, shift_enter).await?;
    let read = tokio::time::timeout(PASTE_READ_TIMEOUT, focus.paste_read())
        .await
        .unwrap_or(false);
    if sends {
        if read {
            tokio::time::sleep(SEND_SETTLE).await;
            let delay = Duration::from_millis(send.map_or(0, |send| send.delay_ms).into());
            let sends = match &pending {
                Some(pending) => pending.wait(delay).await,
                None => true,
            };
            if !sends {
                tracing::info!("sending the dictation was cancelled");
            } else {
                let pressed = match send.map(|send| send.key).unwrap_or_default() {
                    SendKey::Return => focus.press_return(target).await,
                    SendKey::ModifiedReturn => focus.press_modified_return(target).await,
                };
                if let Err(reason) = pressed {
                    tracing::info!(%reason, "did not press the send key after the dictation");
                }
            }
        } else {
            tracing::info!("the app never read the pasted dictation; Return was not pressed");
        }
    }
    Ok(Some(text))
}

struct Native;

#[cfg(target_os = "macos")]
impl Focus for Native {
    async fn no_text_field(&self) -> bool {
        tokio::task::spawn_blocking(anlg_dictation_ui_macos::no_text_field)
            .await
            .unwrap_or(false)
    }

    async fn capture(&self) -> Result<String, String> {
        tokio::task::spawn_blocking(anlg_dictation_ui_macos::capture_target)
            .await
            .map_err(|error| error.to_string())?
    }

    async fn insert(&self, target: String, text: String) -> Result<(), String> {
        note_insertion();
        tokio::task::spawn_blocking(move || anlg_dictation_ui_macos::insert_text(&target, &text))
            .await
            .map_err(|error| error.to_string())?
    }

    async fn paste_read(&self) -> bool {
        tokio::task::spawn_blocking(|| {
            anlg_dictation_ui_macos::wait_for_paste_read(PASTE_READ_TIMEOUT)
        })
        .await
        .unwrap_or(false)
    }

    // The app Accessibility gives focus to, which follows panels such as Spotlight that the
    // frontmost app does not.
    async fn app(&self) -> Option<crate::target_app::TargetApp> {
        use field::FieldSource as _;
        let facts = MacField.facts().await?;
        Some(crate::target_app::TargetApp {
            name: facts.app_name.or_else(|| facts.bundle_id.clone())?,
            id: facts.bundle_id,
        })
    }

    async fn press_return(&self, _target: String) -> Result<(), String> {
        tokio::task::spawn_blocking(anlg_dictation_ui_macos::press_return)
            .await
            .map_err(|error| error.to_string())?
    }

    async fn press_modified_return(&self, _target: String) -> Result<(), String> {
        tokio::task::spawn_blocking(anlg_dictation_ui_macos::press_command_return)
            .await
            .map_err(|error| error.to_string())?
    }

    async fn press_shift_return(&self, _target: String) -> Result<(), String> {
        tokio::task::spawn_blocking(anlg_dictation_ui_macos::press_shift_return)
            .await
            .map_err(|error| error.to_string())?
    }
}

#[cfg(target_os = "linux")]
impl Focus for Native {
    fn no_text_field(&self) -> impl Future<Output = bool> + Send {
        linux::no_text_field()
    }

    fn capture(&self) -> impl Future<Output = Result<String, String>> + Send {
        linux::capture()
    }

    fn insert(
        &self,
        target: String,
        text: String,
    ) -> impl Future<Output = Result<(), String>> + Send {
        note_insertion();
        linux::insert(target, text)
    }

    fn paste_read(&self) -> impl Future<Output = bool> + Send {
        std::future::ready(true)
    }

    fn app(&self) -> impl Future<Output = Option<crate::target_app::TargetApp>> + Send {
        crate::target_app::frontmost()
    }

    fn press_return(&self, target: String) -> impl Future<Output = Result<(), String>> + Send {
        linux::press_return(target)
    }

    fn press_modified_return(
        &self,
        target: String,
    ) -> impl Future<Output = Result<(), String>> + Send {
        linux::press_control_return(target)
    }

    fn press_shift_return(
        &self,
        target: String,
    ) -> impl Future<Output = Result<(), String>> + Send {
        linux::press_shift_return(target)
    }
}

#[cfg(target_os = "windows")]
impl Focus for Native {
    fn no_text_field(&self) -> impl Future<Output = bool> + Send {
        windows::no_text_field()
    }

    fn capture(&self) -> impl Future<Output = Result<String, String>> + Send {
        windows::capture()
    }

    fn insert(
        &self,
        target: String,
        text: String,
    ) -> impl Future<Output = Result<(), String>> + Send {
        windows::insert(target, text)
    }

    fn paste_read(&self) -> impl Future<Output = bool> + Send {
        std::future::ready(true)
    }

    fn app(&self) -> impl Future<Output = Option<crate::target_app::TargetApp>> + Send {
        crate::target_app::frontmost()
    }

    fn press_return(&self, target: String) -> impl Future<Output = Result<(), String>> + Send {
        windows::press_return(target)
    }

    fn press_modified_return(
        &self,
        target: String,
    ) -> impl Future<Output = Result<(), String>> + Send {
        windows::press_control_return(target)
    }

    fn press_shift_return(
        &self,
        target: String,
    ) -> impl Future<Output = Result<(), String>> + Send {
        windows::press_shift_return(target)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex as Log};

    use tokio::sync::Notify;

    use super::field::FieldSource as _;
    use super::*;

    /// A focus where each target is a fresh token and only the newest one
    /// inserts, as on macOS. `hold` keeps an insertion waiting, as it does
    /// until the shortcut's keys are released, and `read` each paste until
    /// the app reads it.
    #[derive(Clone, Default)]
    struct Fake {
        token: Arc<Log<u32>>,
        log: Arc<Log<Vec<String>>>,
        at: Arc<Log<Vec<tokio::time::Instant>>>,
        hold: Option<Arc<Notify>>,
        read: Option<Arc<Notify>>,
        app: Option<&'static str>,
        /// The app took only part of the text.
        partial: bool,
        /// The paste never reached the app.
        unread: bool,
        /// Focus moves to another field right after the text lands.
        moves: bool,
        /// A button has focus.
        no_field: bool,
    }

    impl Focus for Fake {
        async fn no_text_field(&self) -> bool {
            self.no_field
        }

        async fn capture(&self) -> Result<String, String> {
            let mut token = self.token.lock().unwrap();
            *token += 1;
            Ok(token.to_string())
        }

        async fn insert(&self, target: String, text: String) -> Result<(), String> {
            tokio::task::yield_now().await;
            if let Some(hold) = &self.hold {
                hold.notified().await;
            }
            if target != self.token.lock().unwrap().to_string() {
                return Err(format!("{text} lost its target"));
            }
            self.log.lock().unwrap().push(text);
            self.at.lock().unwrap().push(tokio::time::Instant::now());
            if self.moves {
                *self.token.lock().unwrap() += 1;
            }
            if self.partial {
                return Err("part of it".into());
            }
            Ok(())
        }

        async fn paste_read(&self) -> bool {
            if let Some(read) = &self.read {
                read.notified().await;
            }
            !self.unread
        }

        async fn app(&self) -> Option<crate::target_app::TargetApp> {
            self.app.map(|name| crate::target_app::TargetApp {
                name: name.into(),
                id: Some(format!("{}.exe", name.to_lowercase())),
            })
        }

        async fn press_return(&self, target: String) -> Result<(), String> {
            if target != self.token.lock().unwrap().to_string() {
                return Err("focus moved".into());
            }
            self.log.lock().unwrap().push("⏎".into());
            Ok(())
        }

        async fn press_modified_return(&self, target: String) -> Result<(), String> {
            if target != self.token.lock().unwrap().to_string() {
                return Err("focus moved".into());
            }
            self.log.lock().unwrap().push("⌘⏎".into());
            Ok(())
        }

        async fn press_shift_return(&self, target: String) -> Result<(), String> {
            if target != self.token.lock().unwrap().to_string() {
                return Err("focus moved".into());
            }
            self.log.lock().unwrap().push("⇧⏎".into());
            Ok(())
        }

        async fn return_to(&self, _start: &ReturnTarget) {}
    }

    /// A focused field that reads `selected` as its selection.
    struct Field(&'static str);

    impl field::FieldSource for Field {
        async fn facts(&self) -> Option<anlg_dictation_core::context::WindowFacts> {
            None
        }

        async fn read(&self, _deep: bool) -> Option<field::FieldRead> {
            Some(field::FieldRead {
                length: self.0.len(),
                start: 0,
                before: String::new(),
                selected: self.0.into(),
                after: String::new(),
                single_line: false,
            })
        }

        async fn window_text(&self, _max_chars: usize) -> Option<String> {
            None
        }
    }

    async fn dictate(focus: &Fake, mode: InsertMode, apps: &[&str]) -> Vec<String> {
        let lane = Mutex::new(());
        let send = SendAfterInsert {
            apps: apps.iter().map(|app| (*app).into()).collect(),
            ..SendAfterInsert::default()
        };
        let field = async { Field("Kubernetes") };
        let target = DictationTarget {
            send: Some(send),
            return_to: Some(ReturnTarget {
                pid: 7,
                window: None,
            }),
        };
        let _ = dictation_in(&lane, focus, field, "Ship it.".into(), mode, None, target).await;
        focus.log.lock().unwrap().clone()
    }

    #[test]
    fn a_long_dictation_inserts_and_only_an_empty_or_huge_one_is_refused() {
        assert!(insertable(&"palavra ".repeat(50_000)).is_ok());
        assert_eq!(insertable(""), Err("Dictation text is empty".into()));
        assert!(
            insertable(&"a".repeat(MAX_INSERT_BYTES + 1))
                .unwrap_err()
                .contains("too long to insert")
        );
        assert!(insertable("a\0b").is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn return_follows_only_a_whole_dictation_into_the_still_focused_listed_app() {
        let fit = || InsertMode::Fit;
        let slack = || Fake {
            app: Some("Slack"),
            ..Fake::default()
        };
        assert_eq!(dictate(&slack(), fit(), &[]).await, ["Ship it.", "⏎"]);
        assert_eq!(
            dictate(&slack(), fit(), &["slack.app"]).await,
            ["Ship it.", "⏎"]
        );
        assert_eq!(
            dictate(&slack(), fit(), &["SLACK.EXE"]).await,
            ["Ship it.", "⏎"]
        );
        assert_eq!(dictate(&slack(), fit(), &["Notes"]).await, ["Ship it."]);
        assert_eq!(
            dictate(&Fake::default(), fit(), &["Slack"]).await,
            ["Ship it."]
        );
        for focus in [
            Fake {
                partial: true,
                ..slack()
            },
            Fake {
                unread: true,
                ..slack()
            },
            Fake {
                moves: true,
                ..slack()
            },
        ] {
            assert_eq!(dictate(&focus, fit(), &[]).await, ["Ship it."]);
        }
        let fingerprint = Field("Kubernetes").read(true).await.unwrap().fingerprint();
        let edit = InsertMode::ReplaceSelection { fingerprint };
        assert_eq!(dictate(&slack(), edit, &[]).await, ["Ship it."]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_delayed_send_cancelled_while_it_waits_keeps_the_text_and_never_presses_return() {
        let focus = Fake {
            app: Some("Slack"),
            ..Fake::default()
        };
        let target = DictationTarget {
            send: Some(SendAfterInsert {
                apps: vec![],
                delay_ms: 2_000,
                ..SendAfterInsert::default()
            }),
            return_to: None,
        };
        let lane = Mutex::new(());
        let field = async { Field("") };
        let dictation = dictation_in(
            &lane,
            &focus,
            field,
            "Ship it.".into(),
            InsertMode::Fit,
            None,
            target,
        );
        let cancel = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            cancel_send();
        };
        let (inserted, ()) = tokio::join!(dictation, cancel);
        assert_eq!(inserted.unwrap().text, "Ship it.");
        assert_eq!(*focus.log.lock().unwrap(), ["Ship it."]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_delayed_send_cancelled_before_the_text_is_in_never_presses_return() {
        let read = Arc::new(Notify::new());
        let focus = Fake {
            app: Some("Slack"),
            read: Some(read.clone()),
            ..Fake::default()
        };
        let target = DictationTarget {
            send: Some(SendAfterInsert {
                apps: vec![],
                delay_ms: 2_000,
                ..SendAfterInsert::default()
            }),
            return_to: None,
        };
        let lane = Mutex::new(());
        let dictation = dictation_in(
            &lane,
            &focus,
            async { Field("") },
            "Ship it.".into(),
            InsertMode::Fit,
            None,
            target,
        );
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cancel_send();
            read.notify_one();
        };
        let (inserted, ()) = tokio::join!(dictation, cancel);
        assert_eq!(inserted.unwrap().text, "Ship it.");
        assert_eq!(*focus.log.lock().unwrap(), ["Ship it."]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_send_with_the_modified_key_presses_it_instead_of_return() {
        let focus = Fake {
            app: Some("Slack"),
            ..Fake::default()
        };
        let target = DictationTarget {
            send: Some(SendAfterInsert {
                key: SendKey::ModifiedReturn,
                ..SendAfterInsert::default()
            }),
            return_to: None,
        };
        let lane = Mutex::new(());
        let inserted = dictation_in(
            &lane,
            &focus,
            async { Field("") },
            "Ship it.".into(),
            InsertMode::Fit,
            None,
            target,
        )
        .await;
        assert_eq!(inserted.unwrap().text, "Ship it.");
        assert_eq!(*focus.log.lock().unwrap(), ["Ship it.", "⌘⏎"]);
    }

    /// A line break that reached a chat as Return sent the message halfway through.
    #[tokio::test(start_paused = true)]
    async fn line_breaks_are_shift_return_in_the_listed_apps_while_the_field_keeps_focus() {
        set_options(InsertionOptions {
            shift_enter: Some(vec!["Slack".into()]),
            ..InsertionOptions::default()
        });
        let insert = |focus: Fake| async move {
            let lane = Mutex::new(());
            let text = std::future::ready(Ok("Hi.\n\nShip it.".to_owned()));
            let result = prepared_insert_in(&lane, &focus, Turn::default(), text).await;
            (result.is_ok(), focus.log.lock().unwrap().clone())
        };
        let slack = || Fake {
            app: Some("Slack"),
            ..Fake::default()
        };
        assert_eq!(
            insert(slack()).await,
            (
                true,
                vec!["Hi.".into(), "⇧⏎".into(), "⇧⏎".into(), "Ship it.".into()]
            )
        );
        let notes = Fake {
            app: Some("Notes"),
            ..Fake::default()
        };
        assert_eq!(insert(notes).await, (true, vec!["Hi.\n\nShip it.".into()]));
        let moved = Fake {
            moves: true,
            ..slack()
        };
        assert_eq!(insert(moved).await, (false, vec!["Hi.".into()]));

        // Without a text field the text is only reported back, when that was chosen.
        let without_field = |copies| async move {
            set_options(InsertionOptions {
                copy_without_field: copies,
                ..InsertionOptions::default()
            });
            let button = Fake {
                no_field: true,
                ..Fake::default()
            };
            let lane = Mutex::new(());
            let source = async { Field("") };
            let went = dictation_in(
                &lane,
                &button,
                source,
                "Hi.".into(),
                InsertMode::Fit,
                None,
                DictationTarget::default(),
            )
            .await;
            (went.unwrap().no_field, button.log.lock().unwrap().len())
        };
        assert_eq!(without_field(true).await, (true, 0));
        assert_eq!(without_field(false).await, (false, 1));
        set_options(InsertionOptions::default());
    }

    #[test]
    fn an_app_is_listed_by_its_name_or_id_and_neither_an_unknown_one_nor_librelog_sends() {
        use crate::target_app::TargetApp;
        let ghostty = TargetApp {
            name: "Ghostty".into(),
            id: Some("com.mitchellh.ghostty".into()),
        };
        let listed = |apps: &[&str], app: Option<&TargetApp>| {
            SendAfterInsert {
                apps: apps.iter().map(|app| (*app).into()).collect(),
                ..SendAfterInsert::default()
            }
            .allows(app, Some("Librelog.exe"))
        };
        assert!(listed(&[], None));
        assert!(listed(&[" Ghostty.app "], Some(&ghostty)));
        assert!(listed(&["COM.MITCHELLH.GHOSTTY"], Some(&ghostty)));
        assert!(!listed(&["Ghost"], Some(&ghostty)));
        assert!(!listed(&["", "  "], Some(&ghostty)));
        assert!(!listed(&["Ghostty"], None));
        // Librelog's own windows never send, even when every app does or it is listed.
        let librelog = TargetApp {
            name: "Librelog".into(),
            id: Some("librelog.exe".into()),
        };
        assert!(!listed(&[], Some(&librelog)));
        assert!(!listed(&["Librelog"], Some(&librelog)));
    }

    #[tokio::test]
    async fn overlapping_insertions_each_land_in_the_order_they_asked() {
        static LANE: Mutex<()> = Mutex::const_new(());
        let focus = Fake::default();
        let insertions = ["First.", "Second.", "Pasted again."].map(|text| {
            let focus = focus.clone();
            tokio::spawn(async move { insert_in(&LANE, &focus, text.into()).await })
        });
        for insertion in insertions {
            insertion.await.unwrap().unwrap();
        }
        assert_eq!(
            *focus.log.lock().unwrap(),
            ["First.", "Second.", "Pasted again."]
        );
    }

    #[tokio::test]
    async fn a_capture_starting_mid_insertion_neither_waits_nor_voids_it() {
        static LANE: Mutex<()> = Mutex::const_new(());
        let hold = Arc::new(Notify::new());
        let focus = Fake {
            hold: Some(hold.clone()),
            ..Fake::default()
        };
        let waiting = tokio::spawn({
            let focus = focus.clone();
            async move { insert_in(&LANE, &focus, "First.".into()).await }
        });
        while LANE.try_lock().is_ok() {
            tokio::task::yield_now().await;
        }

        tokio::time::timeout(Duration::from_millis(100), check_in(&LANE, &focus))
            .await
            .unwrap()
            .unwrap();
        hold.notify_one();
        waiting.await.unwrap().unwrap();
        assert_eq!(*focus.log.lock().unwrap(), ["First."]);
    }

    /// A fixed wait after a paste let the next insertion replace the
    /// clipboard before a slow app read it, which then pasted the wrong text.
    #[tokio::test(start_paused = true)]
    async fn the_next_insertion_waits_for_a_paste_to_be_read_but_not_past_the_timeout() {
        static LANE: Mutex<()> = Mutex::const_new(());
        let read = Arc::new(Notify::new());
        let focus = Fake {
            read: Some(read.clone()),
            ..Fake::default()
        };
        let late = Duration::from_millis(1_500);
        tokio::spawn(async move {
            tokio::time::sleep(late).await;
            read.notify_one();
        });
        let insertions = ["Read late.", "Never read.", "Third."].map(|text| {
            let focus = focus.clone();
            tokio::spawn(async move { insert_in(&LANE, &focus, text.into()).await })
        });
        for insertion in insertions {
            insertion.await.unwrap().unwrap();
        }
        let at = focus.at.lock().unwrap();
        assert!(at[1] - at[0] >= late && at[1] - at[0] < PASTE_READ_TIMEOUT);
        assert!(at[2] - at[1] >= PASTE_READ_TIMEOUT);
    }
}
