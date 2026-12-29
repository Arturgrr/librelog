//! New versions of the app: finding them in its feed, downloading, checking
//! the signature, and putting them in the place of this one. A package of the
//! system is only told about them. See `plugins/updater2` for the current app.

#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anlg_db_core::Db;
use anlg_managed_policy::Feature;
use anlg_update_files::{self as files, Release};
use anyhow::Context as _;
use futures::{StreamExt as _, channel::mpsc};
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task};
use serde_json::json;

use crate::{
    annotate,
    capture::{self, captures},
    dictation,
    flags::{self, UPDATES},
    i18n::{fill, tr},
    identity::{FEED, VERSION},
    main_window,
    preferences::preferences,
    recorder::{self, recorder},
    store::Store,
    summarizer::summarizer,
    transcriber::transcriber,
};

/// The one of `apps/desktop/src-tauri/tauri.conf.json`: both apps are signed
/// with the same key.
const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDc2QkYwMzg1OTQ2NDgzNDkKUldSSmcyU1VoUU8vZGxFRkRCQkc5T2dMTmhFK2dVR3pQSHo0WnoydVcyek9YajEzM2pEemp1WWwK";
const RELEASES: &str = "https://github.com/Arturgrr/librelog/releases/tag/desktop_v";
const FOLDER: &str = "updates";
const EVERY: Duration = Duration::from_secs(30 * 60);
/// How long the countdown to a restart takes, in seconds.
const COUNTDOWN: u32 = 30;

const LAST_VERSION: &str = "LastSeenVersion";
const LAST_SCHEMA: &str = "LastSeenSchema";
const PREVIOUS_VERSION: &str = "PreviousVersion";
const PREVIOUS_SCHEMA: &str = "PreviousSchema";

/// How this copy was installed.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// One file that is replaced whole.
    AppImage(PathBuf),
    /// The `.app` of a Mac.
    App(PathBuf),
    /// Of the system's packages, or a build that was never installed.
    Package,
}

impl Place {
    fn of_this_app() -> Self {
        let Ok(program) = std::env::current_exe() else {
            return Self::Package;
        };
        let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
        let mounted = std::env::var_os("APPDIR").map(PathBuf::from);
        Self::of(&program, image.as_deref(), mounted.as_deref())
    }

    /// The variables of an AppImage reach the programs that it opens, and this
    /// may be one of them.
    fn of(program: &Path, image: Option<&Path>, mounted: Option<&Path>) -> Self {
        if cfg!(target_os = "macos") {
            let app = program.ancestors().nth(3);
            return app
                .filter(|app| app.extension().is_some_and(|end| end == "app"))
                .map_or(Self::Package, |app| Self::App(app.to_owned()));
        }
        match (image, mounted) {
            (Some(image), Some(mounted)) if program.starts_with(mounted) => {
                Self::AppImage(image.to_owned())
            }
            _ => Self::Package,
        }
    }

    fn replaces_itself(&self) -> bool {
        *self != Self::Package
    }

    /// Installs it, and says what opens the new one.
    fn put(&self, update: &Path) -> Result<PathBuf, files::Error> {
        match self {
            Self::AppImage(app) => files::replace_file(update, app)?,
            Self::App(app) => files::replace_app(update, app)?,
            Self::Package => return Err(files::Error::NoApp),
        }
        Ok(self.program())
    }

    fn program(&self) -> PathBuf {
        match self {
            Self::AppImage(app) | Self::App(app) => app.clone(),
            Self::Package => PathBuf::new(),
        }
    }
}

/// Where versions come from and where they go.
#[derive(Clone)]
pub struct Source {
    pub feed: String,
    pub key: String,
    pub place: Place,
    /// Opens the new version once this one ends.
    pub restart: fn(PathBuf, &mut App),
}

impl Source {
    pub fn of_this_app() -> Self {
        Self {
            feed: FEED.into(),
            key: KEY.into(),
            place: Place::of_this_app(),
            restart: |program, cx| {
                cx.set_restart_path(program);
                cx.restart();
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    None,
    /// Out, and not here yet.
    Available,
    /// From 0 to 1, when the size is known.
    Downloading(Option<f32>),
    Ready,
    Failed(SharedString),
}

/// The version that this one took the place of.
#[derive(Clone, Debug, PartialEq)]
pub struct Previous {
    pub version: String,
    /// Whether it can open the notes as they are now.
    pub opens_the_notes: bool,
}

pub struct Updates {
    source: Source,
    profile: PathBuf,
    status: Status,
    release: Option<Release>,
    checking: bool,
    /// Seconds until it restarts by itself.
    countdown: Option<u32>,
    /// The version whose countdown was stopped.
    not_now: Option<String>,
    hidden: Option<String>,
    previous: Option<Previous>,
    going_back: bool,
    back_failed: Option<SharedString>,
    waiting: Task<()>,
}

struct Installed(Entity<Updates>);

impl Global for Installed {}

pub fn updates(cx: &App) -> Option<Entity<Updates>> {
    Some(cx.try_global::<Installed>()?.0.clone())
}

/// Whether an administrator turned them off.
pub fn are_managed() -> bool {
    anlg_managed_policy::disables(Feature::Updates)
}

fn is_automatic(cx: &App) -> bool {
    !are_managed()
        && preferences(cx)
            .read(cx)
            .settings()
            .is_on("automatic_updates")
}

/// Something that a restart would cut.
fn is_busy(cx: &App) -> bool {
    let records = recorder(cx).read(cx).phase() != recorder::Phase::Idle;
    let captures =
        capture::available() && captures(cx).read(cx).phase() != anlg_capture_runtime::Phase::Idle;
    let annotates = annotate::available()
        && annotate::annotate(cx).read(cx).phase() != anlg_annotate_runtime::Phase::Idle;
    let status = dictation::dictation(cx);
    let status = status.read(cx).status();
    let dictates = status.capture.is_some() || !status.jobs.is_empty();
    records
        || captures
        || annotates
        || dictates
        || transcriber(cx).read(cx).is_working()
        || summarizer(cx).read(cx).is_writing()
}

fn folder(profile: &Path) -> PathBuf {
    profile.join(FOLDER)
}

/// The signature that a download was checked with, to check it again before it
/// is installed.
fn signature_of(update: &Path) -> PathBuf {
    update.with_extension("sig")
}

/// Puts a downloaded version in the place of this one. It is tried once.
fn put(source: &Source, profile: &Path, version: &str) -> Result<PathBuf, files::Error> {
    let folder = folder(profile);
    let update = files::cache_file(&folder, version).ok_or(files::Error::NoApp)?;
    let signature = std::fs::read_to_string(signature_of(&update))?;
    let checked = std::fs::read(&update)
        .map_err(files::Error::from)
        .and_then(|bytes| files::verify_signature(&bytes, &signature, &source.key));
    let done = checked.and_then(|()| source.place.put(&update));
    files::prune(&folder, None);
    done
}

/// Installs what the last run downloaded, and opens it. Whether it did.
pub fn install_waiting(source: &Source, cx: &mut App) -> bool {
    let Some(program) = put_waiting(source, cx) else {
        return false;
    };
    (source.restart)(program, cx);
    true
}

fn put_waiting(source: &Source, cx: &App) -> Option<PathBuf> {
    if !source.place.replaces_itself() || !is_automatic(cx) || is_busy(cx) {
        return None;
    }
    let profile = cx.global::<Store>().profile();
    let version = files::newest_cached(&folder(profile), VERSION)?;
    match put(source, profile, &version) {
        Ok(program) => {
            tracing::info!(version, "installed an update");
            Some(program)
        }
        Err(error) => {
            tracing::error!(%error, version, "could not install an update");
            None
        }
    }
}

/// The newest change of the database, and the oldest version of it that a build
/// has to know to open it.
async fn schema(db: &Db) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "SELECT COALESCE((SELECT MAX(version) FROM _sqlx_migrations WHERE success = 1), 0),
                COALESCE((SELECT min_supported_version FROM _anlg_schema_compat WHERE id = 0), 0)",
    )
    .fetch_one(db.pool())
    .await
}

/// Keeps which version this one took the place of, and says it.
fn remember(profile: &Path, applied: i64, floor: i64) -> anyhow::Result<Option<Previous>> {
    let last: Option<String> = flags::get_in(profile, UPDATES, LAST_VERSION);
    if let Some(last) = last.filter(|last| last != VERSION && !last.is_empty()) {
        // After going back, the newer one is an update and not a way back.
        let (version, schema) = if files::is_older(&last, VERSION) {
            let schema: Option<i64> = flags::get_in(profile, UPDATES, LAST_SCHEMA);
            (last, schema)
        } else {
            Default::default()
        };
        flags::set_in(
            profile,
            UPDATES,
            [
                (PREVIOUS_VERSION, json!(version)),
                (PREVIOUS_SCHEMA, json!(schema)),
            ],
        )?;
    }
    flags::set_in(
        profile,
        UPDATES,
        [
            (LAST_VERSION, json!(VERSION)),
            (LAST_SCHEMA, json!(applied)),
        ],
    )?;
    let version: Option<String> = flags::get_in(profile, UPDATES, PREVIOUS_VERSION);
    let schema: Option<i64> = flags::get_in(profile, UPDATES, PREVIOUS_SCHEMA);
    Ok(version
        .filter(|version| files::is_older(version, VERSION))
        .map(|version| Previous {
            version,
            opens_the_notes: floor <= schema.unwrap_or_default(),
        }))
}

pub fn install(source: Source, cx: &mut App) {
    let store = cx.global::<Store>().clone();
    let profile = store.profile().to_owned();
    let previous = store
        .block_on(|db| async move { schema(&db).await })
        .map_err(anyhow::Error::from)
        .and_then(|(applied, floor)| remember(&profile, applied, floor))
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "the version before this one is not known");
            None
        });
    let previous = previous.filter(|_| source.place.replaces_itself() && !are_managed());
    let updates = cx.new(|cx| {
        if !cfg!(debug_assertions) {
            cx.spawn(async move |this, cx| {
                loop {
                    let looked = this.update(cx, |this: &mut Updates, cx| this.look(cx));
                    let Ok(looked) = looked else {
                        return;
                    };
                    looked.await;
                    cx.background_executor().timer(EVERY).await;
                }
            })
            .detach();
        }
        let on_quit = source.clone();
        cx.on_app_quit(move |_: &mut Updates, cx| {
            put_waiting(&on_quit, cx);
            async {}
        })
        .detach();
        Updates {
            source,
            profile,
            status: Status::None,
            release: None,
            checking: false,
            countdown: None,
            not_now: None,
            hidden: None,
            previous,
            going_back: false,
            back_failed: None,
            waiting: Task::ready(()),
        }
    });
    cx.set_global(Installed(updates));
}

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(client_builder().timeout(Duration::from_secs(30)).build()?)
}

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::ClientBuilder::new().user_agent(concat!("librelog-native/", env!("LIBRELOG_VERSION")))
}

fn platform() -> String {
    let system = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    format!("{system}-{}", std::env::consts::ARCH)
}

/// The version of a feed for this computer.
async fn read(feed: String) -> anyhow::Result<Option<Release>> {
    Ok(files::latest(&client()?, &feed, &platform()).await?)
}

/// Downloads a version, unless it is here already, and checks it.
async fn fetch(
    release: Release,
    key: String,
    folder: PathBuf,
    tell: mpsc::UnboundedSender<Option<f32>>,
) -> anyhow::Result<()> {
    let update = files::cache_file(&folder, &release.version).context("not a version")?;
    if update.exists() && signature_of(&update).exists() {
        return Ok(());
    }
    let mut done = 0;
    files::download_to_path(
        client_builder(),
        &release.url.parse()?,
        &Default::default(),
        &release.signature,
        &key,
        &update,
        |more, total| {
            done += more;
            let share = total.map(|total| done as f32 / total.max(1) as f32);
            let _ = tell.unbounded_send(share);
        },
    )
    .await?;
    tokio::fs::write(signature_of(&update), &release.signature).await?;
    Ok(())
}

impl Updates {
    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn version(&self) -> Option<&str> {
        Some(&self.release.as_ref()?.version)
    }

    pub fn is_checking(&self) -> bool {
        self.checking
    }

    pub fn countdown(&self) -> Option<u32> {
        self.countdown
    }

    pub fn replaces_itself(&self) -> bool {
        self.source.place.replaces_itself()
    }

    pub fn previous(&self) -> Option<&Previous> {
        self.previous.as_ref()
    }

    pub fn is_going_back(&self) -> bool {
        self.going_back
    }

    pub fn back_failed(&self) -> Option<&SharedString> {
        self.back_failed.as_ref()
    }

    /// Whether there is something to show that was not put away.
    pub fn is_shown(&self) -> bool {
        self.status != Status::None && self.hidden.as_deref() != self.version()
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.hidden = self.version().map(str::to_owned);
        cx.notify();
    }

    /// Checks by itself, and downloads what is new.
    fn look(&mut self, cx: &mut Context<Self>) -> Task<()> {
        if !is_automatic(cx) || recorder(cx).read(cx).phase() != recorder::Phase::Idle {
            return Task::ready(());
        }
        let checked = self.check(cx);
        cx.spawn(async move |this, cx| {
            match checked.await {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    tracing::warn!(%error, "could not look for a new version");
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if this.status == Status::Available && this.replaces_itself() {
                    this.download(cx);
                }
            });
        })
    }

    /// Asks the feed. Whether a newer version is out.
    pub fn check(&mut self, cx: &mut Context<Self>) -> Task<anyhow::Result<bool>> {
        if are_managed() {
            return Task::ready(Ok(false));
        }
        self.checking = true;
        cx.notify();
        let feed = self.source.feed.clone();
        let asked = cx.global::<Store>().runtime().spawn(read(feed));
        cx.spawn(async move |this, cx| {
            let found = asked.await.map_err(anyhow::Error::from).flatten();
            this.update(cx, |this, cx| {
                this.checking = false;
                cx.notify();
                Ok(this.found(found?))
            })?
        })
    }

    fn found(&mut self, release: Option<Release>) -> bool {
        // What is on its way is not replaced under it.
        if matches!(self.status, Status::Downloading(_)) {
            return true;
        }
        let newer = release.filter(|release| files::is_older(VERSION, &release.version));
        let folder = folder(&self.profile);
        let Some(release) = newer else {
            files::prune(&folder, None);
            self.release = None;
            self.status = Status::None;
            return false;
        };
        files::prune(&folder, Some(&release.version));
        let here = files::cache_file(&folder, &release.version)
            .is_some_and(|update| update.exists() && signature_of(&update).exists());
        self.status = if here && self.replaces_itself() {
            Status::Ready
        } else {
            Status::Available
        };
        self.release = Some(release);
        true
    }

    /// Downloads it, or opens the page of the package.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.release.clone() else {
            return;
        };
        if !self.replaces_itself() {
            cx.open_url(&format!("{RELEASES}{}", release.version));
            return;
        }
        if matches!(self.status, Status::Downloading(_)) {
            return;
        }
        self.status = Status::Downloading(None);
        cx.notify();
        let fetched = self.fetch(release, cx);
        cx.spawn(async move |this, cx| {
            let fetched = fetched.await;
            let _ = this.update(cx, |this, cx| {
                this.status = match fetched {
                    Ok(()) => Status::Ready,
                    Err(error) => {
                        tracing::error!(%error, "could not download the update");
                        Status::Failed(fill(
                            tr("Failed to download update: {error}"),
                            "error",
                            &error.to_string(),
                        ))
                    }
                };
                if this.status == Status::Ready {
                    this.wait_to_restart(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn fetch(&self, release: Release, cx: &mut Context<Self>) -> Task<anyhow::Result<()>> {
        let (tell, mut steps) = mpsc::unbounded();
        let work = cx.global::<Store>().runtime().spawn(fetch(
            release,
            self.source.key.clone(),
            folder(&self.profile),
            tell,
        ));
        cx.spawn(async move |this, cx| {
            while let Some(done) = steps.next().await {
                let _ = this.update(cx, |this, cx| {
                    if let Status::Downloading(shown) = &mut this.status {
                        *shown = done;
                    }
                    cx.notify();
                });
            }
            work.await.map_err(anyhow::Error::from).flatten()
        })
    }

    /// With the setting on, counts down to a restart whenever nothing would be
    /// cut by it.
    fn wait_to_restart(&mut self, cx: &mut Context<Self>) {
        self.waiting = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let goes_on = this.update(cx, |this, cx| this.count_down(cx));
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        });
    }

    fn count_down(&mut self, cx: &mut Context<Self>) -> bool {
        if self.status != Status::Ready {
            self.countdown = None;
            return false;
        }
        let wanted = is_automatic(cx)
            && preferences(cx)
                .read(cx)
                .settings()
                .is_on("restart_to_update")
            && self.not_now.as_deref() != self.version()
            && !is_busy(cx);
        let left = match (wanted, self.countdown) {
            (false, _) => None,
            (true, None) => Some(COUNTDOWN),
            (true, Some(left)) => Some(left.saturating_sub(1)),
        };
        if left != self.countdown {
            self.countdown = left;
            cx.notify();
        }
        if left == Some(0) {
            self.countdown = None;
            self.restart(cx);
            return false;
        }
        true
    }

    /// Stops the countdown of this version.
    pub fn not_now(&mut self, cx: &mut Context<Self>) {
        self.not_now = self.version().map(str::to_owned);
        self.countdown = None;
        cx.notify();
    }

    /// Installs what was downloaded and opens it.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.version().map(str::to_owned) else {
            return;
        };
        if self.status != Status::Ready {
            return;
        }
        if recorder(cx).read(cx).phase() != recorder::Phase::Idle {
            self.failed(tr("Stop the recording first.").as_ref(), cx);
            return;
        }
        match put(&self.source, &self.profile, &version) {
            Ok(program) => (self.source.restart)(program, cx),
            Err(error) => self.failed(&error.to_string(), cx),
        }
    }

    fn failed(&mut self, why: &str, cx: &mut Context<Self>) {
        self.status = Status::Failed(fill(tr("Failed to install update: {error}"), "error", why));
        cx.notify();
    }

    /// Checks because someone asked, and says what it found.
    pub fn check_and_say(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.hidden = None;
        let checked = self.check(cx);
        cx.spawn(async move |_, cx| {
            let (text, failed) = match checked.await {
                Ok(true) => return,
                Ok(false) => (tr("There are currently no updates available."), false),
                Err(error) => {
                    let text = tr("Failed to check for updates: {error}");
                    (fill(text, "error", &error.to_string()), true)
                }
            };
            cx.update(|cx| {
                main_window::show(move |shell, _, cx| shell.say(text, failed, cx), cx);
            });
        })
        .detach();
    }

    /// Reinstalls the version that this one took the place of, from its own
    /// release.
    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(previous) = self.previous.clone().filter(|it| it.opens_the_notes) else {
            return;
        };
        if self.going_back {
            return;
        }
        self.going_back = true;
        self.back_failed = None;
        cx.notify();
        let version = previous.version;
        let feed = files::of_version(&self.source.feed, &version);
        let asked = cx.global::<Store>().runtime().spawn({
            let version = version.clone();
            async move {
                let feed = feed.context("this build has no list of versions")?;
                read(feed)
                    .await?
                    .filter(|release| release.version == version)
                    .with_context(|| format!("{version} is not in its release"))
            }
        });
        cx.spawn(async move |this, cx| {
            let fetched = async {
                let release = asked.await??;
                this.update(cx, |this, cx| this.fetch(release, cx))?.await
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.going_back = false;
                let is_recording = recorder(cx).read(cx).phase() != recorder::Phase::Idle;
                let done = match fetched {
                    Ok(()) if is_recording => Err(tr("Stop the recording first.")),
                    Ok(()) => put(&this.source, &this.profile, &version)
                        .map_err(|error| error.to_string().into()),
                    Err(error) => Err(format!("{error:#}").into()),
                };
                match done {
                    Ok(program) => (this.source.restart)(program, cx),
                    Err(why) => this.back_failed = Some(why),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
