//! Transcription on this computer without the desktop app: the model the app
//! downloaded or selected (or one passed with `--model`) runs in this process.

use std::path::{Path, PathBuf};

use anlg_gguf_model::{DevicePreference, GgufModel};
use serde_json::json;

use crate::cli::TranscriptFormat;
use crate::{Args, Error, Result, db, semantic, settings};

const NO_MODEL: &str = "No on-device transcription model found. Download one in Librelog > Settings > Transcription, or pass --model FILE";

#[derive(Debug, Clone, PartialEq)]
pub struct LocalModel {
    pub path: PathBuf,
    /// The catalog entry the file is, for its language rules.
    pub catalog: Option<GgufModel>,
    pub device: DevicePreference,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    /// Seconds from the start of the audio.
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalTranscript {
    pub text: String,
    pub language: Option<String>,
    pub duration: f64,
    pub words: Vec<Word>,
}

/// The model to run: `--model`, else the app's selected on-device model,
/// else the first catalog model downloaded beside the database.
pub async fn resolve_model(args: &Args, explicit: Option<&Path>) -> Result<LocalModel> {
    let database = db::resolve_path(args)?;
    let mut selected = Selected::default();
    if database.is_file() {
        let db = db::open(args).await?;
        let mut connection = db
            .pool()
            .acquire()
            .await
            .map_err(|error| Error::operation("read settings", error.to_string()))?;
        selected = Selected {
            provider: ai_setting(&mut connection, "current_stt_provider").await?,
            model: ai_setting(&mut connection, "current_stt_model").await?,
            file: ai_setting(&mut connection, "local_stt_model_path").await?,
            device: ai_setting(&mut connection, "local_stt_device").await?,
        };
    }
    selected.resolve(explicit, &semantic::models_base(&database))
}

/// A text setting the app keeps under `ai` in its legacy document.
pub(crate) async fn ai_setting(
    connection: &mut sqlx::SqliteConnection,
    id: &str,
) -> Result<String> {
    Ok(settings::text(connection, id, &["ai", id])
        .await?
        .unwrap_or_default())
}

#[derive(Debug, Default)]
struct Selected {
    provider: String,
    model: String,
    file: String,
    device: String,
}

impl Selected {
    fn resolve(self, explicit: Option<&Path>, models_base: &Path) -> Result<LocalModel> {
        // "gpu:<id>" names one GPU of several; the CLI takes the best GPU.
        let device = match self.device.as_str() {
            "cpu" => DevicePreference::Cpu,
            "gpu" => DevicePreference::Gpu,
            device if device.starts_with("gpu:") => DevicePreference::Gpu,
            _ => DevicePreference::Auto,
        };
        let picked = |path: PathBuf| {
            let catalog = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(GgufModel::from_filename);
            LocalModel {
                path,
                catalog,
                device,
            }
        };
        if let Some(path) = explicit {
            if !path.is_file() {
                return Err(Error::NotFound(format!("model file {}", path.display())));
            }
            return Ok(picked(path.to_path_buf()));
        }
        if self.provider == "local_file" && Path::new(&self.file).is_file() {
            return Ok(picked(PathBuf::from(self.file)));
        }
        let downloaded = |model: GgufModel| {
            let path = models_base.join(model.relative_path());
            path.is_file().then_some(LocalModel {
                path,
                catalog: Some(model),
                device,
            })
        };
        self.model
            .parse::<GgufModel>()
            .ok()
            .and_then(downloaded)
            .or_else(|| GgufModel::ALL.iter().copied().find_map(downloaded))
            .ok_or_else(|| Error::InvalidRequest(NO_MODEL.into()))
    }
}

pub async fn transcribe(
    model: LocalModel,
    file: PathBuf,
    language: Option<String>,
) -> Result<LocalTranscript> {
    tokio::task::spawn_blocking(move || engine::transcribe(&model, &file, language))
        .await
        .map_err(|error| Error::operation("transcribe", error.to_string()))?
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
))]
mod engine {
    use std::num::NonZero;
    use std::path::Path;

    use super::{LocalModel, LocalTranscript, Word};
    use crate::{Error, Result};

    const SAMPLE_RATE: u32 = 16_000;

    pub fn transcribe(
        model: &LocalModel,
        file: &Path,
        language: Option<String>,
    ) -> Result<LocalTranscript> {
        let samples = decode(file)?;
        let mut engine = anlg_transcribe_gguf::Engine::load(
            &model.path,
            &anlg_transcribe_gguf::LoadOptions {
                catalog: model.catalog,
                device: model.device,
            },
        )
        .map_err(|error| Error::operation("load the transcription model", error.to_string()))?;
        let transcript = engine
            .transcribe(
                &samples,
                &anlg_transcribe_gguf::Request {
                    languages: language.into_iter().collect(),
                    ..Default::default()
                },
            )
            .map_err(|error| Error::operation("transcribe", error.to_string()))?;
        Ok(LocalTranscript {
            text: transcript.text,
            language: transcript.language,
            duration: samples.len() as f64 / f64::from(SAMPLE_RATE),
            words: transcript
                .words
                .into_iter()
                .map(|word| Word {
                    text: word.text,
                    start: word.start,
                    end: word.end,
                })
                .collect(),
        })
    }

    /// The file as 16 kHz mono samples.
    fn decode(file: &Path) -> Result<Vec<f32>> {
        let opened = std::fs::File::open(file).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound(format!("audio file {}", file.display()))
            } else {
                Error::operation("read the audio file", error.to_string())
            }
        })?;
        let decoder = rodio::Decoder::try_from(opened)
            .map_err(|error| Error::operation("decode the audio file", error.to_string()))?;
        let mono = rodio::source::UniformSourceIterator::new(
            decoder,
            NonZero::<u16>::MIN,
            NonZero::new(SAMPLE_RATE).expect("16 kHz is not zero"),
        );
        let samples = mono.collect::<Vec<f32>>();
        if samples.is_empty() {
            return Err(Error::InvalidRequest(format!(
                "{} has no audio",
                file.display()
            )));
        }
        Ok(samples)
    }
}

#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
mod engine {
    use std::path::Path;

    use super::{LocalModel, LocalTranscript};
    use crate::{Error, Result};

    pub fn transcribe(_: &LocalModel, _: &Path, _: Option<String>) -> Result<LocalTranscript> {
        Err(Error::InvalidRequest(
            "On-device transcription without the app is not available on this computer; use --engine app".into(),
        ))
    }
}

/// The transcript in the format the app's local API answers with.
pub fn render(transcript: &LocalTranscript, format: TranscriptFormat, words: bool) -> String {
    let text = transcript.text.trim();
    match format {
        TranscriptFormat::Text => format!("{text}\n"),
        TranscriptFormat::Json => json!({ "text": text }).to_string(),
        TranscriptFormat::VerboseJson => {
            let segments = cues(&transcript.words)
                .iter()
                .enumerate()
                .map(|(id, cue)| {
                    json!({ "id": id, "start": cue.start, "end": cue.end, "text": cue.text })
                })
                .collect::<Vec<_>>();
            let mut body = json!({
                "task": "transcribe",
                "language": transcript.language.clone().unwrap_or_default(),
                "duration": transcript.duration,
                "text": text,
                "segments": segments,
            });
            if words {
                body["words"] = transcript
                    .words
                    .iter()
                    .map(|word| json!({ "word": word.text.trim(), "start": word.start, "end": word.end }))
                    .collect();
            }
            body.to_string()
        }
        TranscriptFormat::Srt => cues(&transcript.words)
            .iter()
            .enumerate()
            .map(|(index, cue)| {
                format!(
                    "{}\n{} --> {}\n{}\n\n",
                    index + 1,
                    timestamp(cue.start, ','),
                    timestamp(cue.end, ','),
                    cue.text
                )
            })
            .collect(),
        TranscriptFormat::Vtt => {
            let mut vtt = "WEBVTT\n\n".to_string();
            for cue in cues(&transcript.words) {
                vtt.push_str(&format!(
                    "{} --> {}\n{}\n\n",
                    timestamp(cue.start, '.'),
                    timestamp(cue.end, '.'),
                    cue.text.replace("-->", "->")
                ));
            }
            vtt
        }
    }
}

struct Cue {
    start: f64,
    end: f64,
    text: String,
}

/// Subtitle cues of at most about six seconds and two short lines, ending at
/// a sentence or a pause where one comes.
fn cues(words: &[Word]) -> Vec<Cue> {
    const MAX_SECONDS: f64 = 6.0;
    const MAX_CHARS: usize = 84;
    const PAUSE_SECONDS: f64 = 1.0;
    let mut cues: Vec<Cue> = Vec::new();
    let mut open = false;
    for word in words {
        let text = word.text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some(cue) = cues.last_mut().filter(|_| open) {
            let full = cue.end - cue.start >= MAX_SECONDS
                || cue.text.chars().count() + text.chars().count() >= MAX_CHARS;
            let paused = word.start - cue.end >= PAUSE_SECONDS;
            if !(full || paused) {
                cue.text.push(' ');
                cue.text.push_str(text);
                cue.end = word.end.max(cue.end);
                open = !text.ends_with(['.', '?', '!']);
                continue;
            }
        }
        cues.push(Cue {
            start: word.start,
            end: word.end,
            text: text.to_string(),
        });
        open = !text.ends_with(['.', '?', '!']);
    }
    cues
}

fn timestamp(seconds: f64, separator: char) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02}{separator}{:03}",
        millis / 3_600_000,
        millis / 60_000 % 60,
        millis / 1000 % 60,
        millis % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_selected_model_is_used_before_any_other_download() {
        let base = tempfile::tempdir().unwrap();
        for model in [GgufModel::ALL[0], GgufModel::ALL[1]] {
            let path = base.path().join(model.relative_path());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"gguf").unwrap();
        }
        let selected = Selected {
            provider: "gguf".into(),
            model: GgufModel::ALL[1].as_str().into(),
            device: "cpu".into(),
            ..Default::default()
        };

        let model = selected.resolve(None, base.path()).unwrap();

        assert_eq!(model.catalog, Some(GgufModel::ALL[1]));
        assert_eq!(model.device, DevicePreference::Cpu);
        assert!(
            Selected::default()
                .resolve(None, &base.path().join("elsewhere"))
                .is_err()
        );
    }

    #[test]
    fn subtitles_break_at_sentences_and_pauses() {
        let word = |text: &str, start: f64, end: f64| Word {
            text: text.into(),
            start,
            end,
        };
        let transcript = LocalTranscript {
            text: "Hello there. Next one".into(),
            language: Some("en".into()),
            duration: 4.0,
            words: vec![
                word("Hello", 0.1, 0.4),
                word("there.", 0.5, 0.9),
                word("Next", 1.0, 1.2),
                word("one", 2.5, 2.8),
            ],
        };

        assert_eq!(
            render(&transcript, TranscriptFormat::Srt, false),
            "1\n00:00:00,100 --> 00:00:00,900\nHello there.\n\n\
             2\n00:00:01,000 --> 00:00:01,200\nNext\n\n\
             3\n00:00:02,500 --> 00:00:02,800\none\n\n"
        );
    }
}
