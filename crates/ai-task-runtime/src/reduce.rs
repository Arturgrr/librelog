use crate::types::{
    AiTaskEffect as Effect, AiTaskEvent as Event, AiTaskFailure as Failure, AiTaskModel as Model,
    AiTaskStatus as Status, AiTaskStep as Step,
};

/// Tasks remembered at once; the oldest make room for new ones.
pub const MAX_TASKS: usize = 256;

const START_TIMEOUT_MS: u32 = 60_000;
/// Loading a model's weights and reading a long transcript takes minutes on some devices.
const SLOW_START_TIMEOUT_MS: u32 = 5 * 60_000;
const IDLE_TIMEOUT_MS: u32 = 30_000;
const DATABASE_LOCK_DELAYS_MS: [u32; 8] = [250, 500, 1_000, 2_000, 4_000, 8_000, 16_000, 30_000];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The one asked for last is at the end.
    tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Task {
    id: String,
    /// Its latest run.
    run: u32,
    stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    Running(Run),
    Idle,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    model: Model,
    /// Until it is used.
    fallback: Option<Model>,
    step: Step,
    /// How often `step` found the database locked.
    locked: usize,
}

/// What `event` does to `state`. An answer from a run that is no longer at that step changes
/// nothing, so a late or repeated one is harmless.
pub fn reduce(mut state: State, event: Event) -> (State, Vec<Effect>) {
    let mut effects = Vec::new();
    match event {
        Event::Start {
            task,
            run,
            model,
            fallback,
        } => state.start(task, run, model, fallback, &mut effects),
        Event::Cancel { task } => state.stop(&task, false, &mut effects),
        Event::Reset { task } => state.stop(&task, true, &mut effects),
        Event::StepDone { run, step } => {
            if let Some(task) = state.running_at(run, step) {
                task.step_done(&mut effects);
            }
        }
        Event::StepFailed { run, step, failure } => {
            if let Some(task) = state.running_at(run, step) {
                task.step_failed(failure, &mut effects);
            }
        }
    }
    (state, effects)
}

impl State {
    pub fn status(&self, task: &str) -> Option<Status> {
        let task = self.tasks.iter().find(|entry| entry.id == task)?;
        Some(task.status())
    }

    fn running_at(&mut self, run: u32, step: Step) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|task| {
            task.run == run && matches!(&task.stage, Stage::Running(run) if run.step == step)
        })
    }

    fn start(
        &mut self,
        id: String,
        run: u32,
        model: Model,
        fallback: Option<Model>,
        effects: &mut Vec<Effect>,
    ) {
        if self.status(&id) == Some(Status::Generating) {
            effects.push(Effect::End {
                run,
                completed: false,
            });
            return;
        }
        self.tasks.retain(|task| task.id != id);
        let mut task = Task {
            id,
            run,
            stage: Stage::Running(Run {
                // Trying the same model again would fail the same way.
                fallback: fallback.filter(|fallback| {
                    (&fallback.provider, &fallback.id) != (&model.provider, &model.id)
                }),
                model,
                step: Step::ReadSettings,
                locked: 0,
            }),
        };
        task.show(true, effects);
        task.take(Step::ReadSettings, effects);
        self.make_room(effects);
        self.tasks.push(task);
    }

    /// The oldest task that is not being written goes first.
    fn make_room(&mut self, effects: &mut Vec<Effect>) {
        while self.tasks.len() >= MAX_TASKS {
            let index = self
                .tasks
                .iter()
                .position(|task| task.status() != Status::Generating)
                .unwrap_or_default();
            let task = self.tasks.remove(index);
            if task.status() == Status::Generating {
                task.end(false, effects);
            }
            effects.push(Effect::Forget { task: task.id });
        }
    }

    fn stop(&mut self, id: &str, clear_text: bool, effects: &mut Vec<Effect>) {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
            return;
        };
        let was_running = task.status() == Status::Generating;
        task.stage = Stage::Idle;
        task.show(clear_text, effects);
        if was_running {
            task.end(false, effects);
        }
    }
}

impl Task {
    fn status(&self) -> Status {
        match self.stage {
            Stage::Running(_) => Status::Generating,
            Stage::Idle => Status::Idle,
            Stage::Succeeded => Status::Success,
            Stage::Failed => Status::Error,
        }
    }

    fn show(&self, clear_text: bool, effects: &mut Vec<Effect>) {
        effects.push(Effect::Show {
            task: self.id.clone(),
            run: self.run,
            status: self.status(),
            clear_text,
        });
    }

    fn end(&self, completed: bool, effects: &mut Vec<Effect>) {
        effects.push(Effect::End {
            run: self.run,
            completed,
        });
    }

    fn take(&mut self, step: Step, effects: &mut Vec<Effect>) {
        let number = self.run;
        let Stage::Running(run) = &mut self.stage else {
            return;
        };
        run.step = step;
        run.locked = 0;
        effects.push(if step == Step::Generate {
            Effect::Generate {
                run: number,
                start_timeout_ms: if run.model.slow_start {
                    SLOW_START_TIMEOUT_MS
                } else {
                    START_TIMEOUT_MS
                },
                idle_timeout_ms: IDLE_TIMEOUT_MS,
            }
        } else {
            Effect::Step {
                run: number,
                step,
                after_ms: 0,
            }
        });
    }

    fn step_done(&mut self, effects: &mut Vec<Effect>) {
        let Stage::Running(run) = &self.stage else {
            return;
        };
        match run.step {
            Step::ReadSettings => self.take(Step::Prepare, effects),
            Step::Prepare => self.take(Step::Generate, effects),
            Step::Generate => self.take(Step::Save, effects),
            Step::Save => {
                self.stage = Stage::Succeeded;
                self.show(false, effects);
                self.end(true, effects);
            }
        }
    }

    fn step_failed(&mut self, failure: Failure, effects: &mut Vec<Effect>) {
        let number = self.run;
        let Stage::Running(run) = &mut self.stage else {
            return;
        };
        if run.step == Step::Generate {
            if let Some(fallback) = run.fallback.take() {
                run.model = fallback;
                effects.push(Effect::FallBack { run: number });
                self.show(true, effects);
                // The model decides how much fits and whether images are sent.
                self.take(Step::Prepare, effects);
                return;
            }
        } else if failure == Failure::DatabaseLocked
            && let Some(&after_ms) = DATABASE_LOCK_DELAYS_MS.get(run.locked)
        {
            run.locked += 1;
            effects.push(Effect::Step {
                run: number,
                step: run.step,
                after_ms,
            });
            return;
        }
        self.stage = if failure == Failure::Aborted {
            Stage::Idle
        } else {
            Stage::Failed
        };
        self.show(true, effects);
        self.end(false, effects);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(provider: &str, id: &str) -> Model {
        Model {
            provider: provider.into(),
            id: id.into(),
            slow_start: provider == "ollama",
        }
    }

    /// Applies events to a state and answers with the effects of the last one.
    #[derive(Default)]
    struct Tasks(State);

    impl Tasks {
        fn tell(&mut self, event: Event) -> Vec<Effect> {
            let (state, effects) = reduce(std::mem::take(&mut self.0), event);
            self.0 = state;
            effects
        }

        fn start(&mut self, task: &str, run: u32, fallback: Option<Model>) -> Vec<Effect> {
            self.tell(Event::Start {
                task: task.into(),
                run,
                model: model("openai", "main"),
                fallback,
            })
        }

        fn done(&mut self, run: u32, step: Step) -> Vec<Effect> {
            self.tell(Event::StepDone { run, step })
        }

        fn failed(&mut self, run: u32, step: Step, failure: Failure) -> Vec<Effect> {
            self.tell(Event::StepFailed { run, step, failure })
        }

        fn cancel(&mut self, task: &str) -> Vec<Effect> {
            self.tell(Event::Cancel { task: task.into() })
        }

        /// Starts `task` and brings it to its call of the model.
        fn generating(&mut self, task: &str, run: u32, fallback: Option<Model>) -> Vec<Effect> {
            self.start(task, run, fallback);
            self.done(run, Step::ReadSettings);
            self.done(run, Step::Prepare)
        }
    }

    fn show(task: &str, run: u32, status: Status, clear_text: bool) -> Effect {
        Effect::Show {
            task: task.into(),
            run,
            status,
            clear_text,
        }
    }

    fn step(run: u32, step: Step, after_ms: u32) -> Effect {
        Effect::Step {
            run,
            step,
            after_ms,
        }
    }

    fn end(run: u32, completed: bool) -> Effect {
        Effect::End { run, completed }
    }

    #[test]
    fn a_task_is_generating_until_its_text_is_saved() {
        let mut tasks = Tasks::default();
        assert_eq!(
            tasks.start("a", 1, None),
            [
                show("a", 1, Status::Generating, true),
                step(1, Step::ReadSettings, 0)
            ]
        );
        assert_eq!(
            tasks.done(1, Step::ReadSettings),
            [step(1, Step::Prepare, 0)]
        );
        assert_eq!(
            tasks.done(1, Step::Prepare),
            [Effect::Generate {
                run: 1,
                start_timeout_ms: 60_000,
                idle_timeout_ms: 30_000
            }]
        );
        assert_eq!(tasks.done(1, Step::Generate), [step(1, Step::Save, 0)]);
        assert_eq!(tasks.0.status("a"), Some(Status::Generating));
        assert_eq!(
            tasks.done(1, Step::Save),
            [show("a", 1, Status::Success, false), end(1, true)]
        );
    }

    #[test]
    fn a_task_asked_for_while_it_is_written_goes_on_as_it_was() {
        let mut tasks = Tasks::default();
        tasks.generating("a", 1, None);
        assert_eq!(tasks.start("a", 2, None), [end(2, false)]);
        assert_eq!(tasks.done(1, Step::Generate), [step(1, Step::Save, 0)]);
    }

    #[test]
    fn a_cancelled_run_changes_nothing_with_what_it_still_answers() {
        let mut tasks = Tasks::default();
        tasks.generating("a", 1, Some(model("ollama", "backup")));
        assert_eq!(
            tasks.cancel("a"),
            [show("a", 1, Status::Idle, false), end(1, false)]
        );
        assert_eq!(tasks.failed(1, Step::Generate, Failure::Aborted), []);

        // Cancelled while it was saved.
        tasks.generating("a", 2, None);
        tasks.done(2, Step::Generate);
        tasks.cancel("a");
        assert_eq!(tasks.done(2, Step::Save), []);

        tasks.generating("a", 3, None);
        assert_eq!(tasks.done(2, Step::Generate), []);
        assert_eq!(tasks.0.status("a"), Some(Status::Generating));
    }

    #[test]
    fn a_reset_forgets_the_result_so_the_task_can_be_written_again() {
        let mut tasks = Tasks::default();
        tasks.generating("a", 1, None);
        tasks.done(1, Step::Generate);
        tasks.done(1, Step::Save);
        assert_eq!(
            tasks.tell(Event::Reset { task: "a".into() }),
            [show("a", 1, Status::Idle, true)]
        );
        assert_eq!(tasks.tell(Event::Reset { task: "b".into() }), []);
    }

    #[test]
    fn the_fallback_model_takes_over_once_when_the_first_fails() {
        let mut tasks = Tasks::default();
        tasks.generating("a", 1, Some(model("ollama", "backup")));
        assert_eq!(
            tasks.failed(1, Step::Generate, Failure::Other),
            [
                Effect::FallBack { run: 1 },
                show("a", 1, Status::Generating, true),
                step(1, Step::Prepare, 0)
            ]
        );
        assert_eq!(
            tasks.done(1, Step::Prepare),
            [Effect::Generate {
                run: 1,
                start_timeout_ms: 300_000,
                idle_timeout_ms: 30_000
            }]
        );
        assert_eq!(
            tasks.failed(1, Step::Generate, Failure::Other),
            [show("a", 1, Status::Error, true), end(1, false)]
        );
    }

    #[test]
    fn the_same_model_is_no_fallback_and_only_a_failed_model_calls_for_one() {
        let mut tasks = Tasks::default();
        let failed = |task: &str, run| [show(task, run, Status::Error, true), end(run, false)];
        tasks.generating("a", 1, Some(model("openai", "main")));
        assert_eq!(
            tasks.failed(1, Step::Generate, Failure::Other),
            failed("a", 1)
        );
        tasks.start("b", 2, Some(model("ollama", "backup")));
        assert_eq!(
            tasks.failed(2, Step::ReadSettings, Failure::Other),
            failed("b", 2)
        );
    }

    #[test]
    fn a_locked_database_is_tried_again_for_a_while_without_writing_the_text_twice() {
        let mut tasks = Tasks::default();
        tasks.generating("a", 1, None);
        tasks.done(1, Step::Generate);
        for after_ms in DATABASE_LOCK_DELAYS_MS {
            assert_eq!(
                tasks.failed(1, Step::Save, Failure::DatabaseLocked),
                [step(1, Step::Save, after_ms)]
            );
        }
        assert_eq!(
            tasks.failed(1, Step::Save, Failure::DatabaseLocked),
            [show("a", 1, Status::Error, true), end(1, false)]
        );

        // Each step has its own tries.
        tasks.start("a", 2, None);
        tasks.failed(2, Step::ReadSettings, Failure::DatabaseLocked);
        tasks.done(2, Step::ReadSettings);
        assert_eq!(
            tasks.failed(2, Step::Prepare, Failure::DatabaseLocked),
            [step(2, Step::Prepare, 250)]
        );
    }

    #[test]
    fn a_step_that_stopped_itself_leaves_the_task_idle() {
        let mut tasks = Tasks::default();
        tasks.generating("a", 1, None);
        assert_eq!(
            tasks.failed(1, Step::Generate, Failure::Aborted),
            [show("a", 1, Status::Idle, true), end(1, false)]
        );
    }

    #[test]
    fn the_oldest_finished_tasks_make_room_and_then_the_oldest_running() {
        let mut tasks = Tasks::default();
        for run in 0..MAX_TASKS as u32 {
            tasks.start(&run.to_string(), run, None);
        }
        tasks.failed(7, Step::ReadSettings, Failure::Other);
        let forget = |task: &str| Effect::Forget { task: task.into() };
        assert!(tasks.start("new", 1_000, None).contains(&forget("7")));
        let effects = tasks.start("newer", 1_001, None);
        assert_eq!(effects[2..], [end(0, false), forget("0")]);
        assert_eq!(tasks.0.tasks.len(), MAX_TASKS);
    }
}
