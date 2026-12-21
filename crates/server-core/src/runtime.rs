//! Start-up pieces both binaries share: reading the environment and serving.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::Router;

use crate::blob::{Blobs, S3Config};
use crate::engine::local::{LocalConfig, LocalEngine};
use crate::engine::runpod::{RunPodConfig, RunPodEngine};
use crate::engine::{Engine, EngineRouter};

/// A variable that is set and not blank.
pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

pub fn env_or(name: &str, default: &str) -> String {
    env(name).unwrap_or_else(|| default.to_string())
}

pub fn env_flag(name: &str) -> bool {
    env(name)
        .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

/// The local engine (speaches and Ollama next to the server) and RunPod, as configured.
///
/// The local engine is always offered: without speaches or Ollama it still
/// embeds for search by meaning when the server was built with `onnx`.
/// The local engine's settings from the environment.
pub fn local_config(models_dir: &Path) -> LocalConfig {
    LocalConfig {
        stt_url: env("LIBRELOG_STT_URL"),
        ollama_url: env("LIBRELOG_OLLAMA_URL"),
        models_dir: models_dir.to_path_buf(),
        default_stt_model: env_or("LIBRELOG_STT_MODEL", "Systran/faster-whisper-small"),
        default_llm_model: env_or("LIBRELOG_LLM_MODEL", "qwen2.5:3b"),
        ollama_embedding_model: env_or(
            "LIBRELOG_OLLAMA_EMBEDDING_MODEL",
            "jeffh/intfloat-multilingual-e5-small:f16",
        ),
    }
}

pub fn engine_from_env(models_dir: &Path, local: bool) -> EngineRouter {
    let local: Option<Arc<dyn Engine>> =
        local.then(|| Arc::new(LocalEngine::new(local_config(models_dir))) as Arc<dyn Engine>);
    let runpod: Option<Arc<dyn Engine>> = env("RUNPOD_API_KEY").map(|key| {
        let mut config = RunPodConfig::new(key);
        config.stt_endpoint = env("RUNPOD_STT_ENDPOINT");
        config.llm_endpoint = env("RUNPOD_LLM_ENDPOINT");
        config.embedding_endpoint = env("RUNPOD_EMBEDDING_ENDPOINT");
        if let Some(model) = env("RUNPOD_STT_MODEL") {
            config.stt_model = model;
        }
        if let Some(model) = env("RUNPOD_LLM_MODEL") {
            config.llm_model = model;
        }
        if let Some(model) = env("RUNPOD_EMBEDDING_MODEL") {
            config.embedding_model = model;
        }
        Arc::new(RunPodEngine::new(config)) as Arc<dyn Engine>
    });
    EngineRouter::new(local, runpod)
}

/// S3 (or any S3-compatible store) when a bucket is named, else a folder.
pub fn blobs_from_env(data_dir: &Path) -> Result<Blobs, object_store::Error> {
    match env("LIBRELOG_S3_BUCKET") {
        Some(bucket) => Blobs::s3(S3Config {
            bucket,
            region: env("LIBRELOG_S3_REGION"),
            endpoint: env("LIBRELOG_S3_ENDPOINT"),
            access_key_id: env("LIBRELOG_S3_ACCESS_KEY_ID"),
            secret_access_key: env("LIBRELOG_S3_SECRET_ACCESS_KEY"),
        }),
        None => Blobs::local(&data_dir.join("files")),
    }
}

/// SMTP for invitations and sign-in codes, when `LIBRELOG_SMTP_URL` is set.
pub fn mailer_from_env() -> Result<Option<Arc<dyn crate::mailer::Mailer>>, String> {
    let Some(url) = env("LIBRELOG_SMTP_URL") else {
        return Ok(None);
    };
    #[cfg(feature = "smtp")]
    {
        let from = env_or("LIBRELOG_SMTP_FROM", "Librelog <no-reply@localhost>");
        Ok(Some(Arc::new(crate::mailer::Smtp::new(&url, &from)?)))
    }
    #[cfg(not(feature = "smtp"))]
    {
        let _ = url;
        Err("LIBRELOG_SMTP_URL is set but this build has no SMTP support".into())
    }
}

pub fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_env("LIBRELOG_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=warn,sqlx=warn"));
    let json = env("LIBRELOG_LOG_FORMAT").is_some_and(|f| f == "json");
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if json {
        builder.json().init();
    } else {
        builder.init();
    }
}

/// Serves the API and, when given, public pages on their own address, until
/// SIGTERM or Ctrl-C.
pub async fn serve(
    api_addr: SocketAddr,
    api: Router,
    public: Option<(SocketAddr, Router)>,
) -> std::io::Result<()> {
    let api_listener = tokio::net::TcpListener::bind(api_addr).await?;
    tracing::info!(%api_addr, "API listening");
    let api_server = axum::serve(
        api_listener,
        api.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown());
    match public {
        Some((public_addr, public)) => {
            let public_listener = tokio::net::TcpListener::bind(public_addr).await?;
            tracing::info!(%public_addr, "public pages listening");
            let public_server = axum::serve(
                public_listener,
                public.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown());
            let (a, b) = tokio::join!(api_server, public_server);
            a?;
            b
        }
        None => api_server.await,
    }
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
    tracing::info!("shutting down");
}
