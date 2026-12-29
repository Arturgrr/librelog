//! Meetings that start and end by themselves. Another app on the microphone may
//! be a call: this asks whether to record it, or records it when the person
//! chose so, and ends the recording when the call does or nobody is left in it.

mod apps;
mod outside;
mod rules;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

use std::{
    collections::HashSet,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anlg_meeting_detect::{
    DetectEvent, ProcessorState, default_ignored_bundle_ids,
    detect::{InstalledApp, MeetingAccessibilityInspection},
};
use futures::{StreamExt as _, channel::mpsc};
use gpui::{
    App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, Global, SharedString, Task,
    WeakEntity,
};
use tokio::runtime::Runtime;

pub use apps::RECORDED;
pub use outside::{Outside, Tell, ThisComputer};

use crate::{
    i18n::{fill, tr},
    main_window,
    notices::{self, Answer, Notice},
    preferences::preferences,
    recorder::{Phase, recorder},
    store::{self, Settings, SourceApp, Store},
};
use rules::{COUNTDOWN, Forgotten, LONGEST, Live, Reason, Step};

/// Between the app letting go of the microphone and the recording ending.
const CONFIRM: Duration = Duration::from_secs(5);
const LOOK_WITHIN: Duration = Duration::from_secs(10);
/// A call that lost the network may come back.
const NETWORK_HOLD: Duration = Duration::from_secs(8 * 60);
const RECENT_DROP: Duration = Duration::from_secs(60);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
const ASK_FOR: Duration = Duration::from_secs(15);
const OFFER: u64 = 5;
const SECOND: Duration = Duration::from_secs(1);
const CAMERA_EVERY: Duration = Duration::from_secs(10);
const STOP_AGAIN: Duration = Duration::from_secs(30);

/// Something about a recording that the window shows until it is over.
#[derive(Clone, Debug, PartialEq)]
pub struct Banner {
    pub title: SharedString,
    pub text: SharedString,
    pub action: SharedString,
}

pub enum CallsEvent {
    Say(SharedString),
}

/// The call may have ended, and this makes sure of it.
struct Ending {
    /// Only another look at the microphone can tell.
    needs_microphone: bool,
    /// The network went away since.
    interrupted: bool,
    _task: Task<()>,
}

enum Waiting {
    /// Counting down to the end of a recording.
    Stop,
    /// Counting down to recording the open note.
    Start { _task: Task<()> },
}

pub struct Calls {
    outside: Arc<dyn Outside>,
    runtime: Runtime,
    apps: ProcessorState,
    /// The apps of the call that is being recorded.
    triggers: Vec<String>,
    /// The notes that a call started to record.
    detected: HashSet<String>,
    phase: Phase,
    /// Told once the recording runs.
    announce: Option<Notice>,
    ending: Option<Ending>,
    /// The note whose recording is asked about.
    asked: Option<String>,
    deciding: bool,
    forgotten: Forgotten,
    limit_reached: Option<Instant>,
    banner: Option<(Banner, Waiting)>,
    online: bool,
    came_back: Option<Instant>,
    ticks: Task<()>,
    camera: Option<Task<()>>,
}

impl EventEmitter<CallsEvent> for Calls {}

struct Installed(Entity<Calls>);

impl Global for Installed {}

pub fn calls(cx: &App) -> Option<Entity<Calls>> {
    Some(cx.try_global::<Installed>()?.0.clone())
}

pub fn install(outside: Arc<dyn Outside>, cx: &mut App) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("librelog-calls")
        .enable_all()
        .build()?;
    let (sender, mut events) = mpsc::unbounded();
    let calls = cx.new(|cx| {
        cx.observe(&recorder(cx), |this: &mut Calls, _, cx| this.recorded(cx))
            .detach();
        cx.observe(&preferences(cx), |this, _, cx| this.follow_settings(cx))
            .detach();
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this
                    .update(cx, |this: &mut Calls, cx| this.heard(event, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let mut calls = Calls {
            outside,
            runtime,
            apps: ProcessorState::default(),
            triggers: Vec::new(),
            detected: HashSet::new(),
            phase: Phase::Idle,
            announce: None,
            ending: None,
            asked: None,
            deciding: false,
            forgotten: Forgotten::default(),
            limit_reached: None,
            banner: None,
            online: true,
            came_back: None,
            ticks: Task::ready(()),
            camera: None,
        };
        calls.follow_settings(cx);
        calls
    });
    let this = calls.read(cx);
    let tell: Tell = Arc::new(move |event| {
        let _ = sender.unbounded_send(event);
    });
    this.outside
        .follow(this.apps.clone(), this.runtime.handle(), tell);
    cx.set_global(Installed(calls));
    Ok(())
}

fn settings(cx: &App) -> Rc<Settings> {
    preferences(cx).read(cx).settings()
}

fn texts(settings: &Settings, key: &str) -> Vec<String> {
    let list = settings.list(key).into_iter();
    list.filter_map(|value| Some(value.as_str()?.to_owned()))
        .collect()
}

fn whole(settings: &Settings, key: &str) -> u32 {
    settings.number(key).max(0.) as u32
}

/// Whether the person wants to be told of something.
fn tells(settings: &Settings, key: &str) -> bool {
    settings.is_on(key) && !settings.is_on("notification_disabled")
}

/// The apps that never count as a call unless the person says so.
pub fn left_out_apps() -> Vec<String> {
    default_ignored_bundle_ids()
}

fn ids(apps: &[InstalledApp]) -> Vec<String> {
    apps.iter().map(|app| app.id.clone()).collect()
}

type Look = Option<Vec<MeetingAccessibilityInspection>>;

impl Calls {
    pub fn banner(&self) -> Option<&Banner> {
        self.banner.as_ref().map(|(banner, _)| banner)
    }

    /// The button of the banner.
    pub fn press_banner(&mut self, cx: &mut Context<Self>) {
        match self.banner.take() {
            Some((_, Waiting::Stop)) => self.keep_recording(cx),
            Some((_, Waiting::Start { .. })) => cx.notify(),
            None => {}
        }
    }

    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        let settings = settings(cx);
        {
            let mut apps = self.apps.lock().unwrap_or_else(|it| it.into_inner());
            apps.ignore(texts(&settings, "ignored_platforms"));
            apps.include(texts(&settings, "included_platforms"));
            apps.policy.respect_dnd = settings.is_on("respect_dnd");
            apps.mic_active_threshold_secs = whole(&settings, "mic_active_threshold").into();
        }
        if !tells(&settings, "camera_meeting_detect") {
            self.camera = None;
        } else if self.camera.is_none() {
            self.camera = Some(self.watch_camera(cx));
        }
    }

    fn heard(&mut self, event: DetectEvent, cx: &mut Context<Self>) {
        match event {
            DetectEvent::MicDetected { key, apps, .. } => self.call_started(key, apps, cx),
            DetectEvent::MicStopped { apps } => self.call_ended(apps, cx),
            DetectEvent::SleepStateChanged { value: true } => {
                self.ending = None;
                stop(cx);
            }
            DetectEvent::SleepStateChanged { value: false } => {}
            DetectEvent::MicMuteStateChanged { value } => {
                recorder(cx).update(cx, |recorder, _| recorder.mute_with_call(value));
            }
        }
    }

    fn call_started(&mut self, key: String, apps: Vec<InstalledApp>, cx: &mut Context<Self>) {
        let apps = apps::told_apart(apps);
        if self.records_already(cx) {
            self.joined(apps, cx);
            return;
        }
        let settings = settings(cx);
        // Privacy Mode neither records a call by itself nor asks to.
        if settings.is_on("privacy_mode") || self.deciding {
            return;
        }
        let chosen = texts(&settings, "auto_record_meeting_apps");
        let forgot = settings.is_on("forgot_to_record_autostart");
        if chosen.is_empty() && !forgot && !tells(&settings, "notification_detect") {
            return;
        }
        self.deciding = true;
        cx.spawn(async move |this, cx| {
            decide(&this, key, apps, chosen, forgot, cx).await;
            let _ = this.update(cx, |this, _| this.deciding = false);
        })
        .detach();
    }

    fn records_already(&self, cx: &App) -> bool {
        matches!(
            recorder(cx).read(cx).phase(),
            Phase::Starting | Phase::Recording
        )
    }

    /// More apps in the call that is being recorded.
    fn joined(&mut self, apps: Vec<InstalledApp>, cx: &mut Context<Self>) {
        if apps.is_empty() {
            return;
        }
        if apps.iter().any(|app| self.triggers.contains(&app.id)) {
            self.ending = None;
            self.take_question_back(cx);
        }
        for app in &apps {
            if !self.triggers.contains(&app.id) {
                self.triggers.push(app.id.clone());
            }
        }
        if let Some(note) = recorder(cx).read(cx).note().map(str::to_owned) {
            keep_source_apps(note, &apps, cx);
        }
    }

    fn take_question_back(&mut self, cx: &mut Context<Self>) {
        if let Some(note) = self.asked.take() {
            notices::withdraw(&ended_key(&note), cx);
        }
    }

    /// Records a new note, or says why it can't be done in the window.
    fn record(
        &mut self,
        apps: Vec<InstalledApp>,
        front: bool,
        announce: Option<Notice>,
        cx: &mut Context<Self>,
    ) {
        let made = cx
            .global::<Store>()
            .spawn(|db| async move { store::create_note(&db, "").await });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Ok(note)) => {
                    if recorder(cx).read(cx).phase() != Phase::Idle {
                        return;
                    }
                    this.announce = announce;
                    this.record_into(note.clone(), apps, cx);
                    show_note(note, front, cx);
                }
                failed => {
                    tracing::error!(?failed, "could not create a note for the call");
                    cx.emit(CallsEvent::Say(tr("Could not create the note.")));
                }
            });
        })
        .detach();
    }

    fn record_into(&mut self, note: String, apps: Vec<InstalledApp>, cx: &mut Context<Self>) {
        self.detected.insert(note.clone());
        self.triggers = ids(&apps);
        // What the recorder says of its start must not look for the apps again.
        self.phase = Phase::Starting;
        recorder(cx).update(cx, |recorder, cx| {
            recorder.start_by_itself(note.clone(), cx)
        });
        keep_source_apps(note, &apps, cx);
    }

    /// The recorder changed.
    fn recorded(&mut self, cx: &mut Context<Self>) {
        let phase = recorder(cx).read(cx).phase();
        if phase == self.phase {
            return;
        }
        let before = std::mem::replace(&mut self.phase, phase);
        match phase {
            Phase::Starting => self.find_triggers(cx),
            Phase::Recording => {
                self.asked = None;
                notices::notices(cx).update(cx, |notices, cx| notices.clear(cx));
                if let Some(notice) = self.announce.take() {
                    notices::show(notice, cx);
                }
                self.limit_reached = None;
                self.online = self.outside.is_online();
                self.came_back = None;
                self.ticks = cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(SECOND).await;
                        if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                            return;
                        }
                    }
                });
            }
            Phase::Saving | Phase::Idle => {
                if phase == Phase::Idle {
                    self.triggers.clear();
                    self.announce = None;
                }
                if before == Phase::Recording {
                    self.look_after_it(None, cx);
                }
                self.ending = None;
                self.take_question_back(cx);
                self.ticks = Task::ready(());
            }
        }
    }

    /// A recording started by hand belongs to the apps on the microphone now.
    fn find_triggers(&mut self, cx: &mut Context<Self>) {
        let outside = self.outside.clone();
        let found = self
            .runtime
            .spawn_blocking(move || outside.on_the_microphone());
        cx.spawn(async move |this, cx| {
            let Ok(Ok(apps)) = found.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.records_already(cx) && this.triggers.is_empty() {
                    this.triggers = ids(&apps::told_apart(apps));
                }
            });
        })
        .detach();
    }

    fn call_ended(&mut self, stopped: Vec<InstalledApp>, cx: &mut Context<Self>) {
        if !settings(cx).is_on("auto_stop_meetings")
            || recorder(cx).read(cx).phase() != Phase::Recording
        {
            return;
        }
        let candidates = rules::stop_candidates(&self.triggers, &stopped);
        if candidates.is_empty() {
            return;
        }
        let of_the_call = |app: &InstalledApp| self.triggers.contains(&app.id);
        let needs_microphone = !stopped.iter().any(of_the_call);
        if needs_microphone && self.ending.as_ref().is_some_and(|it| !it.needs_microphone) {
            return;
        }
        let now = cx.background_executor().now();
        let dropped = self.came_back.is_some_and(|at| now - at <= RECENT_DROP);
        self.ending = Some(Ending {
            needs_microphone,
            interrupted: !self.online || dropped,
            _task: cx.spawn(async move |this, cx| {
                let ended = make_sure(&this, &candidates, &stopped, needs_microphone, cx).await;
                let _ = this.update(cx, |this, cx| this.settle(ended, &candidates, &stopped, cx));
            }),
        });
    }

    fn settle(
        &mut self,
        ended: Ended,
        candidates: &[String],
        stopped: &[InstalledApp],
        cx: &mut Context<Self>,
    ) {
        self.ending = None;
        match ended {
            Ended::No => {}
            Ended::Still(apps) => {
                self.take_question_back(cx);
                // The recording ends when these do.
                self.joined(apps, cx);
            }
            Ended::Yes { sure } => {
                let Some(note) = recorder(cx).read(cx).note().map(str::to_owned) else {
                    return;
                };
                // Without notifications there is no question to answer.
                let tells = tells(&settings(cx), "notification_recording");
                let by_hand = tells && !self.detected.contains(&note);
                if sure && !rules::asks_before_stopping(candidates, by_hand) {
                    stop(cx);
                } else if tells {
                    self.ask_to_stop(note, candidates, stopped, cx);
                }
            }
        }
    }

    fn ask_to_stop(
        &mut self,
        note: String,
        candidates: &[String],
        stopped: &[InstalledApp],
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let asked = note.clone();
        let seconds = ANSWER_WITHIN.as_secs();
        self.asked = Some(note.clone());
        let notice = Notice {
            key: ended_key(&note),
            title: tr("Did your meeting end?"),
            message: fill(
                tr("Librelog will stop listening in {AUTO_STOP_CONFIRM_TIMEOUT_SECONDS} seconds."),
                "AUTO_STOP_CONFIRM_TIMEOUT_SECONDS",
                &seconds.to_string(),
            ),
            lasts: Some(ANSWER_WITHIN),
            action: tr("Stop"),
            ends: true,
            footer: None,
            icon: rules::left_the_call(candidates, stopped).and_then(apps::icon_of),
            answered: Rc::new(move |answer, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this.asked.as_ref() != Some(&asked) {
                        return;
                    }
                    this.asked = None;
                    let ends = matches!(answer, Answer::Accepted | Answer::TimedOut);
                    if ends && recorder(cx).read(cx).holds(&asked) {
                        stop(cx);
                    }
                });
                if answer == Answer::Opened {
                    main_window::show(|_, _, _| {}, cx);
                }
            }),
        };
        notices::show(notice, cx);
    }

    /// Once a second while something is recorded.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let online = self.outside.is_online();
        if online && !self.online {
            self.came_back = Some(now);
        } else if !online && let Some(ending) = &mut self.ending {
            ending.interrupted = true;
        }
        self.online = online;

        let recorder = recorder(cx);
        let recorder = recorder.read(cx);
        let recording = recorder.phase() == Phase::Recording && !recorder.paused();
        let Some(note) = recorder.note().filter(|_| recording).map(str::to_owned) else {
            self.look_after_it(None, cx);
            return;
        };
        let (elapsed, loudest) = (recorder.elapsed(), recorder.loudest());
        if elapsed >= LONGEST && self.limit_reached.is_none_or(|at| now - at >= STOP_AGAIN) {
            let first = self.limit_reached.replace(now).is_none();
            stop(cx);
            if first {
                let text = tr("The recording reached the 12-hour limit.");
                self.say_stopped(&note, text, cx);
            }
            return;
        }
        self.look_after_it(Some((note, elapsed, loudest)), cx);
    }

    fn look_after_it(&mut self, live: Option<(String, Duration, f32)>, cx: &mut Context<Self>) {
        let settings = settings(cx);
        let step = self.forgotten.look(
            cx.background_executor().now(),
            live.as_ref().map(|(note, elapsed, loudest)| Live {
                note,
                elapsed: *elapsed,
                loudest: *loudest,
            }),
            whole(&settings, "meeting_silence_stop_minutes"),
            whole(&settings, "meeting_max_duration_hours"),
        );
        let Some(step) = step else {
            return;
        };
        if let Step::Countdown {
            reason,
            seconds,
            first,
        } = step
        {
            let banner = Banner {
                title: tr("Still in a meeting?"),
                text: countdown_text(reason, seconds),
                action: tr("Keep recording"),
            };
            if let Some((note, ..)) = live.filter(|_| first) {
                self.warn(&note, &banner, cx);
            }
            self.banner = Some((banner, Waiting::Stop));
            cx.notify();
            return;
        }
        if matches!(self.banner, Some((_, Waiting::Stop))) {
            self.banner = None;
        }
        cx.notify();
        if let (Step::Stop(reason), Some((note, ..))) = (step, live) {
            notices::withdraw(&forgotten_key(&note), cx);
            stop(cx);
            self.say_stopped(&note, stopped_text(reason), cx);
        }
    }

    fn warn(&self, note: &str, banner: &Banner, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let notice = Notice {
            key: forgotten_key(note),
            title: banner.title.clone(),
            message: banner.text.clone(),
            lasts: Some(COUNTDOWN),
            action: banner.action.clone(),
            ends: false,
            footer: None,
            icon: None,
            answered: Rc::new(move |answer, cx| match answer {
                Answer::Accepted => {
                    let _ = this.update(cx, |this, cx| this.keep_recording(cx));
                }
                Answer::Opened => main_window::show(|_, _, _| {}, cx),
                _ => {}
            }),
        };
        notices::show(notice, cx);
    }

    fn keep_recording(&mut self, cx: &mut Context<Self>) {
        self.forgotten.keep();
        if matches!(self.banner, Some((_, Waiting::Stop))) {
            self.banner = None;
        }
        if let Some(note) = recorder(cx).read(cx).note().map(str::to_owned) {
            notices::withdraw(&forgotten_key(&note), cx);
        }
        cx.notify();
    }

    fn say_stopped(&self, note: &str, why: SharedString, cx: &mut Context<Self>) {
        let title = tr("Recording stopped");
        cx.emit(CallsEvent::Say(format!("{title}. {why}").into()));
        let notice = about_note(format!("stopped:{note}"), note, title, why, None);
        notices::show(notice, cx);
    }

    /// The note that is open was never recorded: records it after a moment,
    /// unless the person says no. Says whether it offered.
    fn offer(&mut self, note: String, apps: Vec<InstalledApp>, cx: &mut Context<Self>) -> bool {
        if self.banner.is_some() || !is_idle_with(&note, cx) {
            return false;
        }
        let banner = |seconds: u64| Banner {
            title: tr("Forgot to record?"),
            text: fill(
                tr("Recording this note starts in {secondsLeft} s."),
                "secondsLeft",
                &seconds.to_string(),
            ),
            action: tr("Cancel"),
        };
        let task = cx.spawn(async move |this, cx| {
            for left in (0..OFFER).rev() {
                cx.background_executor().timer(SECOND).await;
                let _ = this.update(cx, |this, cx| {
                    if left > 0 {
                        if let Some((shown, _)) = &mut this.banner {
                            *shown = banner(left);
                        }
                    } else {
                        // Kept until here, for this runs in it.
                        let over = this.banner.take();
                        if is_idle_with(&note, cx) {
                            this.record_into(note.clone(), apps.clone(), cx);
                        }
                        cx.defer(|_| drop(over));
                    }
                    cx.notify();
                });
            }
        });
        self.banner = Some((banner(OFFER), Waiting::Start { _task: task }));
        cx.notify();
        true
    }

    fn ask_to_record(
        &self,
        key: String,
        title: SharedString,
        apps: Vec<InstalledApp>,
        ignores: bool,
        cx: &mut Context<Self>,
    ) {
        let footer = (ignores && !apps.is_empty()).then(|| {
            let label = if apps.len() == 1 {
                tr("Ignore it")
            } else {
                tr("Ignore them")
            };
            (apps::ignore_text(&apps), label)
        });
        let this = cx.weak_entity();
        let notice = Notice {
            key,
            title,
            message: SharedString::default(),
            lasts: Some(ASK_FOR),
            action: tr("Yes"),
            ends: false,
            footer,
            icon: apps.iter().find_map(apps::icon_of),
            answered: Rc::new(move |answer, cx| match answer {
                Answer::Opened | Answer::Accepted => {
                    let _ = this.update(cx, |this, cx| {
                        if recorder(cx).read(cx).phase() == Phase::Idle {
                            this.record(apps.clone(), true, None, cx);
                        } else {
                            main_window::show(|_, _, _| {}, cx);
                        }
                    });
                }
                Answer::Footer => ignore(ids(&apps), cx),
                Answer::Dismissed | Answer::TimedOut => {}
            }),
        };
        notices::show(notice, cx);
    }

    /// Asks when an app turns the camera on. One that keeps it on is asked about
    /// once.
    fn watch_camera(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            // A camera that is on already isn't a new call.
            let mut before: Option<HashSet<String>> = None;
            loop {
                let look = this.update(cx, |this, _| {
                    let outside = this.outside.clone();
                    this.runtime.spawn_blocking(move || outside.on_the_camera())
                });
                let Ok(look) = look else {
                    return;
                };
                if let Ok(Some(apps)) = look.await {
                    let now = apps.iter().map(|app| app.id.clone()).collect();
                    let seen = before.replace(now);
                    let _ = this.update(cx, |this, cx| {
                        let ignored = texts(&settings(cx), "ignored_platforms");
                        let mut fresh = apps;
                        fresh.retain(|app| {
                            seen.as_ref().is_some_and(|seen| !seen.contains(&app.id))
                                && !ignored.contains(&app.id)
                        });
                        if !fresh.is_empty() && recorder(cx).read(cx).phase() == Phase::Idle {
                            let key = format!("camera:{}", ids(&fresh).join(","));
                            let title = tr("Your camera turned on. Are you in a meeting?");
                            this.ask_to_record(key, title, fresh, false, cx);
                        }
                    });
                }
                cx.background_executor().timer(CAMERA_EVERY).await;
            }
        })
    }
}

/// What to do about an app that has been on the microphone for a while.
async fn decide(
    this: &WeakEntity<Calls>,
    key: String,
    apps: Vec<InstalledApp>,
    chosen: Vec<String>,
    forgot: bool,
    cx: &mut AsyncApp,
) {
    let windows = if apps::needs_a_look(&apps, &chosen) {
        look(this, cx).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let recorded = this.update(cx, |this, cx| {
        let Some((app, name)) = apps::to_record(&apps, &chosen, &windows) else {
            return false;
        };
        if recorder(cx).read(cx).phase() != Phase::Idle {
            return false;
        }
        let title = fill(tr("Recording your {appName} call"), "appName", name);
        let text = fill(
            tr("You chose to always record {appName} calls. Open the note to stop."),
            "appName",
            name,
        );
        let mut notice = about_note(
            String::from("auto-record"),
            "",
            title,
            text,
            apps::icon_of(app),
        );
        notice.lasts = Some(Duration::from_secs(10));
        notice.action = tr("Open");
        this.record(apps.clone(), false, Some(notice), cx);
        true
    });
    if !matches!(recorded, Ok(false)) {
        return;
    }
    if forgot && let Some(note) = open_note(cx) {
        let text = cx.update(|cx| {
            let id = note.clone();
            cx.global::<Store>()
                .spawn(|db| async move { store::has_transcript(&db, &id, None).await })
        });
        if matches!(text.await, Ok(Ok(false)))
            && let Ok(true) = this.update(cx, |this, cx| this.offer(note, apps.clone(), cx))
        {
            return;
        }
    }
    let _ = this.update(cx, |this, cx| {
        if this.records_already(cx) {
            this.joined(apps, cx);
        } else if tells(&settings(cx), "notification_detect") {
            let title = tr("Are you in a meeting?");
            this.ask_to_record(key, title, apps, true, cx);
        }
    });
}

async fn look(this: &WeakEntity<Calls>, cx: &mut AsyncApp) -> Look {
    let (looked, timer) = this
        .update(cx, |this, cx| {
            let windows = this.outside.windows();
            let looked = this.runtime.spawn(windows);
            (looked, cx.background_executor().timer(LOOK_WITHIN))
        })
        .ok()?;
    match futures::future::select(looked, timer).await {
        futures::future::Either::Left((Ok(Ok(windows)), _)) => Some(windows),
        _ => None,
    }
}

enum Ended {
    No,
    /// These are still in the call.
    Still(Vec<InstalledApp>),
    /// `sure` when the windows were looked at and the network was there.
    Yes {
        sure: bool,
    },
}

/// Looks again and again at an app that let go of the microphone, for as long as
/// there is a sign that the call goes on.
async fn make_sure(
    this: &WeakEntity<Calls>,
    candidates: &[String],
    stopped: &[InstalledApp],
    needs_microphone: bool,
    cx: &mut AsyncApp,
) -> Ended {
    let mut wait = CONFIRM;
    let mut hold: Option<Instant> = None;
    loop {
        cx.background_executor().timer(wait).await;
        let asked = this.update(cx, |this, _| {
            let outside = this.outside.clone();
            let using = this
                .runtime
                .spawn_blocking(move || outside.on_the_microphone());
            (this.triggers.clone(), using)
        });
        let Ok((triggers, using)) = asked else {
            return Ended::No;
        };
        if !candidates.iter().any(|id| triggers.contains(id)) {
            return Ended::No;
        }
        let quiet = rules::must_be_quiet(&triggers, candidates);
        match using.await {
            Ok(Ok(using)) => {
                if using.iter().any(|app| quiet.contains(&app.id)) {
                    return Ended::No;
                }
                let mut left = stopped.to_vec();
                for id in candidates {
                    if !left.iter().any(|app| app.id == *id) {
                        left.push(InstalledApp {
                            id: id.clone(),
                            name: String::new(),
                        });
                    }
                }
                let still = rules::still_on_call(&triggers, &left, using);
                if !still.is_empty() {
                    return Ended::Still(still);
                }
            }
            _ if needs_microphone || quiet.len() > candidates.len() => return Ended::No,
            _ => {}
        }
        let windows = look(this, cx).await;
        let shows = windows.as_ref().is_some_and(|windows| {
            windows
                .iter()
                .any(|it| quiet.contains(&it.app.id) && apps::shows_call(it))
        });
        if shows {
            wait = CONFIRM;
            continue;
        }
        let now = cx.background_executor().now();
        let interrupted = this.read_with(cx, |this, _| {
            !this.online || this.ending.as_ref().is_some_and(|it| it.interrupted)
        });
        if interrupted.unwrap_or(false) {
            let until = *hold.get_or_insert(now + NETWORK_HOLD);
            if until > now {
                wait = until - now;
                continue;
            }
            return Ended::Yes { sure: false };
        }
        return Ended::Yes {
            sure: windows.is_some(),
        };
    }
}

fn stop(cx: &mut App) {
    recorder(cx).update(cx, |recorder, cx| recorder.stop(cx));
}

fn ended_key(note: &str) -> String {
    format!("call-ended:{note}")
}

fn forgotten_key(note: &str) -> String {
    format!("forgotten:{note}")
}

/// A card that opens a note, or the one being recorded when it has none.
pub fn about_note(
    key: String,
    note: &str,
    title: SharedString,
    message: SharedString,
    icon: Option<SharedString>,
) -> Notice {
    let note = note.to_owned();
    Notice {
        key,
        title,
        message,
        lasts: None,
        action: tr("Open Librelog"),
        ends: false,
        footer: None,
        icon,
        answered: Rc::new(move |answer, cx| {
            if !matches!(answer, Answer::Opened | Answer::Accepted) {
                return;
            }
            let recorded = || recorder(cx).read(cx).note().map(str::to_owned);
            let note = if note.is_empty() {
                recorded()
            } else {
                Some(note.clone())
            };
            match note {
                Some(note) => show_note(note, true, cx),
                None => main_window::show(|_, _, _| {}, cx),
            }
        }),
    }
}

/// Opens a note in the window: brought to the front, or only if it is open.
fn show_note(note: String, front: bool, cx: &mut App) {
    if front {
        main_window::show(
            move |shell, window, cx| shell.show_note(note, window, cx),
            cx,
        );
    } else if let Some(main) = main_window::window(cx) {
        cx.defer(move |cx| {
            let _ = main.update(cx, |shell, window, cx| shell.show_note(note, window, cx));
        });
    }
}

/// The note that the person has in front of them.
fn open_note(cx: &mut AsyncApp) -> Option<String> {
    cx.update(|cx| main_window::window(cx)?.read(cx).ok()?.note_in_sight(cx))
}

fn is_idle_with(note: &str, cx: &App) -> bool {
    let in_sight = || main_window::window(cx)?.read(cx).ok()?.note_in_sight(cx);
    recorder(cx).read(cx).phase() == Phase::Idle && in_sight().as_deref() == Some(note)
}

fn ignore(apps: Vec<String>, cx: &mut App) {
    let mut ignored = texts(&settings(cx), "ignored_platforms");
    let before = ignored.len();
    for app in apps {
        if !ignored.contains(&app) {
            ignored.push(app);
        }
    }
    if ignored.len() > before {
        let value = serde_json::json!(ignored).to_string();
        preferences(cx).update(cx, |it, cx| {
            it.set([("ignored_platforms", value.into())], cx)
        });
    }
}

/// The summary says where the meeting was.
fn keep_source_apps(note: String, apps: &[InstalledApp], cx: &App) {
    let apps: Vec<_> = apps
        .iter()
        .map(|app| SourceApp {
            app: app.id.clone(),
            name: Some(app.name.clone()),
            platform: apps::platform_of(app).map(str::to_owned),
        })
        .collect();
    if apps.is_empty() {
        return;
    }
    cx.global::<Store>().spawn(move |db| async move {
        if let Err(error) = store::add_source_apps(&db, &note, apps).await {
            tracing::warn!(%error, "could not store the apps of a call");
        }
    });
}

fn countdown_text(reason: Reason, seconds: u64) -> SharedString {
    let text = match reason {
        Reason::Silence { minutes } => fill(
            tr(
                "Nothing has been heard for {minutes} minutes. Librelog stops recording in {seconds} seconds.",
            ),
            "minutes",
            &minutes.to_string(),
        ),
        Reason::Length { hours: 1 } => tr(
            "This meeting has been recording for an hour. Librelog stops recording in {seconds} seconds.",
        ),
        Reason::Length { hours } => fill(
            tr(
                "This meeting has been recording for {hours} hours. Librelog stops recording in {seconds} seconds.",
            ),
            "hours",
            &hours.to_string(),
        ),
    };
    fill(text, "seconds", &seconds.to_string())
}

fn stopped_text(reason: Reason) -> SharedString {
    match reason {
        Reason::Silence { minutes } => fill(
            tr("Nothing was heard for {minutes} minutes."),
            "minutes",
            &minutes.to_string(),
        ),
        Reason::Length { hours: 1 } => tr("The meeting reached the 1-hour limit you set."),
        Reason::Length { hours } => fill(
            tr("The meeting reached the {hours}-hour limit you set."),
            "hours",
            &hours.to_string(),
        ),
    }
}
