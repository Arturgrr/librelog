//! The app's shortcuts in place of the ones macOS has for screenshots: ⌘⇧3,
//! ⌘⇧4 and ⌘⇧5.

use std::sync::Arc;

use anlg_capture_engine::SystemShortcuts;
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task};
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;

use super::{Outside, done};
use crate::{preferences::preferences, store::Settings};

const REPLACED: &str = "capture_replace_system_shortcuts";
/// The person's own shortcuts, while those of macOS take their place.
const BEFORE: &str = "capture_shortcuts_before_replace";

const KEYS: [(&str, &str); 4] = [
    ("capture_shortcut_area", "Super+Shift+Digit4"),
    ("capture_shortcut_fullscreen", "Super+Shift+Digit3"),
    ("capture_shortcut_record", "Super+Shift+Digit5"),
    ("capture_shortcut_gif", "Super+Shift+Digit6"),
];

/// What is asked of the shortcuts of macOS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemKeysWork {
    Read,
    /// Turns them off, and remembers how they were.
    Replace,
    /// Puts them back.
    Restore,
}

#[derive(Clone, Copy)]
enum Step {
    /// Turns them off; when some stay on, the person does it by hand.
    On,
    /// After the person did.
    Check,
    Off,
    /// Turns the captures off, and gives them back first, or the Mac would be
    /// left without a shortcut for screenshots.
    NoCaptures,
}

pub struct SystemKeys {
    outside: Arc<dyn Outside>,
    runtime: Handle,
    status: Option<SystemShortcuts>,
    problem: Option<SharedString>,
    work: Option<Task<()>>,
    reading: Task<()>,
}

struct Installed(Entity<SystemKeys>);

impl Global for Installed {}

pub(super) fn install(outside: Arc<dyn Outside>, runtime: Handle, cx: &mut App) {
    if outside.has_system_keys() {
        let keys = cx.new(|_| SystemKeys {
            outside,
            runtime,
            status: None,
            problem: None,
            work: None,
            reading: Task::ready(()),
        });
        cx.set_global(Installed(keys));
    }
}

/// None where the system has no such shortcuts.
pub fn system_keys(cx: &App) -> Option<Entity<SystemKeys>> {
    Some(cx.try_global::<Installed>()?.0.clone())
}

/// Turns the captures off, once macOS has its shortcuts back.
pub fn turn_captures_off(cx: &mut App) {
    match system_keys(cx) {
        Some(keys) => keys.update(cx, |keys, cx| keys.run(Step::NoCaptures, cx)),
        None => set([("capture_enabled".to_owned(), false.into())], cx),
    }
}

fn set(values: impl IntoIterator<Item = (String, Value)>, cx: &mut App) {
    preferences(cx).update(cx, |it, cx| it.set(values, cx));
}

fn is_replaced(cx: &App) -> bool {
    preferences(cx).read(cx).settings().is_on(REPLACED)
}

/// None of the shortcuts of macOS is on.
fn all_off(status: &SystemShortcuts) -> bool {
    !status.area && !status.fullscreen && !status.options
}

/// The keys of macOS for the app, with the person's own to put back later.
fn taken(settings: &Settings) -> Vec<(String, Value)> {
    let own = KEYS.map(|(key, _)| (key.to_owned(), Value::from(settings.text(key))));
    let own: Map<_, _> = own.into_iter().collect();
    let mut values: Vec<_> = KEYS
        .map(|(key, keys)| (key.to_owned(), Value::from(keys)))
        .into();
    values.push((BEFORE.into(), Value::Object(own).to_string().into()));
    values.push((REPLACED.into(), true.into()));
    values
}

/// The person's own again. What can't be read is as in a new install.
fn given_back(settings: &Settings) -> Vec<(String, Value)> {
    let own: Value = serde_json::from_str(&settings.text(BEFORE)).unwrap_or_default();
    let mut values: Vec<_> = KEYS
        .map(|(key, _)| {
            let usual = || anlg_settings_core::setting(key).default_value();
            let keys = own.get(key).filter(|it| it.is_string()).cloned();
            (key.to_owned(), keys.or_else(usual).unwrap_or(json!("")))
        })
        .into();
    values.push((BEFORE.into(), "".into()));
    values.push((REPLACED.into(), false.into()));
    values
}

impl SystemKeys {
    pub fn status(&self) -> Option<&SystemShortcuts> {
        self.status.as_ref()
    }

    /// All of them are off, and the app did it.
    pub fn are_replaced(&self) -> bool {
        self.status.is_some_and(|it| it.replaced && all_off(&it))
    }

    pub fn are_off(&self) -> bool {
        self.status.as_ref().is_some_and(all_off)
    }

    pub fn problem(&self) -> Option<SharedString> {
        self.problem.clone()
    }

    pub fn is_busy(&self) -> bool {
        self.work.is_some()
    }

    /// The app turned some off, and macOS still has one on.
    pub fn need_a_hand(&self, cx: &App) -> bool {
        !is_replaced(cx) && self.status.is_some_and(|it| it.replaced && !all_off(&it))
    }

    pub fn replace(&mut self, on: bool, cx: &mut Context<Self>) {
        self.run(if on { Step::On } else { Step::Off }, cx);
    }

    pub fn check_again(&mut self, cx: &mut Context<Self>) {
        self.run(Step::Check, cx);
    }

    /// Reads them again, for the person may have changed them.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let status = self.ask(SystemKeysWork::Read, cx);
        self.reading = cx.spawn(async move |this, cx| {
            let status = status.await;
            let _ = this.update(cx, |this, cx| {
                match status {
                    Ok(status) => this.status = Some(status),
                    Err(why) => {
                        tracing::warn!(%why, "the shortcuts of the system");
                        this.status = None;
                    }
                }
                cx.notify();
            });
        });
    }

    fn ask(&self, work: SystemKeysWork, cx: &App) -> Task<Result<SystemShortcuts, SharedString>> {
        let answer = self.runtime.spawn(self.outside.system_keys(work));
        cx.background_spawn(done(answer))
    }

    fn run(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.problem = None;
        self.reading = Task::ready(());
        self.work = Some(cx.spawn(async move |this, cx| {
            let ask = |work, cx: &mut gpui::AsyncApp| {
                this.update(cx, |this, cx| this.ask(work, cx))
                    .unwrap_or_else(|error| Task::ready(Err(error.to_string().into())))
            };
            let done = match step {
                Step::On => ask(SystemKeysWork::Replace, cx).await.map(Some),
                Step::Check => ask(SystemKeysWork::Read, cx).await.map(Some),
                Step::Off => ask(SystemKeysWork::Restore, cx).await.map(Some),
                Step::NoCaptures => {
                    let theirs = match cx.update(|cx| is_replaced(cx)) {
                        true => Ok(true),
                        false => ask(SystemKeysWork::Read, cx).await.map(|it| it.replaced),
                    };
                    match theirs {
                        Ok(true) => ask(SystemKeysWork::Restore, cx).await.map(Some),
                        Ok(false) => Ok(None),
                        Err(why) => Err(why),
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                match done {
                    Ok(status) => this.finish(step, status, cx),
                    Err(why) => this.problem = Some(why),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn finish(&mut self, step: Step, status: Option<SystemShortcuts>, cx: &mut Context<Self>) {
        let settings = preferences(cx).read(cx).settings();
        let is_replaced = settings.is_on(REPLACED);
        let mut values = match step {
            Step::On | Step::Check => {
                let ready = status.as_ref().is_some_and(all_off) && !is_replaced;
                if ready { taken(&settings) } else { Vec::new() }
            }
            Step::Off | Step::NoCaptures if is_replaced => given_back(&settings),
            Step::Off | Step::NoCaptures => Vec::new(),
        };
        if let Step::NoCaptures = step {
            values.push(("capture_enabled".into(), false.into()));
        }
        self.status = status.or(self.status);
        if !values.is_empty() {
            set(values, cx);
        }
    }
}
