//! Corti (corti.ai) speech to text: `/transcribe` over a WebSocket while
//! recording, and the interaction REST flow (create, upload, transcribe,
//! delete) for a recording that is done. The flow and the sign-in follow
//! OpenWhispr's `cortiStreaming.js`, `cortiTranscription.js` and
//! `cortiAuth.js` (MIT, Copyright (c) 2024 OpenWhispr Team).
//!
//! The API key is `client id:client secret`, which buys a five-minute token.
//! The tenant is `base` unless the base URL ends in another name, as in
//! `https://api.eu.corti.app/acme`.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anlg_language::Language;
use anlg_ws_client::client::Message;
use owhisper_interface::ListenParams;
use owhisper_interface::batch::{Alternatives, Channel, Response, Results, Word};
use owhisper_interface::stream::StreamResponse;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    BatchFuture, BatchSttAdapter, ClientWithMiddleware, LanguageQuality, LanguageSupport,
    MIXED_CAPTURE_CHANNEL, RealtimeSttAdapter, http::ensure_success, is_local_host, segment,
};
use crate::error::Error;
use crate::polling::{PollingConfig, PollingResult, poll_until};

const DEFAULT_BASE: &str = "https://api.eu.corti.app";
const LIVE_PATH: &str = "/audio-bridge/v2/transcribe";
const SAMPLE_RATE: u32 = 16_000;
const MAX_KEYTERMS: usize = 1_000;
const MAX_KEYTERM_CHARS: usize = 50;
/// <https://docs.corti.ai/stt/languages.md>
const LANGUAGES: &[&str] = &[
    "da", "en", "fr", "de", "es", "sv", "ar", "nl", "fi", "hu", "no", "bg", "yue", "hr", "cs",
    "et", "el", "he", "hi", "it", "ja", "ko", "lv", "lt", "ms", "zh", "mt", "mr", "pl", "pt", "ro",
    "ru", "sk", "sl", "sw", "ta", "th", "tr", "uk", "ur", "vi",
];
const REGIONAL: &[&str] = &["en-US", "en-AU", "en-GB", "fr-CH", "de-CH"];

#[derive(Default)]
struct Session {
    samples: u64,
    end: f64,
}

#[derive(Clone, Default)]
pub struct CortiAdapter {
    session: Arc<Mutex<Session>>,
}

/// Where requests go. Only Corti's two regions, or a local server for tests,
/// ever get the client secret.
struct Target {
    api: url::Url,
    tenant: String,
}

impl Target {
    fn parse(base: &str) -> Result<Self, Error> {
        let invalid = |message: &str| Error::provider_configuration("corti", message);
        let mut api = url::Url::parse(if base.is_empty() { DEFAULT_BASE } else { base })
            .map_err(|_| invalid("invalid base URL"))?;
        let host = api.host_str().unwrap_or_default();
        let corti =
            api.scheme() == "https" && matches!(host, "api.eu.corti.app" | "api.us.corti.app");
        if !corti && !is_local_host(host) {
            return Err(invalid(
                "the base URL must be https://api.eu.corti.app or https://api.us.corti.app",
            ));
        }
        let tenant = match api.path().trim_matches('/') {
            "" => "base".to_owned(),
            tenant => tenant.to_owned(),
        };
        if !tenant
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(invalid("invalid tenant name"));
        }
        api.set_query(None);
        api.set_fragment(None);
        api.set_path("/");
        Ok(Self { api, tenant })
    }

    fn token_url(&self) -> url::Url {
        let mut url = self.api.clone();
        if let Some(region) = url.host_str().and_then(|host| host.strip_prefix("api.")) {
            let auth = format!("auth.{region}");
            url.set_host(Some(&auth)).expect("a host with another name");
        }
        url.set_path(&format!(
            "/realms/{}/protocol/openid-connect/token",
            self.tenant
        ));
        url
    }

    fn path(&self, path: &str) -> String {
        let mut url = self.api.clone();
        url.set_path(&format!("/v2/interactions/{path}"));
        url.to_string()
    }

    fn live_url(&self, token: Option<&str>) -> url::Url {
        let mut url = self.api.clone();
        let scheme = if url.scheme() == "http" { "ws" } else { "wss" };
        url.set_scheme(scheme)
            .expect("http and ws are both special");
        url.set_path(LIVE_PATH);
        if let Some(region) = url
            .host_str()
            .and_then(|host| host.strip_prefix("api.")?.strip_suffix(".corti.app"))
            .map(str::to_owned)
        {
            url.query_pairs_mut().append_pair("environment", &region);
        }
        url.query_pairs_mut()
            .append_pair("tenant-name", &self.tenant);
        if let Some(token) = token {
            url.query_pairs_mut()
                .append_pair("token", &format!("Bearer {token}"));
        }
        url
    }

    /// Swaps the client id and secret for an access token.
    async fn token(&self, key: &str) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct Token {
            access_token: String,
        }

        let Some((id, secret)) = key
            .trim()
            .split_once(':')
            .map(|(id, secret)| (id.trim(), secret.trim()))
            .filter(|(id, secret)| !id.is_empty() && !secret.is_empty())
        else {
            return Err(Error::provider_configuration(
                "corti",
                "Enter the API key as your Corti client ID and client secret with a colon between them.",
            ));
        };
        let response = reqwest::Client::new()
            .post(self.token_url())
            .timeout(Duration::from_secs(12))
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", id),
                ("client_secret", secret),
                ("scope", "openid"),
            ])
            .send()
            .await?;
        let token: Token = ensure_success(response).await?.json().await?;
        Ok(token.access_token)
    }
}

impl CortiAdapter {
    pub fn is_corti_url(base_url: &str) -> bool {
        super::host_matches(base_url, |host| host.ends_with(".corti.app"))
    }

    /// Corti takes one language per recording and detects none.
    pub fn language_support(languages: &[Language]) -> LanguageSupport {
        if languages.len() <= 1 && languages.iter().all(|language| code(language).is_some()) {
            LanguageSupport::Supported {
                quality: LanguageQuality::NoData,
            }
        } else {
            LanguageSupport::NotSupported
        }
    }
}

fn code(language: &Language) -> Option<&'static str> {
    let bcp47 = language.bcp47_code();
    if let Some(regional) = REGIONAL
        .iter()
        .find(|code| code.eq_ignore_ascii_case(&bcp47))
    {
        return Some(regional);
    }
    let code = match language.iso639_code() {
        "nb" | "nn" => "no",
        code => code,
    };
    match *LANGUAGES.iter().find(|known| **known == code)? {
        "zh" => Some("cmn"),
        code => Some(code),
    }
}

fn primary_language(params: &ListenParams) -> Result<&'static str, Error> {
    match &params.languages[..] {
        [] => Ok("en"),
        [language] => code(language).ok_or_else(|| {
            Error::provider_configuration("corti", "Corti doesn't transcribe this language.")
        }),
        _ => Err(Error::provider_configuration(
            "corti",
            "Corti takes one language per recording; choose a single spoken language.",
        )),
    }
}

/// The meeting title, participants and Dictionary, as Corti's key terms.
fn keyterms(params: &ListenParams) -> Option<Value> {
    let terms: Vec<_> = params
        .keywords
        .iter()
        .map(|term| term.trim())
        .filter(|term| !term.is_empty() && term.chars().count() <= MAX_KEYTERM_CHARS)
        .take(MAX_KEYTERMS)
        .map(|term| json!({ "term": term }))
        .collect();
    (!terms.is_empty()).then(|| json!({ "terms": terms }))
}

impl RealtimeSttAdapter for CortiAdapter {
    fn fork_session(&self) -> Self {
        Self::default()
    }

    fn provider_name(&self) -> &'static str {
        "corti"
    }

    fn initial_response_type(&self) -> Option<&'static str> {
        Some("CONFIG_ACCEPTED")
    }

    fn required_sample_rate(&self) -> Option<u32> {
        Some(SAMPLE_RATE)
    }

    fn is_supported_languages(&self, languages: &[Language], _model: Option<&str>) -> bool {
        Self::language_support(languages).is_supported()
    }

    fn supports_native_multichannel(&self) -> bool {
        false
    }

    fn build_ws_url(&self, api_base: &str, _params: &ListenParams, _channels: u8) -> url::Url {
        Target::parse(api_base)
            .or_else(|_| Target::parse(DEFAULT_BASE))
            .expect("the default URL is valid")
            .live_url(None)
    }

    // Without a token Corti refuses the connection, which reads as a wrong key.
    fn build_ws_url_with_api_key(
        &self,
        api_base: &str,
        _params: &ListenParams,
        _channels: u8,
        api_key: Option<&str>,
    ) -> impl std::future::Future<Output = Option<url::Url>> + Send {
        let target = Target::parse(api_base);
        let key = api_key.unwrap_or_default().to_owned();
        async move {
            let target = target.ok()?;
            match target.token(&key).await {
                Ok(token) => Some(target.live_url(Some(&token))),
                Err(error) => {
                    tracing::warn!(%error, "corti_sign_in_failed");
                    None
                }
            }
        }
    }

    // The token goes in the address, as Corti asks.
    fn build_auth_header(&self, _api_key: Option<&str>) -> Option<(&'static str, String)> {
        None
    }

    fn keep_alive_message(&self) -> Option<Message> {
        None
    }

    fn finalize_message(&self) -> Message {
        segment::message(json!({ "type": "flush" }))
    }

    fn finalize_messages(&self) -> Vec<Message> {
        vec![
            self.finalize_message(),
            segment::message(json!({ "type": "end" })),
        ]
    }

    fn initial_message(
        &self,
        _api_key: Option<&str>,
        params: &ListenParams,
        _channels: u8,
    ) -> Option<Message> {
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = Session::default();
        let mut configuration = json!({
            // Corti answers CONFIG_DENIED to a language it doesn't have.
            "primaryLanguage": primary_language(params).unwrap_or("unsupported"),
            "interimResults": true,
            "automaticPunctuation": true,
            "audioFormat": format!("audio/pcm; rate={SAMPLE_RATE}; channels=1; bits=16"),
        });
        if let Some(keyterms) = keyterms(params) {
            configuration["keyterms"] = keyterms;
        }
        Some(segment::message(
            json!({ "type": "config", "configuration": configuration }),
        ))
    }

    fn audio_to_message(&self, audio: bytes::Bytes) -> Message {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .samples += audio.len() as u64 / 2;
        Message::Binary(audio)
    }

    fn parse_response(&self, raw: &str) -> Vec<StreamResponse> {
        let Ok(event) = serde_json::from_str::<Value>(raw) else {
            return vec![];
        };
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        match event["type"].as_str().unwrap_or_default() {
            "transcript" => {
                let data = &event["data"];
                let Some(text) = data["text"].as_str().map(str::trim) else {
                    return vec![];
                };
                let heard = session.samples as f64 / f64::from(SAMPLE_RATE);
                let start = data["start"].as_f64().unwrap_or(session.end);
                let end = data["end"].as_f64().unwrap_or(heard).max(start);
                let is_final = data["isFinal"] == true;
                if is_final {
                    session.end = session.end.max(end);
                }
                vec![segment::response(text, start, end, is_final, None)]
            }
            // Everything said before the stop has been transcribed.
            "flushed" => vec![segment::finished(session.end)],
            "error" => vec![segment::error(
                "corti",
                &json!({
                    "message": event["error"]["details"].as_str().unwrap_or("Corti error"),
                }),
            )],
            _ => vec![],
        }
    }
}

impl BatchSttAdapter for CortiAdapter {
    fn provider_name(&self) -> &'static str {
        "corti"
    }

    fn is_supported_languages(&self, languages: &[Language], _model: Option<&str>) -> bool {
        Self::language_support(languages).is_supported()
    }

    fn transcribe_file<'a, P: AsRef<Path> + Send + 'a>(
        &'a self,
        client: &'a ClientWithMiddleware,
        api_base: &'a str,
        api_key: &'a str,
        params: &'a ListenParams,
        file_path: P,
    ) -> BatchFuture<'a> {
        let path = file_path.as_ref().to_path_buf();
        Box::pin(async move {
            let target = Target::parse(api_base)?;
            let language = primary_language(params)?;
            let audio = tokio::fs::read(&path)
                .await
                .map_err(|e| Error::AudioProcessing(e.to_string()))?;
            let mut rest = Rest {
                client,
                target,
                key: api_key,
                token: String::new(),
                issued: std::time::Instant::now(),
            };
            rest.sign_in().await?;
            let created: Created = rest
                .send(
                    reqwest::Method::POST,
                    "",
                    Body::Json(json!({ "encounter": {
                        "identifier": format!("librelog-{}", uuid::Uuid::new_v4()),
                        "status": "completed",
                        "type": "consultation",
                    }})),
                )
                .await?;
            let result = rest
                .transcribe(&created.interaction_id, audio, language, params)
                .await;
            // Deleting the interaction deletes its recording and transcript too.
            rest.delete(&created.interaction_id).await;
            Ok(convert(result?, params))
        })
    }
}

/// Corti's tokens last five minutes; a long transcript takes longer.
const TOKEN_AGE: Duration = Duration::from_secs(4 * 60);

struct Rest<'a> {
    client: &'a ClientWithMiddleware,
    target: Target,
    key: &'a str,
    token: String,
    issued: std::time::Instant,
}

enum Body {
    None,
    Json(Value),
    Audio(Vec<u8>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    interaction_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Uploaded {
    recording_id: String,
}

#[derive(Deserialize)]
struct Transcript {
    id: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    transcripts: Option<Vec<Segment>>,
}

/// Times are in milliseconds.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    #[serde(default)]
    channel: i32,
    #[serde(default)]
    speaker_id: Option<i64>,
    text: String,
    start: f64,
    end: f64,
    #[serde(default)]
    delimiter_before: Option<String>,
}

impl Rest<'_> {
    async fn sign_in(&mut self) -> Result<(), Error> {
        self.token = self.target.token(self.key).await?;
        self.issued = std::time::Instant::now();
        Ok(())
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Body,
    ) -> Result<reqwest::Response, Error> {
        let request = self
            .client
            .request(method, self.target.path(path))
            .bearer_auth(&self.token)
            .header("Tenant-Name", &self.target.tenant);
        let request = match body {
            Body::None => request,
            Body::Json(json) => request
                .header("Content-Type", "application/json")
                .body(json.to_string()),
            Body::Audio(audio) => request
                .header("Content-Type", "application/octet-stream")
                .body(audio),
        };
        ensure_success(request.send().await?).await
    }

    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Body,
    ) -> Result<T, Error> {
        Ok(self.request(method, path, body).await?.json().await?)
    }

    async fn transcribe(
        &mut self,
        interaction: &str,
        audio: Vec<u8>,
        language: &str,
        params: &ListenParams,
    ) -> Result<Transcript, Error> {
        let uploaded: Uploaded = self
            .send(
                reqwest::Method::POST,
                &format!("{interaction}/recordings/"),
                Body::Audio(audio),
            )
            .await?;
        let mut request = json!({
            "recordingId": uploaded.recording_id,
            "primaryLanguage": language,
            "isMultichannel": params.channels == 2,
            "diarize": params.channels != 2 && params.num_speakers != Some(1),
            "wordLevel": { "enabled": true },
            "async": true,
        });
        if let Some(keyterms) = keyterms(params) {
            request["keyterms"] = keyterms;
        }
        // The upload can outlast the token.
        self.sign_in().await?;
        let started: Transcript = self
            .send(
                reqwest::Method::POST,
                &format!("{interaction}/transcripts/"),
                Body::Json(request),
            )
            .await?;
        let path = format!("{interaction}/transcripts/{}/", started.id);
        let rest = tokio::sync::Mutex::new(self);
        poll_until(
            || async {
                let mut rest = rest.lock().await;
                if rest.issued.elapsed() > TOKEN_AGE {
                    rest.sign_in().await?;
                }
                let transcript: Transcript =
                    rest.send(reqwest::Method::GET, &path, Body::None).await?;
                Ok(match transcript.status.as_deref() {
                    Some("failed") => PollingResult::Failed {
                        message: "Corti could not transcribe this recording.".into(),
                        retryable: false,
                    },
                    Some("processing") => PollingResult::Continue,
                    _ => PollingResult::Complete(transcript),
                })
            },
            PollingConfig {
                interval: Duration::from_secs(2),
                max_attempts: 1_800,
                timeout_error: "Corti took more than an hour to transcribe.".into(),
            },
        )
        .await
    }

    async fn delete(&mut self, interaction: &str) {
        let deleted = async {
            if self.issued.elapsed() > TOKEN_AGE {
                self.sign_in().await?;
            }
            self.request(reqwest::Method::DELETE, interaction, Body::None)
                .await
        };
        if let Err(error) = deleted.await {
            tracing::warn!(%error, "corti_interaction_not_deleted");
        }
    }
}

fn convert(transcript: Transcript, params: &ListenParams) -> Response {
    let channels = usize::from(params.channels.clamp(1, 2));
    let mixed = channels == 1 && params.num_speakers != Some(1);
    let mut alternatives: Vec<_> = (0..channels)
        .map(|_| Alternatives {
            transcript: String::new(),
            confidence: 1.0,
            words: Vec::new(),
        })
        .collect();
    for segment in transcript.transcripts.unwrap_or_default() {
        let channel = usize::try_from(segment.channel)
            .unwrap_or_default()
            .min(channels - 1);
        let alternative = &mut alternatives[channel];
        if !alternative.transcript.is_empty() {
            alternative
                .transcript
                .push_str(segment.delimiter_before.as_deref().unwrap_or(" "));
        }
        alternative.transcript.push_str(&segment.text);
        alternative.words.push(Word {
            punctuated_word: Some(segment.text.clone()),
            word: segment.text,
            start: segment.start / 1000.0,
            end: segment.end / 1000.0,
            confidence: 1.0,
            channel: if mixed {
                MIXED_CAPTURE_CHANNEL
            } else {
                channel as i32
            },
            speaker: segment
                .speaker_id
                .and_then(|speaker| usize::try_from(speaker).ok()),
        });
    }
    Response {
        metadata: json!({ "provider": "corti" }),
        results: Results {
            channels: alternatives
                .into_iter()
                .map(|alternative| Channel {
                    alternatives: vec![alternative],
                })
                .collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_string_contains, header, method, path},
    };

    async fn signing_in(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/realms/acme/protocol/openid-connect/token"))
            .and(body_string_contains("client_id=id&client_secret=secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "token", "expires_in": 300,
            })))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_recording_is_transcribed_and_then_deleted_from_corti() {
        let server = MockServer::start().await;
        signing_in(&server).await;
        let answer = |json: Value| ResponseTemplate::new(200).set_body_json(json);
        for (verb, route, response) in [
            ("POST", "/v2/interactions/", json!({"interactionId": "i"})),
            (
                "POST",
                "/v2/interactions/i/recordings/",
                json!({"recordingId": "r"}),
            ),
            (
                "POST",
                "/v2/interactions/i/transcripts/",
                json!({"id": "t", "status": "processing", "transcripts": null}),
            ),
            (
                "GET",
                "/v2/interactions/i/transcripts/t/",
                json!({"id": "t", "status": "completed", "transcripts": [
                    {"channel": 0, "participant": 0, "speakerId": 1, "text": "Hello", "start": 1000, "end": 1400, "delimiterBefore": ""},
                    {"channel": 0, "participant": 0, "speakerId": 1, "text": "there.", "start": 1400, "end": 1900, "delimiterBefore": " "},
                ]}),
            ),
        ] {
            Mock::given(method(verb))
                .and(path(route))
                .and(header("authorization", "Bearer token"))
                .and(header("tenant-name", "acme"))
                .respond_with(answer(response))
                .expect(1)
                .mount(&server)
                .await;
        }
        Mock::given(method("DELETE"))
            .and(path("/v2/interactions/i"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let file = tempfile::NamedTempFile::new().unwrap();
        let client = reqwest_middleware::ClientBuilder::new(reqwest::Client::new()).build();

        let response = CortiAdapter::default()
            .transcribe_file(
                &client,
                &format!("{}/acme", server.uri()),
                "id:secret",
                &ListenParams {
                    channels: 1,
                    languages: vec!["pt-BR".parse().unwrap()],
                    ..Default::default()
                },
                file.path(),
            )
            .await
            .unwrap();

        let alternative = &response.results.channels[0].alternatives[0];
        assert_eq!(alternative.transcript, "Hello there.");
        assert_eq!(alternative.words[1].start, 1.4);
        assert_eq!(alternative.words[1].speaker, Some(1));
        assert_eq!(alternative.words[1].channel, MIXED_CAPTURE_CHANNEL);
    }

    #[tokio::test]
    async fn live_signs_in_first_and_never_sends_the_secret_elsewhere() {
        let server = MockServer::start().await;
        signing_in(&server).await;
        let adapter = CortiAdapter::default();
        let url = adapter
            .build_ws_url_with_api_key(
                &format!("{}/acme?provider=corti", server.uri()),
                &ListenParams::default(),
                1,
                Some("id:secret"),
            )
            .await
            .unwrap();
        assert_eq!(url.scheme(), "ws");
        assert_eq!(url.path(), LIVE_PATH);
        assert_eq!(url.query(), Some("tenant-name=acme&token=Bearer+token"),);

        let eu = Target::parse("https://api.eu.corti.app").unwrap();
        assert_eq!(
            eu.token_url().as_str(),
            "https://auth.eu.corti.app/realms/base/protocol/openid-connect/token"
        );
        for elsewhere in [
            "https://corti.example.com",
            "http://api.eu.corti.app",
            "https://api.eu.corti.app/acme/x",
        ] {
            assert!(Target::parse(elsewhere).is_err(), "{elsewhere}");
        }
    }

    #[test]
    fn live_captions_replace_each_other_until_final_and_the_flush_ends_them() {
        let adapter = CortiAdapter::default();
        let read = |event: Value| {
            let responses = adapter.parse_response(&event.to_string());
            let [
                StreamResponse::TranscriptResponse {
                    channel,
                    is_final,
                    from_finalize,
                    start,
                    ..
                },
            ] = &responses[..]
            else {
                panic!("expected one transcript, got {responses:?}");
            };
            (
                channel.alternatives[0].transcript.clone(),
                *is_final,
                *from_finalize,
                *start,
            )
        };
        assert_eq!(
            read(json!({"type": "transcript", "data": {
                "text": "patient rep", "start": 1.0, "end": 1.5, "isFinal": false,
            }})),
            ("patient rep".into(), false, false, 1.0)
        );
        assert_eq!(
            read(json!({"type": "transcript", "data": {
                "text": "Patient reports pain.", "start": 1.0, "end": 3.2, "isFinal": true, "delimiterBefore": "",
            }})),
            ("Patient reports pain.".into(), true, false, 1.0)
        );
        assert_eq!(
            read(json!({"type": "flushed"})),
            ("".into(), true, true, 3.2)
        );
    }

    #[test]
    fn one_language_per_recording() {
        let supports = |codes: &[&str]| {
            let languages: Vec<Language> = codes.iter().map(|code| code.parse().unwrap()).collect();
            CortiAdapter::language_support(&languages).is_supported()
        };
        assert!(supports(&["pt-BR"]) && supports(&[]));
        assert!(!supports(&["pt", "en"]) && !supports(&["is"]));
        assert_eq!(code(&"en-GB".parse().unwrap()), Some("en-GB"));
        assert_eq!(code(&"zh".parse().unwrap()), Some("cmn"));
    }
}
