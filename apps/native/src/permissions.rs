//! What the system lets the app do, followed while a screen shows it.

use std::{
    collections::{BTreeSet, HashMap},
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

use anlg_annotate_runtime::ScreenAccess;
use anlg_audio::AudioProvider;
pub use anlg_permissions::{Permission, PermissionStatus};
use futures::{FutureExt as _, channel::oneshot, future::BoxFuture};
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task};

use crate::{annotate, dictation::words::in_language, i18n::tr};

const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// macOS still says no for a moment after the person allows it.
const GRACE: Duration = Duration::from_secs(1);

pub type Answer<T> = BoxFuture<'static, Result<T, String>>;

/// The system that gives the permissions. What fails says why in English.
pub trait System: Send + Sync {
    fn check(&self, permission: Permission) -> Answer<PermissionStatus>;
    /// Ends once the person answers.
    fn request(&self, permission: Permission) -> Answer<()>;
    /// Shows where the person allows it.
    fn open(&self, permission: Permission) -> Answer<()>;
    /// Takes away the help over the settings of the system.
    fn close_help(&self);
}

/// Must only be used by the running app: on macOS it waits for the main thread.
pub struct ThisSystem(pub Arc<dyn AudioProvider>);

fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> anlg_permissions::Result<T> + Send + 'static,
) -> Answer<T> {
    let (sender, answer) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work().map_err(|error| error.to_string()));
    });
    async move { answer.await.map_err(|error| error.to_string())? }.boxed()
}

impl System for ThisSystem {
    fn check(&self, permission: Permission) -> Answer<PermissionStatus> {
        let audio = self.0.clone();
        blocking(move || anlg_permissions::check(permission, Some(audio.as_ref())))
    }

    fn request(&self, permission: Permission) -> Answer<()> {
        let audio = self.0.clone();
        blocking(move || anlg_permissions::request(permission, Some(audio.as_ref())))
    }

    fn open(&self, permission: Permission) -> Answer<()> {
        blocking(move || anlg_permissions::open(permission))
    }

    fn close_help(&self) {
        anlg_permissions::close_assistant();
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    /// Nothing until it is first read.
    pub status: Option<PermissionStatus>,
    /// The person is being asked.
    pub asking: bool,
    pub problem: Option<SharedString>,
}

impl Known {
    pub fn is_given(&self) -> bool {
        self.status == Some(PermissionStatus::Authorized)
    }
}

pub struct Permissions {
    system: Option<Arc<dyn System>>,
    known: HashMap<Permission, Known>,
    /// Said to be given until then, whatever is read.
    given_until: HashMap<Permission, Instant>,
    screen: Option<ScreenAccess>,
    shown: Vec<(BTreeSet<&'static str>, Weak<()>)>,
    watch: Task<()>,
}

struct Installed(Entity<Permissions>);

impl Global for Installed {}

/// Where nothing was installed, they are never known.
pub fn permissions(cx: &mut App) -> Entity<Permissions> {
    if cx.try_global::<Installed>().is_none() {
        let none = cx.new(|_| Permissions::of(None));
        cx.set_global(Installed(none));
    }
    cx.global::<Installed>().0.clone()
}

pub fn install(system: Arc<dyn System>, cx: &mut App) {
    let permissions = cx.new(|_| Permissions::of(Some(system)));
    cx.set_global(Installed(permissions));
}

const WATCHED: [(&str, Permission); 3] = [
    ("microphone", Permission::Microphone),
    ("system-audio", Permission::SystemAudio),
    ("accessibility", Permission::Accessibility),
];
const SCREEN: &str = "screen";

/// Only macOS has one for the screen that can be asked about.
pub fn asks_for_screen() -> bool {
    cfg!(target_os = "macos") && annotate::available()
}

impl Permissions {
    fn of(system: Option<Arc<dyn System>>) -> Self {
        Self {
            system,
            known: HashMap::new(),
            given_until: HashMap::new(),
            screen: None,
            shown: Vec::new(),
            watch: Task::ready(()),
        }
    }

    pub fn get(&self, permission: Permission) -> Known {
        self.known.get(&permission).cloned().unwrap_or_default()
    }

    /// Looks once, for what no screen shows.
    pub fn check(&self, permission: Permission, cx: &App) -> Task<bool> {
        let Some(system) = &self.system else {
            return Task::ready(false);
        };
        let read = system.check(permission);
        cx.background_executor()
            .spawn(async move { matches!(read.await, Ok(PermissionStatus::Authorized)) })
    }

    pub fn screen(&self) -> Option<ScreenAccess> {
        self.screen
    }

    /// Reads these every second while what this gives is kept. `screen` too when
    /// it is asked for: reading it can make macOS ask the person.
    pub fn show(&mut self, which: &[Permission], screen: bool, cx: &mut Context<Self>) -> Rc<()> {
        let shown = Rc::new(());
        let mut names: BTreeSet<_> = WATCHED
            .iter()
            .filter(|(_, permission)| which.contains(permission))
            .map(|(name, _)| *name)
            .collect();
        if screen {
            names.insert(SCREEN);
        }
        self.shown.push((names, Rc::downgrade(&shown)));
        self.watch = cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(read)) = this.update(cx, |this, cx| this.look(cx)) else {
                    return;
                };
                read.await;
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        });
        shown
    }

    /// Nothing when no screen shows them any more.
    fn look(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        self.shown.retain(|(_, shown)| shown.strong_count() > 0);
        if self.shown.is_empty() {
            return None;
        }
        let system = self.system.clone()?;
        let wanted: BTreeSet<_> = self
            .shown
            .iter()
            .flat_map(|(names, _)| names)
            .copied()
            .collect();
        let reads: Vec<_> = WATCHED
            .iter()
            .filter(|(name, _)| wanted.contains(name))
            .map(|(_, permission)| (*permission, system.check(*permission)))
            .collect();
        let screen = wanted
            .contains(SCREEN)
            .then(|| annotate::annotate(cx).read(cx).outside().screen_access());
        Some(cx.spawn(async move |this, cx| {
            for (permission, read) in reads {
                let read = read.await;
                let _ = this.update(cx, |this, cx| this.read(permission, read, cx));
            }
            if let Some(screen) = screen {
                let screen = screen.await;
                let _ = this.update(cx, |this, cx| {
                    this.screen = Some(screen.unwrap_or(ScreenAccess::Denied));
                    cx.notify();
                });
            }
        }))
    }

    fn read(
        &mut self,
        permission: Permission,
        read: Result<PermissionStatus, String>,
        cx: &mut Context<Self>,
    ) {
        let known = self.known.entry(permission).or_default();
        let before = known.clone();
        let is_new = self
            .given_until
            .get(&permission)
            .is_some_and(|until| Instant::now() < *until);
        known.status = Some(match &read {
            _ if is_new => PermissionStatus::Authorized,
            Ok(status) => *status,
            Err(_) => PermissionStatus::Denied,
        });
        if known.is_given() {
            known.problem = None;
        } else if let Err(why) = read {
            known.problem = Some(in_language(&why));
        }
        if *known != before {
            cx.notify();
        }
    }

    pub fn request(&mut self, permission: Permission, cx: &mut Context<Self>) {
        let Some(system) = &self.system else {
            return;
        };
        let known = self.known.entry(permission).or_default();
        if std::mem::replace(&mut known.asking, true) {
            return;
        }
        known.problem = None;
        let asked = system.request(permission);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                let known = this.known.entry(permission).or_default();
                known.asking = false;
                match answer {
                    // What was heard is the proof, whatever macOS says yet.
                    Ok(()) if permission == Permission::SystemAudio => {
                        known.status = Some(PermissionStatus::Authorized);
                        this.given_until.insert(permission, Instant::now() + GRACE);
                    }
                    Ok(()) => {}
                    Err(why) => known.problem = Some(in_language(&why)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn open(&self, permission: Permission, cx: &mut Context<Self>) {
        let Some(system) = &self.system else {
            return;
        };
        let opened = system.open(permission);
        cx.spawn(async move |this, cx| {
            if let Err(why) = opened.await {
                let _ = this.update(cx, |this, cx| {
                    let known = this.known.entry(permission).or_default();
                    known.problem = Some(in_language(&why));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Asks for what the person was not asked yet, and shows where to allow what
    /// they refused.
    pub fn act(&mut self, permission: Permission, cx: &mut Context<Self>) {
        let status = self.get(permission).status;
        let opens = is_added_by_hand(permission)
            || (cfg!(target_os = "macos") && status == Some(PermissionStatus::Denied));
        if opens {
            self.open(permission, cx);
        } else {
            self.request(permission, cx);
        }
    }

    pub fn act_on_screen(&mut self, cx: &mut Context<Self>) {
        let outside = annotate::annotate(cx).read(cx).outside();
        let asked = if self.screen == Some(ScreenAccess::NotDetermined) {
            outside.ask_for_screen()
        } else {
            outside.open_screen_settings()
        };
        cx.spawn(async move |_, _| {
            if let Err(error) = asked.await {
                tracing::warn!(error, "could not ask to see the screen");
            }
        })
        .detach();
    }

    pub fn close_help(&self) {
        if let Some(system) = &self.system {
            system.close_help();
        }
    }
}

/// macOS has a list for it, where the person adds the app.
pub fn is_added_by_hand(permission: Permission) -> bool {
    cfg!(target_os = "macos") && permission.settings_guidance().is_assisted()
}

/// The words of the help over the settings of macOS.
pub fn translate_help() {
    anlg_permissions::set_labels(anlg_permissions::AssistantLabels {
        allow_accessibility: tr("Allow Accessibility").into(),
        drag_hint: tr("Drag the app below into the list above.").into(),
        dismiss: tr("Dismiss").into(),
    });
}
