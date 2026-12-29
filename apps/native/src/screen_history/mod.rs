//! The replay, the last seconds of the screen that a shortcut saves, and the
//! screen memory, which finds what was on it. Both are off until the person
//! turns them on. `anlg_screen_history` keeps them; this runs it as the settings
//! say, and as it does in the current app.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod computer;
mod outside;
mod recap;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod words;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anlg_global_shortcuts::CaptureAction;
pub use anlg_screen_history::{
    ContextExclusions, HistoryStatus, Hold, MemoryPhase, MemorySettings, MemoryStatus, Moment,
    ReadsPictures, Recap, ReplayPhase, ReplaySettings, ReplayStatus, Usage,
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use tokio::runtime::{Handle, Runtime};

pub use outside::{Answer, Outside};
pub use recap::Day;
pub use words::{act as act_name, hold as hold_reason, in_language};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::hotkeys::Hotkeys;
use crate::{
    annotate::{self, annotate},
    helper::{Brief, Helper},
    i18n::tr,
    preferences::preferences,
    store::{Settings, Store, excluded_of, recaps_stay_here, shortcuts_of},
};

pub enum HistoryNews {
    Notice(Toast),
    /// The memory lost something, or has a new recap.
    MemoryChanged,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: SharedString,
    pub failed: bool,
    pub acts: Vec<Act>,
}

/// What a button of a toast does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Makes an annotation of a replay.
    Annotate(PathBuf),
    Reveal(PathBuf),
}

/// What the parts that work on their own tell the one that decides.
pub enum Message {
    /// One of the two starts, stops, holds or fails.
    Changed,
    Shortcut(anlg_global_shortcuts::Event),
    /// Why the shortcuts don't work.
    NotHeld(String),
    Saved(Result<PathBuf, String>),
}

type Messages = UnboundedSender<Message>;

/// The shortcuts of each, of which the first is the main one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryKeys {
    pub replay: Vec<String>,
    pub memory: Vec<String>,
}

/// The moments of a day, and its recap.
pub type Seen = (Vec<Moment>, Option<Recap>);

/// What the settings say of both.
#[derive(Clone, PartialEq)]
struct Choices {
    replay: ReplaySettings,
    memory: MemorySettings,
    keys: HistoryKeys,
    recaps: bool,
}

/// Everything kept out: the list of dictation and the one of the screen history.
/// None when one can't be read, and then nothing may run.
pub fn exclusions(settings: &Settings) -> Option<ContextExclusions> {
    let mut all = excluded_of(settings, "dictation_context_exclusions")?;
    let own = excluded_of(settings, "screen_history_exclusions")?;
    let add = |to: &mut Vec<String>, from: Vec<String>| {
        for it in from {
            if !to.contains(&it) {
                to.push(it);
            }
        }
    };
    add(&mut all.apps, own.apps);
    add(&mut all.websites, own.websites);
    Some(all)
}

impl Choices {
    fn of(settings: &Settings) -> Self {
        let kept_out = exclusions(settings);
        let may = kept_out.is_some() && !settings.is_on("privacy_mode");
        let kept_out = kept_out.unwrap_or_default();
        let on = |key| settings.is_on(key);
        let main = settings.text("ai_language");
        let main = if main.is_empty() { "en".into() } else { main };
        let spoken = settings.list("spoken_languages").into_iter();
        let spoken = spoken.filter_map(|it| Some(it.as_str()?.to_owned()));
        let mut languages: Vec<String> = Vec::new();
        for language in std::iter::once(main).chain(spoken) {
            if !language.is_empty() && !languages.contains(&language) {
                languages.push(language);
            }
        }
        let keys = |is_on, key| {
            if on(is_on) {
                shortcuts_of(settings, key, false)
            } else {
                Vec::new()
            }
        };
        Self {
            replay: ReplaySettings {
                enabled: may && on("replay_enabled"),
                exclusions: kept_out.clone(),
            },
            memory: MemorySettings {
                enabled: may && on("screen_memory_enabled"),
                exclusions: kept_out,
                any_browser: on("screen_memory_any_browser"),
                languages,
                keep_days: settings.number("screen_memory_keep_days") as u32,
                most_mb: settings.number("screen_memory_max_mb") as u32,
            },
            keys: HistoryKeys {
                replay: keys("replay_enabled", "replay_shortcut"),
                memory: keys("screen_memory_enabled", "screen_memory_shortcut"),
            },
            recaps: on("screen_memory_daily_recap"),
        }
    }
}

pub struct ScreenHistory {
    runtime: Runtime,
    outside: Arc<dyn Outside>,
    messages: Messages,
    status: HistoryStatus,
    choices: Option<Choices>,
    /// Writes the recap of yesterday while it runs.
    daily: Option<Task<()>>,
    _messages: Task<()>,
}

impl EventEmitter<HistoryNews> for ScreenHistory {}

struct Installed(Entity<ScreenHistory>);

impl Global for Installed {}

/// None where the screen can't be kept.
pub fn screen_history(cx: &App) -> Option<Entity<ScreenHistory>> {
    Some(cx.try_global::<Installed>()?.0.clone())
}

/// Runs both as the settings say. Has to come after the annotations and what
/// writes the summaries.
pub fn install(
    outside: impl FnOnce(&Handle, Messages) -> Arc<dyn Outside>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-screen-history")
        .enable_all()
        .build()?;
    let (messages, mut heard) = unbounded();
    let outside = outside(runtime.handle(), messages.clone());
    let history = cx.new(|cx| {
        cx.on_app_quit(|this: &mut ScreenHistory, cx| this.finish(cx))
            .detach();
        cx.observe(&preferences(cx), |this: &mut ScreenHistory, _, cx| {
            this.follow_the_settings(cx);
        })
        .detach();
        let mut this = ScreenHistory {
            runtime,
            status: outside.status(),
            outside,
            messages,
            choices: None,
            daily: None,
            _messages: cx.spawn(async move |this, cx| {
                while let Some(message) = heard.next().await {
                    if this.update(cx, |this, cx| this.take(message, cx)).is_err() {
                        return;
                    }
                }
            }),
        };
        this.follow_the_settings(cx);
        this
    });
    cx.set_global(Installed(history));
    Ok(())
}

/// The computer that this runs on, for [`install`].
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn computer(
    hotkeys: &Arc<Hotkeys>,
    cx: &App,
) -> impl FnOnce(&Handle, Messages) -> Arc<dyn Outside> + use<> {
    let hotkeys = hotkeys.clone();
    let root = cx.global::<Store>().profile().to_owned();
    let annotations = annotate(cx).read(cx).outside();
    move |runtime, messages| {
        computer::Computer::new(&root, &hotkeys, annotations, runtime, messages)
    }
}

impl ScreenHistory {
    pub fn status(&self) -> &HistoryStatus {
        &self.status
    }

    fn follow_the_settings(&mut self, cx: &mut Context<Self>) {
        let choices = Choices::of(&preferences(cx).read(cx).settings());
        let before = self.choices.replace(choices.clone());
        if before.as_ref().map(|it| &it.replay) != Some(&choices.replay) {
            self.outside.configure_replay(choices.replay);
        }
        let writes = choices.recaps && choices.memory.enabled;
        if before.as_ref().map(|it| &it.memory) != Some(&choices.memory) {
            self.outside.configure_memory(choices.memory);
        }
        if before.map(|it| it.keys).unwrap_or_default() != choices.keys {
            self.outside.hold(choices.keys);
        }
        if writes != self.daily.is_some() {
            self.daily = writes.then(|| self.write_each_day(cx));
        }
    }

    fn take(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Changed => {
                let status = self.outside.status();
                if self.status != status {
                    self.status = status;
                    cx.notify();
                }
            }
            Message::Shortcut(event) => {
                let action = match &event {
                    anlg_global_shortcuts::Event::Capture(action) => *action,
                    anlg_global_shortcuts::Event::Action { id } => match &**id {
                        "alternative:replay" => CaptureAction::Replay,
                        "alternative:screen-memory" => CaptureAction::Memory,
                        _ => return,
                    },
                    _ => return,
                };
                match action {
                    CaptureAction::Replay => self.save_replay(),
                    CaptureAction::Memory => self.toggle_pause(),
                    _ => {}
                }
            }
            Message::NotHeld(problem) => {
                tracing::warn!(problem, "the shortcuts of the screen history");
                self.say(in_language(&problem), true, Vec::new(), cx);
            }
            Message::Saved(Ok(path)) => {
                let shows = preferences(cx).read(cx).settings();
                let mut acts = vec![Act::Reveal(path.clone())];
                if annotate::available() && shows.is_on("annotate_enabled") {
                    acts.insert(0, Act::Annotate(path));
                }
                self.say(tr("Replay saved"), false, acts, cx);
            }
            Message::Saved(Err(error)) => {
                self.say(in_language(&error), true, Vec::new(), cx);
            }
        }
    }

    fn say(&self, text: SharedString, failed: bool, acts: Vec<Act>, cx: &mut Context<Self>) {
        cx.emit(HistoryNews::Notice(Toast { text, failed, acts }));
    }

    /// Writes the last seconds of the screen as a video, and says where.
    pub fn save_replay(&self) {
        let (saved, messages) = (self.outside.save_replay(), self.messages.clone());
        self.runtime.spawn(async move {
            let _ = messages.unbounded_send(Message::Saved(saved.await));
        });
    }

    pub fn toggle_pause(&self) {
        self.outside.pause_memory(!self.status.memory.paused);
    }

    pub fn act(&self, act: Act, cx: &mut Context<Self>) {
        match act {
            Act::Annotate(path) => {
                let path = path.to_string_lossy().into_owned();
                annotate(cx).update(cx, |it, cx| it.import_video(path, Vec::new(), cx));
            }
            Act::Reveal(path) => {
                if path.exists() {
                    self.outside.reveal(&path, cx);
                } else {
                    let text = tr("The file is no longer available.");
                    self.say(text, true, Vec::new(), cx);
                }
            }
        }
    }

    fn ask<T: Send + 'static>(&self, answer: Answer<T>, cx: &App) -> Task<Result<T, SharedString>> {
        let answer = self.runtime.spawn(answer);
        cx.background_spawn(async move {
            answer
                .await
                .unwrap_or_else(|error| Err(error.to_string()))
                .map_err(|error| in_language(&error))
        })
    }

    /// Shows the folder of the replays.
    pub fn show_replays(&self, cx: &mut Context<Self>) {
        let folder = self.ask(self.outside.replays(), cx);
        cx.spawn(async move |this, cx| {
            let folder = folder.await;
            let _ = this.update(cx, |this, cx| match folder {
                Ok(folder) => this.outside.open(Path::new(&folder), cx),
                Err(why) => this.say(why, true, Vec::new(), cx),
            });
        })
        .detach();
    }

    pub fn search(&self, words: String, cx: &App) -> Task<Result<Vec<Moment>, SharedString>> {
        self.ask(self.outside.search(words), cx)
    }

    pub fn picture(&self, id: i64, cx: &App) -> Task<Result<Option<Vec<u8>>, SharedString>> {
        self.ask(self.outside.picture(id), cx)
    }

    /// The moments of a day and its recap.
    pub fn day(&self, day: Day, cx: &App) -> Task<Result<Seen, SharedString>> {
        self.ask(self.outside.day(day), cx)
    }

    pub fn usage(&self, cx: &App) -> Task<Result<Usage, SharedString>> {
        self.ask(self.outside.usage(), cx)
    }

    pub fn reads_pictures(&self, cx: &App) -> Task<Result<ReadsPictures, SharedString>> {
        self.ask(self.outside.reads_pictures(), cx)
    }

    pub fn ask_for_screen(&self, cx: &App) -> Task<Result<(), SharedString>> {
        self.ask(self.outside.ask_for_screen(), cx)
    }

    pub fn delete(&self, id: i64, cx: &Context<Self>) -> Task<Result<(), SharedString>> {
        self.change(self.outside.delete(id), cx)
    }

    /// Deletes every picture, text and recap.
    pub fn delete_all(&self, cx: &Context<Self>) -> Task<Result<(), SharedString>> {
        self.change(self.outside.delete_all(), cx)
    }

    fn change(&self, work: Answer<()>, cx: &Context<Self>) -> Task<Result<(), SharedString>> {
        let done = self.ask(work, cx);
        cx.spawn(async move |this, cx| {
            done.await?;
            let _ = this.update(cx, |_, cx| cx.emit(HistoryNews::MemoryChanged));
            Ok(())
        })
    }

    /// Writes the recap of a day and keeps it. Does nothing for one without
    /// moments.
    pub fn write_recap(&self, day: Day, cx: &Context<Self>) -> Task<Result<(), SharedString>> {
        let language = self.choices.as_ref().map(|it| &it.memory.languages);
        let language = language.and_then(|it| it.first()).cloned();
        let language = language.unwrap_or_else(|| "en".into());
        let (helper, outside) = (Helper::of(cx), self.outside.clone());
        let written = self.runtime.spawn(async move {
            let (moments, _) = outside.day(day).await.map_err(|why| in_language(&why))?;
            if moments.is_empty() {
                return Ok(());
            }
            let mut brief = Brief {
                system: recap::INSTRUCTIONS.into(),
                question: recap::question(&moments, &language),
                most_tokens: None,
                within: recap::WITHIN,
                again: 1,
            };
            let written = helper.recap(&mut brief).await;
            let (text, model) = written.map_err(|failure| {
                tracing::warn!(%failure, "a recap of the screen");
                failure.text()
            })?;
            let kept = outside.keep_recap(Recap {
                day: day.name(),
                text,
                model,
                created_at: chrono::Utc::now().timestamp_millis(),
            });
            kept.await.map_err(|why| in_language(&why))
        });
        cx.spawn(async move |this, cx| {
            written
                .await
                .unwrap_or_else(|error| Err(error.to_string().into()))?;
            let _ = this.update(cx, |_, cx| cx.emit(HistoryNews::MemoryChanged));
            Ok(())
        })
    }

    /// The recap of yesterday, once the day is over and when there is none.
    fn write_each_day(&self, cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut tried = None;
            loop {
                let day = Day::ago(1);
                let kept = this.update(cx, |this, cx| {
                    let has_model = recaps_stay_here(&preferences(cx).read(cx).settings());
                    (has_model.is_some() && tried != Some(day)).then(|| this.day(day, cx))
                });
                let Ok(kept) = kept else { return };
                match futures::future::OptionFuture::from(kept).await {
                    Some(Ok((_, None))) => {
                        tried = Some(day);
                        let Ok(written) = this.update(cx, |this, cx| this.write_recap(day, cx))
                        else {
                            return;
                        };
                        if let Err(why) = written.await {
                            tracing::warn!(%why, "the daily recap");
                        }
                    }
                    Some(Ok(_)) => tried = Some(day),
                    Some(Err(why)) => tracing::warn!(%why, "the daily recap"),
                    None => {}
                }
                cx.background_executor().timer(recap::EVERY).await;
            }
        })
    }

    /// Ends both, before the app does. What the replay holds is gone.
    pub fn finish(&self, cx: &App) -> Task<()> {
        let done = self.runtime.spawn(self.outside.stop());
        cx.background_spawn(async move {
            if let Err(error) = done.await {
                tracing::error!(%error, "the screen history did not end");
            }
        })
    }
}
