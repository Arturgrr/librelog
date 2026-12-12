//! `librelog-cloud`: the managed Librelog server.
//!
//! The same core as `librelog-server`, with Cloud's rules: plans, sign-in by
//! e-mail, billing through Stripe, processing on RunPod, end-to-end
//! encryption on by default, custom domains for public links, and data kept
//! in the region `LIBRELOG_DATA_REGION` names (Brazil for Librelog Cloud).

mod account;
mod policy;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anlg_server_core::runtime::{env, env_flag, env_or};
use anlg_server_core::{AppState, Parts, config, db, runtime};
use anlg_server_protocol::ServerKind;
use anyhow::Context;

fn config() -> config::Config {
    config::Config {
        kind: ServerKind::Cloud,
        default_name: env_or("LIBRELOG_NAME", "Librelog Cloud"),
        version: env!("CARGO_PKG_VERSION").into(),
        data_dir: PathBuf::from(env_or("LIBRELOG_DATA_DIR", "/data")),
        public_url: env("LIBRELOG_PUBLIC_URL"),
        api_url: env("LIBRELOG_API_URL"),
        workers: env("LIBRELOG_WORKERS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(4),
        trust_proxy: env_flag("LIBRELOG_TRUST_PROXY"),
        ffmpeg: env_or("LIBRELOG_FFMPEG", "ffmpeg"),
        ffprobe: env_or("LIBRELOG_FFPROBE", "ffprobe"),
        update_hook: None,
        update_check_url: None,
        update_command: "Librelog Cloud is updated by its operator.".into(),
        data_region: Some(env_or("LIBRELOG_DATA_REGION", "Brazil (São Paulo)")),
    }
}

fn cloud_config() -> account::CloudConfig {
    account::CloudConfig {
        stripe_secret_key: env("STRIPE_SECRET_KEY"),
        stripe_webhook_secret: env("STRIPE_WEBHOOK_SECRET"),
        stripe_price_personal: env("STRIPE_PRICE_PERSONAL"),
        stripe_price_team: env("STRIPE_PRICE_TEAM"),
        billing_return_url: env_or("LIBRELOG_BILLING_RETURN_URL", "https://librelog.app/cloud"),
        links_host: env_or("LIBRELOG_LINKS_HOST", "links.librelog.app"),
        admin_token: env("LIBRELOG_ADMIN_TOKEN"),
        stripe_api: env_or("STRIPE_API_URL", "https://api.stripe.com"),
    }
}

fn blocklist() -> anyhow::Result<HashSet<String>> {
    let Some(path) = env("LIBRELOG_BLOCKLIST_PATH") else {
        return Ok(HashSet::new());
    };
    let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {path}"))?;
    Ok(text
        .lines()
        .map(|line| line.trim().to_ascii_lowercase())
        .filter(|line| line.len() == 64)
        .collect())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    runtime::init_tracing();
    let config = config();
    tokio::fs::create_dir_all(&config.data_dir).await?;
    let database_url = env("DATABASE_URL").context("DATABASE_URL (PostgreSQL) is required")?;
    let db = db::Db::connect(&database_url)
        .await
        .context("cannot open the database")?;
    if env("LIBRELOG_S3_BUCKET").is_none() {
        tracing::warn!("LIBRELOG_S3_BUCKET is not set; files are kept on this machine's disk");
    }
    let blobs = runtime::blobs_from_env(&config.data_dir)?;
    // Cloud processes on RunPod; a local engine only embeds (search by meaning).
    let engine = runtime::engine_from_env(&config.models_dir(), env_flag("LIBRELOG_LOCAL_ENGINE"));
    let mailer = runtime::mailer_from_env().map_err(anyhow::Error::msg)?;
    if mailer.is_none() {
        tracing::warn!("LIBRELOG_SMTP_URL is not set; nobody can sign in");
    }
    let policy = Arc::new(policy::Cloud {
        blocklist: blocklist()?,
        data_region: config.data_region.clone().unwrap_or_default(),
    });
    let state = AppState::new(Parts {
        db,
        blobs,
        config,
        policy,
        engine,
        mailer,
    });
    anlg_server_core::spawn_background(&state);
    let cloud = account::Cloud {
        state: state.clone(),
        config: cloud_config(),
    };
    let api = anlg_server_core::router(state.clone()).merge(account::router(cloud));
    let public = anlg_server_core::public::router(state);
    let api_addr: SocketAddr = env_or("LIBRELOG_ADDR", "0.0.0.0:8787").parse()?;
    let public_addr: SocketAddr = env_or("LIBRELOG_PUBLIC_ADDR", "0.0.0.0:8788").parse()?;
    runtime::serve(api_addr, api, Some((public_addr, public))).await?;
    Ok(())
}
