mod accumulator;
mod cleanup;
mod consolidate;
mod diarize;
mod estimate;
mod progressive;
mod simple;
#[cfg(test)]
mod test_fixtures;
mod upload;

use std::sync::Arc;

use owhisper_client::{AdapterKind, OpenAIAdapter};

use crate::{BatchEvent, BatchRuntime};

use consolidate::consolidate_hosted_speakers;
pub use diarize::KnownSpeaker;
use diarize::{apply_local_diarization, existing_words_response};
pub use estimate::{
    ESTIMATED_PROGRESS_INTERVAL, estimated_batch_progress, estimates_batch_progress,
};
use progressive::run_progressive_batch_session;
use simple::{run_apple_speech_batch, run_direct_batch_for_adapter_kind, run_soniqo_batch};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, strum::Display, strum::EnumString)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum BatchProvider {
    #[serde(rename = "whispercpp")]
    #[strum(serialize = "whispercpp")]
    WhisperLocal,
    Deepgram,
    Soniox,
    AssemblyAI,
    Fireworks,
    OpenAI,
    #[serde(rename = "openai_compatible")]
    #[strum(serialize = "openai_compatible")]
    OpenAICompatible,
    OpenRouter,
    SiliconFlow,
    Zai,
    Gladia,
    ElevenLabs,
    Pyannote,
    DashScope,
    Mistral,
    Meta,
    Soniqo,
    AppleSpeech,
    AquaVoice,
    Cartesia,
    Cohere,
    #[serde(rename = "aws_transcribe")]
    #[strum(serialize = "aws_transcribe")]
    AwsTranscribe,
    #[serde(rename = "azure_speech")]
    #[strum(serialize = "azure_speech")]
    AzureSpeech,
    #[serde(rename = "google_cloud")]
    #[strum(serialize = "google_cloud")]
    GoogleCloud,
    #[serde(rename = "google_generative_ai")]
    #[strum(serialize = "google_generative_ai")]
    GoogleGenerativeAi,
    Groq,
    RevAi,
    Speechmatics,
    Together,
    Xai,
    SmallestAI,
    WisprFlow,
    Scaleway,
    Tinfoil,
    #[serde(rename = "fishaudio")]
    #[strum(serialize = "fishaudio")]
    FishAudio,
    Sarvam,
    #[serde(rename = "zoom_scribe")]
    #[strum(serialize = "zoom_scribe")]
    ZoomScribe,
    Corti,
    Speechify,
    #[serde(rename = "local_diarization")]
    #[strum(serialize = "local_diarization")]
    LocalDiarization,
}

impl BatchProvider {
    pub fn to_adapter_kind(&self) -> Option<AdapterKind> {
        match self {
            Self::Deepgram => Some(AdapterKind::Deepgram),
            Self::Soniox => Some(AdapterKind::Soniox),
            Self::AssemblyAI => Some(AdapterKind::AssemblyAI),
            Self::Fireworks => Some(AdapterKind::Fireworks),
            Self::OpenAI => Some(AdapterKind::OpenAI),
            Self::OpenAICompatible => Some(AdapterKind::OpenAICompatible),
            Self::OpenRouter => Some(AdapterKind::OpenRouter),
            Self::SiliconFlow => Some(AdapterKind::SiliconFlow),
            Self::Zai => Some(AdapterKind::Zai),
            Self::Gladia => Some(AdapterKind::Gladia),
            Self::ElevenLabs => Some(AdapterKind::ElevenLabs),
            Self::Pyannote => Some(AdapterKind::Pyannote),
            Self::Mistral => Some(AdapterKind::Mistral),
            Self::Meta => Some(AdapterKind::Meta),
            Self::AquaVoice => Some(AdapterKind::AquaVoice),
            Self::Cartesia => Some(AdapterKind::Cartesia),
            Self::Cohere => Some(AdapterKind::Cohere),
            Self::AwsTranscribe => Some(AdapterKind::AwsTranscribe),
            Self::AzureSpeech => Some(AdapterKind::AzureSpeech),
            Self::GoogleCloud => Some(AdapterKind::GoogleCloud),
            Self::GoogleGenerativeAi => Some(AdapterKind::GoogleGenerativeAi),
            Self::Groq => Some(AdapterKind::Groq),
            Self::RevAi => Some(AdapterKind::RevAi),
            Self::Speechmatics => Some(AdapterKind::Speechmatics),
            Self::Together => Some(AdapterKind::Together),
            Self::Xai => Some(AdapterKind::Xai),
            Self::SmallestAI => Some(AdapterKind::SmallestAI),
            Self::WisprFlow => Some(AdapterKind::WisprFlow),
            Self::Scaleway => Some(AdapterKind::Scaleway),
            Self::Tinfoil => Some(AdapterKind::Tinfoil),
            Self::FishAudio => Some(AdapterKind::FishAudio),
            Self::Sarvam => Some(AdapterKind::Sarvam),
            Self::ZoomScribe => Some(AdapterKind::ZoomScribe),
            Self::Corti => Some(AdapterKind::Corti),
            Self::Speechify => Some(AdapterKind::Speechify),
            Self::WhisperLocal
            | Self::Soniqo
            | Self::AppleSpeech
            | Self::DashScope
            | Self::LocalDiarization => None,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct BatchParams {
    pub session_id: String,
    pub provider: BatchProvider,
    pub file_path: String,
    #[serde(default)]
    pub model: Option<String>,
    pub base_url: String,
    pub api_key: String,
    #[serde(default)]
    pub languages: Vec<anlg_language::Language>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub keyword_boost: owhisper_interface::KeywordBoost,
    #[serde(default)]
    pub num_speakers: Option<u32>,
    #[serde(default)]
    pub min_speakers: Option<u32>,
    #[serde(default)]
    pub max_speakers: Option<u32>,
    /// Voiceprints of expected participants; consulted on device to label
    /// local transcripts and to consolidate hosted ones, never sent to a
    /// provider.
    #[serde(default)]
    pub known_speakers: Vec<KnownSpeaker>,
    /// Words of an existing transcript, timed against `file_path`. With
    /// [`BatchProvider::LocalDiarization`] nothing is transcribed: the
    /// on-device diarizer labels these words from the recording.
    #[serde(default)]
    pub diarize_words: Vec<owhisper_interface::batch::Word>,
    /// Transcribes a copy of the recording with the steady noise cut. Speakers
    /// are still told apart from the recording itself.
    #[serde(default)]
    pub noise_cleanup: bool,
    /// Leaves out other people heard by the microphone of a recording with a
    /// side for each end of the call, once a voice is enrolled.
    #[serde(default)]
    pub own_voice_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum BatchRunMode {
    Direct,
    Streamed,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct BatchRunOutput {
    pub session_id: String,
    pub mode: BatchRunMode,
    pub response: owhisper_interface::batch::Response,
}

pub async fn run_batch(
    runtime: Arc<dyn BatchRuntime>,
    params: BatchParams,
) -> crate::Result<BatchRunOutput> {
    runtime.emit(BatchEvent::BatchStarted {
        session_id: params.session_id.clone(),
    });

    let session_id = params.session_id.clone();
    let result = run_batch_inner(runtime.clone(), params).await;

    if let Err(error) = &result {
        let (code, message) = match error {
            crate::Error::BatchFailed(failure) => (failure.code(), failure.to_string()),
            _ => (crate::BatchErrorCode::Unknown, error.to_string()),
        };

        runtime.emit(BatchEvent::BatchFailed {
            session_id,
            code,
            error: message,
        });
    } else {
        let output = result.as_ref().unwrap();

        runtime.emit(BatchEvent::BatchResponse {
            session_id: output.session_id.clone(),
            response: output.response.clone(),
            mode: output.mode,
        });
        runtime.emit(BatchEvent::BatchCompleted {
            session_id: output.session_id.clone(),
        });
    }

    result
}

/// Whether this run transcribes on-device, in which case speaker labels come
/// from the local diarizer.
pub fn uses_local_diarization(params: &BatchParams) -> bool {
    diarize::is_local_batch(params)
}

pub fn expects_progressive_batch(params: &BatchParams) -> bool {
    match params.provider {
        BatchProvider::OpenAI => {
            let listen_params = owhisper_interface::ListenParams {
                model: params.model.clone(),
                languages: params.languages.clone(),
                ..Default::default()
            };

            supports_progressive_batch(
                resolve_batch_adapter_kind(params, &listen_params),
                listen_params.model.as_deref(),
            )
        }
        BatchProvider::WhisperLocal => true,
        _ => false,
    }
}

async fn run_batch_inner(
    runtime: Arc<dyn BatchRuntime>,
    params: BatchParams,
) -> crate::Result<BatchRunOutput> {
    let recording = params.clone();
    let (params, _cleaned) = cleanup::clean_for_transcription(&runtime, params).await;
    let metadata_joined = tokio::task::spawn_blocking({
        let path = params.file_path.clone();
        move || anlg_audio_utils::audio_file_metadata(path)
    })
    .await;

    let metadata_result = match metadata_joined {
        Ok(result) => result,
        Err(_err) => {
            tracing::error!(error.type = "audio_metadata_task_join_failed", "audio_metadata_task_join_failed");
            return Err(crate::BatchFailure::AudioMetadataJoinFailed.into());
        }
    };

    let metadata = match metadata_result {
        Ok(metadata) => metadata,
        Err(err) => {
            let raw_error = err.to_string();
            let message = format_user_friendly_error(&raw_error);
            log_batch_failure("audio_metadata_read", &raw_error);
            return Err(crate::BatchFailure::AudioMetadataReadFailed { message }.into());
        }
    };

    let listen_params = build_listen_params(&params, metadata.channels, metadata.sample_rate);

    let post_process = (runtime.clone(), recording, listen_params.clone());
    let mut output = match params.provider {
        BatchProvider::OpenAI => {
            let adapter_kind = resolve_batch_adapter_kind(&params, &listen_params);
            if supports_progressive_batch(adapter_kind, listen_params.model.as_deref()) {
                run_progressive_batch_session(runtime, params, listen_params).await
            } else {
                run_direct_batch_for_adapter_kind(adapter_kind, params, listen_params).await
            }
        }
        BatchProvider::WhisperLocal => {
            run_progressive_batch_session(runtime, params, listen_params).await
        }
        BatchProvider::Soniqo => run_soniqo_batch(runtime, params, listen_params).await,
        BatchProvider::AppleSpeech => run_apple_speech_batch(runtime, params, listen_params).await,
        BatchProvider::LocalDiarization => Ok(BatchRunOutput {
            session_id: params.session_id.clone(),
            mode: BatchRunMode::Direct,
            response: existing_words_response(&params.diarize_words, listen_params.channels),
        }),
        BatchProvider::DashScope => Err(crate::BatchFailure::BatchCapabilityUnsupported {
            provider: batch_provider_label(BatchProvider::DashScope),
        }
        .into()),
        ref provider => {
            let adapter_kind = provider
                .to_adapter_kind()
                .expect("all non-special BatchProvider variants have an AdapterKind mapping");
            run_direct_batch_for_adapter_kind(adapter_kind, params, listen_params).await
        }
    }?;

    let (runtime, params, listen_params) = post_process;
    let diarized =
        apply_local_diarization(runtime.clone(), &params, &listen_params, &mut output).await;
    // Separating speakers is the whole point of a diarize-only run, so its
    // failure must reach the caller instead of returning the words unchanged.
    match (&params.provider, diarized) {
        (BatchProvider::LocalDiarization, Err(message)) => {
            return Err(crate::BatchFailure::DirectRequestFailed {
                provider: batch_provider_label(BatchProvider::LocalDiarization),
                message,
            }
            .into());
        }
        // The words are kept, but the note says which step failed instead of
        // showing everyone as one speaker without a word.
        (_, Err(message)) => mark_speaker_separation_failed(&mut output.response, &message),
        _ => {}
    }
    consolidate_hosted_speakers(runtime, &params, &listen_params, &mut output).await;
    Ok(output)
}

pub const SPEAKER_SEPARATION_ERROR_KEY: &str = "speaker_separation_error";

fn mark_speaker_separation_failed(
    response: &mut owhisper_interface::batch::Response,
    message: &str,
) {
    if !response.metadata.is_object() {
        response.metadata = serde_json::json!({});
    }
    if let Some(metadata) = response.metadata.as_object_mut() {
        metadata.insert(
            SPEAKER_SEPARATION_ERROR_KEY.to_string(),
            serde_json::Value::String(message.to_string()),
        );
    }
}

fn resolve_batch_adapter_kind(
    params: &BatchParams,
    listen_params: &owhisper_interface::ListenParams,
) -> AdapterKind {
    let resolved = AdapterKind::from_url_and_languages(
        &params.base_url,
        &listen_params.languages,
        listen_params.model.as_deref(),
    );
    if matches!(params.provider, BatchProvider::OpenAI) && resolved != AdapterKind::AmazonBedrock {
        AdapterKind::OpenAI
    } else {
        resolved
    }
}

fn supports_progressive_batch(adapter_kind: AdapterKind, model: Option<&str>) -> bool {
    adapter_kind == AdapterKind::OpenAI && OpenAIAdapter::supports_progressive_batch_model(model)
}

fn build_listen_params(
    params: &BatchParams,
    channels: u8,
    sample_rate: u32,
) -> owhisper_interface::ListenParams {
    owhisper_interface::ListenParams {
        model: params.model.clone(),
        channels,
        sample_rate,
        languages: params.languages.clone(),
        keywords: params.keywords.clone(),
        keyword_boost: params.keyword_boost,
        num_speakers: params.num_speakers,
        min_speakers: params.min_speakers,
        max_speakers: params.max_speakers,
        mic_num_speakers: None,
        channel_languages: None,
        custom_query: None,
    }
}

pub(super) fn batch_provider_label(provider: BatchProvider) -> String {
    provider.to_string()
}

pub(super) fn session_span(session_id: &str) -> tracing::Span {
    let _ = session_id;
    tracing::info_span!("session")
}

pub(super) fn log_batch_failure(operation: &str, error: &str) {
    if anlg_user_error::is_user_error_text(error) {
        tracing::warn!(
            anarlog.operation = operation,
            error.type = "user_error",
            "batch_operation_rejected"
        );
    } else {
        tracing::error!(
            anarlog.operation = operation,
            error.type = "batch_operation_failed",
            "batch_operation_failed"
        );
    }
}

pub(super) fn format_user_friendly_error(error: &str) -> String {
    let error_lower = error.to_lowercase();

    if error_lower.contains("401") || error_lower.contains("unauthorized") {
        return "Authentication failed. Please check your API key in settings.".to_string();
    }
    if error_lower.contains("403") || error_lower.contains("forbidden") {
        return "Access denied. Your API key may not have permission for this operation."
            .to_string();
    }
    // The local whisper server's answer when it is still busy with another job
    // after letting this one wait; it is not a provider quota.
    if error_lower.contains("batch_busy") {
        return "Local transcription is busy with another recording. Try again when it finishes."
            .to_string();
    }
    if error_lower.contains("429") || error_lower.contains("rate limit") {
        return "Rate limit exceeded. Wait a few minutes or check your provider plan's quota, then try again.".to_string();
    }
    if error_lower.contains("timeout") {
        return "Connection timed out. Please check your internet connection and try again."
            .to_string();
    }
    if error_lower.contains("connection refused")
        || error_lower.contains("failed to connect")
        || error_lower.contains("network")
    {
        return "Could not connect to the transcription service. Please check your internet connection.".to_string();
    }
    if error_lower.contains("413")
        || error_lower.contains("payload too large")
        || error_lower.contains("file too large")
        || error_lower.contains("upload limit")
        || error_lower.contains("audio duration")
    {
        return "This recording is too large for the selected transcription provider. Try another provider or split the recording.".to_string();
    }
    if error_lower.contains("invalid audio")
        || error_lower.contains("unsupported format")
        || error_lower.contains("codec")
    {
        return "The audio file format is not supported. Please try a different file.".to_string();
    }
    if error_lower.contains("file not found") || error_lower.contains("no such file") {
        return "Audio file not found. The recording may have been moved or deleted.".to_string();
    }

    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen_params(model: Option<&str>) -> owhisper_interface::ListenParams {
        owhisper_interface::ListenParams {
            model: model.map(ToOwned::to_owned),
            languages: vec![anlg_language::ISO639::En.into()],
            ..Default::default()
        }
    }

    fn batch_params(provider: BatchProvider, base_url: &str) -> BatchParams {
        BatchParams {
            session_id: "session".to_string(),
            provider,
            file_path: "/tmp/audio.wav".to_string(),
            model: None,
            base_url: base_url.to_string(),
            api_key: "key".to_string(),
            languages: vec![anlg_language::ISO639::En.into()],
            keywords: vec![],
            keyword_boost: Default::default(),
            num_speakers: None,
            min_speakers: None,
            max_speakers: None,
            known_speakers: vec![],
            diarize_words: vec![],
            noise_cleanup: false,
            own_voice_only: false,
        }
    }

    #[test]
    fn build_listen_params_preserves_speaker_options() {
        let mut params = batch_params(BatchProvider::Pyannote, "https://api.pyannote.ai");
        params.num_speakers = Some(3);
        params.min_speakers = Some(2);
        params.max_speakers = Some(4);

        let listen_params = build_listen_params(&params, 2, 48_000);
        assert_eq!(listen_params.num_speakers, Some(3));
        assert_eq!(listen_params.min_speakers, Some(2));
        assert_eq!(listen_params.max_speakers, Some(4));
        assert_eq!(listen_params.channels, 2);
        assert_eq!(listen_params.sample_rate, 48_000);
        assert!(listen_params.custom_query.is_none());
    }

    #[test]
    fn openai_routes_each_model_to_its_batch_mode() {
        let cases = [
            (
                "https://api.openai.com/v1",
                Some("gpt-4o-transcribe"),
                AdapterKind::OpenAI,
                true,
            ),
            (
                "https://api.openai.com/v1",
                Some("gpt-4o-transcribe-diarize"),
                AdapterKind::OpenAI,
                false,
            ),
        ];

        for (base_url, model, expected_adapter_kind, expected_progressive) in cases {
            let params = batch_params(BatchProvider::OpenAI, base_url);
            let adapter_kind = resolve_batch_adapter_kind(&params, &listen_params(model));

            assert_eq!(adapter_kind, expected_adapter_kind);
            assert_eq!(
                supports_progressive_batch(adapter_kind, model),
                expected_progressive
            );
        }
    }

    #[test]
    fn only_local_batches_expect_progressive() {
        let cases = [
            (
                BatchProvider::Deepgram,
                "https://api.deepgram.com/v1",
                false,
            ),
            (BatchProvider::OpenAI, "http://localhost:9000/v1", true),
            (
                BatchProvider::OpenAI,
                "http://localhost:9000/v1?provider=amazon_bedrock",
                false,
            ),
        ];

        for (provider, base_url, expected) in cases {
            assert_eq!(
                expects_progressive_batch(&batch_params(provider, base_url)),
                expected
            );
        }
    }

    #[test]
    fn provider_size_limit_errors_are_explained() {
        let errors = [
            r#"UnexpectedStatus { status: 400, body: "Audio file exceeds the 25 MB multipart upload limit." }"#,
            r#"UnexpectedStatus { status: 400, body: "{\"error\":{\"message\":\"audio duration 1500.012 seconds is longer than 1400 seconds which is the maximum for this model\"}}" }"#,
        ];

        for error in errors {
            let message = format_user_friendly_error(error);
            assert!(message.starts_with("This recording is too large"));
        }
    }

    struct Cancelled;

    impl BatchRuntime for Cancelled {
        fn emit(&self, _event: BatchEvent) {}

        fn is_cancelled(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_diarize_only_run_that_cannot_separate_fails_instead_of_returning_the_words() {
        let file = test_fixtures::in_person_fixture();
        let mut params = test_fixtures::params(
            BatchProvider::LocalDiarization,
            "",
            file.path().to_str().unwrap(),
        );
        params.diarize_words = vec![owhisper_interface::batch::Word {
            word: " hi".to_string(),
            start: 0.0,
            end: 0.5,
            confidence: 1.0,
            channel: 0,
            speaker: None,
            punctuated_word: None,
        }];

        assert!(run_batch_inner(Arc::new(Cancelled), params).await.is_err());
    }

    #[test]
    fn a_busy_local_server_is_not_reported_as_a_provider_rate_limit() {
        let error = r#"UnexpectedStatus { status: 429, body: "{\"error\":\"batch_busy\",\"detail\":\"another local batch transcription is already running\"}" }"#;

        assert!(format_user_friendly_error(error).starts_with("Local transcription is busy"));
    }
}
