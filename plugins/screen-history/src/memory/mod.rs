//! The screen memory: every few seconds, a picture of the window in front
//! and the text read in it on this device, to search later. Only that window
//! is pictured, never the rest of the screen; nothing is kept while the
//! screen is locked, while paused, or of anything excluded.

mod store;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anlg_dictation_core::context::{ContextExclusions, WindowFacts};
use anlg_screen_ocr::{Options, window};
use tokio_util::sync::CancellationToken;

use crate::Error;
use crate::watch::{self, Hold};

pub use store::{Moment, Recap, Usage};
use store::{NewMoment, Store};

const EVERY: Duration = Duration::from_secs(10);
/// Reading one window may take this long.
const READ_WITHIN: Duration = Duration::from_secs(20);
/// The longest side of a kept picture.
const LONGEST: u32 = 1280;
/// Text kept of one window.
const MOST_TEXT: usize = 20_000;
/// A gap this long starts a new moment of the same window.
const SAME_WITHIN_MS: i64 = 60_000;
/// Old moments are looked for this often, counted in pictures taken.
const PRUNE_EVERY: u32 = 60;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPhase {
    #[default]
    Off,
    On,
    /// Nothing is kept for now; `hold` says why.
    Held,
    /// It can't work here; `error` says why.
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStatus {
    pub phase: MemoryPhase,
    pub paused: bool,
    pub hold: Option<Hold>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemorySettings {
    pub enabled: bool,
    pub exclusions: ContextExclusions,
    /// Also keep browsers that don't tell which windows are private.
    pub any_browser: bool,
    /// The languages to read, as BCP 47 tags.
    pub languages: Vec<String>,
    pub keep_days: u32,
    pub most_mb: u32,
}

#[derive(Default)]
struct State {
    settings: MemorySettings,
    status: MemoryStatus,
    run: Option<CancellationToken>,
}

pub struct Memory {
    dir: PathBuf,
    state: Mutex<State>,
    /// The open store, for one caller at a time: deleting everything waits
    /// for a picture being kept, and the other way round.
    store: tokio::sync::Mutex<Option<Store>>,
    changed: Box<dyn Fn() + Send + Sync>,
}

/// The last window kept, to tell whether the next picture is of it still.
struct Last {
    id: i64,
    at: i64,
    app: String,
    title: String,
    sketch: Vec<u8>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The picture in very few greys: two of a window that didn't change much are
/// nearly equal, and only a blinking caret or a clock differs.
fn sketch(picture: &image::RgbaImage) -> Vec<u8> {
    image::imageops::thumbnail(picture, 64, 64)
        .pixels()
        .map(|pixel| {
            let [red, green, blue, _] = pixel.0.map(u32::from);
            ((red * 3 + green * 6 + blue) / 10) as u8
        })
        .collect()
}

/// Whether so little differs that nothing new can be read.
fn alike(one: &[u8], other: &[u8]) -> bool {
    let differing = one
        .iter()
        .zip(other)
        .filter(|(one, other)| one.abs_diff(**other) > 6)
        .count();
    one.len() == other.len() && differing * 200 < one.len()
}

struct Seen {
    picture: image::RgbaImage,
    sketch: Vec<u8>,
}

/// The picture of the window `facts` are about, or `None` when another one
/// came to the front, or this system gives none.
fn picture(facts: &WindowFacts) -> Option<Seen> {
    let front = window::front()?;
    let (told, seen) = (
        facts.title.as_deref().unwrap_or("").trim(),
        front.title.trim(),
    );
    if !told.is_empty() && !seen.is_empty() && told != seen {
        return None;
    }
    let picture = window::picture(&front).ok()?;
    let sketch = sketch(&picture);
    Some(Seen { picture, sketch })
}

fn text(picture: &image::RgbaImage, languages: Vec<String>) -> Result<String, String> {
    let options = Options {
        languages,
        timeout: Some(READ_WITHIN),
    };
    anlg_screen_ocr::recognize(picture, &options)
        .map(|read| read.text().chars().take(MOST_TEXT).collect())
        .map_err(|error| error.to_string())
}

fn jpeg(picture: image::RgbaImage) -> Result<Vec<u8>, String> {
    let (width, height) = picture.dimensions();
    let longest = width.max(height);
    let picture = if longest > LONGEST {
        let size = |side: u32| (side * LONGEST / longest).max(1);
        image::imageops::resize(
            &picture,
            size(width),
            size(height),
            image::imageops::FilterType::Triangle,
        )
    } else {
        picture
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 60)
        .encode_image(&image::DynamicImage::ImageRgba8(picture).into_rgb8())
        .map_err(|error| error.to_string())?;
    Ok(out)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tauri::async_runtime::spawn_blocking(work).await.ok()
}

impl Memory {
    pub fn new(dir: PathBuf, changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            dir,
            state: Mutex::default(),
            store: tokio::sync::Mutex::default(),
            changed: Box::new(changed),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> MemoryStatus {
        self.state().status.clone()
    }

    fn say(&self, run: &CancellationToken, seen: Result<(), Hold>) {
        let mut state = self.state();
        // Paused or turned off meanwhile.
        if run.is_cancelled() || (state.status.paused && seen != Err(Hold::Paused)) {
            return;
        }
        let status = MemoryStatus {
            phase: if seen.is_ok() {
                MemoryPhase::On
            } else {
                MemoryPhase::Held
            },
            hold: seen.err(),
            paused: state.status.paused,
            error: None,
        };
        if state.status == status {
            return;
        }
        state.status = status;
        drop(state);
        (self.changed)();
    }

    pub fn configure(self: &Arc<Self>, settings: MemorySettings) {
        let mut state = self.state();
        let enabled = settings.enabled;
        state.settings = settings;
        if enabled == state.run.is_some() {
            return;
        }
        if let Some(run) = state.run.take() {
            run.cancel();
            state.status = MemoryStatus::default();
        } else {
            let run = CancellationToken::new();
            state.run = Some(run.clone());
            state.status.phase = MemoryPhase::On;
            tauri::async_runtime::spawn(self.clone().keep(run));
        }
        drop(state);
        (self.changed)();
    }

    pub fn set_paused(&self, paused: bool) {
        let mut state = self.state();
        if state.run.is_none() || state.status.paused == paused {
            return;
        }
        state.status.paused = paused;
        state.status.hold = paused.then_some(Hold::Paused);
        state.status.phase = if paused {
            MemoryPhase::Held
        } else {
            MemoryPhase::On
        };
        drop(state);
        (self.changed)();
    }

    async fn keep(self: Arc<Self>, run: CancellationToken) {
        let ready = blocking(|| {
            anlg_screen_ocr::available().map_err(|error| error.to_string())?;
            if window::allowed() {
                Ok(())
            } else {
                Err("Librelog isn't allowed to record the screen.".to_owned())
            }
        })
        .await;
        if let Some(Err(error)) = ready {
            let mut state = self.state();
            if !run.is_cancelled() {
                state.status = MemoryStatus {
                    phase: MemoryPhase::Failed,
                    error: Some(error),
                    ..Default::default()
                };
                drop(state);
                (self.changed)();
            }
            return;
        }
        let mut last = None;
        let mut taken = 0_u32;
        loop {
            match self.once(&run, &mut last).await {
                Ok(seen) => self.say(&run, seen),
                Err(error) => tracing::warn!(%error, "screen memory"),
            }
            if taken.is_multiple_of(PRUNE_EVERY)
                && let Err(error) = self.prune().await
            {
                tracing::warn!(%error, "screen memory retention");
            }
            taken = taken.wrapping_add(1);
            tokio::select! {
                () = run.cancelled() => return,
                () = tokio::time::sleep(EVERY) => {}
            }
        }
    }

    /// Keeps the window in front, if it may be; says why not otherwise.
    async fn once(
        &self,
        run: &CancellationToken,
        last: &mut Option<Last>,
    ) -> Result<Result<(), Hold>, Error> {
        let (settings, paused) = {
            let state = self.state();
            (state.settings.clone(), state.status.paused)
        };
        if paused {
            return Ok(Err(Hold::Paused));
        }
        if let Err(hold) = watch::unlocked().await {
            return Ok(Err(hold));
        }
        let look = watch::look().await;
        if look.own {
            return Ok(Ok(()));
        }
        let facts = match look.for_memory(&settings.exclusions, settings.any_browser) {
            Ok(facts) => facts.clone(),
            Err(hold) => return Ok(Err(hold)),
        };
        let about = facts.clone();
        let Some(seen) = blocking(move || picture(&about)).await.flatten() else {
            return Ok(Ok(()));
        };
        // The same window, still allowed, after the picture as before it.
        if watch::unlocked().await.is_err()
            || watch::look().await.facts.is_none_or(|after| {
                (&after.bundle_id, &after.title, &after.browser_host)
                    != (&facts.bundle_id, &facts.title, &facts.browser_host)
            })
        {
            return Ok(Ok(()));
        }
        let app = facts.app_name.or(facts.bundle_id).unwrap_or_default();
        let title = facts.title.unwrap_or_default();
        let at = now();
        if let Some(last) = last.as_mut().filter(|last| {
            last.app == app
                && last.title == title
                && at - last.at < SAME_WITHIN_MS
                && alike(&last.sketch, &seen.sketch)
        }) {
            last.at = at;
            if let Some(store) = self.store.lock().await.as_ref() {
                store.still(last.id, at).await?;
            }
            return Ok(Ok(()));
        }
        let languages = settings.languages.clone();
        let read = blocking(move || {
            let text = text(&seen.picture, languages)?;
            Ok::<_, String>((text, jpeg(seen.picture)?, seen.sketch))
        })
        .await;
        let (text, jpeg, sketch) = match read {
            Some(Ok(read)) => read,
            Some(Err(error)) => return Err(Error::Memory(error)),
            None => return Ok(Ok(())),
        };
        let mut store = self.store.lock().await;
        // Paused, turned off or excluded while it was read: not kept.
        {
            let state = self.state();
            if run.is_cancelled() || state.status.paused || state.settings != settings {
                return Ok(Ok(()));
            }
        }
        if store.is_none() {
            *store = Some(Store::open(&self.dir).await?);
        }
        if let Some(store) = store.as_ref() {
            let id = store
                .add(NewMoment {
                    at,
                    app: &app,
                    title: &title,
                    site: facts.browser_host.as_deref().unwrap_or_default(),
                    text: &text,
                    jpeg: &jpeg,
                })
                .await?;
            *last = Some(Last {
                id,
                at,
                app,
                title,
                sketch,
            });
        }
        Ok(Ok(()))
    }

    /// Runs `work` on the store, opened when there is one; the default
    /// otherwise. Reading never makes one.
    async fn with<T: Default>(
        &self,
        work: impl AsyncFnOnce(&Store) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut store = self.store.lock().await;
        if store.is_none() {
            if !Store::exists(&self.dir) {
                return Ok(T::default());
            }
            *store = Some(Store::open(&self.dir).await?);
        }
        match store.as_ref() {
            Some(store) => work(store).await,
            None => Ok(T::default()),
        }
    }

    /// Deletes what is too old or too much. Runs while the memory is on, and
    /// whenever its settings change.
    pub async fn prune(&self) -> Result<(), Error> {
        let (days, most_mb) = {
            let settings = &self.state().settings;
            (settings.keep_days, settings.most_mb)
        };
        if days == 0 || most_mb == 0 {
            // Not told yet.
            return Ok(());
        }
        let oldest = now() - i64::from(days) * DAY_MS;
        let first_day = chrono::DateTime::from_timestamp_millis(oldest)
            .unwrap_or_default()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string();
        self.with(async |store| {
            store
                .prune(oldest, &first_day, i64::from(most_mb) * 1024 * 1024)
                .await
        })
        .await
    }

    pub async fn search(&self, words: &str, before: Option<i64>) -> Result<Vec<Moment>, Error> {
        self.with(async |store| store.search(words, before).await)
            .await
    }

    pub async fn between(&self, from: i64, until: i64) -> Result<Vec<Moment>, Error> {
        self.with(async |store| store.between(from, until).await)
            .await
    }

    pub async fn picture(&self, id: i64) -> Result<Option<Vec<u8>>, Error> {
        self.with(async |store| match store.picture(id) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            read => Ok(Some(read?)),
        })
        .await
    }

    pub async fn recap(&self, day: &str) -> Result<Option<Recap>, Error> {
        self.with(async |store| store.recap(day).await).await
    }

    pub async fn save_recap(&self, recap: &Recap) -> Result<(), Error> {
        self.with(async |store| store.save_recap(recap).await).await
    }

    pub async fn usage(&self) -> Result<Usage, Error> {
        self.with(async |store| store.usage().await).await
    }

    pub async fn delete(&self, id: i64) -> Result<(), Error> {
        self.with(async |store| store.delete(id).await).await
    }

    /// Deletes every picture, text and recap.
    pub async fn delete_all(&self) -> Result<(), Error> {
        let mut store = self.store.lock().await;
        match store.take() {
            Some(open) => open.destroy().await,
            None => store::remove_all(&self.dir),
        }
    }

    /// Ends it, for an app that is quitting.
    pub fn stop(&self) {
        if let Some(run) = self.state().run.take() {
            run.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blinking_caret_is_the_same_screen_and_a_new_page_is_not() {
        let mut page = image::RgbaImage::from_pixel(1200, 800, image::Rgba([255; 4]));
        for row in (40..760).step_by(24) {
            for x in 60..900 {
                for y in row..row + 10 {
                    if (x / 7 + row) % 3 != 0 {
                        page.put_pixel(x, y, image::Rgba([20, 20, 20, 255]));
                    }
                }
            }
        }
        let mut caret = page.clone();
        for y in 300..318 {
            caret.put_pixel(950, y, image::Rgba([0, 0, 0, 255]));
        }
        let scrolled = image::imageops::rotate180(&page);
        assert!(alike(&sketch(&page), &sketch(&caret)));
        assert!(!alike(&sketch(&page), &sketch(&scrolled)));
    }
}
