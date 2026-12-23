use chrono::{DateTime, TimeZone};

use crate::{AutomationEffect, AutomationEvent, State, reduce};

/// The one automations state of the app, and the effects that wait for the window that carries
/// them out. Lives as long as the app, so windows come and go around it.
#[derive(Default)]
pub struct Runtime {
    state: State,
    /// The last executor's number; 0 before the first.
    executor: u32,
    outbox: Vec<AutomationEffect>,
}

impl Runtime {
    /// Makes the caller the one that carries out the effects, and returns its number. The
    /// executor before it is no longer heard, and what it was doing is given up.
    pub fn attach(&mut self) -> u32 {
        let untaken: Vec<_> = self.outbox.iter().map(AutomationEffect::run).collect();
        let (state, effects) = std::mem::take(&mut self.state).abandon(&untaken);
        self.state = state;
        self.outbox.extend(effects);
        self.executor += 1;
        self.executor
    }

    pub fn executor(&self) -> u32 {
        self.executor
    }

    /// Applies an event that doesn't come from the executor, and says whether effects now wait
    /// for it.
    pub fn tell<Z: TimeZone>(&mut self, now: &DateTime<Z>, event: AutomationEvent) -> bool {
        let (state, effects) = reduce(std::mem::take(&mut self.state), now, event);
        self.state = state;
        self.outbox.extend(effects);
        !self.outbox.is_empty()
    }

    /// Applies the executor's `events` in order and hands over every effect that waits; none to
    /// an executor another one has replaced, which should stop.
    pub fn dispatch<Z: TimeZone>(
        &mut self,
        executor: u32,
        now: &DateTime<Z>,
        events: Vec<AutomationEvent>,
    ) -> Option<Vec<AutomationEffect>> {
        if executor != self.executor {
            return None;
        }
        for event in events {
            self.tell(now, event);
        }
        Some(std::mem::take(&mut self.outbox))
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::AutomationTrigger::{NoteEnhanced, SpeakersNamed};
    use crate::{AutomationPlan, AutomationTrigger};

    fn triggered(trigger: AutomationTrigger, session: &str) -> AutomationEvent {
        AutomationEvent::Triggered {
            trigger,
            session: session.into(),
        }
    }

    /// A summary can be ready before the main window listens, or while it reloads.
    #[test]
    fn a_new_window_takes_what_none_had_begun_and_what_waited_but_not_what_was_under_way() {
        let now = Utc::now();
        let mut runtime = Runtime::default();
        assert!(runtime.tell(&now, triggered(NoteEnhanced, "a")));
        runtime.tell(&now, triggered(SpeakersNamed, "b"));

        let first = runtime.attach();
        let read = |run, trigger, session: &str| AutomationEffect::ReadWorkflows {
            run,
            trigger,
            session: session.into(),
        };
        assert_eq!(
            runtime.dispatch(first, &now, Vec::new()),
            Some(vec![read(1, NoteEnhanced, "a")])
        );

        let second = runtime.attach();
        let late = AutomationEvent::WorkflowsRead {
            run: 1,
            workflows: Vec::<AutomationPlan>::new(),
        };
        assert_eq!(runtime.dispatch(first, &now, vec![late]), None);
        assert_eq!(
            runtime.dispatch(second, &now, Vec::new()),
            Some(vec![read(2, SpeakersNamed, "b")])
        );
    }
}
