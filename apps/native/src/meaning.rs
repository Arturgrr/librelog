//! Search by meaning: its model, its index and what it finds.

#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;

use std::{path::PathBuf, sync::Arc};

use anlg_semantic_index::{
    Config, DownloadStatus, Host, MULTILINGUAL_E5_SMALL, SemanticIndexStatus, load_model,
};
pub use anlg_semantic_index::{
    Embed, Load, ModelFile, ModelSpec, SemanticIndex, SemanticSearchInput, SemanticSearchPage,
    Status,
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task};

use crate::{
    models::{models_of_current_apps, save},
    preferences::preferences,
    store::Store,
};

pub const SETTING: &str = "semantic_search";

/// The model and what loads it.
pub struct Engine {
    pub model: &'static ModelSpec,
    pub load: Load,
    /// Folders of models of the current app.
    pub shared: Vec<PathBuf>,
}

impl Engine {
    pub fn of_the_computer() -> Self {
        Self {
            model: &MULTILINGUAL_E5_SMALL,
            load: Arc::new(load_model),
            shared: dirs::data_dir()
                .map(|data| models_of_current_apps(&data))
                .unwrap_or_default(),
        }
    }
}

enum News {
    Download(DownloadStatus),
    Index(bool, SemanticIndexStatus),
}

struct Teller(UnboundedSender<News>);

impl Host for Teller {
    fn download_progress(&self, status: DownloadStatus) {
        let _ = self.0.unbounded_send(News::Download(status));
    }

    fn index_progress(&self, indexing: bool, index: SemanticIndexStatus) {
        let _ = self.0.unbounded_send(News::Index(indexing, index));
    }
}

pub struct Meaning {
    index: SemanticIndex,
    status: Option<Status>,
    /// How much of the model is here, in hundredths, while it downloads.
    percent: Option<u8>,
    failure: Option<SharedString>,
    refresh: Task<()>,
    work: Task<()>,
    _news: Task<()>,
}

struct Installed(Entity<Meaning>);

impl Global for Installed {}

/// Nothing where it was not installed.
pub fn meaning(cx: &App) -> Option<Entity<Meaning>> {
    cx.try_global::<Installed>().map(|it| it.0.clone())
}

pub fn install(engine: Engine, cx: &mut App) {
    let store = cx.global::<Store>();
    let (sender, mut news) = unbounded();
    let config = Config {
        db: store.db(),
        models_base: store.profile().join("models"),
        shared_models_bases: engine.shared,
        model: engine.model,
        load: engine.load,
    };
    let index = SemanticIndex::new(config, Arc::new(Teller(sender)));
    let runs = index.clone();
    drop(store.spawn(move |_| async move { runs.run().await }));
    let meaning = cx.new(|cx| {
        let mut this = Meaning {
            index,
            status: None,
            percent: None,
            failure: None,
            refresh: Task::ready(()),
            work: Task::ready(()),
            _news: cx.spawn(async move |this, cx| {
                while let Some(news) = news.next().await {
                    let told = this.update(cx, |this: &mut Meaning, cx| this.heard(news, cx));
                    if told.is_err() {
                        return;
                    }
                }
            }),
        };
        this.reload(cx);
        this
    });
    cx.set_global(Installed(meaning));
}

impl Meaning {
    pub fn index(&self) -> &SemanticIndex {
        &self.index
    }

    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub fn percent(&self) -> Option<u8> {
        self.percent
    }

    pub fn failure(&self) -> Option<&SharedString> {
        self.failure.as_ref()
    }

    /// It is on, and the model is in place.
    pub fn is_ready(&self, cx: &App) -> bool {
        preferences(cx).read(cx).settings().is_on(SETTING)
            && self.status.as_ref().is_some_and(|it| it.downloaded)
    }

    fn heard(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Download(DownloadStatus::Downloading(percent)) => {
                self.failure = None;
                self.percent = Some(percent);
            }
            News::Download(DownloadStatus::Completed) => {
                self.percent = None;
                self.reload(cx);
            }
            News::Download(DownloadStatus::Failed(why)) => {
                self.percent = None;
                self.failure = Some(why.into());
                self.reload(cx);
            }
            News::Index(indexing, index) => {
                if let Some(status) = &mut self.status {
                    status.indexing = indexing;
                    status.index = index;
                }
            }
        }
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let index = self.index.clone();
        let status = cx
            .global::<Store>()
            .spawn(move |_| async move { index.status().await });
        self.refresh = cx.spawn(async move |this, cx| {
            let status = status.await;
            let _ = this.update(cx, |this, cx| {
                match status {
                    Ok(Ok(status)) => this.status = Some(status),
                    failed => tracing::error!(?failed, "could not look for the model of meaning"),
                }
                cx.notify();
            });
        });
    }

    /// Turning it on downloads the model when it isn't here.
    pub fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        save(vec![(SETTING.into(), on.into())], cx);
        let missing = self
            .status
            .as_ref()
            .is_some_and(|it| !it.downloaded && !it.downloading);
        if on && missing {
            self.download(cx);
        }
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        self.failure = None;
        let index = self.index.clone();
        let begun = cx
            .global::<Store>()
            .spawn(move |_| async move { index.download().await });
        self.work = cx.spawn(async move |this, cx| {
            let begun = begun.await;
            let _ = this.update(cx, |this, cx| {
                match begun {
                    Ok(Ok(())) => {}
                    Ok(Err(why)) => this.failure = Some(why.into()),
                    Err(error) => this.failure = Some(error.to_string().into()),
                }
                this.reload(cx);
            });
        });
        cx.notify();
    }

    /// Takes the model and the index away, and turns the search off. Says
    /// whether it could.
    pub fn delete(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let index = self.index.clone();
        let deleted = cx
            .global::<Store>()
            .spawn(move |_| async move { index.delete().await });
        cx.spawn(async move |this, cx| {
            let deleted = deleted.await;
            this.update(cx, |this, cx| {
                this.percent = None;
                this.reload(cx);
                match deleted {
                    Ok(Ok(())) => {
                        save(vec![(SETTING.into(), false.into())], cx);
                        true
                    }
                    failed => {
                        tracing::error!(?failed, "could not delete the model of meaning");
                        false
                    }
                }
            })
            .unwrap_or(false)
        })
    }
}
