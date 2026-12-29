use std::{
    collections::HashSet,
    io::{self, BufRead as _, BufReader, Write as _},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anlg_dictation_engine::wake::Recognize;
use anlg_file::ProxyMode;
use anlg_local_llm::{Endpoint, LlmError, LlmModel, LocalLlm, RuntimeStatus};
use anlg_local_stt_engine::{
    CustomSttModelFormat, CustomSttModelInfo, FoundSttModel, GgufModel, LocalModel,
    SUPPORTED_MODELS, SttDevice, stt_model_info,
};
use anlg_model_downloader::{
    DownloadStatus, DownloadableModel, Error, ModelDownloadManager, ModelDownloaderRuntime,
    sha256_hex,
};
use futures::{FutureExt as _, channel::mpsc::UnboundedSender, future::BoxFuture};
use serde_json::json;
use tokio::runtime::Handle;

use super::{Catalog, Computer, For, LocalSpeech, Model, News, Served, SpeechEntry, TextEntry};
use crate::store::Store;

pub const SPEECH: LocalModel = LocalModel::Gguf(GgufModel::WhisperTiny);
pub const TEXT: LlmModel = LlmModel::Qwen3_4B;

/// What a made up computer has and what was done to it.
#[derive(Default)]
pub struct Shelf {
    /// Where the files come from, and what they should be.
    pub files: String,
    pub sha256: String,
    pub here: HashSet<Model>,
    /// The ones that belong to the current app.
    pub shared: HashSet<Model>,
    /// The servers that answer for all the models.
    pub speech: Option<String>,
    /// What the small model hears each time.
    pub phrase: Option<String>,
    pub text: Option<(String, u32)>,
    pub served: Vec<(For, LocalSpeech)>,
    pub written_with: Vec<LlmModel>,
    pub held: usize,
    pub let_go: usize,
    pub restarted: usize,
    pub devices: Vec<SttDevice>,
    pub forgiven: usize,
    pub found: Vec<FoundSttModel>,
    pub adopted: Vec<PathBuf>,
    pub closed: bool,
}

/// A computer whose models are a few bytes and that runs none of them.
#[derive(Clone, Default)]
pub struct FakeComputer {
    shelf: Arc<Mutex<Shelf>>,
    downloads: Arc<Mutex<Option<ModelDownloadManager<Made>>>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A model that comes from a made up server.
#[derive(Clone)]
struct Made {
    model: Model,
    files: String,
    sha256: String,
}

impl Made {
    fn name(&self) -> String {
        self.model.names().1
    }
}

impl DownloadableModel for Made {
    fn download_key(&self) -> String {
        self.name()
    }

    fn download_url(&self) -> Option<String> {
        Some(format!("{}/{}", self.files, self.name()))
    }

    fn download_sha256(&self) -> Option<String> {
        Some(self.sha256.clone())
    }

    fn download_destination(&self, base: &Path) -> PathBuf {
        base.join(self.name())
    }

    fn is_downloaded(&self, base: &Path) -> Result<bool, Error> {
        Ok(self.download_destination(base).is_file())
    }

    fn finalize_download(&self, _: &Path, _: &Path) -> Result<(), Error> {
        Ok(())
    }

    fn delete_downloaded(&self, base: &Path) -> Result<(), Error> {
        std::fs::remove_file(self.download_destination(base))
            .map_err(|error| Error::OperationFailed(error.to_string()))
    }
}

struct Host {
    base: PathBuf,
    shelf: Arc<Mutex<Shelf>>,
    news: UnboundedSender<News>,
}

impl ModelDownloaderRuntime<Made> for Host {
    fn models_base(&self) -> Result<PathBuf, Error> {
        Ok(self.base.clone())
    }

    fn emit_progress(&self, made: &Made, status: DownloadStatus) {
        if status == DownloadStatus::Completed {
            lock(&self.shelf).here.insert(made.model.clone());
        }
        let news = News::Download(made.model.clone(), status);
        let _ = self.news.unbounded_send(news);
    }
}

impl FakeComputer {
    /// For [`super::install`].
    pub fn found(
        &self,
    ) -> impl FnOnce(&Store, Arc<AtomicBool>, UnboundedSender<News>, Handle) -> Arc<dyn Computer> + use<>
    {
        let this = self.clone();
        move |store, _, news, runtime| {
            let host = Host {
                base: store.profile().join("models"),
                shelf: this.shelf.clone(),
                news,
            };
            *lock(&this.downloads) = Some(ModelDownloadManager::new(Arc::new(host)));
            Arc::new(Running { this, runtime })
        }
    }

    pub fn shelf(&self) -> MutexGuard<'_, Shelf> {
        lock(&self.shelf)
    }

    fn made(&self, model: Model) -> Made {
        let shelf = self.shelf();
        Made {
            model,
            files: shelf.files.clone(),
            sha256: shelf.sha256.clone(),
        }
    }

    fn manager(&self) -> ModelDownloadManager<Made> {
        lock(&self.downloads).clone().expect("it was installed")
    }

    fn catalog(&self) -> Catalog {
        let shelf = self.shelf();
        let speech = SUPPORTED_MODELS
            .iter()
            .filter(|model| matches!(model, LocalModel::Gguf(_)))
            .map(|model| SpeechEntry {
                downloaded: shelf.here.contains(&Model::Speech(model.clone())),
                shared: shelf.shared.contains(&Model::Speech(model.clone())),
                info: Arc::new(stt_model_info(model)),
            })
            .collect();
        let text = LocalLlm::entries(16 << 30)
            .into_iter()
            .map(|mut entry| {
                let model = Model::Text(entry.id);
                entry.downloaded = shelf.here.contains(&model);
                TextEntry {
                    shared: shelf.shared.contains(&model),
                    info: Arc::new(entry),
                }
            })
            .collect();
        Catalog {
            speech,
            text,
            text_runtime: Some(RuntimeStatus {
                available: true,
                reason: None,
                total_memory_bytes: 16 << 30,
            }),
            devices: shelf.devices.clone(),
        }
    }
}

impl gpui::Global for FakeComputer {}

struct Running {
    this: FakeComputer,
    runtime: Handle,
}

impl Running {
    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> BoxFuture<'static, T> {
        let work = self.runtime.spawn(work);
        async move { work.await.expect("it doesn't panic") }.boxed()
    }
}

impl Computer for Running {
    fn catalog(&self) -> BoxFuture<'static, Catalog> {
        std::future::ready(self.this.catalog()).boxed()
    }

    fn download(&self, model: Model) -> BoxFuture<'static, Result<(), String>> {
        let (made, manager) = (self.this.made(model), self.this.manager());
        self.run(async move {
            let begun = manager.download(&made).await;
            begun.map_err(|error| error.to_string())
        })
    }

    fn cancel(&self, model: Model) -> BoxFuture<'static, Result<(), String>> {
        let (made, manager) = (self.this.made(model), self.this.manager());
        self.run(async move {
            let ended = manager.cancel_download(&made).await;
            ended.map(|_| ()).map_err(|error| error.to_string())
        })
    }

    fn delete(&self, model: Model) -> BoxFuture<'static, Result<(), String>> {
        let shared = self.this.shelf().shared.contains(&model);
        self.this.shelf().here.remove(&model);
        let (made, manager) = (self.this.made(model), self.this.manager());
        self.run(async move {
            if shared {
                return Err("another app's".into());
            }
            let deleted = manager.delete(&made).await;
            deleted.map_err(|error| error.to_string())
        })
    }

    fn listener(
        &self,
        _: String,
        _: Vec<String>,
    ) -> BoxFuture<'static, Result<Option<Recognize>, String>> {
        let this = self.this.clone();
        let hears = this.shelf().phrase.is_some();
        let recognize = hears.then(|| -> Recognize {
            Box::new(move |_| Ok(this.shelf().phrase.clone().unwrap_or_default()))
        });
        std::future::ready(Ok(recognize)).boxed()
    }

    fn serve_speech(
        &self,
        whose: For,
        speech: LocalSpeech,
    ) -> BoxFuture<'static, Result<Served, String>> {
        let mut shelf = self.this.shelf();
        let here = match &speech {
            LocalSpeech::Model(model) => shelf.here.contains(&Model::Speech(model.clone())),
            LocalSpeech::File(_) => true,
        };
        let served = match shelf.speech.clone().filter(|_| here) {
            Some(address) => {
                shelf.served.push((whose, speech));
                Ok(Served {
                    address,
                    _used: None,
                })
            }
            None => Err("Model not downloaded".into()),
        };
        std::future::ready(served).boxed()
    }

    fn hold(&self, _: LocalSpeech, _: Duration) -> BoxFuture<'static, Option<String>> {
        self.this.shelf().held += 1;
        std::future::ready(Some("hold".into())).boxed()
    }

    fn let_go(&self, _: String) {
        self.this.shelf().let_go += 1;
    }

    fn restart_speech(&self) -> BoxFuture<'static, ()> {
        self.this.shelf().restarted += 1;
        std::future::ready(()).boxed()
    }

    fn serve_text(&self, model: LlmModel) -> BoxFuture<'static, Result<Endpoint, LlmError>> {
        let mut shelf = self.this.shelf();
        let answers = shelf.here.contains(&Model::Text(model));
        let served = match shelf.text.clone().filter(|_| answers) {
            Some((base_url, context)) => {
                shelf.written_with.push(model);
                Ok(Endpoint {
                    base_url,
                    api_key: "secret".into(),
                    model: Model::Text(model).names().1,
                    context,
                })
            }
            None => Err(LlmError::new(
                anlg_local_llm::LlmErrorKind::NotDownloaded,
                "not downloaded",
            )),
        };
        std::future::ready(served).boxed()
    }

    fn stop_text(&self) -> BoxFuture<'static, ()> {
        std::future::ready(()).boxed()
    }

    fn unload_after(&self, _: Option<Duration>) {}

    fn use_proxy(&self, _: ProxyMode) {}

    fn forgive_devices(&self) {
        let mut shelf = self.this.shelf();
        shelf.forgiven += 1;
        for device in &mut shelf.devices {
            device.failed = false;
        }
    }

    fn found(&self) -> BoxFuture<'static, Vec<FoundSttModel>> {
        std::future::ready(self.this.shelf().found.clone()).boxed()
    }

    fn adopt(&self, found: FoundSttModel) -> BoxFuture<'static, Result<(), String>> {
        let mut shelf = self.this.shelf();
        let adopted = match found.model {
            Some(model) => {
                shelf.here.insert(Model::Speech(LocalModel::Gguf(model)));
                shelf.adopted.push(found.path.into());
                Ok(())
            }
            None => Err("not a model of the catalog".into()),
        };
        std::future::ready(adopted).boxed()
    }

    fn inspect(&self, file: PathBuf) -> BoxFuture<'static, Result<CustomSttModelInfo, String>> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let read = if name.ends_with(".gguf") {
            Ok(CustomSttModelInfo {
                path: file.to_string_lossy().into(),
                name: name.into(),
                size_bytes: 1 << 20,
                format: CustomSttModelFormat::Gguf,
            })
        } else {
            Err("not a model".into())
        };
        std::future::ready(read).boxed()
    }

    fn close(&self) {
        self.this.shelf().closed = true;
    }
}

/// A server that gives the same `file` at every address, in two halves: the
/// second one once it is `open`. Says its address and the file's SHA-256.
pub fn serve_files(file: Vec<u8>, open: Arc<AtomicBool>) -> io::Result<(String, String)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}", listener.local_addr()?);
    let copy = tempfile::NamedTempFile::new()?;
    std::fs::write(copy.path(), &file)?;
    let sha256 = sha256_hex(copy.path())?;
    let file = Arc::new(file);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (file, open) = (file.clone(), open.clone());
            std::thread::spawn(move || -> io::Result<()> {
                let mut request = BufReader::new(stream.try_clone()?);
                let mut first = String::new();
                request.read_line(&mut first)?;
                let mut line = String::new();
                while request.read_line(&mut line)? > 2 {
                    line.clear();
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    file.len()
                )?;
                if first.starts_with("HEAD") {
                    return Ok(());
                }
                let (start, end) = file.split_at(file.len() / 2);
                stream.write_all(start)?;
                stream.flush()?;
                while !open.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                stream.write_all(end)
            });
        }
    });
    Ok((address, sha256))
}

/// What a local speech model answers when it heard these words.
pub fn heard_here(text: &str) -> String {
    let words: Vec<_> = text
        .split_whitespace()
        .enumerate()
        .map(|(at, word)| {
            json!({
                "word": word,
                "punctuated_word": word,
                "start": at as f64 * 0.1,
                "end": at as f64 * 0.1 + 0.08,
                "confidence": 1.,
                "channel": 0,
                "speaker": null,
            })
        })
        .collect();
    let alternative = json!({ "transcript": text, "confidence": 1., "words": words });
    let response = json!({
        "metadata": { "duration": 1. },
        "results": { "channels": [{ "alternatives": [alternative] }] },
    });
    let result = json!({ "type": "result", "response": response });
    format!("event: batch\ndata: {result}\n\n")
}
