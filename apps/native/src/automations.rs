//! Runs what the person automated while the app is open: what a note sets off,
//! the digests of a schedule, and the updates of the profile and of the
//! knowledge base. What runs, when and in which order is decided in
//! `automation-runtime`; this carries it out.

mod digest;
mod export;
pub mod knowledge;
mod profile;
pub mod quotes;

use std::{collections::HashSet, time::Duration};

use anlg_automation_runtime::{
    AutomaticUpdate, AutomationEffect, AutomationEvent as Answer, AutomationTrigger, Runtime,
};
use anlg_db_core::Db;
use anlg_meeting_runtime::SummaryMode;
use anyhow::Context as _;
use chrono::{DateTime, Local, Utc};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};

use crate::{
    helper::Helper,
    hooks,
    i18n::{fill, tr},
    preferences::preferences,
    recorder::{RecorderEvent, recorder},
    store::{self, Action, Ask, ModelError, Settings, Store, Trigger, Workflow, workflows},
    summarizer::{Failure, SummarizerEvent, summarizer},
    transcriber::transcriber,
};

const FIRST_CHECK: Duration = Duration::from_secs(15);
const EACH_CHECK: Duration = Duration::from_secs(60);
/// How long after a transcript was written its speakers are looked at.
const JUST_NOW: chrono::TimeDelta = chrono::TimeDelta::seconds(30);

/// What is written again from the meetings now and then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Update {
    Profile,
    Knowledge,
}

pub enum AutomationsEvent {
    Said(SharedString),
    Failed(SharedString),
}

pub struct Automations {
    core: Runtime,
    executor: u32,
    /// As they were when the run that is on read them.
    triggered: Vec<Workflow>,
    scheduled: Vec<Workflow>,
    /// The meetings that ended and still have no transcript.
    ending: HashSet<String>,
    /// What the person asked to update now.
    updating: HashSet<Update>,
    _heard: Task<()>,
    _clock: Task<()>,
}

impl EventEmitter<AutomationsEvent> for Automations {}

struct Automating(Entity<Automations>);

impl Global for Automating {}

/// The automations of the app.
pub fn automations(cx: &App) -> Entity<Automations> {
    cx.global::<Automating>().0.clone()
}

/// Has to come after the summarizer.
pub fn install(cx: &mut App) {
    let store = cx.global::<Store>();
    let db = store.db();
    let mut filed = store.changes();
    let changes = db.change_notifier().subscribe();
    drop(store.spawn(|db| async move {
        anlg_meeting_files::follow(db.pool().clone(), changes).await;
    }));
    let automations = cx.new(|cx| {
        cx.subscribe(
            &recorder(cx),
            |this: &mut Automations, _, event, cx| match event {
                RecorderEvent::Recorded { note, .. } => {
                    this.ending.insert(note.clone());
                    this.look_for_ended(cx);
                }
                RecorderEvent::Transcribed { note, .. } => {
                    this.ended(note.clone(), cx);
                }
                RecorderEvent::Trouble(_) | RecorderEvent::News(_) => {}
            },
        )
        .detach();
        cx.observe(&transcriber(cx), |this: &mut Automations, _, cx| {
            this.look_for_ended(cx);
        })
        .detach();
        cx.subscribe(&summarizer(cx), |this: &mut Automations, _, event, cx| {
            if let SummarizerEvent::Written { note, .. } = event {
                this.summarized(note.clone(), cx);
            }
        })
        .detach();
        let mut core = Runtime::default();
        Automations {
            executor: core.attach(),
            core,
            triggered: Vec::new(),
            scheduled: Vec::new(),
            ending: HashSet::new(),
            updating: HashSet::new(),
            _heard: cx.spawn(async move |this, cx| {
                while let Some(tables) = filed.recv().await {
                    let listening = this.update(cx, |this: &mut Automations, cx| {
                        for note in tables.iter().filter_map(|it| store::just_filed(it)) {
                            this.trigger(AutomationTrigger::Tagged, note.to_owned(), cx);
                        }
                        if tables.contains("transcripts") {
                            this.look_for_named(cx);
                        }
                    });
                    if listening.is_err() {
                        return;
                    }
                }
            }),
            _clock: cx.spawn(async move |this, cx| {
                let mut wait = FIRST_CHECK;
                loop {
                    cx.background_executor().timer(wait).await;
                    wait = EACH_CHECK;
                    let tick = |this: &mut Automations, cx: &mut Context<Automations>| {
                        this.tell(Answer::Tick, cx);
                    };
                    if this.update(cx, tick).is_err() {
                        return;
                    }
                }
            }),
        }
    });
    cx.set_global(Automating(automations));
}

impl Automations {
    /// Something happened to a note that automations may wait for.
    pub fn trigger(&mut self, trigger: AutomationTrigger, note: String, cx: &mut Context<Self>) {
        let session = note;
        self.tell(Answer::Triggered { trigger, session }, cx);
    }

    fn tell(&mut self, event: Answer, cx: &mut Context<Self>) {
        self.answer(vec![event], cx);
    }

    fn answer(&mut self, events: Vec<Answer>, cx: &mut Context<Self>) {
        let effects = self.core.dispatch(self.executor, &Local::now(), events);
        for effect in effects.unwrap_or_default() {
            self.carry_out(effect, cx);
        }
    }

    fn look_for_ended(&mut self, cx: &mut Context<Self>) {
        let ended: Vec<_> = {
            let transcriber = transcriber(cx);
            let transcriber = transcriber.read(cx);
            let ended = |note: &String| transcriber.progress(note).is_none();
            self.ending.extract_if(ended).collect()
        };
        for note in ended {
            self.ended(note, cx);
        }
    }

    fn ended(&mut self, note: String, cx: &mut Context<Self>) {
        hooks::meeting_ended(&note, cx);
        self.trigger(AutomationTrigger::MeetingCompleted, note, cx);
    }

    fn summarized(&mut self, note: String, cx: &mut Context<Self>) {
        hooks::summary_written(&note, cx);
        let of = note.clone();
        // The file that was written when the meeting ended has no summary.
        let written = cx.global::<Store>().spawn(|db| async move {
            anlg_meeting_files::run_markdown_export_automation(db.pool(), &of).await;
        });
        cx.spawn(async move |this, cx| {
            let _ = written.await;
            let _ = this.update(cx, |this, cx| {
                this.trigger(AutomationTrigger::NoteEnhanced, note.clone(), cx);
                this.trigger(AutomationTrigger::Tagged, note, cx);
            });
        })
        .detach();
    }

    fn look_for_named(&mut self, cx: &mut Context<Self>) {
        let list = workflows(&preferences(cx).read(cx).settings());
        if !list.iter().any(|it| it.answers(Trigger::SpeakersNamed)) {
            return;
        }
        let recording = recorder(cx).read(cx).note().map(str::to_owned);
        let since = (Utc::now() - JUST_NOW).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let named = cx.global::<Store>().spawn(|db| async move {
            store::just_named(&db, &since)
                .await
                .inspect_err(|error| tracing::error!(%error, "the speakers were not read"))
                .unwrap_or_default()
        });
        cx.spawn(async move |this, cx| {
            let named = named.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                for note in named {
                    let is_growing = recording.as_ref() == Some(&note)
                        || transcriber(cx).read(cx).progress(&note).is_some();
                    if !is_growing {
                        this.trigger(AutomationTrigger::SpeakersNamed, note, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn carry_out(&mut self, effect: AutomationEffect, cx: &mut Context<Self>) {
        if let AutomationEffect::RunStep {
            run,
            session,
            workflow,
            step,
        } = &effect
            && matches!(
                find(&self.triggered, workflow, step),
                Ok((_, Action::RegenerateSummary))
            )
        {
            let ask = Ask {
                after_meeting: Some(SummaryMode::Regenerate),
                ..Ask::default()
            };
            summarizer(cx).update(cx, |it, cx| it.start(session.clone(), ask, cx));
            let detail = tr("summary regeneration requested").into();
            self.tell(Answer::StepRan { run: *run, detail }, cx);
            return;
        }
        let helper = Helper::of(cx);
        let list = match effect {
            AutomationEffect::RunDigest { .. } => self.scheduled.clone(),
            _ => self.triggered.clone(),
        };
        let run = effect.run();
        let work = cx.global::<Store>().spawn(|db| async move {
            let ready = store::has_text_model(&db).await.unwrap_or_default();
            (ready, perform(&helper, &list, effect).await)
        });
        cx.spawn(async move |this, cx| {
            let (ready, done) = match work.await {
                Ok(done) => done,
                Err(error) => (false, Err(Trouble::Other(error.into()))),
            };
            let _ = this.update(cx, |this, cx| {
                let answer = match done {
                    Ok(Done::Answer(answer)) => answer,
                    Ok(Done::Triggered(list, plans)) => {
                        this.triggered = list;
                        plans
                    }
                    Ok(Done::Scheduled(list, plans)) => {
                        this.scheduled = list;
                        plans
                    }
                    Err(trouble) => {
                        tracing::warn!(?trouble, "an automation failed");
                        let message = trouble.text().into();
                        Answer::Failed { run, message }
                    }
                };
                this.answer(vec![Answer::ModelReady { ready }, answer], cx);
            });
        })
        .detach();
    }

    pub fn is_updating(&self, what: Update) -> bool {
        self.updating.contains(&what)
    }

    /// The person doesn't want to wait for its time.
    pub fn update_now(&mut self, what: Update, cx: &mut Context<Self>) {
        if !self.updating.insert(what) {
            return;
        }
        cx.notify();
        let helper = Helper::of(cx);
        let work = cx.global::<Store>().spawn(|_| async move {
            let now = Utc::now();
            match what {
                Update::Profile => profile::update(&helper, now).await,
                Update::Knowledge => knowledge::update(&helper, now).await.map(|read| read > 0),
            }
        });
        cx.spawn(async move |this, cx| {
            let done = work
                .await
                .unwrap_or_else(|error| Err(Failure::Other(error.into())));
            let _ = this.update(cx, |this, cx| {
                this.updating.remove(&what);
                cx.notify();
                let (nothing, failed) = match what {
                    Update::Profile => (
                        tr("There are no meetings from the last month yet."),
                        tr("The profile could not be updated"),
                    ),
                    Update::Knowledge => (
                        tr("There are no new meetings to read."),
                        tr("The knowledge base could not be updated"),
                    ),
                };
                match done {
                    Ok(true) => {}
                    Ok(false) => cx.emit(AutomationsEvent::Said(nothing)),
                    Err(failure) => {
                        tracing::warn!(%failure, "an update failed");
                        let why = failure.text();
                        cx.emit(AutomationsEvent::Failed(format!("{failed}: {why}").into()));
                    }
                }
            });
        })
        .detach();
    }
}

enum Done {
    Answer(Answer),
    Triggered(Vec<Workflow>, Answer),
    Scheduled(Vec<Workflow>, Answer),
}

/// Why something could not be done, which the list of automations shows.
#[derive(Debug, thiserror::Error)]
enum Trouble {
    #[error("{0}")]
    Told(SharedString),
    #[error(transparent)]
    Model(#[from] Failure),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Trouble {
    fn text(&self) -> SharedString {
        match self {
            Self::Told(text) => text.clone(),
            Self::Model(Failure::Setup(ModelError::Off | ModelError::NotSetUp)) => {
                tr("choose an AI model first")
            }
            Self::Model(failure) => failure.text(),
            Self::Other(error) => error.to_string().into(),
        }
    }
}

fn find<'a>(
    list: &'a [Workflow],
    workflow: &str,
    step: &str,
) -> anyhow::Result<(&'a Workflow, &'a Action)> {
    let workflow = list.iter().find(|it| it.id == workflow);
    let workflow = workflow.context("the automation is gone")?;
    let step = workflow.steps.iter().find(|it| it.id == step);
    Ok((workflow, &step.context("the step is gone")?.action))
}

async fn perform(
    helper: &Helper,
    list: &[Workflow],
    effect: AutomationEffect,
) -> Result<Done, Trouble> {
    use AutomationEffect as E;
    let db: &Db = &helper.db;
    let run = effect.run();
    let time = |at: &str| at.parse::<DateTime<Utc>>().context("read the time");
    let answer = match effect {
        E::ExportStarter { session, .. } => {
            anlg_meeting_files::run_markdown_export_automation(db.pool(), &session).await;
            Answer::StarterExported { run }
        }
        E::ReadWorkflows {
            trigger, session, ..
        } => {
            let mut list = workflows(&Settings::load(db).await?);
            list.retain(|it| it.answers(trigger.into()));
            let plans = list.iter().map(|it| it.plan(Some(&session))).collect();
            let workflows = plans;
            return Ok(Done::Triggered(
                list,
                Answer::WorkflowsRead { run, workflows },
            ));
        }
        E::CheckNote {
            session, workflow, ..
        } => {
            let workflow = list.iter().find(|it| it.id == workflow);
            let workflow = workflow.context("the automation is gone")?;
            let filed = workflow.trigger != Trigger::Tagged
                || store::is_filed_in(db, &session, &workflow.tag).await?;
            let (kind, sub) = store::type_of_note(db, &session).await?;
            let matches = filed && workflow.conditions.allow(&kind, &sub);
            Answer::NoteChecked { run, matches }
        }
        E::CheckRan {
            session, workflow, ..
        } => {
            let ran = store::has_ran(db, &session, &workflow).await?;
            Answer::RanChecked { run, ran }
        }
        E::CheckSensitive { session, .. } => {
            let sensitive = store::sensitive_notes(db).await?.contains(&session);
            Answer::SensitiveChecked { run, sensitive }
        }
        E::RunStep {
            session,
            workflow,
            step,
            ..
        } => {
            let (_, action) = find(list, &workflow, &step)?;
            let detail = run_step(db, &session, &workflow, &step, action).await?;
            Answer::StepRan { run, detail }
        }
        E::MarkProcessed {
            session,
            workflow,
            forever,
            ..
        } => {
            if forever {
                store::mark_ran(db, &session, &workflow).await?;
            }
            store::change_workflows(db, |list| {
                for it in list.iter_mut().filter(|it| it.id == workflow) {
                    it.has_run_for(&session);
                }
            })
            .await?;
            Answer::MarkedProcessed { run }
        }
        E::SaveRun {
            workflow, record, ..
        } => {
            store::change_workflows(db, |list| {
                for it in list.iter_mut().filter(|it| it.id == workflow) {
                    it.last_run = Some(record.clone());
                }
            })
            .await?;
            Answer::RunSaved { run }
        }
        E::ReadSchedule { .. } => {
            let settings = Settings::load(db).await?;
            let mut list = workflows(&settings);
            list.retain(|it| it.enabled && it.trigger == Trigger::Schedule && it.is_ready());
            let update = |on, at| AutomaticUpdate {
                enabled: settings.is_on(on),
                updated_at: settings.text(at),
            };
            let answer = Answer::ScheduleRead {
                run,
                workflows: list.iter().map(|it| it.plan(None)).collect(),
                profile: update("agent_profile_auto_update", "agent_profile_updated_at"),
                knowledge: update("knowledge_base_enabled", "knowledge_base_updated_at"),
            };
            return Ok(Done::Scheduled(list, answer));
        }
        E::RunDigest {
            workflow, step, at, ..
        } => {
            let (workflow, action) = find(list, &workflow, &step)?;
            let Action::MeetingDigest {
                period,
                folder_path,
            } = action
            else {
                return Err(anyhow::anyhow!("the step writes no digest").into());
            };
            let conditions = &workflow.conditions;
            let detail =
                digest::write(helper, *period, folder_path, conditions, time(&at)?).await?;
            Answer::StepRan { run, detail }
        }
        E::UpdateProfile { at, .. } => {
            profile::update(helper, time(&at)?).await?;
            Answer::Updated { run }
        }
        E::UpdateKnowledge { at, .. } => {
            knowledge::update(helper, time(&at)?).await?;
            Answer::Updated { run }
        }
    };
    Ok(Done::Answer(answer))
}

/// Does it to the note, and says what it did.
async fn run_step(
    db: &Db,
    note: &str,
    workflow: &str,
    step: &str,
    action: &Action,
) -> Result<String, Trouble> {
    match action {
        Action::MarkdownExport { directory, options } => {
            let directory = directory.trim();
            if directory.is_empty() {
                return Err(Trouble::Told(tr("choose an export folder first")));
            }
            if options
                .as_ref()
                .is_some_and(|it| !store::exports_something(it))
            {
                let text = tr("choose at least one element to export");
                return Err(Trouble::Told(text));
            }
            let key = format!("{workflow}:{step}:{note}");
            Ok(export::export(db, note, directory.as_ref(), options.as_ref(), key).await?)
        }
        Action::MoveToFolder { folder_path } => {
            let path = store::folders::typed_path(folder_path)
                .ok_or_else(|| Trouble::Told(tr("choose a folder first")))?;
            let (_, _, folders) = store::filed(db, note).await?;
            if !folders.contains(&path) {
                let text = tr("folder {path} no longer exists");
                return Err(Trouble::Told(fill(text, "path", &path)));
            }
            store::move_note(db, note, &path).await?;
            Ok(fill(tr("moved to {path}"), "path", &path).into())
        }
        Action::RegenerateSummary
        | Action::SummaryTemplate { .. }
        | Action::MeetingDigest { .. } => Ok(String::new()),
    }
}
