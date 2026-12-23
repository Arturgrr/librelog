//! `librelog-server`: the Librelog server you run yourself, on a VPS or at home.
//!
//! Everything is configured with environment variables (see
//! `docs/server/self-hosting.mdx`); the owner changes the rest from the app.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anlg_server_core::runtime::{env, env_flag, env_or};
use anlg_server_core::{AppState, Parts, auth, config, db, policy, runtime};
use anlg_server_protocol::{ServerKind, UserRole};
use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "librelog-server", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server (the default).
    Serve,
    /// Print the code that pairs the first device as the server's owner.
    OwnerCode,
    /// Make a code that pairs one more device to the owner's account, for when
    /// every paired device was lost.
    RecoveryCode,
    /// Copy the database to a file while the server runs (SQLite only).
    Backup { path: PathBuf },
    /// Put a backup from the owner's bucket into this new, empty server.
    /// The bucket's keys come from LIBRELOG_BACKUP_ACCESS_KEY_ID and
    /// LIBRELOG_BACKUP_SECRET_ACCESS_KEY.
    Restore {
        /// The bucket (or, with a file:// endpoint, the folder inside it).
        #[arg(long)]
        bucket: String,
        /// The S3 address, such as https://<account>.r2.cloudflarestorage.com, or file:///mnt/backups.
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long)]
        region: Option<String>,
        #[arg(long)]
        prefix: Option<String>,
        /// The backup to restore; the newest when left out.
        #[arg(long)]
        id: Option<String>,
    },
}

fn config() -> config::Config {
    let data_dir = PathBuf::from(env_or("LIBRELOG_DATA_DIR", "/data"));
    let update_hook = env("LIBRELOG_WATCHTOWER_URL").zip(env("LIBRELOG_WATCHTOWER_TOKEN"));
    config::Config {
        kind: ServerKind::SelfHosted,
        default_name: env_or("LIBRELOG_NAME", "Librelog"),
        version: env!("CARGO_PKG_VERSION").into(),
        data_dir,
        public_url: env("LIBRELOG_PUBLIC_URL"),
        api_url: env("LIBRELOG_API_URL"),
        workers: env("LIBRELOG_WORKERS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1),
        trust_proxy: env_flag("LIBRELOG_TRUST_PROXY"),
        ffmpeg: env_or("LIBRELOG_FFMPEG", "ffmpeg"),
        ffprobe: env_or("LIBRELOG_FFPROBE", "ffprobe"),
        update_hook,
        update_check_url: Some(env_or(
            "LIBRELOG_UPDATE_CHECK_URL",
            "https://api.github.com/repos/Arturgrr/librelog/releases?per_page=20",
        )),
        update_command: "docker compose pull && docker compose up -d".into(),
        data_region: env("LIBRELOG_DATA_REGION"),
    }
}

async fn state() -> anyhow::Result<AppState> {
    let config = config();
    tokio::fs::create_dir_all(&config.data_dir)
        .await
        .with_context(|| format!("cannot create {}", config.data_dir.display()))?;
    let database_url = env("DATABASE_URL")
        .unwrap_or_else(|| format!("sqlite://{}", config.data_dir.join("librelog.db").display()));
    let db = db::Db::connect(&database_url)
        .await
        .context("cannot open the database")?;
    let blobs = runtime::blobs_from_env(&config.data_dir).context("cannot open the file store")?;
    let engine = runtime::engine_from_env(&config.models_dir(), true);
    let mailer = runtime::mailer_from_env().map_err(anyhow::Error::msg)?;
    Ok(AppState::new(Parts {
        db,
        blobs,
        config,
        policy: Arc::new(policy::SelfHosted),
        engine,
        mailer,
    }))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    runtime::init_tracing();
    let cli = Cli::parse();
    let state = state().await?;
    match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => serve(state).await,
        Command::OwnerCode => {
            match auth::ensure_owner_code(&state).await.map_err(anyhow_api)? {
                Some(code) => println!("{code}"),
                None => {
                    println!("This server already has an owner. Use recovery-code to add a device.")
                }
            }
            Ok(())
        }
        Command::RecoveryCode => {
            let owner: Option<String> =
                sqlx::query_scalar("SELECT id FROM users WHERE role = 'owner' LIMIT 1")
                    .fetch_optional(state.db.pool())
                    .await?;
            let owner = owner.context("nobody owns this server yet; use owner-code")?;
            let (code, _) = auth::create_pairing_code(
                &state,
                Some(&owner),
                None::<UserRole>,
                None,
                None,
                auth::PAIRING_CODE_TTL_MS,
            )
            .await
            .map_err(anyhow_api)?;
            println!("{code}");
            Ok(())
        }
        Command::Restore {
            bucket,
            endpoint,
            region,
            prefix,
            id,
        } => {
            let config = anlg_server_protocol::BackupSettings {
                enabled: true,
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id: env("LIBRELOG_BACKUP_ACCESS_KEY_ID"),
                secret_access_key: env("LIBRELOG_BACKUP_SECRET_ACCESS_KEY"),
                keep: 7,
                last_backup_at: None,
                last_error: None,
            };
            let id = anlg_server_core::backup::latest(&config, id.as_deref())
                .await
                .map_err(anyhow_api)?;
            let rows = anlg_server_core::backup::restore(&state, &config, &id)
                .await
                .map_err(anyhow_api)?;
            println!("Restored backup {id}: {rows} rows and its files.");
            Ok(())
        }
        Command::Backup { path } => {
            state.db.backup_to(&path).await?;
            println!("Saved {}", path.display());
            Ok(())
        }
    }
}

fn anyhow_api(error: anlg_server_core::Error) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

async fn serve(state: AppState) -> anyhow::Result<()> {
    if let Some(code) = auth::ensure_owner_code(&state).await.map_err(anyhow_api)? {
        tracing::warn!(
            "Nobody owns this server yet. In Librelog, open Settings, Servers, Add a server, and enter the code {code}. It is also in pairing-code.txt in the data folder and works for 24 hours."
        );
    }
    anlg_server_core::spawn_background(&state);
    let api_addr: SocketAddr = env_or("LIBRELOG_ADDR", "0.0.0.0:8787")
        .parse()
        .context("LIBRELOG_ADDR")?;
    let api = anlg_server_core::router(state.clone());
    let public = anlg_server_core::public::router(state.clone());
    match env("LIBRELOG_PUBLIC_ADDR") {
        Some(addr) => {
            let public_addr: SocketAddr = addr.parse().context("LIBRELOG_PUBLIC_ADDR")?;
            runtime::serve(api_addr, api, Some((public_addr, public))).await?;
        }
        // One port: anything the API does not answer is a public page.
        None => runtime::serve(api_addr, api.fallback_service(public), None).await?,
    }
    Ok(())
}
