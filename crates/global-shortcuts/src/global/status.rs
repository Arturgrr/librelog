//! What the Wayland desktop did with Librelog's shortcuts, for Settings:
//! whether its dialog is pending, dismissed or failed, and the key it bound
//! for each shortcut, which the user may have changed in its dialog or its
//! keyboard settings.

#[cfg(target_os = "linux")]
use crate::{DesktopShortcut, Event, Shortcut};
use crate::{DesktopShortcuts, DesktopShortcutsState, Shortcuts};

#[derive(Default)]
pub struct DesktopStatus {
    inner: std::sync::Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    event: Option<DesktopShortcuts>,
    #[cfg(target_os = "linux")]
    status: Option<super::desktop::Status>,
    #[cfg(target_os = "linux")]
    labels: std::collections::HashMap<Shortcut, String>,
}

impl DesktopStatus {
    pub fn current(&self) -> DesktopShortcuts {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .event
            .clone()
            .unwrap_or(DesktopShortcuts {
                state: DesktopShortcutsState::Unused,
                shortcuts: Vec::new(),
            })
    }
}

#[cfg(target_os = "linux")]
impl DesktopStatus {
    pub fn label(&self, key: Shortcut, shortcut: &str) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .labels
            .insert(key, shortcut.to_owned());
    }

    pub(super) fn report(&self, shortcuts: &Shortcuts, status: super::desktop::Status) {
        let event = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let event = event(&status, &inner.labels);
            inner.status = Some(status);
            inner.event = Some(event.clone());
            event
        };
        shortcuts.emit(Event::Desktop(event));
    }

    pub(super) fn triggers_changed(
        &self,
        shortcuts: &Shortcuts,
        triggers: super::desktop::Triggers,
    ) {
        let status = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match &inner.status {
                Some(super::desktop::Status::Bound(bindings, known)) => {
                    let mut known = known.clone();
                    known.keys.extend(triggers.keys);
                    // Only a compositor changes its mind, and then it says
                    // so of every shortcut.
                    if !triggers.refused.is_empty() {
                        known.refused = triggers.refused;
                    }
                    super::desktop::Status::Bound(bindings.clone(), known)
                }
                _ => return,
            }
        };
        self.report(shortcuts, status);
    }
}

#[cfg(target_os = "linux")]
fn event(
    status: &super::desktop::Status,
    labels: &std::collections::HashMap<Shortcut, String>,
) -> DesktopShortcuts {
    use super::desktop::Status;
    let entries = |bindings: &[super::bindings::Binding],
                   triggers: Option<&super::desktop::Triggers>| {
        bindings
            .iter()
            .map(|binding| {
                let trigger = triggers
                    .and_then(|triggers| triggers.keys.get(&binding.id))
                    .map(|trigger| trigger.trim().to_owned())
                    .filter(|trigger| !trigger.is_empty());
                DesktopShortcut {
                    id: binding.id.clone(),
                    shortcut: match &binding.chord {
                        Some((_, written)) => Some(written.clone()),
                        None => binding.key.and_then(|key| labels.get(&key).cloned()),
                    },
                    refused: triggers
                        .is_some_and(|triggers| triggers.refused.contains(&binding.id)),
                    tap: binding
                        .chord
                        .as_ref()
                        .is_some_and(|(chord, _)| chord.is_modifier_only()),
                    differs: trigger.as_deref().is_some_and(|trigger| {
                        !super::bindings::same_trigger(&binding.trigger, trigger)
                    }),
                    trigger,
                }
            })
            .collect()
    };
    let (state, shortcuts) = match status {
        Status::Unused => (DesktopShortcutsState::Unused, Vec::new()),
        Status::Waiting(bindings) => (DesktopShortcutsState::Waiting, entries(bindings, None)),
        Status::Bound(bindings, triggers) => (
            DesktopShortcutsState::Bound,
            entries(bindings, Some(triggers)),
        ),
        Status::Dismissed(bindings) => (DesktopShortcutsState::Dismissed, entries(bindings, None)),
        Status::Failed(message) => (
            DesktopShortcutsState::Failed {
                message: message.clone(),
            },
            Vec::new(),
        ),
    };
    DesktopShortcuts { state, shortcuts }
}

impl Shortcuts {
    /// What the desktop did with the shortcuts on Wayland. `unused` elsewhere,
    /// and while no shortcut is set.
    pub fn desktop_shortcuts(&self) -> DesktopShortcuts {
        self.inner.desktop.current()
    }

    /// Shows the desktop's shortcut dialog again after it was dismissed or
    /// failed. Nothing happens outside Wayland.
    pub fn ask_desktop_again(&self) {
        #[cfg(target_os = "linux")]
        if super::uses_portal() {
            self.inner.binder.ask_again();
            super::wanted_changed(self);
        }
    }
}
