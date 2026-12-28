use crate::{AiTaskEffect, AiTaskEvent, State, reduce};

/// The one state of the app's AI tasks, and which window carries its effects out.
#[derive(Default)]
pub struct Runtime {
    state: State,
    /// The last executor's number; 0 before the first.
    executor: u32,
}

impl Runtime {
    /// Makes the caller the one that carries out the effects, and returns its number. The models
    /// and texts of the runs under way went with the executor before it, so they are given up;
    /// the app finds the summaries still owed in its database.
    pub fn attach(&mut self) -> u32 {
        self.state = State::default();
        self.executor += 1;
        self.executor
    }

    /// Applies `events` in order and returns their effects; none to an executor another one has
    /// replaced.
    pub fn dispatch(
        &mut self,
        executor: u32,
        events: Vec<AiTaskEvent>,
    ) -> Option<Vec<AiTaskEffect>> {
        if executor != self.executor {
            return None;
        }
        let mut effects = Vec::new();
        for event in events {
            let (state, next) = reduce(std::mem::take(&mut self.state), event);
            self.state = state;
            effects.extend(next);
        }
        Some(effects)
    }
}
