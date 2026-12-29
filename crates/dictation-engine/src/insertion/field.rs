//! Reads of the focused field and its window for a dictation: the selection a voice edit
//! rewrites, the text before the caret a dictation is fitted to, and the window's text that
//! helps cleanup spell its names. Every privacy fact is settled before any text is read: a
//! secure field, a password manager, a private window or an excluded app is never read, and
//! window text only when the person turned context on and the window may be read.

use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};

use anlg_dictation_core::context::{
    ContextAccess, ContextExclusions, ContextSnapshot, WindowFacts, decide_context,
    may_read_for_fitting,
};
use anlg_dictation_core::corrections::FieldText;
use anlg_dictation_core::terms::OrdinaryWords;
use anlg_dictation_core::{CaretFit, fit_before_caret, fit_to_caret};

/// How much of the field on each side of the selection a read keeps.
pub const FIELD_WINDOW: usize = 4_000;
/// The longest selection a voice edit may send to the person's model.
const MAX_SELECTION_CHARS: usize = 20_000;
/// How much window text is read for a context snapshot, which keeps less.
pub const MAX_WINDOW_TEXT_CHARS: usize = 4_000;

pub const SELECTION_CHANGED: &str =
    "The selected text changed before the edit was ready. It was left unchanged.";

/// The focused field around its selection, as read now, bounded by [`FIELD_WINDOW`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldRead {
    /// The whole value's length, in the platform's own units.
    pub length: usize,
    /// Where the selection starts, in the same units.
    pub start: usize,
    pub before: String,
    pub selected: String,
    pub after: String,
    /// The field holds one line (a search box, a chat's message line), so line breaks don't
    /// belong in it.
    #[serde(default)]
    pub single_line: bool,
}

impl FieldRead {
    /// Tells whether the field still reads the same when the edit is written.
    pub fn fingerprint(&self) -> String {
        let mut hasher = DefaultHasher::new();
        (
            self.length,
            self.start,
            &self.before,
            &self.selected,
            &self.after,
        )
            .hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}

/// What the focused field and its window may be read for.
pub trait FieldSource {
    /// The app, window and field, or `None` when they can't be told.
    fn facts(&self) -> impl Future<Output = Option<WindowFacts>> + Send;
    /// The field around its selection. `deep` also reads apps that are only read for an
    /// option the person turned on (web views, whose accessibility trees cost to build).
    fn read(&self, deep: bool) -> impl Future<Output = Option<FieldRead>> + Send;
    /// The window's static text, the newest `max_chars` of it.
    fn window_text(&self, max_chars: usize) -> impl Future<Output = Option<String>> + Send;
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FieldRequest {
    pub operation_id: String,
    /// The person's opt-in to window context for cleanup.
    pub context: bool,
    /// The person's opt-in to editing a selection by voice.
    pub selection: bool,
    /// `None` while the exclusions can't be read, which denies every read.
    pub exclusions: Option<ContextExclusions>,
    /// The person's opt-in to giving cleanup the selected text the dictation replaces.
    #[serde(default)]
    pub selected_text: bool,
    /// The person's opt-in to reading the window's text from its picture, on this device, when
    /// accessibility gives none.
    #[serde(default)]
    pub ocr: bool,
    /// The languages that picture's text may be in.
    #[serde(default)]
    pub languages: Vec<String>,
}

/// The focused field as a dictation starts. Empty where it may not be read.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationField {
    /// The text around the caret, for learning what the person kept of a dictation.
    pub text: Option<FieldText>,
    /// The selected text, when a voice edit may rewrite it.
    pub selection: Option<String>,
    /// Pass to `insert_dictation` so the edit is written only over the same selection.
    pub fingerprint: Option<String>,
    /// What cleanup may use of the window.
    pub context: Option<ContextSnapshot>,
    /// The selected text, for cleanup's context, where the window may be read for it.
    #[serde(default)]
    pub selected_text: Option<String>,
}

/// The text of the window in front, read from its picture.
pub trait Screen {
    /// Text and the facts it was read under, or `None` when `exclusions` or the window's
    /// privacy deny it. `secure_field` is what accessibility says of the focused field.
    fn text(
        &self,
        secure_field: Option<bool>,
        exclusions: Option<&ContextExclusions>,
        languages: &[String],
    ) -> impl Future<Output = Option<(WindowFacts, String)>> + Send;
}

/// Fewer characters than this from accessibility are a window's title and buttons, not its text.
const READABLE_CHARS: usize = 40;

pub async fn read(
    source: &impl FieldSource,
    screen: &impl Screen,
    request: &FieldRequest,
) -> DictationField {
    let mut field = read_accessible(source, request).await;
    let readable = |context: &ContextSnapshot| {
        context
            .screen
            .as_deref()
            .and_then(|screen| screen.split_once("\n\n"))
            .is_some_and(|(_, text)| text.chars().count() >= READABLE_CHARS)
    };
    if !request.context || !request.ocr || field.context.as_ref().is_some_and(readable) {
        return field;
    }
    let secure = source.facts().await.and_then(|facts| facts.secure_field);
    let seen = screen
        .text(secure, request.exclusions.as_ref(), &request.languages)
        .await;
    if let Some((facts, text)) = seen {
        let before = field.text.as_ref().map(|text| text.before.as_str());
        let snapshot = ContextSnapshot::collect(
            &request.operation_id,
            now_ms(),
            &ContextAccess::Allowed,
            &facts,
            before,
            Some(&text),
            ordinary_words(),
        );
        field.context = snapshot.or(field.context);
    }
    field
}

async fn read_accessible(source: &impl FieldSource, request: &FieldRequest) -> DictationField {
    let exclusions = request.exclusions.as_ref();
    let Some(facts) = source.facts().await else {
        return DictationField::default();
    };
    if !may_read_for_fitting(&facts, exclusions) {
        return DictationField::default();
    }
    let Some(read) = source
        .read(request.context || request.selection || request.selected_text)
        .await
    else {
        return DictationField::default();
    };
    let access = decide_context(true, &facts, exclusions);
    let allowed = access == ContextAccess::Allowed;
    let edit = request.selection
        && allowed
        && !read.selected.is_empty()
        && read.selected.chars().count() <= MAX_SELECTION_CHARS;
    let context = if request.context && allowed {
        let window = source.window_text(MAX_WINDOW_TEXT_CHARS).await;
        ContextSnapshot::collect(
            &request.operation_id,
            now_ms(),
            &access,
            &facts,
            Some(&read.before),
            window.as_deref(),
            ordinary_words(),
        )
    } else {
        None
    };
    let selected_text = (request.selected_text && allowed && !read.selected.trim().is_empty())
        .then(|| read.selected.chars().take(MAX_SELECTION_CHARS).collect());
    DictationField {
        selected_text,
        fingerprint: edit.then(|| read.fingerprint()),
        selection: edit.then(|| read.selected.clone()),
        text: Some(FieldText {
            before: read.before,
            selected: read.selected,
            after: read.after,
        }),
        context,
    }
}

/// `text` spaced and cased for where the caret is now, between the text before and after it, and
/// on one line in a field of one line, or as given where the field may not be read. A dictation
/// never goes over text before the caret, so it never joins a sentence.
pub async fn fit(
    source: &impl FieldSource,
    text: &str,
    exclusions: Option<&ContextExclusions>,
) -> String {
    let read = match source.facts().await {
        Some(facts) if may_read_for_fitting(&facts, exclusions) => source.read(false).await,
        _ => None,
    };
    let before = read.as_ref().map(|read| read.before.as_str());
    let CaretFit { text, .. } = fit_to_caret(text, before, false);
    // A selection is typed over, so what follows it is what the dictation runs into.
    fit_before_caret(
        &text,
        read.as_ref().map(|read| read.after.as_str()),
        read.as_ref().is_some_and(|read| read.single_line),
    )
}

/// Fails unless the field still has the selection `fingerprint` was read from.
pub async fn check_selection(source: &impl FieldSource, fingerprint: &str) -> Result<(), String> {
    match source.read(true).await {
        Some(read) if read.fingerprint() == fingerprint => Ok(()),
        _ => Err(SELECTION_CHANGED.into()),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// The system word list, which tells ordinary capitalized words from names. Without one,
/// capitalized words are left out of extracted terms.
pub fn ordinary_words() -> Option<&'static OrdinaryWords> {
    static WORDS: std::sync::LazyLock<Option<OrdinaryWords>> = std::sync::LazyLock::new(|| {
        std::fs::read_to_string("/usr/share/dict/words")
            .ok()
            .map(|lines| OrdinaryWords::from_lines(&lines))
    });
    WORDS.as_ref()
}

/// Where nothing can be read for context, learning or voice edits: Windows reads only what
/// fitting needs.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub struct Unreadable;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl FieldSource for Unreadable {
    fn facts(&self) -> impl Future<Output = Option<WindowFacts>> + Send {
        std::future::ready(None)
    }

    fn read(&self, _deep: bool) -> impl Future<Output = Option<FieldRead>> + Send {
        std::future::ready(None)
    }

    fn window_text(&self, _max_chars: usize) -> impl Future<Output = Option<String>> + Send {
        std::future::ready(None)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Fake {
        facts: Option<WindowFacts>,
        read: Option<FieldRead>,
        window: Option<String>,
        reads: Mutex<Vec<&'static str>>,
    }

    impl FieldSource for Fake {
        async fn facts(&self) -> Option<WindowFacts> {
            self.facts.clone()
        }

        async fn read(&self, _deep: bool) -> Option<FieldRead> {
            self.reads.lock().unwrap().push("field");
            self.read.clone()
        }

        async fn window_text(&self, _max_chars: usize) -> Option<String> {
            self.reads.lock().unwrap().push("window");
            self.window.clone()
        }
    }

    fn notes() -> WindowFacts {
        WindowFacts {
            bundle_id: Some("com.apple.Notes".into()),
            app_name: Some("Notes".into()),
            title: Some("Launch plan".into()),
            secure_field: Some(false),
            private_window: Some(false),
            browser_host: None,
        }
    }

    fn field(before: &str, selected: &str) -> FieldRead {
        FieldRead {
            length: before.len() + selected.len(),
            start: before.len(),
            before: before.into(),
            selected: selected.into(),
            after: String::new(),
            single_line: false,
        }
    }

    /// A window accessibility can't read, whose picture has text.
    #[derive(Default)]
    struct Picture(Mutex<Vec<Option<bool>>>);

    impl Screen for Picture {
        async fn text(
            &self,
            secure_field: Option<bool>,
            _exclusions: Option<&ContextExclusions>,
            _languages: &[String],
        ) -> Option<(WindowFacts, String)> {
            self.0.lock().unwrap().push(secure_field);
            Some((
                notes(),
                "Mina Okafor reviewed the Kubernetes rollout".into(),
            ))
        }
    }

    fn request(exclusions: ContextExclusions) -> FieldRequest {
        FieldRequest {
            operation_id: "op".into(),
            context: true,
            selection: true,
            exclusions: Some(exclusions),
            selected_text: true,
            ocr: false,
            languages: Vec::new(),
        }
    }

    /// Context and voice edit read the window and field only once the privacy decision allows
    /// it: an excluded app, or a window whose privacy can't be told, is never read.
    #[tokio::test]
    async fn a_window_context_denies_is_never_read() {
        let excluded = Fake {
            facts: Some(notes()),
            read: Some(field("Ship it with ", "Kubernetes")),
            window: Some("Mina Okafor".into()),
            ..Fake::default()
        };
        let exclusions = ContextExclusions {
            apps: vec!["notes".into()],
            websites: Vec::new(),
        };
        let screen = Picture::default();
        let denied = read(&excluded, &screen, &request(exclusions)).await;
        assert!(denied.text.is_none() && denied.selection.is_none() && denied.context.is_none());
        assert!(denied.selected_text.is_none());
        assert!(excluded.reads.lock().unwrap().is_empty());

        let browser = Fake {
            facts: Some(WindowFacts {
                bundle_id: Some("com.google.Chrome".into()),
                private_window: None,
                ..notes()
            }),
            ..Fake::default()
        };
        read(&browser, &screen, &request(ContextExclusions::default())).await;
        assert!(browser.reads.lock().unwrap().is_empty());

        let allowed = Fake {
            facts: Some(notes()),
            read: Some(field("Ship it with ", "Kubernetes")),
            window: Some("Mina Okafor reviewed the Kubernetes rollout".into()),
            ..Fake::default()
        };
        let read = read(&allowed, &screen, &request(ContextExclusions::default())).await;
        assert_eq!(read.selection.as_deref(), Some("Kubernetes"));
        assert_eq!(read.selected_text.as_deref(), Some("Kubernetes"));
        assert!(read.context.is_some_and(|context| context.screen.is_some()));
        assert!(screen.0.lock().unwrap().is_empty(), "off until asked for");
    }

    #[tokio::test]
    async fn the_picture_is_read_only_when_accessibility_gives_no_text() {
        let request = FieldRequest {
            ocr: true,
            ..request(ContextExclusions::default())
        };
        let screen = Picture::default();
        let readable = Fake {
            facts: Some(notes()),
            read: Some(field("", "")),
            window: Some("Everything the window says, read by accessibility".into()),
            ..Fake::default()
        };
        read(&readable, &screen, &request).await;
        assert!(screen.0.lock().unwrap().is_empty());

        let canvas = Fake {
            facts: Some(notes()),
            ..Fake::default()
        };
        let seen = read(&canvas, &screen, &request).await.context.unwrap();
        assert!(seen.screen.unwrap().contains("Mina Okafor"));
        assert_eq!(*screen.0.lock().unwrap(), [Some(false)]);
    }

    #[tokio::test]
    async fn an_edit_is_written_only_over_the_selection_it_was_read_from() {
        let source = Fake {
            facts: Some(notes()),
            read: Some(field("Ship it with ", "Kubernetes")),
            ..Fake::default()
        };
        let fingerprint = read(
            &source,
            &Picture::default(),
            &FieldRequest {
                context: false,
                ..request(ContextExclusions::default())
            },
        )
        .await
        .fingerprint
        .unwrap();
        assert_eq!(check_selection(&source, &fingerprint).await, Ok(()));
        let changed = Fake {
            read: Some(field("Ship it with ", "Nomad")),
            ..source
        };
        assert!(check_selection(&changed, &fingerprint).await.is_err());
    }
}
