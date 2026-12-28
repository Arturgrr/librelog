//! Live typing: a dictation's words in the focused field while they are
//! spoken, from its live preview, then replaced by the finished text.
//!
//! On Wayland they show underlined, as an input method's do, so the field
//! doesn't hold them until the end and keeps nothing of a cancelled one:
//! through the compositor where it lets apps be the input method, else
//! through IBus where it runs (GNOME). See [`anlg_wayland_input`].
//!
//! In an X11 session, the web editors that draw their own text get the words
//! as keys: see [`super::canvas`].
//!
//! Otherwise AT-SPI's `EditableText` types them, which needs no permission
//! and no keystrokes. Only GTK fields take it: Qt counts `InsertText`'s
//! length in UTF-16 units (see `route`), and browsers and Electron expose no
//! `EditableText`. Anywhere else, and when someone edits the field meanwhile,
//! nothing is typed live and the dictation is inserted as usual when it
//! finishes.

use std::time::Duration;

use atspi::ObjectRef;
use atspi::proxy::{editable_text::EditableTextProxy, text::TextProxy};
use tokio::sync::Mutex;

use anlg_wayland_input::{ibus, typing};

use anlg_dictation_core::live_canvas::LiveCanvas;

use super::accessible::{self, Focus};
use super::canvas::Editor;
use crate::insertion::{LANE, LiveTypingEnd, page_is_gone};

/// The dictation typing live now, and where.
enum State {
    Shown {
        token: String,
        preedit: Preedit,
    },
    Typing {
        token: String,
        // Kept so the field's proxies stay connected.
        _bus: zbus::Connection,
        text: TextProxy<'static>,
        editable: EditableTextProxy<'static>,
        typed: Typed,
    },
    /// Keys, in an editor that draws its own text.
    Canvas {
        token: String,
        typing: Box<(LiveCanvas, Editor)>,
    },
    /// This dictation can't type live: it is inserted when it finishes.
    Off {
        token: String,
    },
}

impl State {
    fn token(&self) -> &str {
        match self {
            Self::Shown { token, .. }
            | Self::Typing { token, .. }
            | Self::Canvas { token, .. }
            | Self::Off { token } => token,
        }
    }
}

impl State {
    /// Lets go of the field or the keyboard without another word. What was typed stays; what is
    /// only shown goes.
    async fn give_up(self) {
        match self {
            Self::Shown { preedit, .. } => {
                preedit.finish(None).await;
            }
            // Its keyboard waits for the browser before it takes back the keys it lent.
            Self::Canvas { typing, .. } => {
                let _ = blocking(move || drop(typing)).await;
            }
            Self::Typing { .. } | Self::Off { .. } => {}
        }
    }
}

/// The words shown underlined in the field.
enum Preedit {
    /// Blocks on the compositor, so it moves to a thread for each call.
    Compositor(Box<typing::Typing>),
    IBus(Box<ibus::Typing>),
}

impl Preedit {
    async fn begin() -> Result<Self, String> {
        if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|display| display.is_empty()) {
            return Err("this is not a Wayland session".into());
        }
        let compositor = blocking(typing::Typing::begin).await?;
        let error = match compositor {
            Ok(typing) => return Ok(Self::Compositor(Box::new(typing))),
            Err(error) => error,
        };
        match ibus::Typing::begin().await {
            Ok(typing) => Ok(Self::IBus(Box::new(typing))),
            Err(ibus) => Err(format!("{error}; {ibus}")),
        }
    }

    /// Itself again, or why nothing can show any more; nothing is, then.
    async fn show(self, text: &str) -> Result<Self, String> {
        match self {
            Self::Compositor(mut typing) => {
                let text = text.to_owned();
                blocking(move || typing.show(&text).map(|()| Self::Compositor(typing))).await?
            }
            Self::IBus(mut typing) => match typing.show(text).await {
                Ok(()) => Ok(Self::IBus(typing)),
                Err(error) => {
                    typing.cancel().await;
                    Err(error)
                }
            },
        }
    }

    /// Whether the field took `text` in place of what was shown.
    async fn finish(self, text: Option<&str>) -> bool {
        match (self, text) {
            (Self::Compositor(typing), text) => {
                let text = text.map(str::to_owned);
                blocking(move || text.is_some_and(|text| typing.commit(&text)))
                    .await
                    .unwrap_or(false)
            }
            (Self::IBus(typing), Some(text)) => typing.commit(text).await,
            (Self::IBus(typing), None) => {
                typing.cancel().await;
                false
            }
        }
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())
}

static STATE: Mutex<Option<State>> = Mutex::const_new(None);

/// The text typed so far, from `start` on in the field.
#[derive(Debug, Clone, PartialEq)]
struct Typed {
    start: i32,
    text: String,
}

/// How long one step of an edit gets.
const STEP_TIMEOUT: Duration = Duration::from_secs(1);
/// How long an edit the field accepted gets to show in its text.
const LANDING_WAIT: Duration = Duration::from_millis(300);

/// Types `text`, the words the dictation `token` has said so far, in place of
/// what it typed before. `tentative` follows them, may still change, and only
/// shows where the words are underlined. The first call picks the focused
/// field. `false` once it can't type live.
pub async fn update(token: &str, text: &str, tentative: &str) -> bool {
    let mut state = STATE.lock().await;
    // Another dictation's text stays as it typed it: only its own finish
    // could tell what to put there.
    if let Some(held) = state.as_ref().filter(|state| state.token() != token) {
        if !page_is_gone(held.token(), token) {
            return false;
        }
        if let Some(stale) = state.take() {
            stale.give_up().await;
        }
    }
    if state.is_none() {
        *state = Some(match Preedit::begin().await {
            Ok(preedit) => State::Shown {
                token: token.to_string(),
                preedit,
            },
            Err(shown) => match begin_anywhere(token).await {
                Ok(typing) => typing,
                Err(error) => {
                    tracing::info!(%shown, %error, "live typing is unavailable for this dictation");
                    State::Off {
                        token: token.to_string(),
                    }
                }
            },
        });
    }
    if matches!(*state, Some(State::Shown { .. })) {
        let Some(State::Shown { token, preedit }) = state.take() else {
            return false;
        };
        let words = format!("{text}{tentative}");
        let shown = preedit.show(&words).await;
        let typing = shown.is_ok();
        *state = Some(match shown {
            Ok(preedit) => State::Shown { token, preedit },
            Err(error) => {
                tracing::info!(%error, "live typing stopped");
                State::Off { token }
            }
        });
        return typing;
    }
    if matches!(*state, Some(State::Canvas { .. })) {
        let Some(State::Canvas { token, mut typing }) = state.take() else {
            return false;
        };
        // An earlier insertion going in right now ends first.
        let _lane = LANE.lock().await;
        let words = format!("{text}{tentative}");
        let shown = blocking(move || {
            let (canvas, editor) = &mut *typing;
            let shown = canvas.show(editor, &words);
            (typing, shown)
        })
        .await;
        return match shown {
            Ok((typing, shown)) => {
                *state = Some(State::Canvas { token, typing });
                shown
            }
            Err(error) => {
                tracing::warn!(%error, "live typing stopped");
                *state = Some(State::Off { token });
                false
            }
        };
    }
    let Some(State::Typing {
        text: field,
        editable,
        typed,
        ..
    }) = state.as_mut()
    else {
        return false;
    };
    match retype(field, editable, typed, text).await {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "live typing stopped");
            *state = Some(State::Off {
                token: token.to_string(),
            });
            false
        }
    }
}

/// Ends the dictation `token`'s live typing: replaces what it typed with
/// `text`, or removes it with `None`. What it says is placed is in the field,
/// where the typing was, and needs no other insertion.
pub async fn finish(token: &str, text: Option<String>) -> LiveTypingEnd {
    let mut state = STATE.lock().await;
    if state.as_ref().is_none_or(|state| state.token() != token) {
        return LiveTypingEnd::untouched(text);
    }
    let placed = match state.take() {
        Some(State::Shown { preedit, .. }) => preedit.finish(text.as_deref()).await,
        Some(State::Typing {
            text: field,
            editable,
            mut typed,
            ..
        }) => {
            let wanted = text.as_deref().unwrap_or_default();
            match retype(&field, &editable, &mut typed, wanted).await {
                Ok(()) => text.is_some(),
                Err(error) => {
                    tracing::warn!(%error, "live typing could not finish");
                    false
                }
            }
        }
        Some(State::Canvas { typing, .. }) => {
            let _lane = LANE.lock().await;
            let wanted = text.clone();
            let ended = blocking(move || {
                let (canvas, mut editor) = *typing;
                canvas.finish(&mut editor, wanted.as_deref())
            })
            .await;
            return match ended {
                Ok(ended) => LiveTypingEnd::typed(ended, text.as_deref()),
                Err(error) => {
                    tracing::warn!(%error, "live typing could not finish");
                    LiveTypingEnd::untouched(text)
                }
            };
        }
        Some(State::Off { .. }) | None => false,
    };
    if placed {
        LiveTypingEnd { placed, rest: None }
    } else {
        LiveTypingEnd::untouched(text)
    }
}

/// Where nothing can show underlined: a canvas editor's keys, else a GTK field's text.
async fn begin_anywhere(token: &str) -> Result<State, String> {
    if let Some(editor) = Editor::open().await {
        return Ok(State::Canvas {
            token: token.to_string(),
            typing: Box::new((LiveCanvas::default(), editor)),
        });
    }
    begin(token).await
}

async fn begin(token: &str) -> Result<State, String> {
    let Focus::Editable { object, app } = accessible::focus().await else {
        return Err("the focus is not in an editable field".into());
    };
    let gtk = app
        .toolkit
        .as_deref()
        .is_some_and(|toolkit| toolkit.to_lowercase().starts_with("gtk"));
    if !gtk {
        return Err(format!("{} is not a GTK app", app.name));
    }
    let bus = atspi::AccessibilityConnection::new()
        .await
        .map_err(|error| error.to_string())?
        .connection()
        .clone();
    let (text, editable) = field(&bus, &object)
        .await
        .map_err(|error| error.to_string())?;
    let caret = step(start_offset(&text)).await?;
    Ok(State::Typing {
        token: token.to_string(),
        _bus: bus,
        text,
        editable,
        typed: Typed {
            start: caret,
            text: String::new(),
        },
    })
}

async fn field(
    bus: &zbus::Connection,
    object: &ObjectRef,
) -> zbus::Result<(TextProxy<'static>, EditableTextProxy<'static>)> {
    // Each edit is checked against the field's text: cached values would
    // never change.
    let text = TextProxy::builder(bus)
        .destination(object.name.clone())?
        .path(object.path.clone())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    let editable = EditableTextProxy::builder(bus)
        .destination(object.name.clone())?
        .path(object.path.clone())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    Ok((text, editable))
}

/// Where the typing starts: the caret, in a field with no selection (a
/// dictation replaces a selection, which typing live would not).
async fn start_offset(text: &TextProxy<'_>) -> zbus::Result<Result<i32, String>> {
    // atspi-proxies calls `GetNselections`, which no bridge answers.
    let selections: i32 = text.inner().call("GetNSelections", &()).await?;
    if selections > 0 {
        return Ok(Err("the field has a selection".into()));
    }
    Ok(Ok(text.caret_offset().await?))
}

async fn step<T>(
    call: impl std::future::Future<Output = zbus::Result<Result<T, String>>>,
) -> Result<T, String> {
    match tokio::time::timeout(STEP_TIMEOUT, call).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("the field did not answer".into()),
    }
}

/// The edit from `typed` to `wanted`: the characters to keep, how many to
/// remove after them, and the text to insert there.
fn edit<'a>(typed: &str, wanted: &'a str) -> (usize, usize, &'a str) {
    let keep = typed
        .chars()
        .zip(wanted.chars())
        .take_while(|(typed, wanted)| typed == wanted)
        .count();
    let remove = typed.chars().count() - keep;
    let insert = wanted
        .char_indices()
        .nth(keep)
        .map_or("", |(at, _)| &wanted[at..]);
    (keep, remove, insert)
}

fn chars(text: &str) -> i32 {
    text.chars().count() as i32
}

/// Changes what was typed into `wanted`, checking first that the field still
/// holds it: one the person edited meanwhile is left alone.
async fn retype(
    text: &TextProxy<'_>,
    editable: &EditableTextProxy<'_>,
    typed: &mut Typed,
    wanted: &str,
) -> Result<(), String> {
    let start = typed.start;
    let end = start + chars(&typed.text);
    let held = step(async { Ok(Ok(text.get_text(start, end).await?)) }).await?;
    if held != typed.text {
        return Err("the field was edited while typing".into());
    }
    let (keep, remove, insert) = edit(&typed.text, wanted);
    let at = start + keep as i32;
    if remove > 0 {
        let deleted =
            step(async { Ok(Ok(editable.delete_text(at, at + remove as i32).await?)) }).await?;
        if !deleted {
            return Err("the field refused to remove text".into());
        }
    }
    // Once something changed, the field holds neither text for sure.
    typed.text = String::new();
    if !insert.is_empty() {
        // The length is in bytes, as GTK reads it.
        let inserted = step(async {
            Ok(Ok(editable
                .insert_text(at, insert, insert.len() as i32)
                .await?))
        })
        .await?;
        if !inserted {
            return Err("the field refused the text".into());
        }
    }
    let end = start + chars(wanted);
    let deadline = tokio::time::Instant::now() + LANDING_WAIT;
    loop {
        let now = step(async { Ok(Ok(text.get_text(start, end).await?)) }).await?;
        if now == wanted {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("the field did not take the text".into());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    typed.text = wanted.to_string();
    let _ = tokio::time::timeout(STEP_TIMEOUT, text.set_caret_offset(end)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex as StdMutex};

    use super::*;

    #[tokio::test]
    async fn a_reloaded_page_takes_over_from_the_dictation_it_forgot() {
        STATE.lock().await.replace(State::Off {
            token: "page-1/a".into(),
        });
        // One that still finishes keeps its place.
        assert!(!update("page-1/b", "hello", "").await);
        assert_eq!(STATE.lock().await.as_ref().unwrap().token(), "page-1/a");
        update("page-2/c", "hello", "").await;
        assert_eq!(STATE.lock().await.as_ref().unwrap().token(), "page-2/c");
        finish("page-2/c", None).await;
        assert!(STATE.lock().await.is_none());
    }

    #[test]
    fn an_edit_keeps_what_was_typed_right() {
        assert_eq!(edit("", "Hello"), (0, 0, "Hello"));
        assert_eq!(edit("Hello", "Hello world"), (5, 0, " world"));
        assert_eq!(edit("Hello wold", "Hello world."), (8, 2, "rld."));
        assert_eq!(edit("Olá mundo", "Olá"), (3, 6, ""));
        assert_eq!(edit("café", "cafés"), (4, 0, "s"));
        assert_eq!(edit("Hello", ""), (0, 5, ""));
    }

    /// A GTK entry as its AT-SPI bridge serves it, with `InsertText`'s
    /// length in bytes.
    #[derive(Default)]
    struct Entry {
        text: Vec<char>,
        caret: i32,
    }

    struct Text(Arc<StdMutex<Entry>>);
    struct Editable(Arc<StdMutex<Entry>>);

    #[zbus::interface(name = "org.a11y.atspi.Text")]
    impl Text {
        fn get_text(&self, start: i32, end: i32) -> String {
            let entry = self.0.lock().unwrap();
            let end = (end.max(0) as usize).min(entry.text.len());
            let start = (start.max(0) as usize).min(end);
            entry.text[start..end].iter().collect()
        }

        fn set_caret_offset(&self, offset: i32) -> bool {
            self.0.lock().unwrap().caret = offset;
            true
        }
    }

    #[zbus::interface(name = "org.a11y.atspi.EditableText")]
    impl Editable {
        fn insert_text(&self, position: i32, text: &str, length: i32) -> bool {
            let mut entry = self.0.lock().unwrap();
            let text: Vec<char> = text[..length as usize].chars().collect();
            let at = position as usize;
            entry.text.splice(at..at, text);
            true
        }

        fn delete_text(&self, start: i32, end: i32) -> bool {
            let mut entry = self.0.lock().unwrap();
            entry.text.drain(start as usize..end as usize);
            true
        }
    }

    async fn connect(
        entry: Arc<StdMutex<Entry>>,
    ) -> (
        zbus::Connection,
        TextProxy<'static>,
        EditableTextProxy<'static>,
    ) {
        let (app, client) = tokio::net::UnixStream::pair().unwrap();
        let (app, client) = tokio::try_join!(
            zbus::connection::Builder::unix_stream(app)
                .server(zbus::Guid::generate())
                .unwrap()
                .p2p()
                .serve_at("/field", Text(entry.clone()))
                .unwrap()
                .serve_at("/field", Editable(entry))
                .unwrap()
                .build(),
            zbus::connection::Builder::unix_stream(client).p2p().build(),
        )
        .unwrap();
        let object: ObjectRef =
            serde_json::from_value(serde_json::json!([":1.5", "/field"])).unwrap();
        let (text, editable) = field(&client, &object).await.unwrap();
        (app, text, editable)
    }

    fn held(entry: &StdMutex<Entry>) -> (String, i32) {
        let entry = entry.lock().unwrap();
        (entry.text.iter().collect(), entry.caret)
    }

    #[tokio::test]
    async fn the_words_are_typed_at_the_caret_and_replaced_by_the_final_text() {
        let entry = Arc::new(StdMutex::new(Entry {
            text: "Dear team,  Thanks".chars().collect(),
            caret: 11,
        }));
        let (_app, text, editable) = connect(entry.clone()).await;
        let mut typed = Typed {
            start: 11,
            text: String::new(),
        };
        for words in ["the build", "the build is green", "the bill is green"] {
            retype(&text, &editable, &mut typed, words).await.unwrap();
        }
        assert_eq!(
            held(&entry),
            ("Dear team, the bill is green Thanks".into(), 28)
        );
        retype(&text, &editable, &mut typed, "The build is green.")
            .await
            .unwrap();
        assert_eq!(
            held(&entry),
            ("Dear team, The build is green. Thanks".into(), 30)
        );
        retype(&text, &editable, &mut typed, "").await.unwrap();
        assert_eq!(held(&entry), ("Dear team,  Thanks".into(), 11));
    }

    #[tokio::test]
    async fn a_field_edited_while_typing_is_left_alone() {
        let entry = Arc::new(StdMutex::new(Entry::default()));
        let (_app, text, editable) = connect(entry.clone()).await;
        let mut typed = Typed {
            start: 0,
            text: String::new(),
        };
        retype(&text, &editable, &mut typed, "Hello").await.unwrap();
        entry.lock().unwrap().text.insert(2, 'X');
        assert!(
            retype(&text, &editable, &mut typed, "Hello world")
                .await
                .is_err()
        );
        assert_eq!(held(&entry).0, "HeXllo");
    }
}
