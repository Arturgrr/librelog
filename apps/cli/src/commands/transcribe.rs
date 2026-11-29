use std::path::{Path, PathBuf};

use crate::cli::{Processing, TranscriptFormat};
use crate::local_api::LocalApi;
use crate::{Error, Result, output};

pub struct Request {
    pub file: PathBuf,
    pub language: Option<String>,
    pub format: Option<TranscriptFormat>,
    pub words: bool,
    pub processing: Processing,
    pub out: Option<PathBuf>,
    pub force: bool,
}

/// The response format to ask for: text by default, `verbose_json` for word
/// times and for `--json`, whose envelope carries the whole response.
fn response_format(request: &Request, json: bool) -> Result<TranscriptFormat> {
    match (request.format, request.words) {
        (Some(format), true) if format != TranscriptFormat::VerboseJson => Err(
            Error::InvalidRequest("--words needs --format verbose_json".into()),
        ),
        (Some(format), _) => Ok(format),
        (None, true) => Ok(TranscriptFormat::VerboseJson),
        (None, false) if json => Ok(TranscriptFormat::VerboseJson),
        (None, false) => Ok(TranscriptFormat::Text),
    }
}

fn fields(request: &Request, format: TranscriptFormat) -> Vec<(&'static str, String)> {
    let mut fields = vec![
        ("model", "librelog".to_string()),
        ("response_format", format.as_str().to_string()),
        (
            "librelog_processing",
            request.processing.as_str().to_string(),
        ),
    ];
    if let Some(language) = &request.language {
        fields.push(("language", language.clone()));
    }
    if request.words {
        fields.push(("timestamp_granularities[]", "word".into()));
        fields.push(("timestamp_granularities[]", "segment".into()));
    }
    fields
}

pub async fn run(api: &LocalApi, request: Request, json: bool) -> Result<()> {
    let format = response_format(&request, json)?;
    let audio = std::fs::read(&request.file).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::NotFound(format!("audio file {}", request.file.display()))
        } else {
            Error::operation("read the audio file", error.to_string())
        }
    })?;
    if audio.is_empty() {
        return Err(Error::InvalidRequest(format!(
            "{} is empty",
            request.file.display()
        )));
    }
    let file_name = request
        .file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "audio".into());
    let body = api
        .transcribe(&file_name, audio, &fields(&request, format))
        .await?;
    let rendered = if json {
        let data = match format {
            TranscriptFormat::Json | TranscriptFormat::VerboseJson => serde_json::from_str(&body)
                .map_err(|error| {
                Error::operation("read the transcription", error.to_string())
            })?,
            _ => serde_json::json!({ "format": format.as_str(), "content": body }),
        };
        output::json("transcribe", &data, None)?
    } else {
        body.trim_end_matches('\n').to_string()
    };
    write(&rendered, request.out.as_deref(), request.force)
}

fn write(text: &str, out: Option<&Path>, force: bool) -> Result<()> {
    match out {
        Some(path) => output::write_or_emit(&format!("{text}\n"), Some(path), force),
        None => {
            output::emit(text);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_api::tests::{mock_server, write_discovery};

    fn request(format: Option<TranscriptFormat>, words: bool) -> Request {
        Request {
            file: PathBuf::new(),
            language: None,
            format,
            words,
            processing: Processing::None,
            out: None,
            force: false,
        }
    }

    #[test]
    fn word_times_need_verbose_json() {
        assert_eq!(
            response_format(&request(None, true), false).unwrap(),
            TranscriptFormat::VerboseJson
        );
        assert!(response_format(&request(Some(TranscriptFormat::Srt), true), false).is_err());
        assert_eq!(
            response_format(&request(None, false), false).unwrap(),
            TranscriptFormat::Text
        );
    }

    #[tokio::test]
    async fn uploads_the_file_as_an_openai_form_and_writes_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let (url, received) = mock_server(vec![(
            200,
            "WEBVTT\n\n00:00.100 --> 00:00.900\nHi.\n\n".into(),
        )])
        .await;
        let api = LocalApi::from_discovery(&write_discovery(dir.path(), &url, "llt_x")).unwrap();
        let audio = dir.path().join("clip.wav");
        std::fs::write(&audio, b"RIFF-audio").unwrap();
        let out = dir.path().join("clip.vtt");

        run(
            &api,
            Request {
                file: audio,
                language: Some("pt-BR".into()),
                format: Some(TranscriptFormat::Vtt),
                words: false,
                processing: Processing::Rules,
                out: Some(out.clone()),
                force: false,
            },
            false,
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "WEBVTT\n\n00:00.100 --> 00:00.900\nHi.\n"
        );
        let (head, body) = &received.lock().unwrap()[0];
        assert!(head.starts_with("POST /v1/audio/transcriptions "));
        let body = String::from_utf8_lossy(body);
        assert!(body.contains("filename=\"clip.wav\""));
        assert!(body.contains("RIFF-audio"));
        for (name, value) in [
            ("response_format", "vtt"),
            ("language", "pt-BR"),
            ("librelog_processing", "rules"),
        ] {
            assert!(
                body.contains(&format!("name=\"{name}\"\r\n\r\n{value}\r\n")),
                "missing {name}"
            );
        }
    }
}
