//! The chapters of a meeting, named while it is recorded and set right after it
//! ends. What fails is only in the log.

mod rules;

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    time::Duration,
};

use gpui::{App, AppContext as _, Context, Entity, Global};
use tokio::{
    sync::watch,
    task::{AbortHandle, JoinHandle},
    time::{Instant, sleep, timeout},
};

use crate::{
    helper::{Brief, Helper},
    preferences::preferences,
    recorder::{Phase, recorder},
    store::{self, Line, ModelError, Said, Store, StoredChapters},
    summarizer::Failure,
    transcriber::transcriber,
};
use rules::{Chaptering, Named, PASS, PASS_EVERY, Plan, REFINE};

pub const SETTING: &str = "meeting_live_chapters";
const LOOK_EVERY: Duration = Duration::from_secs(15);
const IDLE_EVERY: Duration = Duration::from_secs(30);
const PASS_LIMIT: Duration = Duration::from_secs(30);
const REFINE_LIMIT: Duration = Duration::from_secs(60);
const BOUNDARY_LIMIT: Duration = Duration::from_secs(20);
const ANSWER_TOKENS: u32 = 256;
/// A model that keeps failing is left alone for the rest of the recording.
const MOST_FAILURES: u32 = 5;

/// The meeting whose chapters are named, and the model that does.
trait Meeting: Clone + Send + Sync + 'static {
    fn wait(&self, time: Duration) -> impl Future<Output = ()> + Send {
        sleep(time)
    }
    fn said(&self) -> impl Future<Output = anyhow::Result<Said>> + Send;
    fn stored(&self) -> impl Future<Output = anyhow::Result<StoredChapters>> + Send;
    fn save(&self, chapters: StoredChapters) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn terms(&self) -> impl Future<Output = Vec<String>> + Send;
    fn name(&self, question: String) -> impl Future<Output = Result<Named, Failure>> + Send;
    fn label(&self, question: String) -> impl Future<Output = Result<Vec<i64>, Failure>> + Send;
}

#[derive(Clone)]
struct Note {
    id: String,
    helper: Helper,
}

#[derive(serde::Deserialize)]
struct Labels {
    lines: Vec<i64>,
}

fn brief(system: &str, question: String, within: Duration) -> Brief {
    Brief {
        system: system.to_owned(),
        question,
        most_tokens: Some(ANSWER_TOKENS),
        within,
        again: 0,
    }
}

impl Meeting for Note {
    async fn said(&self) -> anyhow::Result<Said> {
        store::load_said(&self.helper.db, &self.id).await
    }

    async fn stored(&self) -> anyhow::Result<StoredChapters> {
        store::load_chapters(&self.helper.db, &self.id).await
    }

    async fn save(&self, chapters: StoredChapters) -> anyhow::Result<()> {
        store::save_chapters(&self.helper.db, &self.id, &chapters).await
    }

    async fn terms(&self) -> Vec<String> {
        store::dictionary_terms(&self.helper.db)
            .await
            .unwrap_or_default()
    }

    async fn name(&self, question: String) -> Result<Named, Failure> {
        self.helper.answer(&brief(PASS, question, PASS_LIMIT)).await
    }

    async fn label(&self, question: String) -> Result<Vec<i64>, Failure> {
        let brief = brief(REFINE, question, BOUNDARY_LIMIT);
        Ok(self.helper.answer::<Labels>(&brief).await?.lines)
    }
}

/// Names the chapters until `stop`, and then opens the one that still waited.
async fn follow<M: Meeting>(meeting: M, mut stop: watch::Receiver<bool>) {
    let mut state = match tokio::try_join!(meeting.stored(), meeting.said()) {
        // A meeting that goes on keeps its chapters and reads only what follows.
        Ok((stored, said)) => Chaptering::new(stored.chapters, end_of(&said.turns)),
        Err(error) => {
            tracing::warn!(%error, "could not read the chapters of a meeting");
            Chaptering::default()
        }
    };
    let mut plan = Plan::default();
    let mut wait = LOOK_EVERY;
    loop {
        // An answer that comes after the end is left out.
        let next = tokio::select! {
            biased;
            _ = stop.wait_for(|stop| *stop) => break,
            next = async {
                meeting.wait(wait).await;
                pass(&meeting, &state, plan).await
            } => next,
        };
        match next {
            Pass::Wait(longer) => wait = longer,
            Pass::Named { named, start, end } => {
                plan = Plan::default();
                wait = LOOK_EVERY;
                if state.merge(&named, start, end) {
                    keep(&meeting, &state).await;
                }
            }
            Pass::Failed(now) => {
                plan = plan.after(false, now);
                wait = LOOK_EVERY;
                if plan.failures >= MOST_FAILURES {
                    tracing::warn!("no more chapters for this recording");
                    let _ = stop.wait_for(|stop| *stop).await;
                    break;
                }
            }
        }
    }
    if state.close() {
        keep(&meeting, &state).await;
    }
}

enum Pass {
    Wait(Duration),
    Named { named: Named, start: i64, end: i64 },
    Failed(i64),
}

async fn pass<M: Meeting>(meeting: &M, state: &Chaptering, plan: Plan) -> Pass {
    let turns = match meeting.said().await {
        Ok(said) => said.turns,
        Err(error) => {
            tracing::debug!(%error, "could not read the transcript");
            return Pass::Wait(IDLE_EVERY);
        }
    };
    let now = end_of(&turns);
    let window = state
        .is_due(plan, now, rules::new_words(&turns, state.covered))
        .then(|| rules::window(&turns, state.covered))
        .flatten();
    let Some(window) = window else {
        // The meeting goes on with the clock, so nothing is due before.
        let left = u64::try_from(state.covered + PASS_EVERY - now).unwrap_or(0);
        return Pass::Wait(match left {
            0 => IDLE_EVERY,
            left => LOOK_EVERY.max(Duration::from_millis(left)),
        });
    };
    let current = state.chapters.last().map(|it| &*it.title);
    let question = rules::pass_question(&window, current, &meeting.terms().await);
    match meeting.name(question).await {
        Ok(named) => Pass::Named {
            named,
            start: window.start,
            end: window.end,
        },
        Err(Failure::Setup(ModelError::Off | ModelError::NotSetUp | ModelError::NotHere(_))) => {
            Pass::Wait(IDLE_EVERY)
        }
        Err(error) => {
            tracing::warn!(%error, "could not name a chapter");
            Pass::Failed(now)
        }
    }
}

async fn keep<M: Meeting>(meeting: &M, state: &Chaptering) {
    let chapters = StoredChapters {
        refined: false,
        chapters: state.chapters.clone(),
    };
    if let Err(error) = meeting.save(chapters).await {
        tracing::warn!(%error, "could not save the chapters");
    }
}

/// Moves each chapter to the line where its topic begins, once.
async fn refine<M: Meeting>(meeting: M) -> anyhow::Result<()> {
    let until = Instant::now() + REFINE_LIMIT;
    let stored = meeting.stored().await?;
    if stored.refined || stored.chapters.len() < 2 {
        return Ok(());
    }
    let said = meeting.said().await?;
    let terms = meeting.terms().await;
    let mut chapters = stored.chapters.clone();
    let mut answered = false;
    for section in rules::sections(&said.sentences, &stored.chapters) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let question = rules::refine_question(&section, &stored.chapters, &terms);
        let labels = match timeout(left, meeting.label(question)).await {
            Ok(Ok(labels)) => labels,
            Ok(Err(Failure::Setup(_))) => return Ok(()),
            failed => {
                tracing::warn!(error = ?failed.map(|it| it.err()), "could not find where a chapter starts");
                continue;
            }
        };
        answered = true;
        let at = section.chapter;
        let (live, after) = (stored.chapters[at].start, chapters[at - 1].start);
        if let Some(start) = rules::refined_start(&section, &labels, live, after) {
            chapters[at].start = start;
        }
    }
    // Something else changed them meanwhile.
    if !answered || meeting.stored().await?.chapters != stored.chapters {
        return Ok(());
    }
    meeting
        .save(StoredChapters {
            refined: true,
            chapters,
        })
        .await
}

fn end_of(lines: &[Line]) -> i64 {
    lines.iter().map(|line| line.end).max().unwrap_or(0)
}

struct Run {
    note: String,
    stop: watch::Sender<bool>,
    done: JoinHandle<()>,
}

/// Follows what is recorded.
pub struct Chapters {
    recording: Option<String>,
    run: Option<Run>,
    /// The ones that ended and may still save.
    stopping: HashMap<String, JoinHandle<()>>,
    /// The notes whose transcript is not whole yet.
    waiting: HashSet<String>,
    refining: HashMap<String, AbortHandle>,
}

struct Installed(#[expect(dead_code, reason = "kept alive")] Entity<Chapters>);

impl Global for Installed {}

pub fn install(cx: &mut App) {
    let chapters = cx.new(|cx| {
        cx.observe(&recorder(cx), |this: &mut Chapters, _, cx| this.look(cx))
            .detach();
        cx.observe(&transcriber(cx), |this: &mut Chapters, _, cx| this.look(cx))
            .detach();
        Chapters {
            recording: None,
            run: None,
            stopping: HashMap::new(),
            waiting: HashSet::new(),
            refining: HashMap::new(),
        }
    });
    cx.set_global(Installed(chapters));
}

impl Chapters {
    fn look(&mut self, cx: &mut Context<Self>) {
        let recorder = recorder(cx).read(cx);
        let recording = recorder
            .note()
            .filter(|_| recorder.phase() == Phase::Recording);
        if recording != self.recording.as_deref() {
            self.recording = recording.map(str::to_owned);
            self.changed(cx);
        }
        if self.waiting.is_empty() {
            return;
        }
        let whole: Vec<String> = self
            .waiting
            .iter()
            .filter(|note| !is_changing(note, cx))
            .cloned()
            .collect();
        for note in whole {
            self.waiting.remove(&note);
            self.refine(note, cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.run.take() {
            let _ = run.stop.send(true);
            self.waiting.insert(run.note.clone());
            self.stopping.insert(run.note, run.done);
        }
        let Some(note) = self.recording.clone() else {
            return;
        };
        self.waiting.remove(&note);
        if let Some(refining) = self.refining.remove(&note) {
            refining.abort();
        }
        if !preferences(cx).read(cx).settings().is_on(SETTING) {
            return;
        }
        let meeting = Note {
            id: note.clone(),
            helper: Helper::of(cx),
        };
        let before = self.stopping.remove(&note);
        let (stop, stopped) = watch::channel(false);
        let done = cx.global::<Store>().spawn(|_| async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            follow(meeting, stopped).await;
        });
        self.run = Some(Run { note, stop, done });
    }

    fn refine(&mut self, note: String, cx: &mut Context<Self>) {
        let meeting = Note {
            id: note.clone(),
            helper: Helper::of(cx),
        };
        let before = self.stopping.remove(&note);
        let work = cx.global::<Store>().spawn(|_| async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            if let Err(error) = refine(meeting).await {
                tracing::warn!(%error, "could not set the chapters right");
            }
        });
        self.refining.insert(note, work.abort_handle());
    }
}

/// Whether the transcript of the note is still being written.
fn is_changing(note: &str, cx: &App) -> bool {
    recorder(cx).read(cx).holds(note) || transcriber(cx).read(cx).progress(note).is_some()
}

#[cfg(test)]
mod tests;
