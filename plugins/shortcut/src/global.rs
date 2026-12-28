use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tauri::Manager;
use tauri_plugin_global_shortcut::{Code, Shortcut, ShortcutState};
use tauri_specta::Event;

use crate::{
    ActionShortcut, ActionShortcutEvent, AnnotateShortcutEvent, AutocompleteShortcutEvent,
    CaptureAction, CaptureShortcutEvent, CaptureShortcuts, DictationPresetEvent, DictationShortcut,
    HistoryShortcuts, MeetingShortcutEvent, MuteShortcutEvent, PasteLastAnnotationEvent,
    ShortcutMode, ShortcutPluginExt, TypedTextEvent, annotate,
    chord::{self, Chord},
    press,
};

pub fn uses_portal() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
}

const UNAVAILABLE: &str = "Global shortcuts are unavailable in this desktop session.";
const NEEDS_MODIFIER: &str = "Choose a shortcut with Control, Alt, Shift, or Command.";
const TAKEN_BY_DICTATION: &str = "This shortcut already starts dictation. Choose another one.";
const TAKEN_BY_PASTE_LAST: &str =
    "This shortcut already pastes the last dictation. Choose another one.";
const TAKEN_BY_ANNOTATE: &str = "This shortcut is already used by Show. Choose another one.";
const TAKEN_BY_CAPTURE: &str = "This shortcut is already used by Screenshots. Choose another one.";
const TAKEN_BY_PRESET: &str =
    "This shortcut already switches the dictation preset. Choose another one.";
const AUTOCOMPLETE_NEEDS_MODIFIER: &str = "On Wayland, this shortcut needs Ctrl, Alt or Super.";
const TAKEN: &str =
    "This shortcut is already used by another Librelog shortcut. Choose another one.";

#[derive(Default)]
pub struct GlobalState {
    registration: tokio::sync::Mutex<Registration>,
    /// A capture records, so the cancel shortcut cancels it.
    active: Arc<AtomicBool>,
    /// A recorded dictation can still be cancelled, by the same shortcut.
    processing: Arc<AtomicBool>,
    /// The cancel shortcuts' keys; none until they are configured, for Escape.
    cancel_code: Arc<std::sync::Mutex<Option<Vec<Code>>>>,
    /// Escape turns Annotate's ink off while this is set.
    annotate_escape: Arc<AtomicBool>,
    /// The ids of the action shortcuts, by their position in the configured
    /// list.
    action_ids: Arc<std::sync::Mutex<Vec<String>>>,
    /// The mute key is down, so its repeats mute only once.
    muted: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl GlobalState {
    /// The id of the action shortcut at `index`, as last configured.
    fn action_id(&self, index: usize) -> Option<String> {
        action_id(&self.action_ids, index)
    }
}

fn action_id(ids: &std::sync::Mutex<Vec<String>>, index: usize) -> Option<String> {
    ids.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(index)
        .cloned()
}

#[derive(Default)]
struct Registration {
    keys: Keys,
    #[cfg(target_os = "linux")]
    portal: Portal,
}

/// What Wayland's one Global Shortcuts portal session should bind: what
/// `held` holds, bound by [`desktop::run`] a moment after the last change.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Portal {
    held: bindings::Held,
}

/// Tells the binding task that what is wanted changed, starting it on the
/// first call.
#[cfg(target_os = "linux")]
fn wanted_changed(app: &tauri::AppHandle) {
    let binder = app
        .state::<std::sync::Arc<desktop::Binder>>()
        .inner()
        .clone();
    if binder.start() {
        tauri::async_runtime::spawn(desktop::run(binder.clone(), Portal::desktop(app.clone())));
    }
    binder.changed();
}

#[cfg(target_os = "linux")]
impl Portal {
    fn desktop(app: tauri::AppHandle) -> RealDesktop {
        RealDesktop(app)
    }
}

#[cfg(target_os = "linux")]
struct RealDesktop(tauri::AppHandle);

/// Who holds the shortcuts on Wayland.
#[cfg(target_os = "linux")]
enum Session {
    Compositor(compositor::Registration),
    Portal(portal::Registration),
}

#[cfg(target_os = "linux")]
impl desktop::Desktop for RealDesktop {
    type Session = Session;

    async fn wanted(&self) -> Result<Vec<bindings::Binding>, String> {
        let state = self.0.state::<GlobalState>();
        let registration = state.registration.lock().await;
        registration.portal.held.bindings()
    }

    async fn bind(
        &self,
        bindings: Vec<bindings::Binding>,
        binder: std::sync::Arc<desktop::Binder>,
    ) -> Result<(Self::Session, desktop::Triggers), desktop::Failure> {
        let changed = || {
            let app = self.0.clone();
            move |triggers| {
                app.state::<status::DesktopStatus>()
                    .triggers_changed(&app, triggers)
            }
        };
        if compositor::offered() {
            let binder = binder.clone();
            let bound = compositor::bind(self.0.clone(), bindings.clone(), changed(), move || {
                binder.changed()
            });
            match bound.await {
                Ok((bound, triggers)) => return Ok((Session::Compositor(bound), triggers)),
                Err(error) => {
                    tracing::warn!(%error, "the compositor did not bind Librelog's shortcuts");
                }
            }
        }
        let (bound, triggers) = portal::bind(self.0.clone(), bindings, changed(), move || {
            binder.changed()
        })
        .await?;
        Ok((Session::Portal(bound), triggers))
    }

    async fn close(&self, session: Self::Session) {
        match session {
            Session::Compositor(session) => session.close().await,
            Session::Portal(session) => session.close().await,
        }
    }

    fn ended(&self, session: &Self::Session) -> bool {
        match session {
            Session::Compositor(session) => session.ended(),
            Session::Portal(session) => session.ended(),
        }
    }

    fn report(&self, status: desktop::Status) {
        self.0
            .state::<status::DesktopStatus>()
            .report(&self.0, status);
    }
}

/// Remembers how Settings wrote each shortcut, so the desktop's answer can
/// be shown next to it.
#[cfg(target_os = "linux")]
fn label(app: &tauri::AppHandle, key: Shortcut, shortcut: &str) {
    app.state::<status::DesktopStatus>().label(key, shortcut);
}

/// The accelerators held through tauri-plugin-global-shortcut, kept by what
/// they do so that reconfiguring dictation never drops the paste-last
/// shortcut, and the other way round.
#[derive(Default)]
struct Keys {
    dictation: Vec<Shortcut>,
    paste_last: Option<Shortcut>,
    annotate: Option<Shortcut>,
    annotate_paste: Option<Shortcut>,
    /// Capture's shortcuts, each held on its own; they give way to every
    /// other family's.
    capture: Vec<(CaptureAction, Shortcut)>,
    /// The keys held for dictation's cancel and Annotate's ink's Escape:
    /// one handler serves both, so a key either still wants stays.
    escape: Vec<Shortcut>,
    /// Dictation records, or is transcribed or cleaned up, and takes its
    /// cancel shortcut.
    cancel_wanted: bool,
    /// Dictation records, so the mute keys are taken too.
    mute_wanted: bool,
    /// The cancel shortcuts Settings chose; none until it does, for Escape.
    cancel: Option<Vec<Shortcut>>,
    /// Annotate's ink is on and takes Escape to turn it off.
    annotate_escape_wanted: bool,
    /// The pen shortcuts Settings chose; held only while a recording runs,
    /// so their keys type as usual the rest of the time.
    annotate_pen: Vec<Shortcut>,
    annotate_pen_held: Vec<Shortcut>,
    /// An Annotate recording runs.
    annotate_recording: bool,
    /// Switches the dictation preset; gives way to every other family's.
    preset: Option<Shortcut>,
    /// Transforms the selected text; gives way as the preset one does.
    typed_text: Option<Shortcut>,
    /// Starts or stops the meeting recording; gives way as the preset one
    /// does.
    meeting: Option<Shortcut>,
    /// The action shortcuts and the other shortcuts' alternatives, each with
    /// what it does; they give way to every other Librelog shortcut.
    actions: Vec<(Action, Shortcut)>,
    /// The keys that mute a dictation while held; none while off. Held, as
    /// the cancel shortcut is, only while a dictation records.
    mute: Vec<Shortcut>,
    mute_held: Vec<Shortcut>,
    /// Takes the autocomplete suggestion. Held only while one shows, so its
    /// key, Tab unless changed, types as usual the rest of the time; on
    /// Wayland, whose portal binds its shortcuts for good, all along.
    autocomplete: Vec<Shortcut>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Starts and stops dictation; the shortcut's position in the configured
    /// list.
    Dictate(usize),
    Cancel,
    PasteLast,
    /// Annotate's start, stop and hold-to-ink key.
    Annotate,
    PasteLastAnnotation,
    /// Annotate's pen, on and off, while a recording runs.
    AnnotatePen,
    Capture(CaptureAction),
    /// Switches dictation to its next preset.
    SwitchPreset,
    /// Transforms the text selected in the focused app.
    TransformTypedText,
    /// Starts or stops the meeting recording.
    ToggleMeeting,
    /// An action shortcut; its position in the configured list.
    Run(usize),
    /// Mutes the dictation while held.
    Mute,
    /// Takes the autocomplete suggestion.
    AcceptAutocomplete,
}

trait Backend {
    fn register(&self, key: Shortcut, action: Action) -> Result<(), String>;
    fn unregister(&self, key: Shortcut) -> Result<(), String>;
}

impl Keys {
    fn add_dictation(
        &mut self,
        backend: &impl Backend,
        keys: Vec<(usize, Shortcut)>,
    ) -> Result<(), String> {
        for (source, key) in keys {
            if self.paste_last == Some(key) {
                return Err(TAKEN_BY_PASTE_LAST.into());
            }
            self.yield_annotate(backend, key)?;
            self.yield_capture(backend, key)?;
            self.yield_preset(backend, key)?;
            backend
                .register(key, Action::Dictate(source))
                .map_err(|e| {
                    format!(
                        "Could not register dictation shortcut. It may be used by another app: {e}"
                    )
                })?;
            self.dictation.push(key);
        }
        Ok(())
    }

    fn remove_dictation(&mut self, backend: &impl Backend) -> Result<(), String> {
        self.remove_cancel(backend)?;
        release(&mut self.dictation, backend)
    }

    /// Annotate never keeps a key dictation or paste-last asks for: it lets
    /// it go, so dictation behaves as it would without Annotate.
    fn yield_annotate(&mut self, backend: &impl Backend, key: Shortcut) -> Result<(), String> {
        for slot in [&mut self.annotate, &mut self.annotate_paste] {
            if *slot == Some(key) {
                backend.unregister(key)?;
                *slot = None;
                tracing::warn!("an Annotate shortcut gave way to a dictation shortcut");
            }
        }
        self.yield_pen(backend, key)
    }

    /// The pen gives way to every other Librelog shortcut: it lets the key
    /// go and stays unbound until Settings picks another.
    fn yield_pen(&mut self, backend: &impl Backend, key: Shortcut) -> Result<(), String> {
        if let Some(index) = self.annotate_pen_held.iter().position(|held| *held == key) {
            backend.unregister(key)?;
            self.annotate_pen_held.remove(index);
        }
        if let Some(index) = self.annotate_pen.iter().position(|pen| *pen == key) {
            self.annotate_pen.remove(index);
            tracing::warn!("the Annotate pen shortcut gave way to another Librelog shortcut");
        }
        Ok(())
    }

    /// Capture never keeps a key another Librelog shortcut asks for: it lets
    /// it go, so the others behave as they would without Capture.
    fn yield_capture(&mut self, backend: &impl Backend, key: Shortcut) -> Result<(), String> {
        if let Some(index) = self.capture.iter().position(|(_, held)| *held == key) {
            backend.unregister(key)?;
            let (action, _) = self.capture.remove(index);
            tracing::warn!(
                shortcut = action.name(),
                "a Capture shortcut gave way to another Librelog shortcut"
            );
        }
        Ok(())
    }

    /// The action shortcuts never keep a key another Librelog shortcut asks
    /// for: the one holding it lets it go.
    fn yield_actions(&mut self, backend: &impl Backend, key: Shortcut) -> Result<(), String> {
        if let Some(index) = self.actions.iter().position(|(_, held)| *held == key) {
            backend.unregister(key)?;
            self.actions.remove(index);
            tracing::warn!("an action shortcut gave way to another Librelog shortcut");
        }
        Ok(())
    }

    /// The preset, typed-text, meeting and action shortcuts never keep a key
    /// another Librelog shortcut asks for, as Capture's.
    fn yield_preset(&mut self, backend: &impl Backend, key: Shortcut) -> Result<(), String> {
        self.yield_actions(backend, key)?;
        if self.preset == Some(key) {
            backend.unregister(key)?;
            self.preset = None;
            tracing::warn!("the dictation preset shortcut gave way to another Librelog shortcut");
        }
        if self.typed_text == Some(key) {
            backend.unregister(key)?;
            self.typed_text = None;
            tracing::warn!("the typed-text shortcut gave way to another Librelog shortcut");
        }
        if self.meeting == Some(key) {
            backend.unregister(key)?;
            self.meeting = None;
            tracing::warn!("the meeting shortcut gave way to another Librelog shortcut");
        }
        Ok(())
    }

    /// The cancel shortcut, alone and with each dictation shortcut's
    /// modifiers, which may still be held.
    fn add_cancel(&mut self, backend: &impl Backend) -> Result<(), String> {
        self.cancel_wanted = true;
        self.mute_wanted = true;
        self.sync_escape(backend)
    }

    /// As [`Self::add_cancel`], for a dictation that no longer records.
    fn add_processing_cancel(&mut self, backend: &impl Backend) -> Result<(), String> {
        self.cancel_wanted = true;
        self.mute_wanted = false;
        self.sync_escape(backend)
    }

    fn remove_cancel(&mut self, backend: &impl Backend) -> Result<(), String> {
        self.cancel_wanted = false;
        self.mute_wanted = false;
        self.sync_escape(backend)
    }

    /// Replaces the cancel shortcuts; with none, no key cancels. Their keys
    /// are taken again at once if dictation wants them.
    fn set_cancel(
        &mut self,
        backend: &impl Backend,
        keys: impl IntoIterator<Item = Shortcut>,
    ) -> Result<(), String> {
        let wanted = std::mem::take(&mut self.cancel_wanted);
        self.sync_escape(backend)?;
        self.cancel = Some(keys.into_iter().collect());
        self.cancel_wanted = wanted;
        self.sync_escape(backend)
    }

    /// The keys dictation's cancel and Annotate's Escape want now: alone,
    /// and with the modifiers of their shortcuts, which may still be held.
    fn wanted_escape(&self) -> Vec<Shortcut> {
        let mut wanted = Vec::new();
        if self.cancel_wanted {
            let escape = [Shortcut::new(None, Code::Escape)];
            for cancel in self.cancel.as_deref().unwrap_or(&escape) {
                wanted.push(*cancel);
                wanted.extend(
                    self.dictation.iter().map(|shortcut| {
                        Shortcut::new(Some(cancel.mods | shortcut.mods), cancel.key)
                    }),
                );
            }
        }
        if self.annotate_escape_wanted {
            wanted.push(Shortcut::new(None, Code::Escape));
            wanted.extend(
                self.annotate
                    .into_iter()
                    .chain(
                        self.actions.iter().filter_map(|(action, key)| {
                            (*action == Action::Annotate).then_some(*key)
                        }),
                    )
                    .map(|shortcut| Shortcut::new(Some(shortcut.mods), Code::Escape)),
            );
        }
        let mut keys: Vec<Shortcut> = Vec::new();
        for key in wanted {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    /// Holds exactly the Escape keys someone wants, and the mute key while
    /// dictation does, never one of them.
    fn sync_escape(&mut self, backend: &impl Backend) -> Result<(), String> {
        release(&mut self.mute_held, backend)?;
        self.sync_escape_keys(backend)?;
        self.sync_mute(backend);
        Ok(())
    }

    fn sync_escape_keys(&mut self, backend: &impl Backend) -> Result<(), String> {
        let wanted = self.wanted_escape();
        while let Some(index) = self.escape.iter().position(|key| !wanted.contains(key)) {
            backend.unregister(self.escape[index])?;
            self.escape.remove(index);
        }
        for key in wanted {
            if !self.escape.contains(&key) {
                backend.register(key, Action::Cancel)?;
                self.escape.push(key);
            }
        }
        Ok(())
    }

    /// Whether `key` cancels a dictation.
    fn cancels(&self, key: Shortcut) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|cancel| cancel.contains(&key))
    }

    /// Whether one of Annotate's shortcuts uses `key`.
    fn annotates(&self, key: Shortcut) -> bool {
        [self.annotate, self.annotate_paste].contains(&Some(key))
            || self.annotate_pen.contains(&key)
    }

    /// Replaces the mute keys, or turns them off; they are taken again at
    /// once if a dictation records.
    fn set_mute(
        &mut self,
        backend: &impl Backend,
        keys: impl IntoIterator<Item = Shortcut>,
    ) -> Result<(), String> {
        self.mute = keys.into_iter().collect();
        self.sync_escape(backend)
    }

    /// The mute key while dictation records: alone and with the modifiers of
    /// the dictation shortcuts, which may still be held. A key the cancel
    /// shortcut or another Librelog shortcut holds stays theirs.
    fn wanted_mute(&self) -> Vec<Shortcut> {
        if !self.mute_wanted {
            return Vec::new();
        }
        let escape = self.wanted_escape();
        let mut keys: Vec<Shortcut> = Vec::new();
        let wanted = self.mute.iter().flat_map(|mute| {
            std::iter::once(*mute).chain(
                self.dictation
                    .iter()
                    .map(|shortcut| Shortcut::new(Some(mute.mods | shortcut.mods), mute.key)),
            )
        });
        for key in wanted {
            if !keys.contains(&key) && !escape.contains(&key) && !self.holds(key) {
                keys.push(key);
            }
        }
        keys
    }

    /// Whether another family of Librelog shortcuts holds `key`.
    fn holds(&self, key: Shortcut) -> bool {
        self.dictation.contains(&key)
            || [
                self.paste_last,
                self.annotate,
                self.annotate_paste,
                self.preset,
                self.typed_text,
                self.meeting,
            ]
            .contains(&Some(key))
            || self.annotate_pen_held.contains(&key)
            || self.capture.iter().any(|(_, held)| *held == key)
            || self.actions.iter().any(|(_, held)| *held == key)
    }

    /// Takes the mute keys [`Self::wanted_mute`] asks for. One the system
    /// refuses is left out: muting is a convenience, the dictation goes on.
    fn sync_mute(&mut self, backend: &impl Backend) {
        for key in self.wanted_mute() {
            match backend.register(key, Action::Mute) {
                Ok(()) => self.mute_held.push(key),
                Err(error) => tracing::warn!(%error, "the mute key could not be taken"),
            }
        }
    }

    /// Holds `keys` for the autocomplete suggestion, or lets go of them. A
    /// key another Librelog shortcut uses stays theirs, and the error says so.
    fn set_autocomplete(
        &mut self,
        backend: &impl Backend,
        keys: impl IntoIterator<Item = Shortcut>,
    ) -> Result<(), String> {
        let keys: Vec<Shortcut> = keys.into_iter().collect();
        if self.autocomplete == keys {
            return Ok(());
        }
        release(&mut self.autocomplete, backend)?;
        let mut result = Ok(());
        for key in keys {
            let taken = self.holds(key)
                || self.escape.contains(&key)
                || self.mute_held.contains(&key)
                || self.autocomplete.contains(&key);
            let registered = if taken {
                Err(TAKEN.into())
            } else {
                backend.register(key, Action::AcceptAutocomplete)
            };
            match registered {
                Ok(()) => self.autocomplete.push(key),
                Err(error) => result = result.and(Err(error)),
            }
        }
        result
    }

    /// Replaces the paste-last shortcut with `key`, or only removes it.
    fn set_paste_last(
        &mut self,
        backend: &impl Backend,
        key: Option<Shortcut>,
    ) -> Result<(), String> {
        if let Some(current) = self.paste_last {
            backend.unregister(current)?;
            self.paste_last = None;
        }
        let Some(key) = key else {
            return Ok(());
        };
        if self.dictation.contains(&key) {
            return Err(TAKEN_BY_DICTATION.into());
        }
        self.yield_annotate(backend, key)?;
        self.yield_capture(backend, key)?;
        self.yield_preset(backend, key)?;
        backend.register(key, Action::PasteLast).map_err(|e| {
            format!(
                "Could not register the paste last dictation shortcut. It may be used by another app: {e}"
            )
        })?;
        self.paste_last = Some(key);
        Ok(())
    }
}

impl Keys {
    /// Replaces Annotate's two shortcuts; `None` leaves one out. Neither may
    /// be a dictation shortcut, the paste-last one or the other.
    fn set_annotate(
        &mut self,
        backend: &impl Backend,
        annotate: Option<Shortcut>,
        paste: Option<Shortcut>,
    ) -> Result<(), String> {
        for current in [self.annotate.take(), self.annotate_paste.take()]
            .into_iter()
            .flatten()
        {
            backend.unregister(current)?;
        }
        if annotate.is_some() && annotate == paste {
            return Err(TAKEN.into());
        }
        for (key, action) in [
            (annotate, Action::Annotate),
            (paste, Action::PasteLastAnnotation),
        ] {
            let Some(key) = key else { continue };
            if self.dictation.contains(&key) {
                return Err(TAKEN_BY_DICTATION.into());
            }
            if self.paste_last == Some(key) {
                return Err(TAKEN_BY_PASTE_LAST.into());
            }
            self.yield_capture(backend, key)?;
            self.yield_preset(backend, key)?;
            self.yield_pen(backend, key)?;
            backend.register(key, action).map_err(|e| {
                format!("Could not register the Show shortcut. It may be used by another app: {e}")
            })?;
            match action {
                Action::Annotate => self.annotate = Some(key),
                _ => self.annotate_paste = Some(key),
            }
        }
        Ok(())
    }

    /// Escape, alone and with the Annotate shortcut's modifiers, which may be
    /// held while inking. Keys dictation also wants are shared.
    fn add_annotate_escape(&mut self, backend: &impl Backend) -> Result<(), String> {
        self.annotate_escape_wanted = true;
        self.sync_escape(backend)
    }

    fn remove_annotate_escape(&mut self, backend: &impl Backend) -> Result<(), String> {
        self.annotate_escape_wanted = false;
        self.sync_escape(backend)
    }

    /// Replaces the pen shortcuts; none leaves the pen out. None may be any
    /// other Librelog shortcut. Held at once only while recording.
    fn set_annotate_pen(
        &mut self,
        backend: &impl Backend,
        keys: impl IntoIterator<Item = Shortcut>,
    ) -> Result<(), String> {
        self.annotate_pen.clear();
        self.sync_pen(backend)?;
        let keys: Vec<Shortcut> = keys.into_iter().collect();
        for key in &keys {
            if self.dictation.contains(key) {
                return Err(TAKEN_BY_DICTATION.into());
            }
            if self.paste_last == Some(*key) {
                return Err(TAKEN_BY_PASTE_LAST.into());
            }
            if self.annotates(*key) {
                return Err(TAKEN.into());
            }
            if self.capture.iter().any(|(_, held)| held == key) {
                return Err(TAKEN_BY_CAPTURE.into());
            }
            if self.preset == Some(*key) {
                return Err(TAKEN_BY_PRESET.into());
            }
        }
        self.annotate_pen = keys;
        self.sync_pen(backend)
    }

    /// A recording began (`true`) or ended: the pen's keys are held only in
    /// between.
    fn set_annotate_recording(
        &mut self,
        backend: &impl Backend,
        recording: bool,
    ) -> Result<(), String> {
        self.annotate_recording = recording;
        self.sync_pen(backend)
    }

    /// Holds the pen shortcuts exactly while a recording runs.
    fn sync_pen(&mut self, backend: &impl Backend) -> Result<(), String> {
        let wanted = if self.annotate_recording {
            self.annotate_pen.clone()
        } else {
            Vec::new()
        };
        if self.annotate_pen_held == wanted {
            return Ok(());
        }
        release(&mut self.annotate_pen_held, backend)?;
        for key in wanted {
            backend.register(key, Action::AnnotatePen).map_err(|e| {
                format!(
                    "Could not register the Show pen shortcut. It may be used by another app: {e}"
                )
            })?;
            self.annotate_pen_held.push(key);
        }
        Ok(())
    }
}

impl Keys {
    /// Replaces Capture's shortcuts. Each registers on its own: one that
    /// another Librelog shortcut holds, that an earlier one in `keys` took,
    /// that did not parse (`Err`), or that the system refused is left out,
    /// and the error names every one left out.
    #[cfg(test)]
    fn set_capture(
        &mut self,
        backend: &impl Backend,
        keys: Vec<(CaptureAction, Result<Shortcut, String>)>,
    ) -> Result<(), String> {
        self.set_screen_keys(backend, false, keys)
    }

    /// The same for the screen history's shortcuts (`history`), which live with Capture's.
    fn set_screen_keys(
        &mut self,
        backend: &impl Backend,
        history: bool,
        keys: Vec<(CaptureAction, Result<Shortcut, String>)>,
    ) -> Result<(), String> {
        while let Some(index) = self
            .capture
            .iter()
            .position(|(action, _)| action.of_history() == history)
        {
            backend.unregister(self.capture[index].1)?;
            self.capture.remove(index);
        }
        let mut failed = Vec::new();
        for (action, key) in keys {
            let registered = key.and_then(|key| {
                if self.dictation.contains(&key) {
                    return Err(TAKEN_BY_DICTATION.to_string());
                }
                if self.paste_last == Some(key) {
                    return Err(TAKEN_BY_PASTE_LAST.to_string());
                }
                if self.annotates(key) {
                    return Err(TAKEN_BY_ANNOTATE.to_string());
                }
                if self.capture.iter().any(|(_, held)| *held == key) {
                    return Err(TAKEN.to_string());
                }
                self.yield_preset(backend, key)?;
                backend
                    .register(key, Action::Capture(action))
                    .map_err(|e| format!("It may be used by another app: {e}"))?;
                self.capture.push((action, key));
                Ok(())
            });
            if let Err(error) = registered {
                failed.push(format!(
                    "Could not register the {} shortcut. {error}",
                    action.name()
                ));
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join("\n"))
        }
    }

    /// Replaces the preset shortcut; `None` only removes it. It may not be
    /// any other Librelog shortcut, and gives its key up to one registered
    /// later. A key that is refused leaves the current one registered.
    fn set_preset(&mut self, backend: &impl Backend, key: Option<Shortcut>) -> Result<(), String> {
        let Some(key) = key else {
            if let Some(current) = self.preset.take() {
                backend.unregister(current)?;
            }
            return Ok(());
        };
        if self.preset == Some(key) {
            return Ok(());
        }
        if self.dictation.contains(&key) {
            return Err(TAKEN_BY_DICTATION.into());
        }
        if self.paste_last == Some(key) {
            return Err(TAKEN_BY_PASTE_LAST.into());
        }
        if self.annotates(key) {
            return Err(TAKEN_BY_ANNOTATE.into());
        }
        if self.capture.iter().any(|(_, held)| *held == key) {
            return Err(TAKEN_BY_CAPTURE.into());
        }
        if self.typed_text == Some(key) || self.meeting == Some(key) || self.cancels(key) {
            return Err(TAKEN.into());
        }
        self.yield_actions(backend, key)?;
        let previous = self.preset;
        if let Some(current) = previous {
            backend.unregister(current)?;
            self.preset = None;
        }
        // Another app holding the key leaves the preset on the one it had.
        if let Err(error) = backend.register(key, Action::SwitchPreset) {
            if let Some(previous) = previous
                && backend.register(previous, Action::SwitchPreset).is_ok()
            {
                self.preset = Some(previous);
            }
            return Err(format!(
                "Could not register the dictation preset shortcut. It may be used by another app: {error}"
            ));
        }
        self.preset = Some(key);
        Ok(())
    }

    /// Replaces the typed-text shortcut; `None` only removes it. Like the
    /// preset one, it may not be any other Librelog shortcut, gives its key up
    /// to one registered later, and keeps the current key when refused.
    fn set_typed_text(
        &mut self,
        backend: &impl Backend,
        key: Option<Shortcut>,
    ) -> Result<(), String> {
        let Some(key) = key else {
            if let Some(current) = self.typed_text.take() {
                backend.unregister(current)?;
            }
            return Ok(());
        };
        if self.typed_text == Some(key) {
            return Ok(());
        }
        if self.dictation.contains(&key) {
            return Err(TAKEN_BY_DICTATION.into());
        }
        if self.paste_last == Some(key) {
            return Err(TAKEN_BY_PASTE_LAST.into());
        }
        if self.annotates(key) {
            return Err(TAKEN_BY_ANNOTATE.into());
        }
        if self.capture.iter().any(|(_, held)| *held == key) {
            return Err(TAKEN_BY_CAPTURE.into());
        }
        if self.preset == Some(key) {
            return Err(TAKEN_BY_PRESET.into());
        }
        // Taken only while dictating, it would fail to register then.
        if self.cancels(key) || self.meeting == Some(key) {
            return Err(TAKEN.into());
        }
        self.yield_actions(backend, key)?;
        let previous = self.typed_text.take();
        if let Some(current) = previous {
            backend.unregister(current)?;
        }
        if let Err(error) = backend.register(key, Action::TransformTypedText) {
            if let Some(previous) = previous
                && backend
                    .register(previous, Action::TransformTypedText)
                    .is_ok()
            {
                self.typed_text = Some(previous);
            }
            return Err(format!(
                "Could not register the transform typed text shortcut. It may be used by another app: {error}"
            ));
        }
        self.typed_text = Some(key);
        Ok(())
    }

    /// Replaces the meeting shortcut; `None` only removes it. Like the
    /// typed-text one, it may not be any other Librelog shortcut, gives its
    /// key up to one registered later, and keeps the current key when
    /// refused.
    fn set_meeting(&mut self, backend: &impl Backend, key: Option<Shortcut>) -> Result<(), String> {
        let Some(key) = key else {
            if let Some(current) = self.meeting.take() {
                backend.unregister(current)?;
            }
            return Ok(());
        };
        if self.meeting == Some(key) {
            return Ok(());
        }
        if self.dictation.contains(&key) {
            return Err(TAKEN_BY_DICTATION.into());
        }
        if self.paste_last == Some(key) {
            return Err(TAKEN_BY_PASTE_LAST.into());
        }
        if self.annotates(key) {
            return Err(TAKEN_BY_ANNOTATE.into());
        }
        if self.capture.iter().any(|(_, held)| *held == key) {
            return Err(TAKEN_BY_CAPTURE.into());
        }
        if self.preset == Some(key) {
            return Err(TAKEN_BY_PRESET.into());
        }
        if self.typed_text == Some(key) || self.cancels(key) {
            return Err(TAKEN.into());
        }
        self.yield_actions(backend, key)?;
        let previous = self.meeting.take();
        if let Some(current) = previous {
            backend.unregister(current)?;
        }
        if let Err(error) = backend.register(key, Action::ToggleMeeting) {
            if let Some(previous) = previous
                && backend.register(previous, Action::ToggleMeeting).is_ok()
            {
                self.meeting = Some(previous);
            }
            return Err(format!(
                "Could not register the meeting shortcut. It may be used by another app: {error}"
            ));
        }
        self.meeting = Some(key);
        Ok(())
    }

    /// Replaces the action shortcuts. Each registers on its own, after every
    /// other Librelog shortcut: one another shortcut holds, that an earlier
    /// one in `keys` took, that did not parse (`Err`), or that the system
    /// refused is left out, and the error names every one left out.
    fn set_actions(
        &mut self,
        backend: &impl Backend,
        keys: Vec<(Action, Result<Shortcut, String>)>,
    ) -> Result<(), String> {
        while let Some((_, key)) = self.actions.last().copied() {
            backend.unregister(key)?;
            self.actions.pop();
        }
        let mut failed = Vec::new();
        for (action, key) in keys {
            let registered = key.and_then(|key| {
                if self.dictation.contains(&key) {
                    return Err(TAKEN_BY_DICTATION.to_string());
                }
                if self.paste_last == Some(key) {
                    return Err(TAKEN_BY_PASTE_LAST.to_string());
                }
                if self.annotates(key) {
                    return Err(TAKEN_BY_ANNOTATE.to_string());
                }
                if self.capture.iter().any(|(_, held)| *held == key) {
                    return Err(TAKEN_BY_CAPTURE.to_string());
                }
                if self.preset == Some(key) {
                    return Err(TAKEN_BY_PRESET.to_string());
                }
                if [self.typed_text, self.meeting].contains(&Some(key))
                    || self.cancels(key)
                    || self.actions.iter().any(|(_, held)| *held == key)
                {
                    return Err(TAKEN.to_string());
                }
                backend
                    .register(key, action)
                    .map_err(|e| format!("It may be used by another app: {e}"))?;
                self.actions.push((action, key));
                Ok(())
            });
            if let Err(error) = registered {
                failed.push(format!("Could not register a dictation shortcut. {error}"));
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join("\n"))
        }
    }
}

fn release(keys: &mut Vec<Shortcut>, backend: &impl Backend) -> Result<(), String> {
    while let Some(key) = keys.last().copied() {
        backend.unregister(key)?;
        keys.pop();
    }
    Ok(())
}

/// Who a press of a cancel key is for: `(dictation, annotate)`. A dictation
/// that records takes its cancel key first, so Escape while dictating over
/// an annotation cancels the dictation and leaves the ink on, as in Hex;
/// otherwise Escape turns Annotate's ink off.
pub(crate) fn escape_reaches(
    dictating: bool,
    annotate_escape: bool,
    key: Code,
    cancel: &[Code],
) -> (bool, bool) {
    let dictation = dictating && cancel.contains(&key);
    (
        dictation,
        annotate_escape && !dictation && key == Code::Escape,
    )
}

struct Global<'a> {
    shortcuts: &'a GlobalShortcut,
    active: &'a Arc<AtomicBool>,
    processing: &'a Arc<AtomicBool>,
    annotate_escape: &'a Arc<AtomicBool>,
    cancel_code: &'a Arc<std::sync::Mutex<Option<Vec<Code>>>>,
    action_ids: &'a Arc<std::sync::Mutex<Vec<String>>>,
    muted: &'a Arc<AtomicBool>,
}

/// Dictation's own keys are pressed while it types live, and must not pass for the person typing.
fn note_own_press(state: ShortcutState) {
    #[cfg(target_os = "macos")]
    if state == ShortcutState::Pressed {
        anlg_shortcut_macos::own_presses::note();
    }
    #[cfg(target_os = "linux")]
    if state == ShortcutState::Pressed {
        anlg_desktop_portal::note_shortcut_press();
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = state;
}

impl Backend for Global<'_> {
    fn register(&self, key: Shortcut, action: Action) -> Result<(), String> {
        let registered = match action {
            Action::Dictate(source) => self.shortcuts.on_shortcut(key, move |app, _, event| {
                note_own_press(event.state);
                let input = if event.state == ShortcutState::Pressed {
                    press::Input::Press
                } else {
                    press::Input::Release
                };
                press::input(app, source, input);
            }),
            Action::Cancel => {
                let recording = self.active.clone();
                let processing = self.processing.clone();
                let annotate = self.annotate_escape.clone();
                let cancel = self.cancel_code.clone();
                self.shortcuts
                    .on_shortcut(key, move |app, shortcut, event| {
                        note_own_press(event.state);
                        if event.state != ShortcutState::Pressed {
                            return;
                        }
                        let cancel = cancel.lock().unwrap_or_else(|e| e.into_inner());
                        let (dictation, ink) = escape_reaches(
                            recording.load(Ordering::SeqCst) || processing.load(Ordering::SeqCst),
                            annotate.load(Ordering::SeqCst),
                            shortcut.key,
                            cancel.as_deref().unwrap_or(&[Code::Escape]),
                        );
                        drop(cancel);
                        if dictation {
                            press::cancel_pressed(app);
                        }
                        if ink {
                            let _ = AnnotateShortcutEvent::Escape.emit(app);
                        }
                    })
            }
            Action::Annotate => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    annotate::pressed(app);
                } else {
                    #[cfg(target_os = "linux")]
                    anlg_desktop_portal::note_shortcut_release();
                    annotate::released(app);
                }
            }),
            Action::PasteLastAnnotation => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    let _ = PasteLastAnnotationEvent {}.emit(app);
                }
            }),
            Action::AnnotatePen => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    let _ = AnnotateShortcutEvent::Pen.emit(app);
                }
            }),
            Action::PasteLast => self.shortcuts.on_shortcut(key, |app, _, event| {
                crate::paste_hold::edge(app, event.state == ShortcutState::Pressed);
            }),
            Action::Capture(action) => self.shortcuts.on_shortcut(key, move |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    let _ = CaptureShortcutEvent { action }.emit(app);
                }
            }),
            Action::SwitchPreset => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    let _ = DictationPresetEvent { preset: None }.emit(app);
                }
            }),
            Action::TransformTypedText => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Released {
                    let _ = TypedTextEvent {}.emit(app);
                }
            }),
            Action::ToggleMeeting => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    let _ = MeetingShortcutEvent {}.emit(app);
                }
            }),
            // On release: what goes in must not meet the key still down.
            Action::AcceptAutocomplete => self.shortcuts.on_shortcut(key, |app, _, event| {
                if event.state == ShortcutState::Released {
                    let _ = AutocompleteShortcutEvent {}.emit(app);
                }
            }),
            // Muted from the press to the release; the key's repeats in
            // between change nothing.
            Action::Mute => {
                let muted = self.muted.clone();
                self.shortcuts.on_shortcut(key, move |app, _, event| {
                    note_own_press(event.state);
                    let down = event.state == ShortcutState::Pressed;
                    if muted.swap(down, Ordering::SeqCst) != down {
                        let _ = MuteShortcutEvent { muted: down }.emit(app);
                    }
                })
            }
            // On release, so what it types doesn't go in with the shortcut's
            // modifiers held.
            Action::Run(index) => {
                let ids = self.action_ids.clone();
                self.shortcuts.on_shortcut(key, move |app, _, event| {
                    if event.state == ShortcutState::Released
                        && let Some(id) = action_id(&ids, index)
                    {
                        let _ = ActionShortcutEvent { id }.emit(app);
                    }
                })
            }
        };
        registered.map_err(|e| e.to_string())
    }

    fn unregister(&self, key: Shortcut) -> Result<(), String> {
        self.shortcuts.unregister(key).map_err(|e| e.to_string())
    }
}

/// None where tauri-plugin-global-shortcut isn't running: on Wayland, or when
/// it failed to start.
fn global<'a>(app: &'a tauri::AppHandle, state: &'a GlobalState) -> Option<Global<'a>> {
    app.try_state::<GlobalShortcut>().map(|shortcuts| Global {
        shortcuts: shortcuts.inner(),
        active: &state.active,
        processing: &state.processing,
        annotate_escape: &state.annotate_escape,
        cancel_code: &state.cancel_code,
        action_ids: &state.action_ids,
        muted: &state.muted,
    })
}

/// The configured shortcuts, each paired with its position in the list and
/// registered once.
#[derive(Default)]
struct Plan {
    #[cfg(target_os = "macos")]
    native: Vec<(usize, anlg_shortcut_macos::Trigger)>,
    /// Modifier-only, sided and mouse shortcuts, held by the native
    /// backends ([`crate::chord`]).
    chords: Vec<(usize, Chord)>,
    /// The Caps Lock shortcut's position (macOS).
    #[cfg(target_os = "macos")]
    caps_lock: Option<usize>,
    accelerators: Vec<(usize, Shortcut)>,
}

type GlobalShortcut = tauri_plugin_global_shortcut::GlobalShortcut<tauri::Wry>;

/// Registers every shortcut in `shortcuts`; any of them starts and stops
/// dictation, as its mode says. An empty list unregisters them all. If one
/// cannot be registered, none stay registered. Any of `cancel` cancels the
/// dictation recording or being processed, and is taken from other apps only
/// while there is one;
/// with none, no key cancels it. The Wayland portal binds its own cancel shortcut for good.
#[tauri::command]
#[specta::specta]
pub async fn configure(
    app: tauri::AppHandle,
    shortcuts: Vec<DictationShortcut>,
    cancel: Vec<String>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let readings: Vec<press::Reading> = shortcuts
        .iter()
        .map(|entry| press::Reading {
            mode: effective_mode(&entry.shortcut, entry.mode),
            ends_on_release: ends_on_release(&entry.shortcut),
        })
        .collect();
    let shortcuts: Vec<String> = shortcuts.into_iter().map(|entry| entry.shortcut).collect();
    let plan = plan(&shortcuts, global_available)?;
    let cancel = cancel
        .iter()
        .filter(|cancel| !cancel.trim().is_empty() && !uses_portal())
        .map(|cancel| cancel_key(cancel))
        .collect::<Result<Vec<_>, _>>()?;
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    state.active.store(false, Ordering::SeqCst);
    app.state::<press::Presses>().configure(readings);
    unregister(&app, &state, registration)?;
    *state.cancel_code.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(cancel.iter().map(|key| key.key).collect());
    if let Some(global) = global(&app, &state) {
        registration.keys.set_cancel(&global, cancel)?;
    }

    #[cfg(target_os = "linux")]
    if uses_portal() {
        for (source, key) in &plan.accelerators {
            label(&app, *key, &shortcuts[*source]);
        }
        let held = &registration.portal.held;
        held.set_chords(
            plan.chords
                .into_iter()
                .map(|(source, chord)| (source, chord, shortcuts[source].clone()))
                .collect(),
        );
        let result = registration.keys.add_dictation(held, plan.accelerators);
        if result.is_err() {
            let _ = registration.keys.remove_dictation(held);
        }
        wanted_changed(&app);
        return result;
    }

    let result = (|| {
        #[cfg(target_os = "macos")]
        if !plan.native.is_empty() || !plan.chords.is_empty() || plan.caps_lock.is_some() {
            app.shortcut()
                .register_triggers(
                    plan.native,
                    plan.chords,
                    plan.caps_lock,
                    state.active.clone(),
                )
                .map_err(|e| e.to_string())?;
        }
        #[cfg(not(target_os = "macos"))]
        if !plan.chords.is_empty() {
            app.shortcut()
                .register_chords(plan.chords)
                .map_err(|e| e.to_string())?;
        }
        if plan.accelerators.is_empty() {
            return Ok(());
        }
        let global = global(&app, &state).ok_or(UNAVAILABLE)?;
        registration.keys.add_dictation(&global, plan.accelerators)
    })();
    if result.is_err() {
        let _ = unregister(&app, &state, registration);
    } else if state.processing.load(Ordering::SeqCst)
        && let Some(global) = global(&app, &state)
    {
        // A dictation still being processed outlives a change of shortcuts.
        registration.keys.add_processing_cancel(&global)?;
    }
    result
}

/// Releases the dictation shortcuts; the paste-last one stays. On Wayland
/// the portal session keeps them until the next rebind.
fn unregister(
    app: &tauri::AppHandle,
    state: &GlobalState,
    registration: &mut Registration,
) -> Result<(), String> {
    app.shortcut().unregister().map_err(|e| e.to_string())?;
    if let Some(global) = global(app, state) {
        registration.keys.remove_dictation(&global)?;
    }
    #[cfg(target_os = "linux")]
    if uses_portal() {
        registration.portal.held.set_chords(Vec::new());
        registration
            .keys
            .remove_dictation(&registration.portal.held)?;
    }
    Ok(())
}

/// Registers `shortcut`, a key with modifiers, to paste the last dictation
/// again, replacing the previous one; `None` unregisters it. The dictation
/// shortcuts are left as they are. Fires on key press only.
#[tauri::command]
#[specta::specta]
pub async fn configure_paste_last(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let key = shortcut
        .as_deref()
        .map(|shortcut| paste_last_key(shortcut, global_available))
        .transpose()?;
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    #[cfg(target_os = "linux")]
    if uses_portal() {
        if let (Some(key), Some(shortcut)) = (key, shortcut.as_deref()) {
            label(&app, key, shortcut);
        }
        let result = registration
            .keys
            .set_paste_last(&registration.portal.held, key);
        wanted_changed(&app);
        return result;
    }
    match global(&app, &state) {
        Some(global) => registration.keys.set_paste_last(&global, key),
        None if key.is_some() => Err(UNAVAILABLE.into()),
        None => Ok(()),
    }
}

/// A capture began (`active`) or ended. `by_shortcut` is false for one
/// that no dictation shortcut started, such as the CLI's: any shortcut's
/// press then stops it. The cancel shortcut is taken while it records.
#[tauri::command]
#[specta::specta]
pub async fn set_active(
    app: tauri::AppHandle,
    active: bool,
    by_shortcut: bool,
) -> Result<(), String> {
    let state = app.state::<GlobalState>();
    let mut registration = state.registration.lock().await;
    #[cfg(target_os = "macos")]
    app.state::<crate::handler::Handler>().set_recording(active);
    app.state::<crate::cancel_confirm::CancelConfirm>()
        .set_active(active);
    let presses = app.state::<press::Presses>();
    if active {
        presses.activate(by_shortcut);
    } else {
        presses.deactivate();
    }
    sync_cancel(&app, &state, &mut registration)
}

/// Whether a dictation that no longer records can still be cancelled: the
/// cancel shortcut is then taken for it too.
#[tauri::command]
#[specta::specta]
pub async fn set_processing(app: tauri::AppHandle, processing: bool) -> Result<(), String> {
    let state = app.state::<GlobalState>();
    let mut registration = state.registration.lock().await;
    state.processing.store(processing, Ordering::SeqCst);
    sync_cancel(&app, &state, &mut registration)
}

/// Takes the cancel shortcut while there is something to cancel, and lets it
/// go otherwise, so it reaches other apps.
fn sync_cancel(
    app: &tauri::AppHandle,
    state: &GlobalState,
    registration: &mut Registration,
) -> Result<(), String> {
    let armed = app.state::<press::Presses>().armed();
    state.active.store(armed, Ordering::SeqCst);
    if !armed {
        state.muted.store(false, Ordering::SeqCst);
    }
    #[cfg(target_os = "linux")]
    if uses_portal() {
        return Ok(());
    }
    let Some(global) = global(app, state) else {
        return Ok(());
    };
    if armed {
        registration.keys.add_cancel(&global)
    } else if state.processing.load(Ordering::SeqCst) {
        registration.keys.add_processing_cancel(&global)
    } else {
        registration.keys.remove_cancel(&global)
    }
}

/// macOS's event tap heard Escape while a shortcut is held: whether it
/// cancels, as the Escape hot key would.
#[cfg(target_os = "macos")]
pub(crate) fn tap_cancels<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    let state = app.state::<GlobalState>();
    state.active.load(Ordering::SeqCst)
        && state
            .cancel_code
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_none_or(|codes| codes.contains(&Code::Escape))
        && crate::cancel_confirm::pressed(app)
}

/// Registers Annotate's shortcut, which starts, stops and inks, and its
/// paste-last-annotation shortcut, replacing the previous ones; `None`
/// leaves one out. Each needs a key with modifiers. If one cannot be
/// registered, neither stays registered. `pen` turns drawing on and off and
/// is held only while a recording runs; Shift with a key is enough. The
/// Wayland portal binds its shortcuts once, for good, so there the pen is
/// left to the capsule.
#[tauri::command]
#[specta::specta]
pub async fn configure_annotate(
    app: tauri::AppHandle,
    shortcut: Option<String>,
    paste: Option<String>,
    pen: Vec<String>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let key = |shortcut: &Option<String>| {
        shortcut
            .as_deref()
            .map(|shortcut| paste_last_key(shortcut, global_available))
            .transpose()
    };
    let (annotate_key, paste_key) = (key(&shortcut)?, key(&paste)?);
    // A pen shortcut that doesn't parse is reported, but never keeps the
    // other two from registering.
    let pen_keys = pen
        .iter()
        .map(|pen| paste_last_key(pen, global_available))
        .collect::<Result<Vec<_>, _>>();
    #[cfg(target_os = "linux")]
    for (key, shortcut) in [(annotate_key, &shortcut), (paste_key, &paste)] {
        if let (Some(key), Some(shortcut)) = (key, shortcut) {
            label(&app, key, shortcut);
        }
    }
    let (annotate, paste) = (annotate_key, paste_key);
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    // A release lost to re-registering would leave the key held forever.
    app.state::<annotate::AnnotateGesture>().release_key();
    #[cfg(target_os = "linux")]
    if uses_portal() {
        let held = &registration.portal.held;
        let result = registration.keys.set_annotate(held, annotate, paste);
        if result.is_err() {
            let _ = registration.keys.set_annotate(held, None, None);
        }
        wanted_changed(&app);
        return result;
    }
    let Some(global) = global(&app, &state) else {
        return if annotate.is_none()
            && paste.is_none()
            && pen_keys.is_ok_and(|keys| keys.is_empty())
        {
            Ok(())
        } else {
            Err(UNAVAILABLE.into())
        };
    };
    let mut result = registration.keys.set_annotate(&global, annotate, paste);
    if result.is_err() {
        let _ = registration.keys.set_annotate(&global, None, None);
    }
    let pen = pen_keys.and_then(|keys| registration.keys.set_annotate_pen(&global, keys));
    if pen.is_err() {
        let _ = registration.keys.set_annotate_pen(&global, None);
    }
    result = result.and(pen);
    // Ink's Escape follows the shortcut's modifiers.
    if let Err(error) = registration.keys.sync_escape(&global) {
        result = result.and(Err(error));
    }
    result
}

/// Checks an Annotate shortcut: a key with modifiers that none of `taken`
/// (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_annotate(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    validate_annotate_shortcut(
        &shortcut,
        &taken,
        app.try_state::<GlobalShortcut>().is_some(),
    )
}

fn validate_annotate_shortcut(
    shortcut: &str,
    taken: &[String],
    global_available: bool,
) -> Result<(), String> {
    let key = paste_last_key(shortcut, global_available)?;
    if taken
        .iter()
        .any(|other| parse_shortcut(other).is_ok_and(|other| other == key))
    {
        return Err(TAKEN.into());
    }
    Ok(())
}

/// Tells the Annotate shortcut whether a recording runs, so its next press
/// starts one or stops or inks this one.
#[tauri::command]
#[specta::specta]
pub async fn set_annotate_recording(app: tauri::AppHandle, recording: bool) -> Result<(), String> {
    app.state::<annotate::AnnotateGesture>()
        .set_recording(recording);
    Ok(())
}

/// Holds the pen shortcut while an Annotate recording runs and lets it go
/// when it ends, so it types as usual the rest of the time. The Annotate
/// plugin calls this as its session starts and stops recording.
pub async fn set_annotate_pen(app: &tauri::AppHandle, recording: bool) -> Result<(), String> {
    let Some(state) = app.try_state::<GlobalState>() else {
        return Ok(());
    };
    let mut registration = state.registration.lock().await;
    let Some(global) = global(app, &state) else {
        return Ok(());
    };
    registration.keys.set_annotate_recording(&global, recording)
}

/// Takes Escape from other apps while Annotate's ink is on, to turn it off.
/// The Annotate plugin calls this as its session's ink changes.
pub async fn set_annotate_escape(app: &tauri::AppHandle, enabled: bool) -> Result<(), String> {
    let Some(state) = app.try_state::<GlobalState>() else {
        return Ok(());
    };
    let mut registration = state.registration.lock().await;
    state.annotate_escape.store(enabled, Ordering::SeqCst);
    let Some(global) = global(app, &state) else {
        return Ok(());
    };
    if enabled {
        registration.keys.add_annotate_escape(&global)
    } else {
        registration.keys.remove_annotate_escape(&global)
    }
}

/// Registers Capture's shortcuts, replacing the previous ones; null or
/// empty leaves one unbound. Each needs a key with modifiers and none may be
/// another Librelog shortcut. Each registers on its own: when some cannot
/// be, the others still are, and the error names those that were not. Capture
/// always gives way: a dictation, paste-last or Annotate shortcut registered
/// later takes its key.
#[tauri::command]
#[specta::specta]
pub async fn configure_capture(
    app: tauri::AppHandle,
    shortcuts: CaptureShortcuts,
) -> Result<(), String> {
    let keys = vec![
        (CaptureAction::Area, shortcuts.area),
        (CaptureAction::Fullscreen, shortcuts.fullscreen),
        (CaptureAction::Window, shortcuts.window),
        (CaptureAction::Record, shortcuts.record),
        (CaptureAction::Gif, shortcuts.gif),
    ];
    configure_screen_keys(app, false, keys).await
}

/// Registers the replay and screen memory shortcuts, as [`configure_capture`]
/// does Capture's; they come as [`CaptureShortcutEvent`]s too.
#[tauri::command]
#[specta::specta]
pub async fn configure_history(
    app: tauri::AppHandle,
    shortcuts: HistoryShortcuts,
) -> Result<(), String> {
    let keys = vec![
        (CaptureAction::Replay, shortcuts.replay),
        (CaptureAction::Memory, shortcuts.memory),
    ];
    configure_screen_keys(app, true, keys).await
}

async fn configure_screen_keys(
    app: tauri::AppHandle,
    history: bool,
    keys: Vec<(CaptureAction, Option<String>)>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let keys: Vec<_> = keys
        .into_iter()
        .filter_map(|(action, shortcut)| {
            let shortcut = shortcut.filter(|shortcut| !shortcut.trim().is_empty())?;
            let key = paste_last_key(&shortcut, global_available);
            #[cfg(target_os = "linux")]
            if let Ok(key) = key {
                label(&app, key, &shortcut);
            }
            Some((action, key))
        })
        .collect();
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    #[cfg(target_os = "linux")]
    if uses_portal() {
        let result = registration
            .keys
            .set_screen_keys(&registration.portal.held, history, keys);
        wanted_changed(&app);
        return result;
    }
    let Some(global) = global(&app, &state) else {
        return if keys.is_empty() {
            Ok(())
        } else {
            Err(UNAVAILABLE.into())
        };
    };
    registration.keys.set_screen_keys(&global, history, keys)
}

/// Checks a Capture shortcut: a key with modifiers that none of `taken` (the
/// other Librelog shortcuts, the other Capture ones included) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_capture(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    validate_annotate_shortcut(
        &shortcut,
        &taken,
        app.try_state::<GlobalShortcut>().is_some(),
    )
}

/// Registers the shortcut that switches dictation to its next preset,
/// replacing the previous one; `None` unregisters it. It needs a key with
/// modifiers, and gives way to every other Librelog shortcut. Fires on key
/// press only.
#[tauri::command]
#[specta::specta]
pub async fn configure_dictation_preset(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let shortcut = shortcut.filter(|shortcut| !shortcut.trim().is_empty());
    let key = shortcut
        .as_deref()
        .map(|shortcut| paste_last_key(shortcut, global_available))
        .transpose()?;
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    #[cfg(target_os = "linux")]
    if uses_portal() {
        if let (Some(key), Some(shortcut)) = (key, shortcut.as_deref()) {
            label(&app, key, shortcut);
        }
        let result = registration.keys.set_preset(&registration.portal.held, key);
        wanted_changed(&app);
        return result;
    }
    match global(&app, &state) {
        Some(global) => registration.keys.set_preset(&global, key),
        None if key.is_some() => Err(UNAVAILABLE.into()),
        None => Ok(()),
    }
}

/// Registers the shortcut that transforms the text selected in the focused
/// app, replacing the previous one; `None` unregisters it. It needs a key
/// with modifiers, and gives way to every other Librelog shortcut. Fires once
/// the key is released, so the selection is read and replaced without its
/// modifiers held.
#[tauri::command]
#[specta::specta]
pub async fn configure_typed_text(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let shortcut = shortcut.filter(|shortcut| !shortcut.trim().is_empty());
    let key = shortcut
        .as_deref()
        .map(|shortcut| paste_last_key(shortcut, global_available))
        .transpose()?;
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    #[cfg(target_os = "linux")]
    if uses_portal() {
        if let (Some(key), Some(shortcut)) = (key, shortcut.as_deref()) {
            label(&app, key, shortcut);
        }
        let result = registration
            .keys
            .set_typed_text(&registration.portal.held, key);
        wanted_changed(&app);
        return result;
    }
    match global(&app, &state) {
        Some(global) => registration.keys.set_typed_text(&global, key),
        None if key.is_some() => Err(UNAVAILABLE.into()),
        None => Ok(()),
    }
}

/// Checks a typed-text shortcut: a key with modifiers that none of `taken`
/// (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_typed_text(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    validate_annotate_shortcut(
        &shortcut,
        &taken,
        app.try_state::<GlobalShortcut>().is_some(),
    )
}

/// Registers the shortcut that starts a meeting recording, or stops the one
/// recording, replacing the previous one; `None` unregisters it. It needs a
/// key with modifiers, and gives way to every other Librelog shortcut. Fires
/// on key press only.
#[tauri::command]
#[specta::specta]
pub async fn configure_meeting(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let shortcut = shortcut.filter(|shortcut| !shortcut.trim().is_empty());
    let key = shortcut
        .as_deref()
        .map(|shortcut| paste_last_key(shortcut, global_available))
        .transpose()?;
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    #[cfg(target_os = "linux")]
    if uses_portal() {
        if let (Some(key), Some(shortcut)) = (key, shortcut.as_deref()) {
            label(&app, key, shortcut);
        }
        let result = registration
            .keys
            .set_meeting(&registration.portal.held, key);
        wanted_changed(&app);
        return result;
    }
    match global(&app, &state) {
        Some(global) => registration.keys.set_meeting(&global, key),
        None if key.is_some() => Err(UNAVAILABLE.into()),
        None => Ok(()),
    }
}

/// Checks a meeting shortcut: a key with modifiers that none of `taken` (the
/// other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_meeting(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    validate_annotate_shortcut(
        &shortcut,
        &taken,
        app.try_state::<GlobalShortcut>().is_some(),
    )
}

/// Registers the action shortcuts, replacing the previous ones; an empty
/// list unregisters them. Each needs a key with modifiers, gives way to every
/// other Librelog shortcut, and fires once released, as
/// [`ActionShortcutEvent`] with its `id`. An id of [`alternative`]'s is one
/// more shortcut for what it names, and works as the main one does. One that can't be registered is left
/// out, and the error says why.
#[tauri::command]
#[specta::specta]
pub async fn configure_actions(
    app: tauri::AppHandle,
    shortcuts: Vec<ActionShortcut>,
) -> Result<(), String> {
    let global_available = app.try_state::<GlobalShortcut>().is_some();
    let shortcuts: Vec<ActionShortcut> = shortcuts
        .into_iter()
        .filter(|entry| !entry.shortcut.trim().is_empty())
        .collect();
    let actions: Vec<(Action, String)> = shortcuts
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            (
                alternative(&entry.id).unwrap_or(Action::Run(index)),
                entry.shortcut.clone(),
            )
        })
        .collect();
    let keys: Vec<_> = actions
        .iter()
        .map(|(action, shortcut)| {
            let key = paste_last_key(shortcut, global_available);
            #[cfg(target_os = "linux")]
            if let Ok(key) = key {
                label(&app, key, shortcut);
            }
            (*action, key)
        })
        .collect();
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    *state.action_ids.lock().unwrap_or_else(|e| e.into_inner()) =
        shortcuts.into_iter().map(|entry| entry.id).collect();
    #[cfg(target_os = "linux")]
    if uses_portal() {
        let result = registration
            .keys
            .set_actions(&registration.portal.held, keys);
        wanted_changed(&app);
        return result;
    }
    let Some(global) = global(&app, &state) else {
        return if keys.is_empty() {
            Ok(())
        } else {
            Err(UNAVAILABLE.into())
        };
    };
    registration.keys.set_actions(&global, keys)
}

/// What another shortcut of a feature that has its own does: the
/// alternatives Settings adds to one, by the ids it gives them.
fn alternative(id: &str) -> Option<Action> {
    Some(match id.strip_prefix("alternative:")? {
        "paste-last" => Action::PasteLast,
        "annotate" => Action::Annotate,
        "annotate-paste" => Action::PasteLastAnnotation,
        "preset" => Action::SwitchPreset,
        "typed-text" => Action::TransformTypedText,
        "meeting" => Action::ToggleMeeting,
        "capture-area" => Action::Capture(CaptureAction::Area),
        "capture-fullscreen" => Action::Capture(CaptureAction::Fullscreen),
        "capture-window" => Action::Capture(CaptureAction::Window),
        "capture-record" => Action::Capture(CaptureAction::Record),
        "capture-gif" => Action::Capture(CaptureAction::Gif),
        "replay" => Action::Capture(CaptureAction::Replay),
        "screen-memory" => Action::Capture(CaptureAction::Memory),
        _ => return None,
    })
}

/// Checks an action shortcut: a key with modifiers that none of `taken` (the
/// other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_action(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    validate_annotate_shortcut(
        &shortcut,
        &taken,
        app.try_state::<GlobalShortcut>().is_some(),
    )
}

/// Sets the keys that mute a dictation while held, or turns it off (none).
/// They are taken from other apps only while a dictation records,
/// so it types as usual the rest of the time, and while held it emits
/// [`MuteShortcutEvent`] as it goes down and up. Not on Wayland, whose
/// portal binds its shortcuts for good.
#[tauri::command]
#[specta::specta]
pub async fn configure_mute(app: tauri::AppHandle, shortcuts: Vec<String>) -> Result<(), String> {
    let keys = shortcuts
        .iter()
        .filter(|shortcut| !shortcut.trim().is_empty() && !uses_portal())
        .map(|shortcut| mute_key(shortcut))
        .collect::<Result<Vec<_>, _>>()?;
    let state = app.state::<GlobalState>();
    let mut registration = state.registration.lock().await;
    match global(&app, &state) {
        Some(global) => registration.keys.set_mute(&global, keys),
        None => Ok(()),
    }
}

/// The mute key: any key, alone or with modifiers.
fn mute_key(shortcut: &str) -> Result<Shortcut, String> {
    shortcut
        .parse()
        .map_err(|e| format!("Invalid mute shortcut: {e}"))
}

/// Checks a mute key: any key alone or with modifiers that none of `taken`
/// (the other Librelog shortcuts, the cancel one included) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_mute(shortcut: String, taken: Vec<String>) -> Result<(), String> {
    let key = mute_key(&shortcut)?;
    if taken
        .iter()
        .any(|other| other.parse::<Shortcut>().is_ok_and(|other| other == key))
    {
        return Err(TAKEN.into());
    }
    Ok(())
}

/// Sets the keys that take the autocomplete suggestion, or turns it off
/// (none); pressed and let go it emits [`AutocompleteShortcutEvent`]. It is
/// taken from other apps only while a suggestion is `showing`. Wayland's
/// portal binds its shortcuts for good, so there it is held all along and
/// needs a modifier.
#[tauri::command]
#[specta::specta]
pub async fn configure_autocomplete(
    app: tauri::AppHandle,
    shortcuts: Vec<String>,
    showing: bool,
) -> Result<(), String> {
    let shortcuts: Vec<String> = shortcuts
        .into_iter()
        .filter(|shortcut| !shortcut.trim().is_empty())
        .collect();
    let keys = shortcuts
        .iter()
        .map(|shortcut| autocomplete_key(shortcut))
        .collect::<Result<Vec<_>, _>>()?;
    let state = app.state::<GlobalState>();
    let mut guard = state.registration.lock().await;
    let registration = &mut *guard;
    #[cfg(target_os = "linux")]
    if uses_portal() {
        for (key, shortcut) in keys.iter().zip(&shortcuts) {
            label(&app, *key, shortcut);
        }
        let before = registration.keys.autocomplete.clone();
        let result = registration
            .keys
            .set_autocomplete(&registration.portal.held, keys);
        if registration.keys.autocomplete != before {
            wanted_changed(&app);
        }
        return result;
    }
    match global(&app, &state) {
        Some(global) => registration
            .keys
            .set_autocomplete(&global, keys.into_iter().filter(|_| showing)),
        None if !keys.is_empty() => Err(UNAVAILABLE.into()),
        None => Ok(()),
    }
}

/// The key that takes the autocomplete suggestion: any key, alone or with
/// modifiers, but with one on Wayland.
fn autocomplete_key(shortcut: &str) -> Result<Shortcut, String> {
    let key: Shortcut = shortcut
        .parse()
        .map_err(|e| format!("Invalid autocomplete shortcut: {e}"))?;
    if uses_portal() && key.mods.is_empty() {
        return Err(AUTOCOMPLETE_NEEDS_MODIFIER.into());
    }
    Ok(key)
}

/// Checks the key that takes the autocomplete suggestion: any key that none
/// of `taken` (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_autocomplete(shortcut: String, taken: Vec<String>) -> Result<(), String> {
    let key = autocomplete_key(&shortcut)?;
    if taken
        .iter()
        .any(|other| other.parse::<Shortcut>().is_ok_and(|other| other == key))
    {
        return Err(TAKEN.into());
    }
    Ok(())
}

/// Checks a dictation preset shortcut: a key with modifiers that none of
/// `taken` (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_dictation_preset(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    validate_annotate_shortcut(
        &shortcut,
        &taken,
        app.try_state::<GlobalShortcut>().is_some(),
    )
}

#[cfg(any(target_os = "linux", test))]
mod bindings;
#[cfg(target_os = "linux")]
mod compositor;
#[cfg(any(target_os = "linux", test))]
pub(crate) mod desktop;
#[cfg(target_os = "linux")]
mod portal;
pub(crate) mod status;
#[cfg(any(target_os = "linux", test))]
mod trigger;

/// Checks a dictation shortcut, which must differ from the `paste_last`
/// shortcut when there is one, from Annotate's shortcuts (`annotate`, empty
/// while Annotate is off), from Capture's (`capture`, empty while Capture
/// is off) and from the dictation preset one (`preset`).
#[tauri::command]
#[specta::specta]
pub fn validate(
    app: tauri::AppHandle,
    shortcut: String,
    paste_last: Option<String>,
    annotate: Vec<String>,
    capture: Vec<String>,
    preset: Option<String>,
) -> Result<(), String> {
    validate_dictation(
        &shortcut,
        paste_last.as_deref(),
        &annotate,
        &capture,
        app.try_state::<GlobalShortcut>().is_some(),
    )?;
    not_the_preset(&shortcut, preset.as_deref())
}

/// Checks a paste-last shortcut: a key with modifiers that none of the
/// `dictation` shortcuts, Annotate's (`annotate`), Capture's (`capture`), the
/// dictation preset one (`preset`) or the `others` (the typed-text and
/// cancel ones) uses.
#[tauri::command]
#[specta::specta]
pub fn validate_paste_last(
    app: tauri::AppHandle,
    shortcut: String,
    dictation: Vec<String>,
    annotate: Vec<String>,
    capture: Vec<String>,
    preset: Option<String>,
    others: Vec<String>,
) -> Result<(), String> {
    validate_paste_last_shortcut(
        &shortcut,
        &dictation,
        &annotate,
        &capture,
        app.try_state::<GlobalShortcut>().is_some(),
    )?;
    not_the_preset(&shortcut, preset.as_deref())?;
    match parse_shortcut(&shortcut) {
        Ok(key) if uses(&others, key) => Err(TAKEN.into()),
        _ => Ok(()),
    }
}

/// The preset shortcut gives way to the others as they register, so Settings
/// refuses its key for them instead of silently unbinding it.
fn not_the_preset(shortcut: &str, preset: Option<&str>) -> Result<(), String> {
    let preset = preset.filter(|preset| !preset.trim().is_empty());
    match (parse_shortcut(shortcut), preset.map(parse_shortcut)) {
        (Ok(key), Some(Ok(other))) if key == other => Err(TAKEN_BY_PRESET.into()),
        _ => Ok(()),
    }
}

fn uses(shortcuts: &[String], key: Shortcut) -> bool {
    shortcuts
        .iter()
        .any(|shortcut| parse_shortcut(shortcut).is_ok_and(|other| other == key))
}

fn validate_dictation(
    shortcut: &str,
    paste_last: Option<&str>,
    annotate: &[String],
    capture: &[String],
    global_available: bool,
) -> Result<(), String> {
    validate_shortcut(shortcut, global_available)?;
    let Ok(key) = parse_shortcut(shortcut) else {
        return Ok(());
    };
    if paste_last.map(parse_shortcut) == Some(Ok(key)) {
        return Err(TAKEN_BY_PASTE_LAST.into());
    }
    if uses(annotate, key) {
        return Err(TAKEN_BY_ANNOTATE.into());
    }
    if uses(capture, key) {
        return Err(TAKEN_BY_CAPTURE.into());
    }
    Ok(())
}

fn validate_paste_last_shortcut(
    shortcut: &str,
    dictation: &[String],
    annotate: &[String],
    capture: &[String],
    global_available: bool,
) -> Result<(), String> {
    let key = paste_last_key(shortcut, global_available)?;
    if uses(dictation, key) {
        return Err(TAKEN_BY_DICTATION.into());
    }
    if uses(annotate, key) {
        return Err(TAKEN_BY_ANNOTATE.into());
    }
    if uses(capture, key) {
        return Err(TAKEN_BY_CAPTURE.into());
    }
    Ok(())
}

/// Paste-last needs a key with modifiers: modifier-only and double-tap
/// triggers are for dictation.
fn paste_last_key(shortcut: &str, global_available: bool) -> Result<Shortcut, String> {
    if is_native(shortcut) {
        return Err(NEEDS_MODIFIER.into());
    }
    validate_shortcut(shortcut, global_available)?;
    parse_shortcut(shortcut)
}

/// `DoubleTap+<KeyboardEvent.code>`: two quick taps of one modifier key.
const DOUBLE_TAP_PREFIX: &str = "DoubleTap+";

/// Caps Lock alone, which dictates on macOS ([`anlg_shortcut_macos::CapsLock`]).
const CAPS_LOCK: &str = "CapsLock";

const NOT_ON_WAYLAND: &str = "Wayland shortcuts need a key with modifiers. Modifiers alone, left or right modifiers and mouse buttons aren't available there.";
#[cfg(target_os = "linux")]
const NOT_BY_COMPOSITOR: &str = "Your desktop can't take this shortcut. A left or right modifier works alone; with other modifiers or a mouse button, choose either side.";
const FN_ONLY_ON_MACOS: &str = "Fn shortcuts are only available on macOS.";
const CAPS_LOCK_ONLY_ON_MACOS: &str = "Caps Lock dictation is only available on macOS.";
const WINDOWS_BUTTONS: &str =
    "Windows shortcuts can use the middle and side mouse buttons (3 to 5).";

/// Shortcuts the native backends hold instead of an accelerator; none of
/// them can paste the last dictation or serve another family.
fn is_native(shortcut: &str) -> bool {
    matches!(shortcut, "Fn" | "RightCommand" | CAPS_LOCK)
        || shortcut.starts_with(DOUBLE_TAP_PREFIX)
        || chord::parse(shortcut).is_some()
}

/// Whether this desktop can hold `chord`: each native backend reads raw
/// keys and buttons, which Wayland's portal never gives. A compositor that
/// binds shortcuts itself takes most of them.
fn chord_supported(chord: &Chord) -> Result<(), String> {
    if uses_portal() {
        #[cfg(target_os = "linux")]
        if compositor::offered() {
            return if compositor::supports(chord) {
                Ok(())
            } else {
                Err(NOT_BY_COMPOSITOR.into())
            };
        }
        return Err(NOT_ON_WAYLAND.into());
    }
    if chord.function && !cfg!(target_os = "macos") {
        return Err(FN_ONLY_ON_MACOS.into());
    }
    if cfg!(target_os = "windows") && chord.button.is_some_and(|button| button > 5) {
        return Err(WINDOWS_BUTTONS.into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn native_trigger(shortcut: &str) -> Option<anlg_shortcut_macos::Trigger> {
    use anlg_shortcut_macos::{HotKey, Modifier, Modifiers, Options, Trigger};
    if let Some(key) = double_tap_key(shortcut) {
        return Some(Trigger::DoubleTap(key));
    }
    let modifier = match shortcut {
        "Fn" => Modifier::Fn,
        "RightCommand" => Modifier::RightCommand,
        _ => return None,
    };
    Some(Trigger::HotKey {
        hotkey: HotKey::modifier_only(Modifiers::from([modifier])),
        options: Options {
            double_tap_lock_enabled: false,
            ..Default::default()
        },
    })
}

#[cfg(target_os = "macos")]
fn double_tap_key(shortcut: &str) -> Option<anlg_shortcut_macos::ModifierKey> {
    use anlg_shortcut_macos::ModifierKey;
    Some(match shortcut.strip_prefix(DOUBLE_TAP_PREFIX)? {
        "AltLeft" => ModifierKey::LeftOption,
        "AltRight" => ModifierKey::RightOption,
        "MetaLeft" => ModifierKey::LeftCommand,
        "MetaRight" => ModifierKey::RightCommand,
        "ControlLeft" => ModifierKey::LeftControl,
        "ControlRight" => ModifierKey::RightControl,
        "ShiftLeft" => ModifierKey::LeftShift,
        "ShiftRight" => ModifierKey::RightShift,
        _ => return None,
    })
}

fn validate_shortcut(shortcut: &str, global_available: bool) -> Result<(), String> {
    if shortcut == CAPS_LOCK {
        return if cfg!(target_os = "macos") {
            Ok(())
        } else {
            Err(CAPS_LOCK_ONLY_ON_MACOS.into())
        };
    }
    if let Some(chord) = chord::parse(shortcut) {
        return chord_supported(&chord?);
    }
    if shortcut.starts_with(DOUBLE_TAP_PREFIX) {
        if !cfg!(target_os = "macos") {
            return Err("Double-tap shortcuts are only available on macOS.".into());
        }
        #[cfg(target_os = "macos")]
        if double_tap_key(shortcut).is_none() {
            return Err(format!("Invalid dictation shortcut: {shortcut}"));
        }
        return Ok(());
    }
    if cfg!(target_os = "macos") && is_native(shortcut) {
        return Ok(());
    }
    let key = parse_shortcut(shortcut)?;
    if !uses_portal() && !global_available {
        return Err(UNAVAILABLE.into());
    }
    #[cfg(target_os = "linux")]
    if uses_portal() {
        trigger::portal_trigger(key)?;
    }
    let _ = key;
    Ok(())
}

fn plan(shortcuts: &[String], global_available: bool) -> Result<Plan, String> {
    let mut plan = Plan::default();
    for (source, shortcut) in shortcuts.iter().enumerate() {
        validate_shortcut(shortcut, global_available)?;
        if let Some(Ok(chord)) = chord::parse(shortcut) {
            if !plan.chords.iter().any(|(_, known)| *known == chord) {
                plan.chords.push((source, chord));
            }
            continue;
        }
        #[cfg(target_os = "macos")]
        if shortcut == CAPS_LOCK {
            plan.caps_lock.get_or_insert(source);
            continue;
        }
        #[cfg(target_os = "macos")]
        if let Some(trigger) = native_trigger(shortcut) {
            if !plan.native.iter().any(|(_, known)| *known == trigger) {
                plan.native.push((source, trigger));
            }
            continue;
        }
        let key = parse_shortcut(shortcut)?;
        if !plan.accelerators.iter().any(|(_, known)| *known == key) {
            plan.accelerators.push((source, key));
        }
    }
    Ok(plan)
}

fn parse_shortcut(shortcut: &str) -> Result<Shortcut, String> {
    let key: Shortcut = shortcut
        .parse()
        .map_err(|e| format!("Invalid dictation shortcut: {e}"))?;
    if key.mods.is_empty() {
        return Err(NEEDS_MODIFIER.into());
    }
    if key.key == Code::Escape {
        return Err("Escape is reserved for cancelling dictation. Choose another key.".into());
    }
    Ok(key)
}

/// A double-tap shortcut is two taps already: holding its second press is
/// Hold, and recording until the next press is Tap. Caps Lock reports
/// presses only, so it can't be held.
fn effective_mode(shortcut: &str, mode: ShortcutMode) -> ShortcutMode {
    if shortcut == CAPS_LOCK {
        return match mode {
            ShortcutMode::DoubleTap => ShortcutMode::DoubleTap,
            _ => ShortcutMode::Tap,
        };
    }
    // The compositor reports a modifier alone once it is let go.
    let tapped = uses_portal()
        && matches!(chord::parse(shortcut), Some(Ok(chord)) if chord.is_modifier_only());
    if tapped && matches!(mode, ShortcutMode::Hold | ShortcutMode::HoldOrDoubleTap) {
        return ShortcutMode::Tap;
    }
    if !shortcut.starts_with(DOUBLE_TAP_PREFIX) {
        return mode;
    }
    match mode {
        ShortcutMode::Hold | ShortcutMode::HoldOrDoubleTap => ShortcutMode::Hold,
        ShortcutMode::Tap | ShortcutMode::DoubleTap => ShortcutMode::Tap,
    }
}

/// Whether the shortcut is modifiers alone, heard by macOS's event tap, which
/// tells their presses apart from another app's shortcut. Elsewhere the press
/// ends a hands-free dictation, as some desktops report no more than that.
fn ends_on_release(shortcut: &str) -> bool {
    cfg!(target_os = "macos")
        && (shortcut == "Fn"
            || shortcut == "RightCommand"
            || shortcut.starts_with(DOUBLE_TAP_PREFIX)
            || matches!(chord::parse(shortcut), Some(Ok(chord)) if chord.is_modifier_only()))
}

/// The cancel shortcut: Escape or a function key alone, or any key with
/// modifiers. It is taken only while a dictation records.
fn cancel_key(shortcut: &str) -> Result<Shortcut, String> {
    let key: Shortcut = shortcut
        .parse()
        .map_err(|e| format!("Invalid cancel shortcut: {e}"))?;
    let name = format!("{:?}", key.key);
    let function_key = name
        .strip_prefix('F')
        .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()));
    let alone_allowed = key.key == Code::Escape || function_key;
    if key.mods.is_empty() && !alone_allowed {
        return Err(
            "Choose Escape, a function key, or a key with Control, Alt, Shift, or Command.".into(),
        );
    }
    Ok(key)
}

/// Checks a cancel shortcut, which none of the `dictation` shortcuts (Dictate
/// without processing included) may be, nor any of the `others`, the rest of
/// Librelog's: taken only while dictating, it would fail to register then.
#[tauri::command]
#[specta::specta]
pub fn validate_cancel(
    shortcut: String,
    dictation: Vec<String>,
    others: Vec<String>,
) -> Result<(), String> {
    let key = cancel_key(&shortcut)?;
    if uses(&dictation, key) {
        return Err(TAKEN_BY_DICTATION.into());
    }
    if uses(&others, key) {
        return Err(TAKEN.into());
    }
    Ok(())
}

#[cfg(test)]
mod validation_tests {
    use super::*;
    /// Escape while dictating during an annotation used to cancel the
    /// dictation and turn the ink off at once.
    #[test]
    fn escape_cancels_a_dictation_over_an_annotation_before_its_ink() {
        let escape =
            |dictating, annotate, key| escape_reaches(dictating, annotate, key, &[Code::Escape]);
        assert_eq!(escape(true, true, Code::Escape), (true, false));
        assert_eq!(escape(false, true, Code::Escape), (false, true));
        assert_eq!(escape(true, false, Code::Escape), (true, false));
        // A custom cancel key leaves Escape to the ink.
        assert_eq!(
            escape_reaches(true, true, Code::Escape, &[Code::F13]),
            (false, true)
        );
        assert_eq!(
            escape_reaches(true, true, Code::F13, &[Code::F13]),
            (true, false)
        );
    }

    #[test]
    fn rejects_invalid_and_reserved_shortcuts_without_registering() {
        for shortcut in ["", "KeyD", "not-a-shortcut", "Control+Escape"] {
            assert!(validate_shortcut(shortcut, true).is_err());
        }
        assert!(validate_shortcut("Control+Alt+KeyD", true).is_ok());
        if !uses_portal() {
            assert!(validate_shortcut("Control+Alt+KeyD", false).is_err());
        }
        #[cfg(target_os = "macos")]
        assert!(validate_shortcut("Fn", false).is_ok());
        assert_eq!(
            validate_shortcut("DoubleTap+AltLeft", false).is_ok(),
            cfg!(target_os = "macos")
        );
        assert!(validate_shortcut("DoubleTap+KeyA", true).is_err());
        assert_eq!(validate_shortcut("AltRight", false).is_ok(), !uses_portal());
        assert_eq!(validate_shortcut("Mouse1", true), Err(chord::CLICKS.into()));
        assert_eq!(
            validate_shortcut("CapsLock", true).is_ok(),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn rejects_a_paste_last_shortcut_that_dictation_uses_and_the_other_way_round() {
        let dictation = ["DoubleTap+AltLeft".to_string(), "Control+Alt+KeyV".into()];
        assert!(validate_paste_last_shortcut("Alt+Shift+KeyV", &dictation, &[], &[], true).is_ok());
        assert_eq!(
            validate_paste_last_shortcut("Alt+Control+KeyV", &dictation, &[], &[], true),
            Err(TAKEN_BY_DICTATION.into())
        );
        assert_eq!(
            validate_dictation("Shift+Alt+KeyV", Some("Alt+Shift+KeyV"), &[], &[], true),
            Err(TAKEN_BY_PASTE_LAST.into())
        );
        assert!(validate_dictation("Shift+Alt+KeyV", None, &[], &[], true).is_ok());
        for modifier_only in [
            "Fn",
            "RightCommand",
            "DoubleTap+AltLeft",
            "KeyV",
            "AltLeft+AltRight",
            "Control+Alt",
            "Shift+Mouse4",
            "CapsLock",
        ] {
            assert_eq!(
                validate_paste_last_shortcut(modifier_only, &[], &[], &[], true),
                Err(NEEDS_MODIFIER.into())
            );
        }
    }

    #[test]
    fn a_cancel_shortcut_is_escape_a_function_key_or_a_chord_and_never_a_dictation_one() {
        for shortcut in ["Escape", "F8", "Control+Period", "Alt+KeyQ"] {
            assert_eq!(
                validate_cancel(shortcut.into(), vec![], vec![]),
                Ok(()),
                "{shortcut}"
            );
        }
        assert!(validate_cancel("KeyQ".into(), vec![], vec![]).is_err());
        assert_eq!(
            validate_cancel(
                "Alt+Control+Space".into(),
                vec!["Control+Alt+Space".into()],
                vec![]
            ),
            Err(TAKEN_BY_DICTATION.into())
        );
        // Paste-last, Annotate, Capture, the preset or typed text failed it
        // at each dictation's start.
        assert_eq!(
            validate_cancel(
                "Shift+Alt+KeyT".into(),
                vec![],
                vec!["Alt+Shift+KeyV".into(), "Alt+Shift+KeyT".into()]
            ),
            Err(TAKEN.into())
        );
    }

    #[test]
    fn capture_takes_the_super_shortcuts_the_screenshot_settings_use() {
        use tauri_plugin_global_shortcut::Modifiers;
        for digit in 3..=6 {
            let shortcut = format!("Super+Shift+Digit{digit}");
            assert_eq!(validate_annotate_shortcut(&shortcut, &[], true), Ok(()));
            let key = paste_last_key(&shortcut, true).unwrap();
            assert_eq!(key.mods, Modifiers::SUPER | Modifiers::SHIFT);
        }
    }

    #[test]
    fn plans_each_listed_shortcut_once_and_rejects_a_list_with_an_invalid_one() {
        let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let sources =
            |items: &[(usize, Shortcut)]| items.iter().map(|(s, _)| *s).collect::<Vec<_>>();

        let accelerators = plan(
            &list(&["Control+Alt+KeyD", "Alt+Control+KeyD", "Shift+Alt+Space"]),
            true,
        )
        .unwrap()
        .accelerators;
        assert_eq!(sources(&accelerators), [0, 2]);
        assert!(plan(&list(&["Control+Alt+KeyD", "KeyD"]), true).is_err());

        if !uses_portal() {
            let plan = plan(
                &list(&["AltRight", "Control+Alt+KeyD", "Alt+Mouse4", "AltRight"]),
                true,
            )
            .unwrap();
            assert_eq!(
                plan.chords.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
                [0, 2]
            );
            assert_eq!(sources(&plan.accelerators), [1]);
        }

        #[cfg(target_os = "macos")]
        {
            let plan = plan(
                &list(&[
                    "DoubleTap+AltLeft",
                    "Control+Alt+KeyD",
                    "Fn",
                    "DoubleTap+AltLeft",
                ]),
                true,
            )
            .unwrap();
            assert_eq!(
                plan.native.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
                [0, 2]
            );
            assert_eq!(sources(&plan.accelerators), [1]);
        }
    }
}

#[cfg(test)]
mod registration_tests {
    use std::{cell::RefCell, collections::HashSet};

    use super::*;

    /// Holds each accelerator once, as the OS does.
    #[derive(Default)]
    struct Os(RefCell<HashSet<Shortcut>>);

    impl Backend for Os {
        fn register(&self, key: Shortcut, _: Action) -> Result<(), String> {
            if self.0.borrow_mut().insert(key) {
                Ok(())
            } else {
                Err("already registered".into())
            }
        }

        fn unregister(&self, key: Shortcut) -> Result<(), String> {
            if self.0.borrow_mut().remove(&key) {
                Ok(())
            } else {
                Err("not registered".into())
            }
        }
    }

    #[test]
    fn reconfiguring_dictation_or_paste_last_never_drops_the_other() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let held = || os.0.borrow().clone();
        let mut keys = Keys::default();

        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyV")))
            .unwrap();
        keys.add_cancel(&os).unwrap();
        keys.remove_dictation(&os).unwrap();
        assert_eq!(held(), HashSet::from([key("Alt+Shift+KeyV")]));

        keys.add_dictation(&os, vec![(0, key("Control+Alt+KeyD"))])
            .unwrap();
        keys.set_paste_last(&os, Some(key("Control+Shift+KeyV")))
            .unwrap();
        assert_eq!(
            held(),
            HashSet::from([key("Control+Alt+KeyD"), key("Control+Shift+KeyV")])
        );
        keys.set_paste_last(&os, None).unwrap();
        assert_eq!(held(), HashSet::from([key("Control+Alt+KeyD")]));

        assert_eq!(
            keys.set_paste_last(&os, Some(key("Alt+Control+KeyD"))),
            Err(TAKEN_BY_DICTATION.into())
        );
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyV")))
            .unwrap();
        assert_eq!(
            keys.add_dictation(&os, vec![(1, key("Shift+Alt+KeyV"))]),
            Err(TAKEN_BY_PASTE_LAST.into())
        );
        assert_eq!(
            held(),
            HashSet::from([key("Control+Alt+KeyD"), key("Alt+Shift+KeyV")])
        );
    }

    #[test]
    fn annotate_shortcuts_never_take_dictations_and_share_its_escape() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let held = || os.0.borrow().clone();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyV")))
            .unwrap();
        // The defaults fit beside dictation's.
        keys.set_annotate(
            &os,
            Some(key("Alt+Shift+KeyS")),
            Some(key("Alt+Shift+KeyA")),
        )
        .unwrap();
        assert_eq!(
            keys.set_annotate(&os, Some(key("Alt+Shift+KeyV")), None),
            Err(TAKEN_BY_PASTE_LAST.into())
        );
        keys.set_annotate(
            &os,
            Some(key("Alt+Shift+KeyS")),
            Some(key("Alt+Shift+KeyA")),
        )
        .unwrap();
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyV")))
            .unwrap();

        // Dictation and Annotate both want Escape; each key is held once,
        // and Annotate keeps its own when dictation lets go.
        keys.add_cancel(&os).unwrap();
        keys.add_annotate_escape(&os).unwrap();
        let held_escape = Shortcut::new(Some(key("Alt+Shift+KeyS").mods), Code::Escape);
        assert!(held().contains(&held_escape));
        keys.remove_cancel(&os).unwrap();
        keys.add_annotate_escape(&os).unwrap();
        assert!(held().contains(&Shortcut::new(None, Code::Escape)));
        keys.remove_annotate_escape(&os).unwrap();
        assert_eq!(
            held(),
            HashSet::from([
                key("Control+Alt+Space"),
                key("Alt+Shift+KeyV"),
                key("Alt+Shift+KeyS"),
                key("Alt+Shift+KeyA"),
            ])
        );
        assert_eq!(
            validate_annotate_shortcut("Alt+Shift+KeyS", &["Alt+Shift+KeyA".into()], true),
            Ok(())
        );
        assert_eq!(
            validate_annotate_shortcut("Shift+Alt+KeyA", &["Alt+Shift+KeyA".into()], true),
            Err(TAKEN.into())
        );
    }

    #[test]
    fn the_pen_shortcut_is_held_only_while_an_annotation_records() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let held = || os.0.borrow().clone();
        let mut keys = Keys::default();
        keys.set_annotate(
            &os,
            Some(key("Alt+Shift+KeyS")),
            Some(key("Alt+Shift+KeyA")),
        )
        .unwrap();
        // Shift alone is enough of a modifier.
        keys.set_annotate_pen(&os, Some(key("Shift+KeyC"))).unwrap();
        assert!(!held().contains(&key("Shift+KeyC")));

        keys.set_annotate_recording(&os, true).unwrap();
        assert!(held().contains(&key("Shift+KeyC")));
        // Settings changes it mid-recording: the new keys are held instead.
        keys.set_annotate_pen(&os, Some(key("Shift+KeyD"))).unwrap();
        assert!(held().contains(&key("Shift+KeyD")) && !held().contains(&key("Shift+KeyC")));
        keys.set_annotate_recording(&os, false).unwrap();
        assert_eq!(
            held(),
            HashSet::from([key("Alt+Shift+KeyS"), key("Alt+Shift+KeyA")])
        );

        // Never another Librelog shortcut, and dictation takes it back.
        assert_eq!(
            keys.set_annotate_pen(&os, Some(key("Shift+Alt+KeyA"))),
            Err(TAKEN.into())
        );
        keys.set_annotate_pen(&os, Some(key("Shift+KeyC"))).unwrap();
        keys.set_annotate_recording(&os, true).unwrap();
        keys.add_dictation(&os, vec![(0, key("Shift+KeyC"))])
            .unwrap();
        keys.set_annotate_recording(&os, false).unwrap();
        keys.set_annotate_recording(&os, true).unwrap();
        assert!(keys.annotate_pen_held.is_empty());
        assert!(held().contains(&key("Shift+KeyC")));
    }

    #[test]
    fn dictation_wins_a_conflict_with_annotate_in_either_order() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.set_annotate(
            &os,
            Some(key("Alt+Shift+KeyS")),
            Some(key("Alt+Shift+KeyA")),
        )
        .unwrap();
        // Saved before validation knew, or registered first at launch.
        keys.add_dictation(&os, vec![(0, key("Shift+Alt+KeyS"))])
            .unwrap();
        keys.set_paste_last(&os, Some(key("Shift+Alt+KeyA")))
            .unwrap();
        assert_eq!((keys.annotate, keys.annotate_paste), (None, None));
        assert_eq!(keys.dictation, [key("Alt+Shift+KeyS")]);
        // Annotate registering second loses as well.
        assert_eq!(
            keys.set_annotate(&os, Some(key("Alt+Shift+KeyS")), None),
            Err(TAKEN_BY_DICTATION.into())
        );
        assert_eq!(
            os.0.borrow().clone(),
            HashSet::from([key("Alt+Shift+KeyS"), key("Alt+Shift+KeyA")])
        );
        assert_eq!(
            validate_dictation(
                "Alt+Shift+KeyX",
                None,
                &["Shift+Alt+KeyX".into()],
                &[],
                true
            ),
            Err(TAKEN_BY_ANNOTATE.into())
        );
        assert_eq!(
            validate_paste_last_shortcut(
                "Alt+Shift+KeyX",
                &[],
                &["Shift+Alt+KeyX".into()],
                &[],
                true
            ),
            Err(TAKEN_BY_ANNOTATE.into())
        );
    }

    #[test]
    fn escape_stays_while_either_dictation_or_annotate_wants_it() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let escape = Shortcut::new(None, Code::Escape);
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_annotate(&os, Some(key("Alt+Shift+KeyS")), None)
            .unwrap();

        // Ink ends while dictation records: dictation keeps its Escape.
        keys.add_cancel(&os).unwrap();
        keys.add_annotate_escape(&os).unwrap();
        keys.remove_annotate_escape(&os).unwrap();
        assert!(os.0.borrow().contains(&escape));
        keys.remove_cancel(&os).unwrap();
        assert!(!os.0.borrow().contains(&escape));

        // Dictation ends while ink is on: ink keeps it.
        keys.add_annotate_escape(&os).unwrap();
        keys.add_cancel(&os).unwrap();
        keys.remove_dictation(&os).unwrap();
        assert!(os.0.borrow().contains(&escape));
        keys.remove_annotate_escape(&os).unwrap();
        assert_eq!(
            os.0.borrow().clone(),
            HashSet::from([key("Alt+Shift+KeyS")])
        );

        // A cancel shortcut of its own, with the dictation shortcut's
        // modifiers too, and Escape stays Annotate's alone.
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.add_cancel(&os).unwrap();
        keys.add_annotate_escape(&os).unwrap();
        keys.set_cancel(&os, Some(cancel_key("F8").unwrap()))
            .unwrap();
        for held in ["F8", "Control+Alt+F8", "Escape", "Alt+Shift+Escape"] {
            assert!(os.0.borrow().contains(&held.parse().unwrap()), "{held}");
        }
        assert!(
            !os.0
                .borrow()
                .contains(&"Control+Alt+Escape".parse().unwrap())
        );
        keys.remove_cancel(&os).unwrap();
        assert!(!os.0.borrow().contains(&cancel_key("F8").unwrap()));
    }

    /// Space typed nothing elsewhere while the mute key was registered for
    /// good, and a mute key on a dictation shortcut's chord stole it.
    #[test]
    fn the_mute_key_is_held_only_while_dictating_and_never_takes_another_shortcut() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let space = mute_key("Space").unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Space")), (1, key("Alt+KeyD"))])
            .unwrap();
        keys.set_mute(&os, Some(space)).unwrap();
        assert!(!os.0.borrow().contains(&space));

        keys.add_cancel(&os).unwrap();
        assert!(os.0.borrow().contains(&space));
        assert!(os.0.borrow().contains(&key("Alt+Space")));
        keys.remove_cancel(&os).unwrap();
        assert!(!os.0.borrow().contains(&space));
        assert!(!os.0.borrow().contains(&key("Alt+Space")));

        // A dictation being transcribed can be cancelled, but no longer muted.
        keys.add_cancel(&os).unwrap();
        keys.add_processing_cancel(&os).unwrap();
        assert!(!os.0.borrow().contains(&space));
        assert!(os.0.borrow().contains(&mute_key("Escape").unwrap()));
        keys.remove_cancel(&os).unwrap();

        // The cancel key stays the cancel key.
        keys.set_mute(&os, Some(mute_key("Escape").unwrap()))
            .unwrap();
        keys.add_cancel(&os).unwrap();
        keys.remove_cancel(&os).unwrap();
        assert_eq!(
            os.0.borrow().clone(),
            HashSet::from([key("Control+Space"), key("Alt+KeyD")])
        );
    }

    /// Tab must type a tab whenever there is nothing to take.
    #[test]
    fn the_autocomplete_key_is_held_only_while_asked_and_never_takes_another_shortcut() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let tab = autocomplete_key("Tab").unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Space"))])
            .unwrap();
        keys.set_autocomplete(&os, Some(tab)).unwrap();
        assert!(os.0.borrow().contains(&tab));
        keys.set_autocomplete(&os, None).unwrap();
        assert!(!os.0.borrow().contains(&tab));

        assert_eq!(
            keys.set_autocomplete(&os, Some(key("Control+Space"))),
            Err(TAKEN.into())
        );
        assert!(os.0.borrow().contains(&key("Control+Space")));
    }

    #[test]
    fn capture_gives_way_to_every_other_shortcut_and_registers_the_rest_on_its_own() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyV")))
            .unwrap();
        keys.set_annotate(&os, Some(key("Alt+Shift+KeyS")), None)
            .unwrap();
        // Another app holds this one.
        os.0.borrow_mut().insert(key("Alt+Shift+Digit6"));

        let error = keys
            .set_capture(
                &os,
                vec![
                    (CaptureAction::Area, Ok(key("Alt+Shift+Digit4"))),
                    (CaptureAction::Fullscreen, Ok(key("Shift+Alt+KeyV"))),
                    (CaptureAction::Window, Err(NEEDS_MODIFIER.into())),
                    (CaptureAction::Record, Ok(key("Alt+Shift+Digit5"))),
                    (CaptureAction::Gif, Ok(key("Alt+Shift+Digit6"))),
                ],
            )
            .unwrap_err();
        assert_eq!(
            keys.capture,
            [
                (CaptureAction::Area, key("Alt+Shift+Digit4")),
                (CaptureAction::Record, key("Alt+Shift+Digit5")),
            ]
        );
        for failed in ["capture full screen", "capture window", "record GIF"] {
            assert!(error.contains(failed), "{error}");
        }
        assert!(!error.contains("capture area") && error.contains(TAKEN_BY_PASTE_LAST));

        // The replay shortcut comes and goes without Capture's.
        let replay = key("Alt+Shift+KeyR");
        keys.set_screen_keys(&os, true, vec![(CaptureAction::Replay, Ok(replay))])
            .unwrap();
        assert_eq!(keys.capture.len(), 3);
        keys.set_screen_keys(&os, true, vec![]).unwrap();
        assert_eq!(keys.capture.len(), 2);

        // Dictation and Annotate registered later take Capture's keys.
        keys.add_dictation(&os, vec![(1, key("Shift+Alt+Digit4"))])
            .unwrap();
        keys.set_annotate(
            &os,
            Some(key("Alt+Shift+KeyS")),
            Some(key("Shift+Alt+Digit5")),
        )
        .unwrap();
        assert!(keys.capture.is_empty());
        assert_eq!(keys.annotate_paste, Some(key("Alt+Shift+Digit5")));
        assert!(os.0.borrow().contains(&key("Alt+Shift+Digit4")));

        let capture = ["Shift+Alt+Digit3".to_string()];
        assert_eq!(
            validate_dictation("Alt+Shift+Digit3", None, &[], &capture, true),
            Err(TAKEN_BY_CAPTURE.into())
        );
        assert_eq!(
            validate_paste_last_shortcut("Alt+Shift+Digit3", &[], &[], &capture, true),
            Err(TAKEN_BY_CAPTURE.into())
        );
    }

    #[test]
    fn the_preset_shortcut_never_takes_another_shortcut_and_gives_its_key_up() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyV")))
            .unwrap();
        keys.set_capture(
            &os,
            vec![(CaptureAction::Area, Ok(key("Alt+Shift+Digit4")))],
        )
        .unwrap();
        for (taken, error) in [
            ("Alt+Control+Space", TAKEN_BY_DICTATION),
            ("Shift+Alt+KeyV", TAKEN_BY_PASTE_LAST),
            ("Shift+Alt+Digit4", TAKEN_BY_CAPTURE),
        ] {
            assert_eq!(keys.set_preset(&os, Some(key(taken))), Err(error.into()));
        }
        keys.set_preset(&os, Some(key("Alt+Shift+KeyL"))).unwrap();
        keys.set_preset(&os, Some(key("Alt+Shift+KeyL"))).unwrap();
        // A refused key, Librelog's own or another app's, leaves the current one registered.
        assert_eq!(
            keys.set_preset(&os, Some(key("Alt+Control+Space"))),
            Err(TAKEN_BY_DICTATION.into())
        );
        os.0.borrow_mut().insert(key("Alt+Shift+KeyM"));
        assert!(keys.set_preset(&os, Some(key("Alt+Shift+KeyM"))).is_err());
        assert_eq!(keys.preset, Some(key("Alt+Shift+KeyL")));
        assert!(os.0.borrow().contains(&key("Alt+Shift+KeyL")));
        keys.set_preset(&os, Some(key("Alt+Shift+KeyK"))).unwrap();
        assert!(!os.0.borrow().contains(&key("Alt+Shift+KeyL")));

        // A shortcut registered later takes its key, as Capture's.
        keys.set_annotate(&os, Some(key("Shift+Alt+KeyK")), None)
            .unwrap();
        assert_eq!(keys.preset, None);
        assert_eq!(keys.annotate, Some(key("Alt+Shift+KeyK")));

        // So Settings refuses the preset's key for the others.
        assert_eq!(
            not_the_preset("Shift+Alt+KeyK", Some("Alt+Shift+KeyK")),
            Err(TAKEN_BY_PRESET.into())
        );
        assert_eq!(
            not_the_preset("Alt+Shift+KeyJ", Some("Alt+Shift+KeyK")),
            Ok(())
        );
        assert_eq!(not_the_preset("Alt+Shift+KeyK", Some("")), Ok(()));
    }

    #[test]
    fn the_typed_text_shortcut_never_takes_another_shortcut_and_gives_its_key_up() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_preset(&os, Some(key("Alt+Shift+KeyL"))).unwrap();
        for (taken, error) in [
            ("Alt+Control+Space", TAKEN_BY_DICTATION),
            ("Shift+Alt+KeyL", TAKEN_BY_PRESET),
        ] {
            assert_eq!(
                keys.set_typed_text(&os, Some(key(taken))),
                Err(error.into())
            );
        }
        keys.set_typed_text(&os, Some(key("Alt+Shift+KeyT")))
            .unwrap();
        assert_eq!(
            keys.set_preset(&os, Some(key("Alt+Shift+KeyT"))),
            Err(TAKEN.into())
        );
        keys.set_paste_last(&os, Some(key("Shift+Alt+KeyT")))
            .unwrap();
        assert_eq!(keys.typed_text, None);
        assert_eq!(keys.paste_last, Some(key("Alt+Shift+KeyT")));

        // The cancel shortcut's key, held only while dictating, is taken.
        keys.set_cancel(&os, Some(cancel_key("Alt+Shift+KeyC").unwrap()))
            .unwrap();
        assert_eq!(
            keys.set_typed_text(&os, Some(key("Shift+Alt+KeyC"))),
            Err(TAKEN.into())
        );
    }

    #[test]
    fn the_meeting_shortcut_never_takes_another_shortcut_and_gives_its_key_up() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        keys.set_typed_text(&os, Some(key("Alt+Shift+KeyT")))
            .unwrap();
        for (taken, error) in [
            ("Alt+Control+Space", TAKEN_BY_DICTATION),
            ("Shift+Alt+KeyT", TAKEN),
        ] {
            assert_eq!(keys.set_meeting(&os, Some(key(taken))), Err(error.into()));
        }
        keys.set_meeting(&os, Some(key("Alt+Shift+KeyM"))).unwrap();
        assert_eq!(
            keys.set_preset(&os, Some(key("Alt+Shift+KeyM"))),
            Err(TAKEN.into())
        );
        keys.set_paste_last(&os, Some(key("Shift+Alt+KeyM")))
            .unwrap();
        assert_eq!(keys.meeting, None);
        assert_eq!(keys.paste_last, Some(key("Alt+Shift+KeyM")));
    }

    #[test]
    fn action_shortcuts_register_on_their_own_and_give_their_keys_up() {
        let key = |shortcut: &str| parse_shortcut(shortcut).unwrap();
        let os = Os::default();
        let mut keys = Keys::default();
        keys.add_dictation(&os, vec![(0, key("Control+Alt+Space"))])
            .unwrap();
        let failed = keys
            .set_actions(
                &os,
                vec![
                    (Action::Run(0), Ok(key("Alt+Shift+KeyR"))),
                    (Action::Run(1), Ok(key("Alt+Control+Space"))),
                    (Action::Run(2), Ok(key("Shift+Alt+KeyR"))),
                    (Action::Run(3), Ok(key("Alt+Shift+KeyE"))),
                ],
            )
            .unwrap_err();
        assert_eq!(failed.lines().count(), 2);
        assert_eq!(
            keys.actions,
            [
                (Action::Run(0), key("Alt+Shift+KeyR")),
                (Action::Run(3), key("Alt+Shift+KeyE"))
            ]
        );
        keys.set_typed_text(&os, Some(key("Alt+Shift+KeyR")))
            .unwrap();
        keys.set_paste_last(&os, Some(key("Alt+Shift+KeyE")))
            .unwrap();
        assert!(keys.actions.is_empty());
    }
}
