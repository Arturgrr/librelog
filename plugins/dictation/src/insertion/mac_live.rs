//! Live typing on macOS, only in the editors that draw their own text and hide it from
//! accessibility ([`is_canvas_editor`]): a dictation's words are typed as keys while they are
//! spoken and corrected with Backspace. What to press is decided in [`LiveCanvas`]; this reads
//! where focus is, and hears whether the person typed or clicked meanwhile.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anlg_dictation_core::context::{WindowFacts, is_browser};
use anlg_dictation_core::live_canvas::{Canvas, Ended, LiveCanvas, Pressed, is_canvas_editor};
use anlg_dictation_ui_macos as native;
use anlg_shortcut_macos::{EventTap, TapEvent, own_presses};
use tokio::sync::Mutex;

use super::{LANE, LiveTypingEnd};
use crate::return_to_app::{ReturnTarget, front_now};

/// How long a finished dictation waits for the shortcut's modifiers to come up, and how long the
/// words still being spoken do.
const RELEASE_WAIT: Duration = Duration::from_secs(2);
const BRIEF_WAIT: Duration = Duration::from_millis(200);
/// How long a shortcut the tap heard may take to be counted as Librelog's own.
const OWN_PRESS_WAIT: Duration = Duration::from_millis(80);

/// Everything else Librelog inserts or erases, such as an earlier dictation, which changes the text
/// typed live as much as the person would.
static OTHER_INSERTIONS: AtomicU64 = AtomicU64::new(0);

pub fn note_insertion() {
    OTHER_INSERTIONS.fetch_add(1, Ordering::SeqCst);
}

struct Session {
    token: String,
    /// `None` where this dictation can't type live: it is inserted when it finishes.
    typing: Option<(LiveCanvas, Editor)>,
}

/// The window typed into, and what happened to it since.
struct Editor {
    front: ReturnTarget,
    keys: Arc<AtomicU64>,
    clicked: Arc<AtomicBool>,
    own_presses: u64,
    insertions: u64,
    // Hears keys and clicks until it is dropped; keys Librelog types never reach it.
    _tap: EventTap,
}

impl Editor {
    /// The editor in front, if it is one that needs this.
    fn open() -> Option<Self> {
        let front = front_now()?;
        let title = native::field_facts()
            .and_then(|facts| serde_json::from_str::<WindowFacts>(&facts).ok())
            .filter(|facts| facts.bundle_id.as_deref().is_some_and(is_browser))
            .and_then(|facts| facts.title);
        if !is_canvas_editor(native::browser_url().as_deref(), title.as_deref()) {
            return None;
        }
        let own_presses = own_presses::count();
        let keys = Arc::new(AtomicU64::new(0));
        let clicked = Arc::new(AtomicBool::new(false));
        let tap = EventTap::start({
            let (keys, clicked) = (keys.clone(), clicked.clone());
            move |event| match event {
                // A repeat only follows a press already counted.
                TapEvent::Key(key) if key.key.is_some() && !key.repeat => {
                    keys.fetch_add(1, Ordering::SeqCst);
                }
                // The other buttons don't move the caret, and may be a dictation shortcut.
                TapEvent::Mouse {
                    button: 1 | 2,
                    down: true,
                } => clicked.store(true, Ordering::SeqCst),
                _ => {}
            }
        })
        .inspect_err(|error| tracing::info!(%error, "live typing can't hear the keyboard"))
        .ok()?;
        Some(Self {
            front,
            keys,
            clicked,
            own_presses,
            insertions: OTHER_INSERTIONS.load(Ordering::SeqCst),
            _tap: tap,
        })
    }

    fn typed(&self) -> bool {
        self.keys.load(Ordering::SeqCst) > own_presses::count().saturating_sub(self.own_presses)
    }
}

impl Canvas for Editor {
    fn untouched(&mut self) -> bool {
        if self.typed() {
            std::thread::sleep(OWN_PRESS_WAIT);
        }
        !self.typed()
            && !self.clicked.load(Ordering::SeqCst)
            && OTHER_INSERTIONS.load(Ordering::SeqCst) == self.insertions
            && front_now().as_ref() == Some(&self.front)
    }

    fn retype(&mut self, erase: usize, text: &str, wait: bool) -> Pressed {
        match native::retype(erase, text, if wait { RELEASE_WAIT } else { BRIEF_WAIT }) {
            native::Retyped::Done => Pressed::Done,
            native::Retyped::ModifierHeld => Pressed::Held,
            native::Retyped::Refused => Pressed::Refused,
        }
    }
}

static SESSION: Mutex<Option<Session>> = Mutex::const_new(None);

/// Runs `work` on `value` off the async threads: it waits for keys and for other apps.
async fn blocking<T: Send + 'static, R: Send + 'static>(
    mut value: T,
    work: impl FnOnce(&mut T) -> R + Send + 'static,
) -> Option<(T, R)> {
    tauri::async_runtime::spawn_blocking(move || {
        let result = work(&mut value);
        (value, result)
    })
    .await
    .ok()
}

/// As Linux's live typing: types `text` and `tentative`, the words the dictation `token` has said
/// so far. The first call only looks at the editor in front, so whoever asked can hold back other
/// insertions before anything is typed. `false` once it can't type live.
pub async fn update(token: &str, text: &str, tentative: &str) -> bool {
    let mut session = SESSION.lock().await;
    if session.as_ref().is_some_and(|open| open.token != token) {
        return false;
    }
    // An earlier dictation going in right now ends first.
    let _lane = LANE.lock().await;
    let Some(open) = session.take() else {
        let typing = blocking((), |_| Editor::open())
            .await
            .and_then(|((), editor)| editor)
            .map(|editor| (LiveCanvas::default(), editor));
        let can_type = typing.is_some();
        *session = Some(Session {
            token: token.to_owned(),
            typing,
        });
        return can_type;
    };
    let words = format!("{text}{tentative}");
    let updated = blocking(open, move |open| match &mut open.typing {
        Some((canvas, editor)) => canvas.show(editor, &words),
        None => false,
    })
    .await;
    match updated {
        Some((open, typing)) => {
            *session = Some(open);
            typing
        }
        None => false,
    }
}

/// Ends the dictation `token`'s live typing: `text` takes the place of what it typed, or nothing
/// does.
pub async fn finish(token: &str, text: Option<String>) -> LiveTypingEnd {
    let mut session = SESSION.lock().await;
    if session.as_ref().is_none_or(|open| open.token != token) {
        return LiveTypingEnd::untouched(text);
    }
    let typing = session.take().and_then(|open| open.typing);
    let Some((canvas, editor)) = typing else {
        return LiveTypingEnd::untouched(text);
    };
    let _lane = LANE.lock().await;
    let wanted = text.clone();
    let ended = blocking(editor, move |editor| {
        canvas.finish(editor, wanted.as_deref())
    })
    .await;
    match ended {
        Some((_, Ended::Placed)) => LiveTypingEnd {
            placed: true,
            rest: None,
        },
        Some((_, Ended::Rest(rest))) => LiveTypingEnd {
            placed: false,
            rest: text.map(|_| rest),
        },
        None => LiveTypingEnd::untouched(text),
    }
}
