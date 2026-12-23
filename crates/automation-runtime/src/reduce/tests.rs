use chrono::{TimeDelta, Utc};
use chrono_tz::{America::New_York, Tz};

use super::*;
use crate::AutomationTrigger::{MeetingCompleted, NoteEnhanced, SpeakersNamed};

/// A window that carries effects out: what the settings and notes say, which steps fail, and
/// a line for everything done. It answers with what a real one would.
struct World {
    state: State,
    now: DateTime<Tz>,
    workflows: Vec<AutomationPlan>,
    /// Workflows whose note type matches, asked only of conditional ones.
    matching: Vec<&'static str>,
    speakers_ran: Vec<String>,
    sensitive: bool,
    fails: Vec<&'static str>,
    profile: AutomaticUpdate,
    knowledge: AutomaticUpdate,
    log: Vec<String>,
    records: Vec<AutomationRunRecord>,
}

impl World {
    fn new(workflows: Vec<AutomationPlan>) -> Self {
        Self {
            state: State::default(),
            now: New_York.with_ymd_and_hms(2026, 12, 21, 8, 1, 0).unwrap(),
            workflows,
            matching: Vec::new(),
            speakers_ran: Vec::new(),
            sensitive: false,
            fails: Vec::new(),
            profile: AutomaticUpdate::default(),
            knowledge: AutomaticUpdate::default(),
            log: Vec::new(),
            records: Vec::new(),
        }
    }

    fn tell(&mut self, event: AutomationEvent) -> Vec<AutomationEffect> {
        let (state, effects) = reduce(std::mem::take(&mut self.state), &self.now, event);
        self.state = state;
        effects
    }

    /// Everything done for `event`, each effect carried out in the order it was asked for.
    fn run(&mut self, event: AutomationEvent) -> Vec<String> {
        let mut waiting: VecDeque<_> = self.tell(event).into();
        while let Some(effect) = waiting.pop_front() {
            let answer = self.perform(effect);
            waiting.extend(self.tell(answer));
        }
        std::mem::take(&mut self.log)
    }

    fn trigger(&mut self, trigger: AutomationTrigger, session: &str) -> Vec<String> {
        self.run(triggered(trigger, session))
    }

    fn perform(&mut self, effect: AutomationEffect) -> AutomationEvent {
        use AutomationEffect as F;
        use AutomationEvent as E;
        let run = effect.run();
        let line = match &effect {
            F::ExportStarter { session, .. } => format!("starter {session}"),
            F::ReadWorkflows { .. } => "read".into(),
            F::CheckNote { workflow, .. } => format!("type {workflow}"),
            F::CheckSpeakersRun { workflow, .. } => format!("speakers {workflow}"),
            F::CheckSensitive { .. } => "sensitive".into(),
            F::RunStep { workflow, step, .. } | F::RunDigest { workflow, step, .. } => {
                format!("{workflow}/{step}")
            }
            F::MarkProcessed {
                session, workflow, ..
            } => format!("mark {workflow} {session}"),
            F::SaveRun { workflow, .. } => format!("save {workflow}"),
            F::ReadSchedule { .. } => "schedule".into(),
            F::UpdateProfile { .. } => "profile".into(),
            F::UpdateKnowledge { .. } => "knowledge".into(),
        };
        self.log.push(line.clone());
        if self.fails.contains(&line.as_str()) {
            return E::Failed {
                run,
                message: format!("no {line}"),
            };
        }
        match effect {
            F::ExportStarter { .. } => E::StarterExported { run },
            F::ReadWorkflows { .. } => E::WorkflowsRead {
                run,
                workflows: self.workflows.clone(),
            },
            F::CheckNote { workflow, .. } => E::NoteChecked {
                run,
                matches: self.matching.contains(&workflow.as_str()),
            },
            F::CheckSpeakersRun {
                session, workflow, ..
            } => E::SpeakersRunChecked {
                run,
                ran: self.speakers_ran.contains(&format!("{workflow} {session}")),
            },
            F::CheckSensitive { .. } => E::SensitiveChecked {
                run,
                sensitive: self.sensitive,
            },
            F::RunStep { .. } | F::RunDigest { .. } => E::StepRan {
                run,
                // A step may have nothing to say.
                detail: if line.ends_with("quiet") {
                    String::new()
                } else {
                    format!("did {line}")
                },
            },
            F::MarkProcessed {
                session,
                workflow,
                speakers,
                ..
            } => {
                if speakers {
                    self.speakers_ran.push(format!("{workflow} {session}"));
                }
                E::MarkedProcessed { run }
            }
            F::SaveRun {
                workflow, record, ..
            } => {
                for plan in &mut self.workflows {
                    if plan.id == workflow {
                        plan.last_run_at = Some(record.at.clone());
                    }
                }
                self.records.push(record);
                E::RunSaved { run }
            }
            F::ReadSchedule { .. } => E::ScheduleRead {
                run,
                workflows: self.workflows.clone(),
                profile: self.profile.clone(),
                knowledge: self.knowledge.clone(),
            },
            F::UpdateProfile { .. } | F::UpdateKnowledge { .. } => E::Updated { run },
        }
    }

    /// The last record's status and detail.
    fn record(&self) -> (AutomationRunStatus, &str) {
        let record = self.records.last().unwrap();
        (record.status, &record.detail)
    }
}

fn triggered(trigger: AutomationTrigger, session: &str) -> AutomationEvent {
    AutomationEvent::Triggered {
        trigger,
        session: session.into(),
    }
}

/// A workflow scheduled daily at 08:00, whose steps named "export" write outside the app.
fn plan(id: &str, steps: &[&str]) -> AutomationPlan {
    AutomationPlan {
        id: id.into(),
        conditional: false,
        schedule: WorkflowSchedule {
            frequency: ScheduleFrequency::Daily,
            weekday: 0,
            time: "08:00".into(),
        },
        steps: steps
            .iter()
            .map(|step| AutomationStep {
                id: (*step).into(),
                exports: step.starts_with("export"),
            })
            .collect(),
        last_run_at: None,
        processed: false,
    }
}

#[test]
fn a_meeting_exports_the_starter_then_runs_its_workflows_and_records_each() {
    let mut world = World::new(vec![plan("a", &["export", "move"]), plan("b", &["quiet"])]);
    assert_eq!(
        world.trigger(MeetingCompleted, "s1"),
        [
            "starter s1",
            "read",
            "sensitive",
            "a/export",
            "mark a s1",
            "a/move",
            "mark a s1",
            "save a",
            "b/quiet",
            "mark b s1",
            "save b"
        ]
    );
    assert_eq!(
        world.records,
        [
            AutomationRunRecord {
                at: "2026-12-21T13:01:00.000Z".into(),
                status: AutomationRunStatus::Success,
                detail: "did a/export · did a/move".into(),
            },
            AutomationRunRecord {
                at: "2026-12-21T13:01:00.000Z".into(),
                status: AutomationRunStatus::Success,
                detail: "ok".into(),
            },
        ]
    );
}

/// A failed starter export must not cost the note its own workflows.
#[test]
fn a_failed_starter_export_still_lets_the_workflows_run() {
    let mut world = World::new(vec![plan("a", &["move"])]);
    world.fails = vec!["starter s1"];
    assert!(
        world
            .trigger(MeetingCompleted, "s1")
            .contains(&"a/move".into())
    );
}

/// Only a finished meeting's workflows run once per note: a summary's run on every new one, as
/// they overwrite the same file.
#[test]
fn a_processed_note_is_skipped_for_a_meeting_and_run_again_for_a_summary() {
    let mut done = plan("a", &["export"]);
    done.processed = true;
    let mut world = World::new(vec![done]);
    assert_eq!(
        world.trigger(MeetingCompleted, "s1"),
        ["starter s1", "read"]
    );
    assert_eq!(
        world.trigger(NoteEnhanced, "s1"),
        ["read", "sensitive", "a/export", "mark a s1", "save a"]
    );
}

#[test]
fn speakers_named_runs_once_per_note_and_a_run_where_every_step_failed_runs_again() {
    let mut world = World::new(vec![plan("a", &["move", "regenerate"])]);
    world.fails = vec!["a/move", "a/regenerate"];
    let run = [
        "read",
        "speakers a",
        "sensitive",
        "a/move",
        "a/regenerate",
        "save a",
    ];
    assert_eq!(world.trigger(SpeakersNamed, "s1"), run);
    assert_eq!(
        world.record(),
        (AutomationRunStatus::Error, "no a/move · no a/regenerate")
    );
    world.fails = vec!["a/move"];
    assert_eq!(world.trigger(SpeakersNamed, "s1").len(), run.len() + 1);
    assert_eq!(
        world.record(),
        (AutomationRunStatus::Error, "no a/move · did a/regenerate")
    );
    assert_eq!(world.trigger(SpeakersNamed, "s1"), ["read", "speakers a"]);
    assert!(
        world
            .trigger(SpeakersNamed, "s2")
            .contains(&"a/regenerate".into())
    );
}

#[test]
fn a_failed_export_stops_its_workflow_but_not_the_next() {
    let mut world = World::new(vec![plan("a", &["export", "move"]), plan("b", &["move"])]);
    world.fails = vec!["a/export"];
    assert_eq!(
        world.trigger(NoteEnhanced, "s1"),
        [
            "read",
            "sensitive",
            "a/export",
            "save a",
            "b/move",
            "mark b s1",
            "save b"
        ]
    );
    assert_eq!(world.records[0].status, AutomationRunStatus::Error);
    // A step that ran and could not be marked keeps what it did beside why.
    world.fails = vec!["mark a s1", "save a"];
    world.trigger(NoteEnhanced, "s1");
    assert_eq!(world.records[1].detail, "did b/move");
    world.fails = vec!["mark a s1"];
    world.workflows.pop();
    assert_eq!(
        world.trigger(NoteEnhanced, "s1"),
        ["read", "sensitive", "a/export", "mark a s1", "save a"]
    );
    assert_eq!(
        world.record(),
        (AutomationRunStatus::Error, "did a/export · no mark a s1")
    );
}

#[test]
fn a_sensitive_note_is_never_exported_and_a_workflow_left_with_nothing_records_no_run() {
    let mut world = World::new(vec![
        plan("a", &["export"]),
        plan("b", &["export", "move", "export-2"]),
    ]);
    world.sensitive = true;
    assert_eq!(
        world.trigger(NoteEnhanced, "s1"),
        ["read", "sensitive", "b/move", "mark b s1", "save b"]
    );
}

#[test]
fn a_workflow_for_a_type_runs_only_on_its_notes_and_the_type_is_read_only_for_those() {
    let mut other = plan("other", &["move"]);
    other.conditional = true;
    let mut mine = plan("mine", &["move"]);
    mine.conditional = true;
    let mut world = World::new(vec![other, mine]);
    world.matching = vec!["mine"];
    assert_eq!(
        world.trigger(NoteEnhanced, "s1"),
        [
            "read",
            "type other",
            "type mine",
            "sensitive",
            "mine/move",
            "mark mine s1",
            "save mine"
        ]
    );
}

/// Exporting without knowing whether the note is sensitive would let it leave the app.
#[test]
fn a_run_ends_when_the_note_cannot_be_read_and_the_next_one_goes_on() {
    let mut conditional = plan("a", &["export"]);
    conditional.conditional = true;
    for (failing, log) in [
        ("read", vec!["read"]),
        ("type a", vec!["read", "type a"]),
        ("sensitive", vec!["read", "type a", "sensitive"]),
    ] {
        let mut world = World::new(vec![conditional.clone(), plan("b", &["move"])]);
        world.matching = vec!["a"];
        world.fails = vec![failing];
        assert_eq!(world.trigger(NoteEnhanced, "s1"), log);
        world.fails.clear();
        assert!(
            world
                .trigger(NoteEnhanced, "s1")
                .contains(&"a/export".into())
        );
    }
}

/// Two runs at once would both see a note as not processed.
#[test]
fn runs_go_one_after_the_other_and_stray_answers_change_nothing() {
    let mut world = World::new(vec![plan("a", &["move"])]);
    let first = world.tell(triggered(NoteEnhanced, "s1"));
    assert_eq!(first.len(), 1);
    assert_eq!(world.tell(triggered(NoteEnhanced, "s2")), []);
    let before = world.state.clone();
    for stray in [
        AutomationEvent::RunSaved { run: 1 },
        AutomationEvent::Failed {
            run: 9,
            message: String::new(),
        },
    ] {
        assert_eq!(world.tell(stray), []);
        assert_eq!(world.state, before);
    }
    let mut waiting: VecDeque<_> = first.into();
    while let Some(effect) = waiting.pop_front() {
        let answer = world.perform(effect);
        waiting.extend(world.tell(answer));
    }
    assert_eq!(
        world.log,
        [
            "read",
            "sensitive",
            "a/move",
            "mark a s1",
            "save a",
            "read",
            "sensitive",
            "a/move",
            "mark a s2",
            "save a"
        ]
    );
}

#[test]
fn a_due_digest_runs_once_per_scheduled_time_failed_or_not() {
    let mut world = World::new(vec![plan("a", &["day", "week"]), plan("b", &["day"])]);
    world.workflows[1].last_run_at = Some("2026-12-21T13:00:30.000Z".into());
    world.fails = vec!["a/day"];
    assert_eq!(
        world.run(AutomationEvent::Tick),
        ["schedule", "a/day", "a/week", "save a"]
    );
    assert_eq!(
        world.record(),
        (AutomationRunStatus::Error, "no a/day · did a/week")
    );
    world.now += TimeDelta::minutes(1);
    assert_eq!(world.run(AutomationEvent::Tick), ["schedule"]);
    world.now += TimeDelta::days(1);
    assert!(world.run(AutomationEvent::Tick).contains(&"save b".into()));
}

/// A digest takes longer than a minute; a second check would write it twice.
#[test]
fn a_check_under_way_is_not_begun_again_and_does_not_hold_a_notes_workflows() {
    let mut world = World::new(vec![plan("a", &["day"])]);
    assert_eq!(world.tell(AutomationEvent::Tick).len(), 1);
    assert_eq!(world.tell(AutomationEvent::Tick), []);
    assert!(world.trigger(NoteEnhanced, "s1").contains(&"save a".into()));
}

#[test]
fn the_automatic_updates_run_when_on_and_old_with_a_model_and_an_hour_after_a_failure() {
    let stale = AutomaticUpdate {
        enabled: true,
        updated_at: String::new(),
    };
    let mut world = World::new(Vec::new());
    world.profile = stale.clone();
    world.knowledge = stale.clone();
    let tick = |world: &mut World, after: TimeDelta| {
        world.now += after;
        world.run(AutomationEvent::Tick)
    };
    let minute = TimeDelta::minutes(1);
    assert_eq!(tick(&mut world, minute), ["schedule"]);
    world.tell(AutomationEvent::ModelReady { ready: true });
    world.fails = vec!["profile"];
    // A failure ends the check, so the knowledge base waits for the next one.
    assert_eq!(tick(&mut world, minute), ["schedule", "profile"]);
    assert_eq!(tick(&mut world, minute), ["schedule", "knowledge"]);
    assert_eq!(tick(&mut world, minute * 58), ["schedule"]);
    world.fails.clear();
    assert_eq!(tick(&mut world, minute), ["schedule", "profile"]);
    assert_eq!(
        tick(&mut world, minute * 60),
        ["schedule", "profile", "knowledge"]
    );

    let day = TimeDelta::days(1);
    let ago = |world: &World, age: TimeDelta| (world.now.with_timezone(&Utc) - age).to_rfc3339();
    for (profile, knowledge, done) in [
        (day * 7, day, vec!["schedule", "profile", "knowledge"]),
        (day * 7 - minute, day - minute, vec!["schedule"]),
    ] {
        world.now += day;
        world.profile.updated_at = ago(&world, profile);
        world.knowledge.updated_at = ago(&world, knowledge);
        assert_eq!(tick(&mut world, TimeDelta::zero()), done);
    }
    world.now += day * 30;
    world.profile.enabled = false;
    world.knowledge.enabled = false;
    assert_eq!(tick(&mut world, minute), ["schedule"]);
}

/// The digest's note comes before its record, so a record that can't be written must not lead
/// to the updates, nor block the checks to come.
#[test]
fn a_check_ends_when_it_cannot_record_a_run() {
    let mut world = World::new(vec![plan("a", &["day"]), plan("b", &["day"])]);
    world.fails = vec!["save a"];
    assert_eq!(
        world.run(AutomationEvent::Tick),
        ["schedule", "a/day", "save a"]
    );
    world.fails = vec!["schedule"];
    assert_eq!(world.run(AutomationEvent::Tick), ["schedule"]);
    world.fails.clear();
    assert_eq!(world.run(AutomationEvent::Tick).len(), 5);
}
