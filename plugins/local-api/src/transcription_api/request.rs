use std::path::Path;

use axum::extract::Multipart;
use axum::extract::multipart::MultipartError;
use axum::http::StatusCode;
use tokio::io::AsyncWriteExt;

use super::TranscriptionApiProcessing;
use super::http::{ApiError, FORM_OVERHEAD_BYTES};

/// A text field longer than this is refused, so a form can't fill memory.
const MAX_TEXT_FIELD_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ResponseFormat {
    #[default]
    Json,
    Text,
    Srt,
    Vtt,
    VerboseJson,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Params {
    pub format: ResponseFormat,
    pub language: Option<String>,
    pub words: bool,
    pub segments: bool,
    pub processing: TranscriptionApiProcessing,
}

pub(crate) struct Upload {
    pub file: tempfile::TempPath,
    pub params: Params,
}

/// Reads the multipart form: the `file` part goes to a temporary file in
/// `dir` as it arrives, and the text fields are checked once the form ends.
/// A file over `max_file_bytes`, or a form much larger, is refused as soon as
/// it is.
pub(crate) async fn read_upload(
    mut form: Multipart,
    dir: &Path,
    max_file_bytes: usize,
) -> Result<Upload, ApiError> {
    let mut file = None;
    let mut fields = Vec::new();
    let mut form_bytes = 0usize;
    let mut count = |bytes: usize| {
        form_bytes += bytes;
        if form_bytes > max_file_bytes + FORM_OVERHEAD_BYTES {
            Err(ApiError::too_large())
        } else {
            Ok(())
        }
    };
    while let Some(mut field) = form.next_field().await.map_err(multipart_error)? {
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            if file.is_some() {
                return Err(ApiError::invalid("Send one file.", Some("file")));
            }
            let extension = field
                .file_name()
                .and_then(|name| Path::new(name).extension())
                .and_then(|extension| extension.to_str())
                .filter(|extension| {
                    extension.len() <= 8 && extension.chars().all(|c| c.is_ascii_alphanumeric())
                })
                .map(|extension| format!(".{}", extension.to_ascii_lowercase()))
                .unwrap_or_default();
            let spooled = tempfile::Builder::new()
                .prefix("transcription-api-")
                .suffix(&extension)
                .tempfile_in(dir)
                .map_err(store_error)?;
            let mut writer =
                tokio::fs::File::from_std(spooled.as_file().try_clone().map_err(store_error)?);
            let mut written = 0usize;
            while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
                written += chunk.len();
                count(chunk.len())?;
                if written > max_file_bytes {
                    return Err(ApiError::too_large());
                }
                writer.write_all(&chunk).await.map_err(store_error)?;
            }
            if written == 0 {
                return Err(ApiError::invalid("The file is empty.", Some("file")));
            }
            writer.flush().await.map_err(store_error)?;
            file = Some(spooled.into_temp_path());
            continue;
        }
        let mut value = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
            count(chunk.len())?;
            if value.len() + chunk.len() > MAX_TEXT_FIELD_BYTES {
                return Err(ApiError::invalid(
                    format!("The {name} field is too long."),
                    Some(&name),
                ));
            }
            value.extend_from_slice(&chunk);
        }
        let value = String::from_utf8(value).map_err(|_| {
            ApiError::invalid(format!("The {name} field is not text."), Some(&name))
        })?;
        fields.push((name, value));
    }
    let params = Params::from_fields(&fields)?;
    let file =
        file.ok_or_else(|| ApiError::invalid("Attach the audio as the file field.", Some("file")))?;
    Ok(Upload { file, params })
}

fn store_error(error: std::io::Error) -> ApiError {
    ApiError::internal(format!("could not store the upload: {error}"))
}

fn multipart_error(error: MultipartError) -> ApiError {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::too_large()
    } else {
        ApiError::invalid(
            format!("The form could not be read: {}", error.body_text()),
            None,
        )
    }
}

impl Params {
    /// The OpenAI transcription fields Librelog reads. `model`, `prompt` and
    /// `temperature` are accepted and ignored: the API always uses the
    /// on-device model selected in Librelog.
    pub(crate) fn from_fields(fields: &[(String, String)]) -> Result<Self, ApiError> {
        let mut params = Params::default();
        let mut granularities = Vec::new();
        for (name, value) in fields {
            let value = value.trim();
            match name.as_str() {
                "response_format" => {
                    params.format = match value {
                        "json" => ResponseFormat::Json,
                        "text" => ResponseFormat::Text,
                        "srt" => ResponseFormat::Srt,
                        "vtt" => ResponseFormat::Vtt,
                        "verbose_json" => ResponseFormat::VerboseJson,
                        _ => {
                            return Err(ApiError::invalid(
                                "response_format must be json, text, srt, verbose_json or vtt.",
                                Some("response_format"),
                            ));
                        }
                    }
                }
                "language" if !value.is_empty() => {
                    if !is_language_tag(value) {
                        return Err(ApiError::invalid(
                            "language must be a language code such as en or pt-BR.",
                            Some("language"),
                        ));
                    }
                    params.language = Some(value.to_string());
                }
                "timestamp_granularities[]" | "timestamp_granularities" => {
                    for granularity in value.split(',').map(str::trim) {
                        match granularity {
                            "word" | "segment" => granularities.push(granularity.to_string()),
                            _ => {
                                return Err(ApiError::invalid(
                                    "timestamp_granularities[] must be word or segment.",
                                    Some("timestamp_granularities[]"),
                                ));
                            }
                        }
                    }
                }
                "librelog_processing" => {
                    params.processing = match value {
                        "" | "none" => TranscriptionApiProcessing::None,
                        "rules" => TranscriptionApiProcessing::Rules,
                        "cleanup" => TranscriptionApiProcessing::Cleanup,
                        _ => {
                            return Err(ApiError::invalid(
                                "librelog_processing must be none, rules or cleanup.",
                                Some("librelog_processing"),
                            ));
                        }
                    }
                }
                "stream" if value == "true" => {
                    return Err(ApiError::invalid(
                        "Streaming responses are not supported.",
                        Some("stream"),
                    ));
                }
                _ => {}
            }
        }
        if !granularities.is_empty() && params.format != ResponseFormat::VerboseJson {
            return Err(ApiError::invalid(
                "timestamp_granularities[] needs response_format verbose_json.",
                Some("timestamp_granularities[]"),
            ));
        }
        if params.processing != TranscriptionApiProcessing::None
            && matches!(params.format, ResponseFormat::Srt | ResponseFormat::Vtt)
        {
            return Err(ApiError::invalid(
                "Subtitles are timed from the words as heard, so librelog_processing needs json, text or verbose_json.",
                Some("librelog_processing"),
            ));
        }
        params.words = granularities
            .iter()
            .any(|granularity| granularity == "word");
        params.segments = granularities.is_empty()
            || granularities
                .iter()
                .any(|granularity| granularity == "segment");
        Ok(params)
    }
}

/// A BCP 47-shaped tag: a two- or three-letter language and optional
/// subtags, such as `en`, `pt-BR` or `zh-Hant`.
fn is_language_tag(value: &str) -> bool {
    let mut parts = value.split(['-', '_']);
    let language = parts.next().unwrap_or_default();
    (2..=3).contains(&language.len())
        && language.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|part| {
            (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(fields: &[(&str, &str)]) -> Result<Params, ApiError> {
        Params::from_fields(
            &fields
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn openai_fields_are_read_and_combinations_that_cannot_be_answered_are_refused() {
        let defaults = parse(&[("model", "whisper-1"), ("prompt", "ignored")]).unwrap();
        assert_eq!(defaults.format, ResponseFormat::Json);
        assert_eq!(defaults.processing, TranscriptionApiProcessing::None);
        assert!(!defaults.words);

        let timed = parse(&[
            ("response_format", "verbose_json"),
            ("timestamp_granularities[]", "word"),
            ("language", "pt-BR"),
            ("librelog_processing", "cleanup"),
        ])
        .unwrap();
        assert!(timed.words && !timed.segments);
        assert_eq!(timed.language.as_deref(), Some("pt-BR"));
        assert_eq!(timed.processing, TranscriptionApiProcessing::Cleanup);

        let both = parse(&[
            ("response_format", "verbose_json"),
            ("timestamp_granularities[]", "word"),
            ("timestamp_granularities[]", "segment"),
        ])
        .unwrap();
        assert!(both.words && both.segments);

        for (fields, param) in [
            (vec![("response_format", "xml")], "response_format"),
            (vec![("language", "english language")], "language"),
            (
                vec![("timestamp_granularities[]", "word")],
                "timestamp_granularities[]",
            ),
            (
                vec![("response_format", "srt"), ("librelog_processing", "rules")],
                "librelog_processing",
            ),
            (vec![("librelog_processing", "ai")], "librelog_processing"),
            (vec![("stream", "true")], "stream"),
        ] {
            let error = parse(&fields).unwrap_err();
            assert_eq!(error.status, StatusCode::BAD_REQUEST);
            assert_eq!(error.param.as_deref(), Some(param));
        }
    }
}
