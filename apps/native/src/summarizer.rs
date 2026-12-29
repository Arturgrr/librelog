use std::{
    collections::HashMap,
    pin::pin,
    sync::Arc,
    time::{Duration, Instant},
};

use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_llm_client::{Error, Event, Image, Request};
use anlg_local_llm::{LlmError, LlmErrorKind};
use anlg_meeting_runtime::SummaryMode;
use anlg_note_summaries::{PendingSummary, forget_pending_summary};
use anlg_summary::{
    MIN_PART_TOKENS, check_opening, estimate_tokens, generated_title, group_by_budget,
    normalize_bullets, output_reserve_tokens, split_transcripts,
};
use futures::{StreamExt as _, channel::mpsc};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use tokio::runtime::Runtime;

use crate::{
    helper,
    i18n::{fill, tr},
    models::{self, Here, text_trouble},
    recorder::{RecorderEvent, recorder},
    store::{self, Ask, Draft, Keys, ModelError, Refusal, Store, TextModel, Writers},
    transcriber::{TranscriberEvent, transcriber},
};

const START_LIMIT: Duration = Duration::from_secs(60);
/// For a model that has to be read from the disk before.
const SLOW_START_LIMIT: Duration = Duration::from_secs(5 * 60);
const IDLE_LIMIT: Duration = Duration::from_secs(30);
const LONGEST_ANSWER: usize = 256 * 1024;
/// How much of a summary is read before it is shown, to ask again when it does
/// not start as it should.
const OPENING: usize = 30;
const TITLE_TOKENS: u32 = 128;
const TASKS_TOKENS: u32 = 4_096;
const LONGEST_REASON: usize = 240;
/// How often the text on screen follows the model.
const PACE: Duration = Duration::from_millis(120);
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
const MOST_FAILURES: u32 = 8;

pub enum SummarizerEvent {
    /// The first model failed and another one goes on.
    Fallback(SharedString),
    /// A meeting ended without a summary, which the person can still ask for.
    LeftOut { note: String, why: LeftOut },
    /// The summary is in the note, in this page of it.
    Written { note: String, page: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftOut {
    NoWords,
    TooShort,
    /// The person turned automatic summaries off.
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Reading,
    Thinking,
    Part { part: usize, total: usize },
    Combining(usize),
}

/// A summary that is being written.
pub struct Writing {
    /// The page that is written again, once it is known.
    pub page: Option<String>,
    pub step: Step,
    pub text: SharedString,
    /// The model may take minutes to begin.
    pub slow: bool,
    /// It is in the note, and only its tasks are left.
    saved: bool,
    work: tokio::task::AbortHandle,
    _shown: Task<()>,
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.work.abort();
    }
}

/// A summary that could not be written.
#[derive(Clone)]
pub struct Failed {
    pub page: Option<String>,
    pub reason: SharedString,
    /// There is no model to write with.
    pub not_set_up: bool,
    ask: Ask,
}

/// Writes the summaries of notes, one at a time in each.
pub struct Summarizer {
    runtime: Runtime,
    keys: Keys,
    jobs: HashMap<String, Writing>,
    failures: HashMap<String, Failed>,
    /// How often each promised summary failed and when it is tried again.
    waits: HashMap<PendingSummary, (u32, Instant)>,
    /// The folders suggested for each note, until they are taken or dismissed.
    folders: HashMap<String, Vec<String>>,
    resume: Task<()>,
}

impl EventEmitter<SummarizerEvent> for Summarizer {}

struct Summarizing(Entity<Summarizer>);

impl Global for Summarizing {}

/// The summarizer of the app.
pub fn summarizer(cx: &App) -> Entity<Summarizer> {
    cx.global::<Summarizing>().0.clone()
}

/// Summarizes each meeting once its transcript is complete, with the `keys` of
/// the providers.
pub fn install(keys: Keys, cx: &mut App) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-summarizer")
        .enable_all()
        .build()?;
    let summarizer = cx.new(|cx| {
        cx.subscribe(&recorder(cx), |this: &mut Summarizer, _, event, cx| {
            if let RecorderEvent::Transcribed { note, capture } = event {
                this.meeting_ended(note.clone(), capture.summary(false), cx);
            }
        })
        .detach();
        cx.subscribe(&transcriber(cx), |this: &mut Summarizer, _, event, cx| {
            if let TranscriberEvent::Done { note, summary } = event {
                this.meeting_ended(note.clone(), *summary, cx);
            }
        })
        .detach();
        Summarizer {
            runtime,
            keys,
            jobs: HashMap::new(),
            failures: HashMap::new(),
            waits: HashMap::new(),
            folders: HashMap::new(),
            resume: Task::ready(()),
        }
    });
    summarizer.update(cx, |summarizer, cx| {
        summarizer.resume_after(Duration::ZERO, cx);
    });
    cx.set_global(Summarizing(summarizer));
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum Failure {
    #[error(transparent)]
    Setup(ModelError),
    #[error(transparent)]
    Refused(Refusal),
    /// The model of this computer doesn't start.
    #[error(transparent)]
    Here(#[from] LlmError),
    #[error(transparent)]
    Provider(#[from] Error),
    #[error("the model answered nothing for too long")]
    Silent,
    #[error("the model stopped in the middle")]
    Stalled,
    #[error("the answer never ends")]
    Endless,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Why a summary is missing, with the promise of it that still stands.
type Unwritten = (Option<PendingSummary>, Failure);

impl Failure {
    /// Whether it can work later without the person changing anything.
    pub fn may_pass(&self) -> bool {
        match self {
            Self::Provider(error) => error.is_retryable(),
            Self::Here(error) => matches!(
                error.kind,
                LlmErrorKind::CaptureActive | LlmErrorKind::StartFailed
            ),
            Self::Silent | Self::Stalled | Self::Other(_) => true,
            Self::Setup(_) | Self::Refused(_) | Self::Endless => false,
        }
    }

    pub fn text(&self) -> SharedString {
        let reason = |reason: &str| {
            let reason: String = reason.trim().chars().take(LONGEST_REASON).collect();
            SharedString::from(reason)
        };
        match self {
            Self::Here(error) => text_trouble(error),
            Self::Setup(ModelError::NotHere(model)) => fill(
                tr("{model} doesn't run in this app yet. Choose another AI model."),
                "model",
                model,
            ),
            Self::Setup(ModelError::Off | ModelError::NotSetUp) => {
                tr("Choose an AI provider to generate a summary from this transcript.")
            }
            Self::Refused(Refusal::TooShort) => {
                tr("This meeting is too short for the automatic summary.")
            }
            Self::Refused(Refusal::NoTranscript) => {
                tr("No words were recorded, so there is nothing to summarize.")
            }
            Self::Provider(Error::Key) => {
                tr("The AI provider didn't accept the key. Check it in the settings.")
            }
            Self::Provider(Error::Limit) => {
                tr("The limit or the credit of your AI provider account was reached.")
            }
            Self::Provider(Error::Busy) => {
                tr("The AI model is overloaded right now. Wait a moment, then retry.")
            }
            Self::Provider(Error::TooLong) => {
                tr("The meeting is too long for this AI model. Choose one that reads more.")
            }
            Self::Provider(Error::Unreachable(why)) => {
                format!("{} {}", tr("Could not reach the AI model."), reason(why)).into()
            }
            Self::Provider(Error::Refused { message, .. }) if !message.trim().is_empty() => {
                reason(message)
            }
            Self::Provider(Error::SignIn(why) | Error::Program(why)) => why.clone().into(),
            Self::Provider(Error::Empty) | Self::Silent => {
                tr("AI generation did not return any text.")
            }
            Self::Stalled => tr("The AI model stopped responding before it finished."),
            Self::Endless => tr("AI generation exceeded the safe output limit."),
            Self::Refused(_) | Self::Setup(_) | Self::Provider(_) | Self::Other(_) => {
                tr("Something went wrong while generating the summary.")
            }
        }
    }
}

enum News {
    /// Where the summary goes, and whether its model is slow to begin.
    Begun {
        page: String,
        slow: bool,
    },
    Step(Step),
    Thinking,
    Text(String),
    /// What was shown is no good.
    Again,
    Fallback {
        failed: String,
        next: String,
    },
    Saved {
        page: String,
    },
    /// Where the note would fit.
    Folders(Vec<String>),
}

type Sender = mpsc::UnboundedSender<News>;

fn say(news: &Sender, what: News) {
    let _ = news.unbounded_send(what);
}

impl Summarizer {
    /// Where the keys of the providers are.
    pub fn keys(&self) -> Keys {
        self.keys.clone()
    }

    pub fn suggested_folders(&self, note: &str) -> &[String] {
        self.folders.get(note).map_or(&[], Vec::as_slice)
    }

    pub fn suggest_folders(&mut self, note: &str, folders: Vec<String>, cx: &mut Context<Self>) {
        self.folders.insert(note.to_owned(), folders);
        cx.notify();
    }

    pub fn is_writing(&self) -> bool {
        self.jobs.values().any(|job| !job.saved)
    }

    /// The summary that a note is getting.
    pub fn writing(&self, note: &str) -> Option<&Writing> {
        self.jobs.get(note).filter(|job| !job.saved)
    }

    pub fn failed(&self, note: &str) -> Option<&Failed> {
        self.failures.get(note)
    }

    /// Writes a summary, unless the note is getting one.
    pub fn start(&mut self, note: String, ask: Ask, cx: &mut Context<Self>) {
        if self.writing(&note).is_some() {
            return;
        }
        self.failures.remove(&note);
        let (news, mut heard) = mpsc::unbounded();
        let (db, keys) = (cx.global::<Store>().db(), self.keys.clone());
        let here = models::here(cx);
        let files = cx.global::<Store>().files();
        let work = {
            let (note, ask) = (note.clone(), ask.clone());
            self.runtime.spawn(async move {
                summarize(&db, &files, &keys, &here, &note, &ask, &news).await
            })
        };
        let (of, page) = (note.clone(), ask.page.clone());
        let stop = work.abort_handle();
        let shown = cx.spawn(async move |this, cx| {
            let mut text = String::new();
            while let Some(mut news) = heard.next().await {
                let listening = this.update(cx, |this: &mut Self, cx| {
                    loop {
                        this.heard(&of, news, &mut text, cx);
                        match heard.try_recv() {
                            Ok(next) => news = next,
                            Err(_) => break,
                        }
                    }
                    cx.notify();
                });
                if listening.is_err() {
                    return;
                }
                cx.background_executor().timer(PACE).await;
            }
            let outcome = work.await;
            let _ = this.update(cx, |this, cx| {
                let outcome = match outcome {
                    Ok(outcome) => outcome,
                    Err(error) => Err(Box::new((None, Failure::Other(error.into())))),
                };
                this.ended(&of, ask, outcome, cx);
            });
        });
        let writing = Writing {
            page,
            step: Step::Reading,
            text: SharedString::default(),
            slow: false,
            saved: false,
            work: stop,
            _shown: shown,
        };
        self.jobs.insert(note, writing);
        cx.notify();
    }

    /// Writes it again as it was asked for.
    pub fn retry(&mut self, note: &str, cx: &mut Context<Self>) {
        if let Some(failed) = self.failures.remove(note) {
            let ask = Ask {
                page: failed.page.or(failed.ask.page),
                after_meeting: None,
                promised: None,
                ..failed.ask
            };
            self.start(note.to_owned(), ask, cx);
        }
    }

    /// Leaves the note as it is after a summary failed.
    pub fn dismiss(&mut self, note: &str, cx: &mut Context<Self>) {
        self.failures.remove(note);
        cx.notify();
    }

    pub fn stop(&mut self, note: &str, cx: &mut Context<Self>) {
        if self.writing(note).is_none() {
            return;
        }
        self.jobs.remove(note);
        // What the person stopped is not owed any more.
        let of = note.to_owned();
        drop(cx.global::<Store>().spawn(move |db| async move {
            let owed = store::list_promised(&db).await.unwrap_or_default();
            for promise in owed.iter().filter(|promise| promise.session_id == of) {
                forget(&db, promise).await;
            }
        }));
        cx.notify();
    }

    fn meeting_ended(&mut self, note: String, mode: Option<SummaryMode>, cx: &mut Context<Self>) {
        let Some(mode) = mode else { return };
        let of = note.clone();
        let on = cx.global::<Store>().spawn(|db| async move {
            let has_one = store::has_summary(&db, &of).await?;
            anyhow::Ok((store::auto_summary(&db).await?, has_one))
        });
        cx.spawn(async move |this, cx| {
            let outcome = on.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(Ok((true, _))) => {
                    // The one that is being written misses the new text.
                    if mode != SummaryMode::IfEmpty {
                        this.jobs.remove(&note);
                    }
                    let ask = Ask {
                        after_meeting: Some(mode),
                        ..Ask::default()
                    };
                    this.start(note, ask, cx);
                }
                Ok(Ok((false, has_one))) => {
                    if !has_one {
                        let why = LeftOut::Off;
                        cx.emit(SummarizerEvent::LeftOut { note, why });
                    }
                }
                failed => tracing::error!(?failed, "could not read whether to summarize"),
            });
        })
        .detach();
    }

    fn heard(&mut self, note: &str, news: News, text: &mut String, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.get_mut(note) else {
            return;
        };
        match news {
            News::Begun { page, slow } => {
                job.page = Some(page);
                job.slow = slow;
            }
            News::Step(step) => job.step = step,
            // Which part it thinks about says more.
            News::Thinking if job.step == Step::Reading => job.step = Step::Thinking,
            News::Thinking => {}
            News::Text(more) => {
                text.push_str(&more);
                job.text = store::answer_text(&normalize_bullets(text)).into();
            }
            News::Again => {
                text.clear();
                job.text = SharedString::default();
                job.step = Step::Reading;
            }
            News::Fallback { failed, next } => {
                let said = tr(
                    "{failedLabel} could not write the summary. Trying {fallbackLabel} instead.",
                );
                let said = fill(said, "failedLabel", &failed);
                cx.emit(SummarizerEvent::Fallback(fill(
                    said,
                    "fallbackLabel",
                    &next,
                )));
            }
            News::Folders(folders) => {
                self.folders.insert(note.to_owned(), folders);
            }
            News::Saved { page } => {
                job.saved = true;
                let note = note.to_owned();
                cx.emit(SummarizerEvent::Written { note, page });
            }
        }
    }

    fn ended(
        &mut self,
        note: &str,
        ask: Ask,
        outcome: Result<(), Box<Unwritten>>,
        cx: &mut Context<Self>,
    ) {
        let page = self.jobs.remove(note).and_then(|job| job.page.clone());
        cx.notify();
        let Err(unwritten) = outcome else {
            return;
        };
        let (promise, failure) = *unwritten;
        let promise = promise.or(ask.promised.clone());
        let automatic = ask.after_meeting.is_some() || ask.promised.is_some();
        match &failure {
            Failure::Refused(Refusal::AlreadyThere) => return,
            Failure::Refused(refusal @ (Refusal::NoTranscript | Refusal::TooShort))
                if automatic =>
            {
                if ask.after_meeting.is_some() {
                    let why = match refusal {
                        Refusal::NoTranscript => LeftOut::NoWords,
                        _ => LeftOut::TooShort,
                    };
                    let note = note.to_owned();
                    cx.emit(SummarizerEvent::LeftOut { note, why });
                }
                self.give_up(promise, cx);
                return;
            }
            // It waits quietly for the person to choose a model.
            Failure::Setup(ModelError::Off | ModelError::NotSetUp) if automatic => {
                self.resume_after(FIRST_WAIT, cx);
                return;
            }
            _ => {}
        }
        tracing::warn!(%failure, "a summary was not written");
        self.failures.insert(
            note.to_owned(),
            Failed {
                page,
                reason: failure.text(),
                not_set_up: matches!(
                    failure,
                    Failure::Setup(ModelError::Off | ModelError::NotSetUp)
                ),
                ask,
            },
        );
        let Some(promise) = promise else { return };
        let (failures, _) = self
            .waits
            .get(&promise)
            .copied()
            .unwrap_or((0, Instant::now()));
        if !failure.may_pass() || failures + 1 >= MOST_FAILURES {
            self.waits.remove(&promise);
            self.give_up(Some(promise), cx);
            return;
        }
        let wait = (FIRST_WAIT * 2u32.pow(failures)).min(LONGEST_WAIT);
        self.waits
            .insert(promise, (failures + 1, Instant::now() + wait));
        self.resume_after(FIRST_WAIT, cx);
    }

    fn give_up(&self, promise: Option<PendingSummary>, cx: &Context<Self>) {
        if let Some(promise) = promise {
            drop(
                cx.global::<Store>()
                    .spawn(move |db| async move { forget(&db, &promise).await }),
            );
        }
    }

    /// Writes the summaries that are still owed, from before the app closed or
    /// from when the provider did not answer.
    fn resume_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.resume = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let Ok(owed) = this.update(cx, |_, cx| {
                cx.global::<Store>().spawn(|db| async move {
                    let ready = store::has_text_model(&db).await?;
                    anyhow::Ok((store::list_promised(&db).await?, ready))
                })
            }) else {
                return;
            };
            let (owed, ready) = match owed.await {
                Ok(Ok(loaded)) => loaded,
                failed => {
                    tracing::error!(?failed, "could not read which summaries are owed");
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.waits.retain(|promise, _| owed.contains(promise));
                if !owed.is_empty() {
                    this.resume_after(FIRST_WAIT, cx);
                }
                for promise in owed.into_iter().filter(|_| ready) {
                    let note = promise.session_id.clone();
                    let waits = this.waits.get(&promise);
                    if waits.is_some_and(|(_, until)| *until > Instant::now())
                        || recorder(cx).read(cx).holds(&note)
                        || this.jobs.contains_key(&note)
                    {
                        continue;
                    }
                    let ask = Ask {
                        promised: Some(promise),
                        ..Ask::default()
                    };
                    this.start(note, ask, cx);
                }
            });
        });
    }
}

async fn forget(db: &Db, promise: &PendingSummary) {
    if let Err(error) = forget_pending_summary(db.pool(), promise).await {
        tracing::error!(%error, "could not forget a summary");
    }
}

async fn summarize(
    db: &Db,
    files: &Arc<FsSyncCore>,
    keys: &Keys,
    here: &Here,
    note: &str,
    ask: &Ask,
    news: &Sender,
) -> Result<(), Box<Unwritten>> {
    let draft = store::prepare_summary(db, note, ask)
        .await
        .map_err(|refusal| Box::new((None, Failure::Refused(refusal))))?;
    match write(db, files, keys, here, ask.model.clone(), &draft, news).await {
        Ok(()) => Ok(()),
        Err(failure) => Err(Box::new((draft.promise, failure))),
    }
}

async fn write(
    db: &Db,
    files: &Arc<FsSyncCore>,
    keys: &Keys,
    here: &Here,
    model: Option<(String, String)>,
    draft: &Draft,
    news: &Sender,
) -> Result<(), Failure> {
    let writers = store::load_writers(db, keys, model)
        .await
        .map_err(Failure::Setup)?;
    let page = &draft.document.id;
    let begun = |model: &TextModel| News::Begun {
        page: page.clone(),
        slow: model.slow_to_start,
    };
    say(news, begun(&writers.model));
    let mut writer = Writer {
        writers: &writers,
        model: writers.model.clone(),
        draft,
        news,
        files,
        pictures: Vec::new(),
    };
    let mut fell_back = false;
    let mut written = writer.write_with(here, &writers.model).await;
    if let (Err(failure), Some(fallback)) = (&written, &writers.fallback) {
        tracing::warn!(%failure, model = writers.model.model.model, "a model failed");
        say(news, News::Again);
        say(
            news,
            News::Fallback {
                failed: writers.model.model.model.clone(),
                next: fallback.model.model.clone(),
            },
        );
        say(news, begun(fallback));
        fell_back = true;
        written = writer.write_with(here, fallback).await;
    }
    let summary = draft
        .read(normalize_bullets(&written?))
        .ok_or(Failure::Provider(Error::Empty))?;

    let title = if store::is_untitled(db, &draft.note).await? {
        let (system, question) = draft.title(&summary)?;
        let answer = writer.answer(system, question, TITLE_TOKENS).await;
        // A summary without a title is better than none.
        answer
            .inspect_err(|failure| tracing::warn!(%failure, "a note got no title"))
            .ok()
            .and_then(|answer| generated_title(&answer))
    } else {
        None
    };
    let fallback = fell_back.then_some(writer.model.model.model.as_str());
    let text = store::save_summary(db, draft, summary, title, fallback).await?;
    say(news, News::Saved { page: page.clone() });

    if let Err(failure) = writer.list_tasks(db, &text).await {
        tracing::warn!(%failure, "the tasks of a summary were not listed");
    }
    let (http, model) = (&writers.http, &writer.model);
    match helper::folders::suggest(db, http, model, &draft.note, &text).await {
        Ok(folders) if !folders.is_empty() => say(news, News::Folders(folders)),
        Ok(_) => {}
        Err(failure) => tracing::warn!(%failure, "no folders were suggested"),
    }
    Ok(())
}

/// One model at work on one summary.
struct Writer<'a> {
    writers: &'a Writers,
    model: TextModel,
    draft: &'a Draft,
    news: &'a Sender,
    files: &'a Arc<FsSyncCore>,
    /// What the note shows, when the model sees.
    pictures: Vec<Image>,
}

impl Writer<'_> {
    async fn write_with(&mut self, here: &Here, model: &TextModel) -> Result<String, Failure> {
        self.model = here.reach(model).await?;
        self.pictures = self.look().await;
        self.write().await
    }

    async fn look(&self) -> Vec<Image> {
        let (files, draft) = (self.files.clone(), self.draft);
        if !self.model.sees() || draft.pictures.is_empty() {
            return Vec::new();
        }
        let (note, pictures) = (draft.note.clone(), draft.pictures.clone());
        tokio::task::spawn_blocking(move || store::read_pictures(&files, &note, &pictures))
            .await
            .unwrap_or_default()
    }

    async fn write(&self) -> Result<String, Failure> {
        let sees = !self.pictures.is_empty();
        let (draft, model) = (self.draft, &self.model);
        let most = model.max_tokens.map(|tokens| tokens as usize);
        let reserve = output_reserve_tokens(model.context, most);
        let room = model
            .context
            .saturating_sub(reserve + estimate_tokens(&draft.system));
        let whole = draft.whole(sees)?;
        if estimate_tokens(&whole) <= room {
            say(self.news, News::Step(Step::Reading));
            return self.show(whole).await;
        }

        // A small model fails or forgets the start of a long meeting, so it
        // reads one part at a time.
        let part_limit = model.max_tokens.or(u32::try_from(reserve).ok());
        let overhead = estimate_tokens(&draft.part(Vec::new(), 1, 1)?);
        let parts = split_transcripts(draft.transcripts(), room.saturating_sub(overhead));
        let total = parts.len();
        let mut texts = Vec::new();
        for (index, transcripts) in parts.into_iter().enumerate() {
            let part = index + 1;
            say(self.news, News::Step(Step::Part { part, total }));
            let question = draft.part(transcripts, part, total)?;
            texts.push(self.collect(&draft.system, question, part_limit).await?);
        }
        let overhead = estimate_tokens(&draft.combine(Vec::new(), sees)?);
        let budget = room.saturating_sub(overhead).max(MIN_PART_TOKENS);
        while texts.len() > 1 && estimate_tokens(&texts.join("\n\n")) > budget {
            let before = texts.len();
            let groups = group_by_budget(texts.clone(), budget);
            let total = groups.len();
            if total >= before {
                break;
            }
            say(self.news, News::Step(Step::Combining(before)));
            let mut fewer = Vec::new();
            for (index, mut group) in groups.into_iter().enumerate() {
                fewer.push(if group.len() == 1 {
                    group.remove(0)
                } else {
                    let question = draft.condense(group, index + 1, total)?;
                    self.collect(&draft.system, question, part_limit).await?
                });
            }
            texts = fewer;
        }
        say(self.news, News::Step(Step::Combining(total)));
        self.show(draft.combine(texts, sees)?).await
    }

    /// Asks for the summary and shows it as it comes. Asks again once when it
    /// does not start as it should.
    async fn show(&self, question: String) -> Result<String, Failure> {
        let first_section = self.draft.first_section.as_deref();
        let mut feedback = None;
        for last in [false, true] {
            let question = match &feedback {
                Some(feedback) => {
                    format!("{question}\n\nIMPORTANT: Previous attempt failed. {feedback}")
                }
                None => question.clone(),
            };
            let mut shown = false;
            let mut wrong = None;
            let text = self
                .stream(
                    &self.draft.system,
                    question,
                    &self.pictures,
                    self.model.answer_limit(),
                    |text, more| {
                        if shown {
                            say(self.news, News::Text(more.to_owned()));
                        } else if text.trim().chars().count() >= OPENING {
                            wrong = check_opening(text, first_section, self.draft.free_format)
                                .err()
                                .filter(|_| !last);
                            if wrong.is_some() {
                                return false;
                            }
                            shown = true;
                            say(self.news, News::Text(text.to_owned()));
                        }
                        true
                    },
                )
                .await?;
            if wrong.is_none() {
                return Ok(text);
            }
            feedback = wrong;
        }
        unreachable!("the last attempt is always taken")
    }

    async fn collect(
        &self,
        system: &str,
        question: String,
        limit: Option<u32>,
    ) -> Result<String, Failure> {
        let text = self
            .stream(system, question, &[], limit, |_, _| true)
            .await?;
        Ok(text.trim().to_owned())
    }

    /// A short answer that is not made with what was set for summaries.
    async fn answer(
        &self,
        system: String,
        question: String,
        limit: u32,
    ) -> Result<String, Failure> {
        self.collect(&system, question, Some(limit)).await
    }

    /// Reads an answer to its end, or until `go_on` says no to the text so far
    /// and what was just added to it.
    async fn stream(
        &self,
        system: &str,
        question: String,
        images: &[Image],
        limit: Option<u32>,
        mut go_on: impl FnMut(&str, &str) -> bool,
    ) -> Result<String, Failure> {
        let request = Request {
            system: system.to_owned(),
            prompt: question,
            images: images.to_vec(),
            max_tokens: limit,
            temperature: self.model.temperature,
            top_p: self.model.top_p,
            audio: None,
        };
        let mut events = pin!(anlg_llm_client::ask(
            &self.writers.http,
            &self.model.model,
            request
        ));
        let mut text = String::new();
        loop {
            let begun = !text.trim().is_empty();
            let patience = match (begun, self.model.slow_to_start) {
                (true, _) => IDLE_LIMIT,
                (false, true) => SLOW_START_LIMIT,
                (false, false) => START_LIMIT,
            };
            let event = tokio::time::timeout(patience, events.next())
                .await
                .map_err(|_| {
                    if begun {
                        Failure::Stalled
                    } else {
                        Failure::Silent
                    }
                })?;
            match event {
                None if begun => return Ok(text),
                None => return Err(Failure::Provider(Error::Empty)),
                Some(Err(error)) => return Err(error.into()),
                Some(Ok(Event::Thinking)) => {
                    if text.is_empty() {
                        say(self.news, News::Thinking);
                    }
                }
                Some(Ok(Event::Text(more))) => {
                    text.push_str(&more);
                    if text.len() > LONGEST_ANSWER {
                        return Err(Failure::Endless);
                    }
                    if !go_on(&text, &more) {
                        return Ok(text);
                    }
                }
            }
        }
    }

    async fn list_tasks(&self, db: &Db, summary: &str) -> Result<(), Failure> {
        let tasks = store::Tasks::load(db, &self.draft.note, summary).await?;
        let answer = self
            .answer(
                tasks.system.to_owned(),
                tasks.question.clone(),
                TASKS_TOKENS,
            )
            .await?;
        tasks.save(db, self.draft, &answer).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use anlg_llm_client::{Model, Protocol};
    use serde_json::json;

    use super::*;
    use crate::audio::testing::{Answer, serve_model};

    const NOTE: &str = "note";
    const MODEL: &str = "tiny";
    const SPARE: &str = "spare";
    const SUMMARY: &str = "# Launch\n\n- It moves to January.\n- Ana sends the text.";

    /// A note with a meeting of so many `words`.
    fn with_meeting(words: usize) -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let said: Vec<_> = (0..words)
            .map(|at| {
                json!({
                    "id": format!("w{at}"),
                    "text": format!(" word{at}{}", if at % 12 == 11 { "." } else { "" }),
                    "start_ms": at * 300,
                    "end_ms": at * 300 + 200,
                    "channel": 0,
                })
            })
            .collect();
        store.block_on(|db| async move {
            sqlx::query("INSERT INTO sessions (id, title, workspace_id) VALUES (?, 'Launch', '')")
                .bind(NOTE)
                .execute(db.pool())
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO transcripts (id, session_id, started_at_ms, words_json)
                 VALUES ('t', ?, 1000, ?)",
            )
            .bind(NOTE)
            .bind(json!(said).to_string())
            .execute(db.pool())
            .await
            .unwrap();
        });
        (folder, store)
    }

    fn model(name: &str, address: &str, context: usize) -> TextModel {
        TextModel {
            model: Model {
                protocol: Protocol::OpenAiChat,
                provider: "custom".into(),
                model: name.into(),
                address: address.into(),
                key: String::new(),
                effort: None,
                hidden: Vec::new(),
                through: None,
            },
            temperature: None,
            top_p: None,
            max_tokens: None,
            context,
            slow_to_start: false,
            local: None,
        }
    }

    struct Outcome {
        text: Result<String, Failure>,
        news: Vec<News>,
        asked: Vec<String>,
    }

    fn write_with(
        words: usize,
        context: usize,
        answer: impl Fn(usize, &str) -> Answer + Send + Sync + 'static,
    ) -> Outcome {
        let (_folder, store) = with_meeting(words);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let questions = asked.clone();
        let address = serve_model(move |question| {
            let mut questions = questions.lock().unwrap();
            questions.push(question.to_owned());
            answer(questions.len() - 1, question)
        })
        .unwrap();
        let (news, heard) = mpsc::unbounded();
        let files = store.files();
        let text = store.block_on(|db| async move {
            let draft = store::prepare_summary(&db, NOTE, &Ask::default())
                .await
                .unwrap();
            let writers = Writers {
                model: model(MODEL, &address, context),
                fallback: None,
                http: reqwest::Client::new(),
            };
            let writer = Writer {
                writers: &writers,
                model: writers.model.clone(),
                draft: &draft,
                news: &news,
                files: &files,
                pictures: Vec::new(),
            };
            writer.write().await
        });
        let asked = asked.lock().unwrap().clone();
        Outcome {
            text,
            news: futures::executor::block_on(heard.collect()),
            asked,
        }
    }

    #[test]
    fn a_long_meeting_is_read_in_parts_that_hold_all_of_it() {
        let outcome = write_with(6_000, 8_192, |_, question| {
            Answer::Write(
                if question.contains("word0 ") || !question.contains("word") {
                    "- A part of the meeting.".into()
                } else {
                    SUMMARY.into()
                },
            )
        });
        outcome.text.unwrap();
        let steps: Vec<_> = outcome
            .news
            .iter()
            .filter_map(|news| match news {
                News::Step(step) => Some(*step),
                _ => None,
            })
            .collect();
        let total = steps.len() - 1;
        assert!(total > 1);
        let parts = (1..=total).map(|part| Step::Part { part, total });
        assert_eq!(steps[..total], parts.collect::<Vec<_>>());
        assert_eq!(steps[total], Step::Combining(total));
        assert_eq!(outcome.asked.len(), total + 1);
        let read = outcome.asked[..total].concat();
        for at in [0, 1_500, 3_000, 5_998] {
            assert!(read.contains(&format!("word{at} ")), "word{at}");
        }
        for question in &outcome.asked {
            assert!(estimate_tokens(question) < 8_192);
        }
    }

    #[test]
    fn a_summary_that_starts_badly_is_asked_for_once_more() {
        let bad = "Sure! Here is the summary of the meeting that you asked for.";
        let outcome = write_with(200, 128_000, move |at, _| {
            Answer::Write(if at == 0 { bad.into() } else { SUMMARY.into() })
        });
        assert_eq!(outcome.text.unwrap(), SUMMARY);
        assert_eq!(outcome.asked.len(), 2);
        assert!(outcome.asked[1].contains("IMPORTANT: Previous attempt failed."));
        let shown: String = outcome
            .news
            .iter()
            .filter_map(|news| match news {
                News::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(shown, SUMMARY);

        let stubborn = write_with(200, 128_000, move |_, _| Answer::Write(bad.into()));
        assert_eq!(stubborn.text.unwrap(), bad);
        assert_eq!(stubborn.asked.len(), 2);
    }

    #[test]
    fn another_model_takes_over_and_the_summary_says_so() {
        let (_folder, store) = with_meeting(200);
        let working = serve_model(|_| Answer::Write(SUMMARY.into())).unwrap();
        let broken = serve_model(|_| Answer::Refuse(401)).unwrap();
        let (news, heard) = mpsc::unbounded();
        let files = store.files();
        let fallback = store.block_on(|db| async move {
            for (key, value) in [
                ("current_llm_provider", json!("custom")),
                ("current_llm_model", json!(MODEL)),
                (
                    "ai_provider:llm:custom",
                    json!({ "base_url": broken, "api_key": "k" }),
                ),
                ("summary_fallback_provider", json!("litellm")),
                ("summary_fallback_model", json!(SPARE)),
                ("ai_provider:llm:litellm", json!({ "base_url": working })),
            ] {
                store::set_setting(&db, key, value).await.unwrap();
            }
            let keys: Keys = Arc::new(|_| Ok(None));
            let written = summarize(
                &db,
                &files,
                &keys,
                &Here::nothing(),
                NOTE,
                &Ask::default(),
                &news,
            )
            .await;
            assert!(written.is_ok());
            let state = store::load_summary_states(&db, NOTE).await.unwrap();
            let page = state.pages.values().next().unwrap().clone();
            // Asked for this time, it is no fallback.
            let ask = Ask {
                page: state.pages.keys().next().cloned(),
                model: Some(("litellm".into(), SPARE.into())),
                ..Ask::default()
            };
            let (quiet, _) = mpsc::unbounded();
            let written = summarize(&db, &files, &keys, &Here::nothing(), NOTE, &ask, &quiet).await;
            assert!(written.is_ok());
            let again = store::load_summary_states(&db, NOTE).await.unwrap();
            let again = again.pages.into_values().next().unwrap();
            assert_eq!(again.fallback_model, None);
            page.fallback_model
        });
        assert_eq!(fallback.as_deref(), Some(SPARE));
        let news: Vec<_> = futures::executor::block_on(heard.collect());
        assert!(news.iter().any(|news| {
            matches!(news, News::Fallback { failed, next } if failed == MODEL && next == SPARE)
        }));
        assert!(matches!(news.last(), Some(News::Saved { .. })));
    }
}
