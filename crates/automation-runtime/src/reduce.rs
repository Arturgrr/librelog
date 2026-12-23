use std::collections::VecDeque;

use chrono::{DateTime, Duration, SecondsFormat, TimeZone, Utc};

use crate::{
    schedule::{is_schedule_due, is_stale},
    types::*,
};

const PROFILE_REFRESH: Duration = Duration::days(7);
const KNOWLEDGE_REFRESH: Duration = Duration::days(1);
/// An update that failed waits this long before it is tried again.
const UPDATE_RETRY: Duration = Duration::hours(1);

/// What runs, what waits its turn and when the automatic updates were last tried. The runs that
/// a note sets off go one after the other; the schedule's check goes beside them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    last_run: u32,
    /// Starter exports under way, whose workflows are queued once they end.
    exports: Vec<(u32, String)>,
    queue: VecDeque<(AutomationTrigger, String)>,
    run: Option<Run>,
    check: Option<Check>,
    model_ready: bool,
    profile_tried: Option<DateTime<Utc>>,
    knowledge_tried: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    id: u32,
    trigger: AutomationTrigger,
    session: String,
    /// The one at hand first.
    workflows: VecDeque<AutomationPlan>,
    sensitive: Option<bool>,
    phase: RunPhase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RunPhase {
    Reading,
    CheckingNote,
    CheckingSpeakers,
    CheckingSensitive,
    Step(Progress),
    Marking(Progress),
    Saving,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Check {
    id: u32,
    now: DateTime<Utc>,
    workflows: VecDeque<AutomationPlan>,
    profile: AutomaticUpdate,
    knowledge: AutomaticUpdate,
    phase: CheckPhase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CheckPhase {
    Reading,
    Step(Progress),
    Saving,
    UpdatingProfile,
    UpdatingKnowledge,
}

/// How the workflow at hand goes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Progress {
    /// The one that runs first.
    steps: VecDeque<AutomationStep>,
    at: String,
    failed: bool,
    details: Vec<String>,
}

impl Progress {
    fn new(steps: VecDeque<AutomationStep>, at: String) -> Self {
        Self {
            steps,
            at,
            failed: false,
            details: Vec::new(),
        }
    }

    fn fail(&mut self, message: String) {
        self.failed = true;
        self.details.push(message);
    }

    fn record(self) -> AutomationRunRecord {
        let details: Vec<_> = self
            .details
            .into_iter()
            .filter(|detail| !detail.is_empty())
            .collect();
        AutomationRunRecord {
            at: self.at,
            status: if self.failed {
                AutomationRunStatus::Error
            } else {
                AutomationRunStatus::Success
            },
            detail: if details.is_empty() {
                "ok".into()
            } else {
                details.join(" · ")
            },
        }
    }
}

/// As JavaScript's `Date.toISOString`, which wrote the times stored so far.
fn iso(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Applies `event`, which happened at `now`; schedules are read in `now`'s time zone. Answers
/// to a run that is over, or that it did not ask for, change nothing.
pub fn reduce<Z: TimeZone>(
    mut state: State,
    now: &DateTime<Z>,
    event: AutomationEvent,
) -> (State, Vec<AutomationEffect>) {
    let mut effects = Vec::new();
    match event {
        AutomationEvent::Triggered {
            trigger: AutomationTrigger::MeetingCompleted,
            session,
        } => {
            let run = state.next_run();
            state.exports.push((run, session.clone()));
            effects.push(AutomationEffect::ExportStarter { run, session });
        }
        AutomationEvent::Triggered { trigger, session } => {
            state.queue.push_back((trigger, session));
        }
        AutomationEvent::Tick if state.check.is_none() => {
            let id = state.next_run();
            state.check = Some(Check {
                id,
                now: now.with_timezone(&Utc),
                workflows: VecDeque::new(),
                profile: AutomaticUpdate::default(),
                knowledge: AutomaticUpdate::default(),
                phase: CheckPhase::Reading,
            });
            effects.push(AutomationEffect::ReadSchedule { run: id });
        }
        AutomationEvent::Tick => {}
        AutomationEvent::ModelReady { ready } => state.model_ready = ready,
        AutomationEvent::StarterExported { run } | AutomationEvent::Failed { run, .. }
            if state.exports.iter().any(|(id, _)| *id == run) =>
        {
            state.end_export(run);
        }
        answer => {
            let run = answer.run();
            if let Some(current) = state.run.take_if(|current| Some(current.id) == run) {
                state.run = current.answer(now, answer, &mut effects);
            } else if let Some(check) = state.check.take_if(|check| Some(check.id) == run) {
                state.check = check.answer(now, answer, &mut effects, &mut state);
            }
        }
    }
    state.start_next(&mut effects);
    (state, effects)
}

impl State {
    fn next_run(&mut self) -> u32 {
        self.last_run = self.last_run.wrapping_add(1);
        self.last_run
    }

    /// A note's own workflows run whether or not its starter export went well.
    fn end_export(&mut self, run: u32) {
        if let Some(index) = self.exports.iter().position(|(id, _)| *id == run) {
            let (_, session) = self.exports.remove(index);
            self.queue
                .push_back((AutomationTrigger::MeetingCompleted, session));
        }
    }

    fn start_next(&mut self, effects: &mut Vec<AutomationEffect>) {
        if self.run.is_some() {
            return;
        }
        let Some((trigger, session)) = self.queue.pop_front() else {
            return;
        };
        let id = self.next_run();
        effects.push(AutomationEffect::ReadWorkflows {
            run: id,
            trigger,
            session: session.clone(),
        });
        self.run = Some(Run {
            id,
            trigger,
            session,
            workflows: VecDeque::new(),
            sensitive: None,
            phase: RunPhase::Reading,
        });
    }

    /// The window that carried the effects out is gone, and with it what it was doing; what is
    /// `untaken` it never began, so that still goes on. An interrupted run is not repeated, as
    /// it may have been halfway, but what waited behind it runs.
    pub(crate) fn abandon(mut self, untaken: &[u32]) -> (Self, Vec<AutomationEffect>) {
        let lost: Vec<_> = self
            .exports
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !untaken.contains(id))
            .collect();
        for run in lost {
            self.end_export(run);
        }
        self.run = self.run.filter(|run| untaken.contains(&run.id));
        self.check = self.check.filter(|check| untaken.contains(&check.id));
        self.model_ready = false;
        let mut effects = Vec::new();
        self.start_next(&mut effects);
        (self, effects)
    }
}

impl AutomationEvent {
    fn run(&self) -> Option<u32> {
        match self {
            Self::Triggered { .. } | Self::Tick | Self::ModelReady { .. } => None,
            Self::StarterExported { run }
            | Self::WorkflowsRead { run, .. }
            | Self::NoteChecked { run, .. }
            | Self::SpeakersRunChecked { run, .. }
            | Self::SensitiveChecked { run, .. }
            | Self::StepRan { run, .. }
            | Self::MarkedProcessed { run }
            | Self::RunSaved { run }
            | Self::ScheduleRead { run, .. }
            | Self::Updated { run }
            | Self::Failed { run, .. } => Some(*run),
        }
    }
}

impl AutomationEffect {
    pub(crate) fn run(&self) -> u32 {
        match self {
            Self::ExportStarter { run, .. }
            | Self::ReadWorkflows { run, .. }
            | Self::CheckNote { run, .. }
            | Self::CheckSpeakersRun { run, .. }
            | Self::CheckSensitive { run, .. }
            | Self::RunStep { run, .. }
            | Self::MarkProcessed { run, .. }
            | Self::SaveRun { run, .. }
            | Self::ReadSchedule { run }
            | Self::RunDigest { run, .. }
            | Self::UpdateProfile { run, .. }
            | Self::UpdateKnowledge { run, .. } => *run,
        }
    }
}

impl Run {
    /// Goes on with the answer to its last effect; none when the run is over.
    fn answer<Z: TimeZone>(
        mut self,
        now: &DateTime<Z>,
        answer: AutomationEvent,
        effects: &mut Vec<AutomationEffect>,
    ) -> Option<Self> {
        use AutomationEvent as E;
        use RunPhase as P;
        let phase = std::mem::replace(&mut self.phase, P::Reading);
        match (phase, answer) {
            (P::Reading, E::WorkflowsRead { workflows, .. }) => {
                self.workflows = workflows.into();
                self.check_note(now, effects)
            }
            (P::CheckingNote, E::NoteChecked { matches: true, .. }) => {
                self.check_processed(now, effects)
            }
            (P::CheckingNote, E::NoteChecked { .. }) => self.next_workflow(now, effects),
            (P::CheckingSpeakers, E::SpeakersRunChecked { ran: false, .. }) => {
                self.check_sensitive(now, effects)
            }
            (P::CheckingSpeakers, E::SpeakersRunChecked { .. }) => self.next_workflow(now, effects),
            (P::CheckingSensitive, E::SensitiveChecked { sensitive, .. }) => {
                self.sensitive = Some(sensitive);
                self.check_sensitive(now, effects)
            }
            // What a note is could not be read, so nothing else is done with it.
            (
                P::Reading | P::CheckingNote | P::CheckingSpeakers | P::CheckingSensitive,
                E::Failed { .. },
            ) => None,
            (P::Step(mut progress), E::StepRan { detail, .. }) => {
                progress.details.push(detail);
                effects.push(AutomationEffect::MarkProcessed {
                    run: self.id,
                    session: self.session.clone(),
                    workflow: self.workflow().to_owned(),
                    speakers: self.trigger == AutomationTrigger::SpeakersNamed,
                });
                self.phase = P::Marking(progress);
                Some(self)
            }
            (P::Marking(mut progress), E::MarkedProcessed { .. }) => {
                progress.steps.pop_front();
                Some(self.run_step(progress, effects))
            }
            // A failed Markdown export stops the workflow; the other steps are independent, so
            // the rest still run.
            (P::Step(mut progress) | P::Marking(mut progress), E::Failed { message, .. }) => {
                progress.fail(message);
                if progress.steps.pop_front().is_some_and(|step| step.exports) {
                    progress.steps.clear();
                }
                Some(self.run_step(progress, effects))
            }
            (P::Saving, E::RunSaved { .. } | E::Failed { .. }) => self.next_workflow(now, effects),
            (phase, _) => {
                self.phase = phase;
                Some(self)
            }
        }
    }

    fn workflow(&self) -> &str {
        self.workflows.front().map_or("", |workflow| &workflow.id)
    }

    fn next_workflow<Z: TimeZone>(
        mut self,
        now: &DateTime<Z>,
        effects: &mut Vec<AutomationEffect>,
    ) -> Option<Self> {
        self.workflows.pop_front();
        self.check_note(now, effects)
    }

    fn check_note<Z: TimeZone>(
        mut self,
        now: &DateTime<Z>,
        effects: &mut Vec<AutomationEffect>,
    ) -> Option<Self> {
        if !self.workflows.front()?.conditional {
            return self.check_processed(now, effects);
        }
        effects.push(AutomationEffect::CheckNote {
            run: self.id,
            session: self.session.clone(),
            workflow: self.workflow().to_owned(),
        });
        self.phase = RunPhase::CheckingNote;
        Some(self)
    }

    /// Markdown exports overwrite the same file, so summary-ready workflows run again on every
    /// new summary.
    fn check_processed<Z: TimeZone>(
        mut self,
        now: &DateTime<Z>,
        effects: &mut Vec<AutomationEffect>,
    ) -> Option<Self> {
        match self.trigger {
            AutomationTrigger::MeetingCompleted if self.workflows.front()?.processed => {
                self.next_workflow(now, effects)
            }
            AutomationTrigger::SpeakersNamed => {
                effects.push(AutomationEffect::CheckSpeakersRun {
                    run: self.id,
                    session: self.session.clone(),
                    workflow: self.workflow().to_owned(),
                });
                self.phase = RunPhase::CheckingSpeakers;
                Some(self)
            }
            _ => self.check_sensitive(now, effects),
        }
    }

    /// Asked once per run, and then the workflow's steps begin. A sensitive note never leaves
    /// the app: its exports are skipped, and a workflow left with nothing to do records no run.
    fn check_sensitive<Z: TimeZone>(
        mut self,
        now: &DateTime<Z>,
        effects: &mut Vec<AutomationEffect>,
    ) -> Option<Self> {
        let Some(sensitive) = self.sensitive else {
            effects.push(AutomationEffect::CheckSensitive {
                run: self.id,
                session: self.session.clone(),
            });
            self.phase = RunPhase::CheckingSensitive;
            return Some(self);
        };
        let steps: VecDeque<_> = self
            .workflows
            .front()?
            .steps
            .iter()
            .filter(|step| !(sensitive && step.exports))
            .cloned()
            .collect();
        if steps.is_empty() {
            return self.next_workflow(now, effects);
        }
        let progress = Progress::new(steps, iso(&now.with_timezone(&Utc)));
        Some(self.run_step(progress, effects))
    }

    fn run_step(mut self, progress: Progress, effects: &mut Vec<AutomationEffect>) -> Self {
        let workflow = self.workflow().to_owned();
        if let Some(step) = progress.steps.front() {
            effects.push(AutomationEffect::RunStep {
                run: self.id,
                session: self.session.clone(),
                workflow,
                step: step.id.clone(),
            });
            self.phase = RunPhase::Step(progress);
        } else {
            effects.push(AutomationEffect::SaveRun {
                run: self.id,
                workflow,
                record: progress.record(),
            });
            self.phase = RunPhase::Saving;
        }
        self
    }
}

impl Check {
    /// Goes on with the answer to its last effect; none when the check is over.
    fn answer<Z: TimeZone>(
        mut self,
        now: &DateTime<Z>,
        answer: AutomationEvent,
        effects: &mut Vec<AutomationEffect>,
        state: &mut State,
    ) -> Option<Self> {
        use AutomationEvent as E;
        use CheckPhase as P;
        let phase = std::mem::replace(&mut self.phase, P::Reading);
        match (phase, answer) {
            (
                P::Reading,
                E::ScheduleRead {
                    workflows,
                    profile,
                    knowledge,
                    ..
                },
            ) => {
                let now = self.now.with_timezone(&now.timezone());
                self.workflows = workflows
                    .into_iter()
                    .filter(|workflow| {
                        is_schedule_due(&workflow.schedule, workflow.last_run_at.as_deref(), &now)
                    })
                    .collect();
                self.profile = profile;
                self.knowledge = knowledge;
                self.run_workflow(effects, state)
            }
            (P::Step(mut progress), E::StepRan { detail, .. }) => {
                progress.details.push(detail);
                progress.steps.pop_front();
                Some(self.run_step(progress, effects))
            }
            (P::Step(mut progress), E::Failed { message, .. }) => {
                progress.fail(message);
                progress.steps.pop_front();
                Some(self.run_step(progress, effects))
            }
            (P::Saving, E::RunSaved { .. }) => {
                self.workflows.pop_front();
                self.run_workflow(effects, state)
            }
            (P::UpdatingProfile, E::Updated { .. }) => self.update_knowledge(effects, state),
            (P::UpdatingKnowledge, E::Updated { .. }) => None,
            // Without its record a workflow would run again at once, so the check stops here.
            (
                P::Reading | P::Saving | P::UpdatingProfile | P::UpdatingKnowledge,
                E::Failed { .. },
            ) => None,
            (phase, _) => {
                self.phase = phase;
                Some(self)
            }
        }
    }

    fn run_workflow(self, effects: &mut Vec<AutomationEffect>, state: &mut State) -> Option<Self> {
        let Some(workflow) = self.workflows.front() else {
            return self.update_profile(effects, state);
        };
        let progress = Progress::new(workflow.steps.clone().into(), iso(&self.now));
        Some(self.run_step(progress, effects))
    }

    /// The run is recorded failed or not, so a failing workflow waits for its next scheduled
    /// time instead of running again every minute.
    fn run_step(mut self, progress: Progress, effects: &mut Vec<AutomationEffect>) -> Self {
        let workflow = self
            .workflows
            .front()
            .map_or(String::new(), |workflow| workflow.id.clone());
        if let Some(step) = progress.steps.front() {
            effects.push(AutomationEffect::RunDigest {
                run: self.id,
                workflow,
                step: step.id.clone(),
                at: iso(&self.now),
            });
            self.phase = CheckPhase::Step(progress);
        } else {
            effects.push(AutomationEffect::SaveRun {
                run: self.id,
                workflow,
                record: progress.record(),
            });
            self.phase = CheckPhase::Saving;
        }
        self
    }

    fn update_profile(
        mut self,
        effects: &mut Vec<AutomationEffect>,
        state: &mut State,
    ) -> Option<Self> {
        if !self.is_update_due(
            &self.profile,
            PROFILE_REFRESH,
            state.profile_tried,
            state.model_ready,
        ) {
            return self.update_knowledge(effects, state);
        }
        state.profile_tried = Some(self.now);
        effects.push(AutomationEffect::UpdateProfile {
            run: self.id,
            at: iso(&self.now),
        });
        self.phase = CheckPhase::UpdatingProfile;
        Some(self)
    }

    fn update_knowledge(
        mut self,
        effects: &mut Vec<AutomationEffect>,
        state: &mut State,
    ) -> Option<Self> {
        if !self.is_update_due(
            &self.knowledge,
            KNOWLEDGE_REFRESH,
            state.knowledge_tried,
            state.model_ready,
        ) {
            return None;
        }
        state.knowledge_tried = Some(self.now);
        effects.push(AutomationEffect::UpdateKnowledge {
            run: self.id,
            at: iso(&self.now),
        });
        self.phase = CheckPhase::UpdatingKnowledge;
        Some(self)
    }

    fn is_update_due(
        &self,
        update: &AutomaticUpdate,
        every: Duration,
        tried: Option<DateTime<Utc>>,
        model_ready: bool,
    ) -> bool {
        model_ready
            && update.enabled
            && is_stale(&update.updated_at, every, &self.now)
            && tried.is_none_or(|tried| self.now - tried >= UPDATE_RETRY)
    }
}

#[cfg(test)]
mod tests;
