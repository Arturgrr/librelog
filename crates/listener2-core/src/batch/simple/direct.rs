use std::time::Duration;

use owhisper_client::{
    AdapterKind, AquaVoiceAdapter, AssemblyAIAdapter, AwsTranscribeAdapter, AzureSpeechAdapter,
    BatchSttAdapter, BatchUploadLimit, CartesiaAdapter, CohereAdapter, CortiAdapter,
    DeepgramAdapter, ElevenLabsAdapter, FireworksAdapter, FishAudioAdapter, GladiaAdapter,
    GoogleCloudAdapter, GoogleGenerativeAiAdapter, GroqAdapter, MetaAdapter, MistralAdapter,
    OpenAIAdapter, OpenAICompatibleAdapter, OpenRouterAdapter, PyannoteAdapter, RevAiAdapter,
    SarvamAdapter, ScalewayAdapter, SiliconFlowAdapter, SmallestAIAdapter, SonioxAdapter,
    SpeechifyAdapter, SpeechmaticsAdapter, TinfoilAdapter, TogetherAdapter, WisprFlowAdapter,
    XaiAdapter, ZaiAdapter, ZoomScribeAdapter,
};
use owhisper_interface::batch::{Alternatives, Channel, Response, Results};
use tracing::Instrument;

use super::super::upload::{audio_duration, segment_plan, split_batch_upload};
use super::super::{
    BatchParams, BatchRunMode, BatchRunOutput, format_user_friendly_error, log_batch_failure,
    session_span,
};

pub(super) const DIRECT_BATCH_TIMEOUT_FLOOR: Duration = Duration::from_secs(15 * 60);
pub(super) const DIRECT_BATCH_TIMEOUT_CEILING: Duration = Duration::from_secs(6 * 60 * 60);
const DIRECT_BATCH_TIMEOUT_BUFFER: Duration = Duration::from_secs(5 * 60);
const DIRECT_BATCH_AUDIO_DURATION_MULTIPLIER: u32 = 2;
// Provider quotas are mostly per-minute windows. Segmented uploads fire several
// requests back to back, so a 429 usually clears within the next minute.
const RATE_LIMIT_MAX_RETRIES: u32 = 3;
pub(super) const RATE_LIMIT_BASE_DELAY: Duration = Duration::from_secs(15);
pub(super) const RATE_LIMIT_MAX_DELAY: Duration = Duration::from_secs(90);

macro_rules! dispatch_batch {
    ($ak:expr, $params:expr, $lp:expr, $limit:expr,
     { $($var:ident => $adapter:ty),+ $(,)? },
     unsupported: [$($unsup:ident),* $(,)?]
    ) => {
        match $ak {
            $(AdapterKind::$var => {
                run_direct_batch::<$adapter>(&AdapterKind::$var.to_string(), $params, $lp, $limit)
                    .await
            })+
            $(AdapterKind::$unsup => {
                Err(crate::BatchFailure::DirectBatchUnsupported {
                    provider: AdapterKind::$unsup.to_string(),
                }.into())
            })*
        }
    };
}

pub(in crate::batch) async fn run_direct_batch_for_adapter_kind(
    adapter_kind: AdapterKind,
    params: BatchParams,
    listen_params: owhisper_interface::ListenParams,
) -> crate::Result<BatchRunOutput> {
    if adapter_kind == AdapterKind::GoogleCloud {
        return super::google_cloud::run(params, listen_params).await;
    }
    if matches!(adapter_kind, AdapterKind::Groq | AdapterKind::Together) {
        return run_without_silent_channels(adapter_kind, params, listen_params).await;
    }

    let limit = adapter_kind.batch_upload_limit(listen_params.model.as_deref());

    dispatch_batch!(adapter_kind, params, listen_params, limit, {
        Cartesia => CartesiaAdapter,
        Deepgram => DeepgramAdapter,
        Soniox => SonioxAdapter,
        AssemblyAI => AssemblyAIAdapter,
        Fireworks => FireworksAdapter,
        OpenAI => OpenAIAdapter,
        OpenAICompatible => OpenAICompatibleAdapter,
        AmazonBedrock => owhisper_client::AmazonBedrockAdapter,
        OpenRouter => OpenRouterAdapter,
        SiliconFlow => SiliconFlowAdapter,
        Zai => ZaiAdapter,
        Gladia => GladiaAdapter,
        ElevenLabs => ElevenLabsAdapter,
        Pyannote => PyannoteAdapter,
        Mistral => MistralAdapter,
        Meta => MetaAdapter,
        AquaVoice => AquaVoiceAdapter,
        Cohere => CohereAdapter,
        AwsTranscribe => AwsTranscribeAdapter,
        AzureSpeech => AzureSpeechAdapter,
        GoogleCloud => GoogleCloudAdapter,
        GoogleGenerativeAi => GoogleGenerativeAiAdapter,
        Groq => GroqAdapter,
        RevAi => RevAiAdapter,
        Speechmatics => SpeechmaticsAdapter,
        Together => TogetherAdapter,
        Xai => XaiAdapter,
        SmallestAI => SmallestAIAdapter,
        WisprFlow => WisprFlowAdapter,
        Scaleway => ScalewayAdapter,
        Tinfoil => TinfoilAdapter,
        FishAudio => FishAudioAdapter,
        Sarvam => SarvamAdapter,
        ZoomScribe => ZoomScribeAdapter,
        Corti => CortiAdapter,
        Speechify => SpeechifyAdapter,
    }, unsupported: [DashScope, Nari, Inworld, Gradium, Modulate, Alebex, Nvidia])
}

async fn run_without_silent_channels(
    adapter_kind: AdapterKind,
    mut params: BatchParams,
    mut listen_params: owhisper_interface::ListenParams,
) -> crate::Result<BatchRunOutput> {
    let file_path = params.file_path.clone();
    let plan = tokio::task::spawn_blocking(move || {
        super::silent_channels::plan_silent_channels(&file_path)
    })
    .await
    .ok()
    .and_then(|plan| {
        plan.inspect_err(|error| tracing::warn!(%error, "silent_channel_check_failed"))
            .ok()
    });
    let limit = adapter_kind.batch_upload_limit(listen_params.model.as_deref());
    let run = |params, listen_params| async move {
        match adapter_kind {
            AdapterKind::Groq => {
                run_direct_batch::<GroqAdapter>("groq", params, listen_params, limit).await
            }
            _ => {
                run_direct_batch::<TogetherAdapter>("together", params, listen_params, limit).await
            }
        }
    };
    match plan {
        Some(super::silent_channels::ChannelPlan::AllSilent) => Ok(BatchRunOutput {
            session_id: params.session_id,
            mode: BatchRunMode::Direct,
            response: merge_segment_responses(Vec::new()),
        }),
        Some(super::silent_channels::ChannelPlan::Only { channel, file }) => {
            params.file_path = file.file.path().to_string_lossy().into_owned();
            listen_params.channels = 1;
            let mut output = run(params, listen_params).await?;
            for result in &mut output.response.results.channels {
                for alternative in &mut result.alternatives {
                    for word in &mut alternative.words {
                        word.channel = channel as i32;
                    }
                }
            }
            drop(file);
            Ok(output)
        }
        _ => run(params, listen_params).await,
    }
}

pub(super) async fn run_direct_batch<A: BatchSttAdapter>(
    provider: &str,
    params: BatchParams,
    listen_params: owhisper_interface::ListenParams,
    limit: Option<BatchUploadLimit>,
) -> crate::Result<BatchRunOutput> {
    let audio_duration = audio_duration(&params.file_path);
    let timeout = direct_batch_timeout_for_audio(audio_duration);

    match segment_plan(&params.file_path, audio_duration, limit) {
        Some(segment_duration) => {
            run_segmented_batch::<A>(provider, params, listen_params, segment_duration, timeout)
                .await
        }
        None => run_direct_batch_with_timeout::<A>(provider, params, listen_params, timeout).await,
    }
}

async fn run_segmented_batch<A: BatchSttAdapter>(
    provider: &str,
    params: BatchParams,
    mut listen_params: owhisper_interface::ListenParams,
    segment_duration: Duration,
    timeout: Duration,
) -> crate::Result<BatchRunOutput> {
    let segments = split_batch_upload(&params.file_path, segment_duration, provider).await?;
    listen_params.channels = 1;

    let mut responses = Vec::with_capacity(segments.segments().len());
    for segment in segments.segments() {
        let mut segment_params = params.clone();
        segment_params.file_path = segment.path.to_string_lossy().into_owned();

        let output = run_direct_batch_with_timeout::<A>(
            provider,
            segment_params,
            listen_params.clone(),
            timeout,
        )
        .await?;
        responses.push((output.response, segment.start));
    }

    Ok(BatchRunOutput {
        session_id: params.session_id,
        mode: BatchRunMode::Direct,
        response: merge_segment_responses(responses),
    })
}

/// Segments are transcribed independently, so their timestamps restart at
/// zero; each response comes with where its segment starts.
pub(super) fn merge_segment_responses(responses: Vec<(Response, Duration)>) -> Response {
    let mut metadata = serde_json::Value::Null;
    let mut speaker_labels = Vec::new();
    let mut speaker_segments = Vec::new();
    let mut speaker_offset = 0;
    let mut transcripts: Vec<String> = Vec::new();
    let mut words = Vec::new();

    for (response, start) in responses {
        let offset = start.as_secs_f64();
        let segment_speaker_labels = response
            .metadata
            .get("speaker_labels")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        speaker_labels.extend(segment_speaker_labels.iter().cloned());
        speaker_segments.extend(
            response
                .metadata
                .get("speaker_segments")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .cloned()
                .map(|mut segment| {
                    for field in ["start", "end"] {
                        if let Some(value) = segment.get_mut(field)
                            && let Some(time) = value.as_f64()
                        {
                            *value = serde_json::json!(time + offset);
                        }
                    }
                    segment
                }),
        );
        if metadata.is_null() {
            metadata = response.metadata;
        }

        let Some(alternative) = response
            .results
            .channels
            .into_iter()
            .next()
            .and_then(|channel| channel.alternatives.into_iter().next())
        else {
            continue;
        };

        let transcript = alternative.transcript.trim();
        if !transcript.is_empty() {
            transcripts.push(transcript.to_string());
        }
        let segment_speaker_count = alternative
            .words
            .iter()
            .filter_map(|word| word.speaker)
            .max()
            .map_or(0, |speaker| speaker + 1)
            .max(segment_speaker_labels.len());
        words.extend(alternative.words.into_iter().map(|mut word| {
            word.start += offset;
            word.end += offset;
            word.speaker = word.speaker.map(|speaker| speaker + speaker_offset);
            word
        }));
        speaker_offset += segment_speaker_count;
    }

    if let Some(object) = metadata.as_object_mut() {
        if !speaker_labels.is_empty() {
            object.insert(
                "speaker_labels".to_string(),
                serde_json::Value::Array(speaker_labels),
            );
        }
        if !speaker_segments.is_empty() {
            object.insert(
                "speaker_segments".to_string(),
                serde_json::Value::Array(speaker_segments),
            );
        }
    }

    Response {
        metadata: if metadata.is_null() {
            serde_json::json!({})
        } else {
            metadata
        },
        results: Results {
            channels: vec![Channel {
                alternatives: vec![Alternatives {
                    transcript: transcripts.join(" "),
                    confidence: 1.0,
                    words,
                }],
            }],
        },
    }
}

pub(super) async fn run_direct_batch_with_timeout<A: BatchSttAdapter>(
    provider: &str,
    params: BatchParams,
    listen_params: owhisper_interface::ListenParams,
    timeout: Duration,
) -> crate::Result<BatchRunOutput> {
    let span = session_span(&params.session_id);

    async {
        let client = owhisper_client::BatchClient::<A>::builder()
            .api_base(params.base_url.clone())
            .api_key(params.api_key.clone())
            .params(listen_params)
            .build();

        tracing::debug!("transcribing file");
        let response = match tokio::time::timeout(
            timeout,
            transcribe_with_rate_limit_retry(&client, &params.file_path),
        )
        .await
        {
            Ok(Ok(response)) => response,
            Ok(Err(err)) => {
                let raw_error = format!("{err:?}");
                let message = format_user_friendly_error(&raw_error);
                log_batch_failure("direct_batch_transcription", &raw_error);
                return Err(crate::BatchFailure::DirectRequestFailed {
                    provider: provider.to_string(),
                    message,
                }
                .into());
            }
            Err(_) => {
                tracing::error!(
                    timeout_seconds = timeout.as_secs(),
                    "batch transcription timed out"
                );
                return Err(crate::BatchFailure::DirectRequestTimedOut {
                    provider: provider.to_string(),
                    timeout_seconds: timeout.as_secs(),
                }
                .into());
            }
        };
        tracing::info!("batch transcription completed");

        Ok(BatchRunOutput {
            session_id: params.session_id,
            mode: BatchRunMode::Direct,
            response,
        })
    }
    .instrument(span)
    .await
}

async fn transcribe_with_rate_limit_retry<A: BatchSttAdapter>(
    client: &owhisper_client::BatchClient<A>,
    file_path: &str,
) -> Result<Response, owhisper_client::Error> {
    let mut attempt = 0;
    loop {
        let error = match client.transcribe_file(file_path).await {
            Ok(response) => return Ok(response),
            Err(error) => error,
        };
        if attempt >= RATE_LIMIT_MAX_RETRIES {
            return Err(error);
        }
        let Some(delay) = rate_limit_retry_delay(&error, attempt) else {
            return Err(error);
        };
        attempt += 1;
        tracing::warn!(
            attempt,
            delay_seconds = delay.as_secs(),
            "batch transcription rate limited, retrying"
        );
        tokio::time::sleep(delay).await;
    }
}

pub(super) fn rate_limit_retry_delay(
    error: &owhisper_client::Error,
    attempt: u32,
) -> Option<Duration> {
    let body = match error {
        owhisper_client::Error::UnexpectedStatus { status, body } if status.as_u16() == 429 => {
            Some(body.as_str())
        }
        owhisper_client::Error::ProviderFailure {
            status: Some(status),
            ..
        } if status.as_u16() == 429 => None,
        _ => return None,
    };
    let backoff = RATE_LIMIT_BASE_DELAY.saturating_mul(2u32.saturating_pow(attempt));
    let delay = body.and_then(server_retry_delay).unwrap_or(backoff);
    Some(delay.min(RATE_LIMIT_MAX_DELAY))
}

/// Google APIs return `google.rpc.RetryInfo` in the 429 body, e.g.
/// `{"error":{"details":[{"retryDelay":"37s"}]}}`.
fn server_retry_delay(body: &str) -> Option<Duration> {
    let payload: serde_json::Value = serde_json::from_str(body).ok()?;
    payload
        .pointer("/error/details")?
        .as_array()?
        .iter()
        .find_map(|detail| detail.get("retryDelay"))
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.strip_suffix('s'))
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .map(Duration::from_secs_f64)
}

pub(super) fn direct_batch_timeout_for_audio(audio_duration: Option<Duration>) -> Duration {
    let timeout = audio_duration
        .map(|duration| {
            duration
                .saturating_mul(DIRECT_BATCH_AUDIO_DURATION_MULTIPLIER)
                .saturating_add(DIRECT_BATCH_TIMEOUT_BUFFER)
        })
        .unwrap_or(DIRECT_BATCH_TIMEOUT_FLOOR);

    timeout
        .max(DIRECT_BATCH_TIMEOUT_FLOOR)
        .min(DIRECT_BATCH_TIMEOUT_CEILING)
}
