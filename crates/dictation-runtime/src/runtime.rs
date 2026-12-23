use crate::{
    DictationAttached, DictationEffect, DictationEvent, DictationSnapshot, State, attach, reduce,
};

/// The one dictation state of the app and who carries out its effects. Lives as long as the
/// app, so windows come and go around it.
#[derive(Default)]
pub struct Runtime {
    state: State,
    /// The last executor's number; 0 before the first.
    executor: u32,
    /// What the recorder calls the executor's recordings.
    owner: String,
    revision: u32,
}

impl Runtime {
    /// Makes the caller, whose recordings go by `owner`, the one that carries out the effects.
    /// The executor before it is no longer heard.
    pub fn attach(&mut self, owner: String) -> DictationAttached {
        let capturing = self.state.status().capture.is_some();
        let (state, orphans) = attach(std::mem::take(&mut self.state));
        self.state = state;
        self.executor += 1;
        self.revision += 1;
        let last = std::mem::replace(&mut self.owner, owner);
        DictationAttached {
            executor: self.executor,
            orphans,
            recording_owner: capturing.then_some(last),
        }
    }

    /// Reduces `events` in order and returns their effects; none from an executor another one
    /// has replaced, which should stop what it is doing.
    pub fn dispatch(
        &mut self,
        executor: u32,
        events: Vec<DictationEvent>,
    ) -> Option<Vec<DictationEffect>> {
        if executor != self.executor {
            return None;
        }
        let mut all = Vec::new();
        for event in events {
            let (state, effects) = reduce(std::mem::take(&mut self.state), event);
            self.state = state;
            all.extend(effects);
        }
        if all
            .iter()
            .any(|effect| matches!(effect, DictationEffect::Status { .. }))
        {
            self.revision += 1;
        }
        Some(all)
    }

    pub fn snapshot(&self) -> DictationSnapshot {
        DictationSnapshot {
            revision: self.revision,
            status: self.state.status(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DictationKind, DictationPhase, Press};

    fn press() -> DictationEvent {
        DictationEvent::Press {
            press: Press {
                id: "a".into(),
                created_at: String::new(),
                kind: DictationKind::Dictation,
                hands_free: true,
                by_shortcut: true,
            },
        }
    }

    /// A webview that reloaded mid-dictation left its recording running, and every dictation
    /// after it failed with "already recording".
    #[test]
    fn a_reloaded_window_learns_what_still_records_and_the_old_one_is_no_longer_heard() {
        let mut runtime = Runtime::default();
        let first = runtime.attach("one".into());
        assert_eq!(first.recording_owner, None);
        assert!(runtime.dispatch(first.executor, vec![press()]).is_some());
        let before = runtime.snapshot();
        assert_eq!(before.status.phase, DictationPhase::Starting);

        let second = runtime.attach("two".into());
        assert_eq!(second.recording_owner.as_deref(), Some("one"));
        assert_eq!(second.orphans.len(), 1);
        assert!(runtime.dispatch(first.executor, vec![press()]).is_none());
        let after = runtime.snapshot();
        assert_eq!(after.status.phase, DictationPhase::Idle);
        assert!(after.revision > before.revision);
    }
}
