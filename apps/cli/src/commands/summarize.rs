//! Summarizes an audio file or a transcript with the AI provider the app is
//! set to use, or one named with flags and environment variables.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anlg_agent_access as access;
use anlg_pii::Redactor;
use serde_json::{Value, json};

use super::local_transcribe::ai_setting;
use super::transcribe;
use crate::cli::{EngineArgs, LlmArgs, Processing, TranscriptFormat};
use crate::{Args, Error, Result, db, output};

pub const API_KEY_ENV: &str = "LIBRELOG_LLM_API_KEY";
const TIMEOUT: Duration = Duration::from_secs(10 * 60);
const TEXT_EXTENSIONS: &[&str] = &["txt", "md", "markdown", "srt", "vtt"];
/// Providers the app signs in to, or runs itself, which the CLI cannot reach.
const APP_ONLY: &[&str] = &[
    "claude",
    "chatgpt",
    "github_copilot",
    "kimi_code",
    "builtin",
    "apple_foundation",
    "amazon_bedrock",
    "google_vertex_ai",
];
/// Providers on this computer, which need no key.
const KEYLESS: &[&str] = &["ollama", "lmstudio", "unsloth", "custom"];
const PROMPT: &str = "You summarize meeting transcripts. Write a concise Markdown summary in the language of the transcript: a short overview paragraph, then the sections ## Key points, ## Decisions and ## Action items (with owners and dates when they were named). Leave out a section with nothing in it. Use only what the transcript says.";

pub struct Request {
    pub file: PathBuf,
    pub language: Option<String>,
    pub out: Option<PathBuf>,
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub id: String,
    pub model: String,
    pub base_url: String,
    pub api_key: Option<String>,
}

pub async fn run(
    args: &Args,
    engine: &EngineArgs,
    llm: &LlmArgs,
    request: Request,
    json: bool,
    env_key: Option<String>,
) -> Result<()> {
    let provider = resolve_provider(args, llm, env_key).await?;
    let transcript = if is_transcript(&request.file) {
        std::fs::read_to_string(&request.file).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound(format!("transcript {}", request.file.display()))
            } else {
                Error::operation("read the transcript", error.to_string())
            }
        })?
    } else {
        transcribe::transcript(
            args,
            engine,
            &transcribe::Request {
                file: request.file.clone(),
                language: request.language.clone(),
                format: Some(TranscriptFormat::Text),
                words: false,
                processing: Processing::None,
                out: None,
                force: false,
            },
            TranscriptFormat::Text,
        )
        .await?
    };
    let transcript = transcript.trim();
    if transcript.is_empty() {
        return Err(Error::InvalidRequest(format!(
            "{} has nothing to summarize",
            request.file.display()
        )));
    }
    // The app's choice of what to hide, or its default where there is no app.
    let mut redactor = if access::stays_on_this_computer(&provider.base_url) {
        Redactor::default()
    } else if db::resolve_path(args)?.is_file() {
        access::private_data_redactor(db::open(args).await?.pool())
            .await
            .map_err(|error| Error::operation("hide private data", error.to_string()))?
    } else {
        Redactor::new(anlg_pii::kinds_from_setting(None).map_err(Error::InvalidRequest)?)
    };
    let transcript = redactor.redact(transcript);
    let summary = redactor.restore(&summarize(&provider, &transcript).await?);
    let rendered = if json {
        output::json(
            "summarize",
            &json!({
                "summary": summary,
                "transcript": transcript,
                "provider": provider.id,
                "model": provider.model,
            }),
            None,
        )?
    } else {
        summary
    };
    match request.out.as_deref() {
        Some(path) => output::write_or_emit(&format!("{rendered}\n"), Some(path), request.force),
        None => {
            output::emit(&rendered);
            Ok(())
        }
    }
}

fn is_transcript(file: &Path) -> bool {
    file.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| TEXT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The flags and environment first, then the app's AI settings.
pub async fn resolve_provider(
    args: &Args,
    llm: &LlmArgs,
    env_key: Option<String>,
) -> Result<Provider> {
    let mut selected = (String::new(), String::new());
    let mut stored = Value::Null;
    let database = db::resolve_path(args)?;
    if database.is_file() {
        let db = db::open(args).await?;
        let mut connection = db
            .pool()
            .acquire()
            .await
            .map_err(|error| Error::operation("read settings", error.to_string()))?;
        selected = (
            ai_setting(&mut connection, "current_llm_provider").await?,
            ai_setting(&mut connection, "current_llm_model").await?,
        );
        let id = llm.provider.as_deref().unwrap_or(&selected.0);
        stored = stored_provider(&mut connection, id).await?;
    }

    let id = llm
        .provider
        .clone()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| selected.0.clone());
    if id.is_empty() {
        return Err(Error::InvalidRequest(
            "No AI provider is set. Choose one in Librelog > Settings > Intelligence, or pass --provider and --llm-model".into(),
        ));
    }
    if APP_ONLY.contains(&id.as_str()) {
        return Err(Error::InvalidRequest(format!(
            "The {id} provider works only inside Librelog. Pass --provider with an API provider, such as openai, anthropic or ollama"
        )));
    }
    let model = llm
        .llm_model
        .clone()
        .or_else(|| (id == selected.0).then(|| selected.1.clone()))
        .filter(|model| !model.trim().is_empty())
        .ok_or_else(|| Error::InvalidRequest(format!("Pass --llm-model with a model of {id}")))?;
    let text = |key: &str| {
        stored
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let base_url = llm
        .base_url
        .clone()
        .or_else(|| text("base_url"))
        .or_else(|| default_base_url(&id).map(str::to_string))
        .ok_or_else(|| Error::InvalidRequest(format!("Pass --base-url for {id}")))?
        .trim_end_matches('/')
        .to_string();
    // The app keeps keys in the system keychain; older versions kept them in
    // the settings row, which the CLI still reads.
    let api_key = env_key
        .filter(|key| !key.trim().is_empty())
        .or_else(|| text("api_key"));
    if api_key.is_none() && !KEYLESS.contains(&id.as_str()) {
        return Err(Error::InvalidRequest(format!(
            "Set {API_KEY_ENV} to the {id} API key; the CLI can't read the keys Librelog keeps in the system keychain"
        )));
    }
    Ok(Provider {
        id,
        model,
        base_url,
        api_key,
    })
}

async fn stored_provider(connection: &mut sqlx::SqliteConnection, id: &str) -> Result<Value> {
    let row: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(format!("ai_provider:llm:{id}"))
            .fetch_optional(&mut *connection)
            .await
            .map_err(|error| Error::operation("read settings", error.to_string()))?;
    if let Some(value) = row.and_then(|row| serde_json::from_str::<Value>(&row).ok())
        && value.is_object()
    {
        return Ok(value);
    }
    let legacy: Option<String> = sqlx::query_scalar(
        "SELECT value_json FROM app_settings WHERE id = 'legacy_settings_document'",
    )
    .fetch_optional(&mut *connection)
    .await
    .map_err(|error| Error::operation("read settings", error.to_string()))?;
    Ok(legacy
        .and_then(|row| serde_json::from_str::<Value>(&row).ok())
        .and_then(|document| document.get("ai")?.get("llm")?.get(id).cloned())
        .unwrap_or(Value::Null))
}

fn default_base_url(id: &str) -> Option<&'static str> {
    Some(match id {
        "anthropic" => "https://api.anthropic.com/v1",
        "openai" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "ollama" => "http://127.0.0.1:11434/v1",
        "lmstudio" => "http://127.0.0.1:1234/v1",
        "unsloth" => "http://127.0.0.1:8888/v1",
        "groq" => "https://api.groq.com/openai/v1",
        "mistral" => "https://api.mistral.ai/v1",
        "deepseek" => "https://api.deepseek.com",
        "xai" | "grok" => "https://api.x.ai/v1",
        "together" => "https://api.together.xyz/v1",
        "fireworks" => "https://api.fireworks.ai/inference/v1",
        "cerebras" => "https://api.cerebras.ai/v1",
        "venice" => "https://api.venice.ai/api/v1",
        "moonshot" => "https://api.moonshot.ai/v1",
        "zai" => "https://api.z.ai/api/paas/v4",
        "alibaba_cloud" => "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        "siliconflow" => "https://api.siliconflow.com/v1",
        "scaleway" => "https://api.scaleway.ai/v1",
        "tinfoil" => "https://inference.tinfoil.sh/v1",
        "cohere" => "https://api.cohere.ai/compatibility/v1",
        "meta" => "https://api.meta.ai/v1",
        "google_generative_ai" => "https://generativelanguage.googleapis.com/v1beta/openai",
        _ => return None,
    })
}

/// Anthropic's Messages API for Anthropic, the OpenAI chat completions API
/// that every other provider offers.
pub async fn summarize(provider: &Provider, transcript: &str) -> Result<String> {
    let anthropic = provider.id == "anthropic";
    let (path, body) = if anthropic {
        (
            "/messages",
            json!({
                "model": provider.model,
                "max_tokens": 4096,
                "system": PROMPT,
                "messages": [{ "role": "user", "content": transcript }],
            }),
        )
    } else {
        (
            "/chat/completions",
            json!({
                "model": provider.model,
                "messages": [
                    { "role": "system", "content": PROMPT },
                    { "role": "user", "content": transcript },
                ],
            }),
        )
    };
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .map_err(|error| Error::operation("summarize", error.to_string()))?;
    let mut request = client
        .post(format!("{}{path}", provider.base_url))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string());
    if let Some(key) = &provider.api_key {
        request = if anthropic {
            request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
        } else {
            request.bearer_auth(key)
        };
    }
    let response = request
        .send()
        .await
        .map_err(|error| Error::operation("summarize", error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| Error::operation("summarize", error.to_string()))?;
    let answer = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let message = answer
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map_or_else(|| text.trim().to_string(), str::to_string);
        return Err(Error::operation(
            "summarize",
            format!("{} answered {status}: {message}", provider.id),
        ));
    }
    let summary = if anthropic {
        answer
            .get("content")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("")
            })
    } else {
        answer
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    summary
        .map(|summary| summary.trim().to_string())
        .filter(|summary| !summary.is_empty())
        .ok_or_else(|| Error::operation("summarize", format!("{} sent no summary", provider.id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Engine;
    use crate::local_api::tests::mock_server;

    #[tokio::test]
    async fn summarizes_a_transcript_with_the_apps_provider_and_model() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("app.db");
        let db = anlg_db_core::Db::connect_local_plain(&db_path)
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let (url, received) = mock_server(vec![(
            200,
            json!({ "choices": [{ "message": { "content": "## Decisions\n- Ship it" } }] })
                .to_string(),
        )])
        .await;
        for (id, value) in [
            ("current_llm_provider", json!("openrouter")),
            ("current_llm_model", json!("some/model")),
            (
                "ai_provider:llm:openrouter",
                json!({ "base_url": format!("{url}/v1"), "api_key": "" }),
            ),
        ] {
            sqlx::query("INSERT INTO app_settings (id, value_json) VALUES (?, ?)")
                .bind(id)
                .bind(value.to_string())
                .execute(db.pool())
                .await
                .unwrap();
        }
        let transcript = dir.path().join("standup.txt");
        std::fs::write(&transcript, "We agreed to ship it on Friday.").unwrap();
        let out = dir.path().join("standup.md");
        let args = Args {
            base: None,
            db_path: Some(db_path),
            json: false,
            command: crate::cli::Command::Doctor,
        };
        let llm = LlmArgs {
            provider: None,
            llm_model: None,
            base_url: None,
        };
        let engine = EngineArgs {
            engine: Engine::Local,
            model: None,
        };
        let request = |out: &Path| Request {
            file: transcript.clone(),
            language: None,
            out: Some(out.to_path_buf()),
            force: false,
        };
        assert!(
            run(&args, &engine, &llm, request(&out), false, None)
                .await
                .is_err()
        );

        run(
            &args,
            &engine,
            &llm,
            request(&out),
            false,
            Some("sk-test".into()),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "## Decisions\n- Ship it\n"
        );
        let (head, body) = &received.lock().unwrap()[0];
        assert!(head.starts_with("POST /v1/chat/completions "));
        assert!(
            head.lines()
                .any(|line| line.eq_ignore_ascii_case("authorization: Bearer sk-test"))
        );
        let body: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(body["model"], "some/model");
        assert_eq!(
            body["messages"][1]["content"],
            "We agreed to ship it on Friday."
        );
    }
}
