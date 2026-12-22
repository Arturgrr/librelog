//! Librelog servers in the app: pairing, signing in to Librelog Cloud,
//! keeping the local library in step with a space, and reaching the
//! server's API.
//!
//! Connections are listed in `servers.json` in the app's data folder; device
//! tokens and recovery keys live in the system's secure store.

mod commands;
mod manifest;
mod store;

use std::sync::Arc;
use std::time::Duration;

pub use store::Connection;
use tauri::Manager;
use tauri_specta::Event;

const PLUGIN_NAME: &str = "server";
const SYNC_EVERY: Duration = Duration::from_secs(60);

pub(crate) struct State {
    pub db: Arc<anlg_db_core::Db>,
    pub store: store::Store,
    /// One sync at a time per app, whoever asks.
    pub syncing: tokio::sync::Mutex<()>,
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::probe::<tauri::Wry>,
            commands::pair::<tauri::Wry>,
            commands::cloud_login_start::<tauri::Wry>,
            commands::cloud_login_verify::<tauri::Wry>,
            commands::connections::<tauri::Wry>,
            commands::disconnect::<tauri::Wry>,
            commands::request::<tauri::Wry>,
            commands::bind_space::<tauri::Wry>,
            commands::sync_now::<tauri::Wry>,
            commands::upload_file::<tauri::Wry>,
            commands::upload_once::<tauri::Wry>,
            commands::send_annotation::<tauri::Wry>,
            commands::uploads::<tauri::Wry>,
            commands::copy_server::<tauri::Wry>,
            commands::claim_mcp::<tauri::Wry>,
            commands::publish_file::<tauri::Wry>,
            commands::ai_endpoint::<tauri::Wry>,
            commands::recovery_key::<tauri::Wry>,
            commands::rename::<tauri::Wry>,
            commands::row_versions::<tauri::Wry>,
            commands::restore_row::<tauri::Wry>,
            commands::set_personal_use::<tauri::Wry>,
            commands::join_team::<tauri::Wry>,
            commands::leave_team::<tauri::Wry>,
            commands::give_note::<tauri::Wry>,
            commands::take_back_note::<tauri::Wry>,
            commands::hold_note::<tauri::Wry>,
            commands::copy_note::<tauri::Wry>,
            commands::use_team_models::<tauri::Wry>,
            commands::download_file::<tauri::Wry>,
        ])
        .events(tauri_specta::collect_events![
            commands::ServerSynced,
            commands::ServerCopying
        ])
        .typ::<anlg_server_protocol::ServerKind>()
        .typ::<anlg_server_protocol::UserRole>()
        .typ::<anlg_server_protocol::SpaceRole>()
        .typ::<anlg_server_protocol::Permission>()
        .typ::<anlg_server_protocol::ResourceKind>()
        .typ::<anlg_server_protocol::TokenScope>()
        .typ::<anlg_server_protocol::FileKind>()
        .typ::<anlg_server_protocol::FileStatus>()
        .typ::<anlg_server_protocol::JobKind>()
        .typ::<anlg_server_protocol::JobStatus>()
        .typ::<anlg_server_protocol::ModelKind>()
        .typ::<anlg_server_protocol::ModelState>()
        .typ::<anlg_server_protocol::ExecutorKind>()
        .typ::<anlg_server_protocol::PublicationKind>()
        .typ::<anlg_server_protocol::PublicationStatus>()
        .typ::<anlg_server_protocol::ReportStatus>()
        .typ::<anlg_server_protocol::Plan>()
        .typ::<anlg_server_protocol::WebhookEvent>()
        .typ::<anlg_server_protocol::DestinationKind>()
        .typ::<anlg_server_protocol::CommentTarget>()
        .typ::<anlg_server_protocol::ServerInfo>()
        .typ::<anlg_server_protocol::PrivacyStatement>()
        .typ::<anlg_server_protocol::PairRequest>()
        .typ::<anlg_server_protocol::PairResponse>()
        .typ::<anlg_server_protocol::PairingCode>()
        .typ::<anlg_server_protocol::CreatePairingCode>()
        .typ::<anlg_server_protocol::NewUserInvite>()
        .typ::<anlg_server_protocol::User>()
        .typ::<anlg_server_protocol::UpdateUser>()
        .typ::<anlg_server_protocol::Device>()
        .typ::<anlg_server_protocol::ApiToken>()
        .typ::<anlg_server_protocol::CreateApiToken>()
        .typ::<anlg_server_protocol::CreatedApiToken>()
        .typ::<anlg_server_protocol::McpClient>()
        .typ::<anlg_server_protocol::McpApproval>()
        .typ::<anlg_server_protocol::ApproveMcp>()
        .typ::<anlg_server_protocol::ServerSettings>()
        .typ::<anlg_server_protocol::UpdateServerSettings>()
        .typ::<anlg_server_protocol::ServerStatus>()
        .typ::<anlg_server_protocol::DiskUsage>()
        .typ::<anlg_server_protocol::QueueStatus>()
        .typ::<anlg_server_protocol::RecentError>()
        .typ::<anlg_server_protocol::UpdateStatus>()
        .typ::<anlg_server_protocol::Model>()
        .typ::<anlg_server_protocol::Space>()
        .typ::<anlg_server_protocol::CreateSpace>()
        .typ::<anlg_server_protocol::UpdateSpace>()
        .typ::<anlg_server_protocol::Member>()
        .typ::<anlg_server_protocol::UpdateMember>()
        .typ::<anlg_server_protocol::Invitation>()
        .typ::<anlg_server_protocol::CreateInvitation>()
        .typ::<anlg_server_protocol::CreatedInvitation>()
        .typ::<anlg_server_protocol::AcceptInvitation>()
        .typ::<anlg_server_protocol::KeyGrant>()
        .typ::<anlg_server_protocol::PutKeyGrants>()
        .typ::<anlg_server_protocol::MemberGrant>()
        .typ::<anlg_server_protocol::ResourceShare>()
        .typ::<anlg_server_protocol::CreateResourceShare>()
        .typ::<anlg_server_protocol::SyncChange>()
        .typ::<anlg_server_protocol::PushChanges>()
        .typ::<anlg_server_protocol::PushResult>()
        .typ::<anlg_server_protocol::AcceptedChange>()
        .typ::<anlg_server_protocol::PulledChange>()
        .typ::<anlg_server_protocol::PullResult>()
        .typ::<anlg_server_protocol::RecordVersion>()
        .typ::<anlg_server_protocol::DeletedRecord>()
        .typ::<anlg_server_protocol::FileInfo>()
        .typ::<anlg_server_protocol::CreateFile>()
        .typ::<anlg_server_protocol::Job>()
        .typ::<anlg_server_protocol::CreateJob>()
        .typ::<anlg_server_protocol::Transcript>()
        .typ::<anlg_server_protocol::TranscriptSegment>()
        .typ::<anlg_server_protocol::TranscriptWord>()
        .typ::<anlg_server_protocol::SearchRequest>()
        .typ::<anlg_server_protocol::Publication>()
        .typ::<anlg_server_protocol::Chapter>()
        .typ::<anlg_server_protocol::CreatePublication>()
        .typ::<anlg_server_protocol::CreatedPublication>()
        .typ::<anlg_server_protocol::UpdatePublication>()
        .typ::<anlg_server_protocol::Comment>()
        .typ::<anlg_server_protocol::CreateComment>()
        .typ::<anlg_server_protocol::Report>()
        .typ::<anlg_server_protocol::CreateReport>()
        .typ::<anlg_server_protocol::ResolveReport>()
        .typ::<anlg_server_protocol::Webhook>()
        .typ::<anlg_server_protocol::CreateWebhook>()
        .typ::<anlg_server_protocol::CreatedWebhook>()
        .typ::<anlg_server_protocol::UpdateWebhook>()
        .typ::<anlg_server_protocol::WebhookDelivery>()
        .typ::<anlg_server_protocol::WebhookPayload>()
        .typ::<anlg_server_protocol::Destination>()
        .typ::<anlg_server_protocol::CreateDestination>()
        .typ::<anlg_server_protocol::LiveUpdate>()
        .typ::<anlg_server_protocol::ApiErrorBody>()
        .typ::<anlg_server_protocol::StartLogin>()
        .typ::<anlg_server_protocol::VerifyLogin>()
        .typ::<anlg_server_protocol::Subscription>()
        .typ::<anlg_server_protocol::PlanLimits>()
        .typ::<anlg_server_protocol::PlanUsage>()
        .typ::<anlg_server_protocol::StartCheckout>()
        .typ::<anlg_server_protocol::CheckoutSession>()
        .typ::<anlg_server_protocol::CustomDomain>()
        .typ::<anlg_server_protocol::SetCustomDomain>()
        .typ::<anlg_server_protocol::AccountAccess>()
        .typ::<anlg_server_protocol::Audience>()
        .typ::<anlg_server_protocol::McpActivityKind>()
        .typ::<anlg_server_protocol::AnnotationStatus>()
        .typ::<anlg_server_protocol::UsageKind>()
        .typ::<anlg_server_protocol::McpScope>()
        .typ::<anlg_server_protocol::McpActivity>()
        .typ::<anlg_server_protocol::UpdateMcpClient>()
        .typ::<anlg_server_protocol::BackupSettings>()
        .typ::<anlg_server_protocol::Backup>()
        .typ::<anlg_server_protocol::AnnotationInfo>()
        .typ::<anlg_server_protocol::AnnotationReply>()
        .typ::<anlg_server_protocol::UpdateAnnotation>()
        .typ::<anlg_server_protocol::CreateAnnotationReply>()
        .typ::<anlg_server_protocol::CreateAnnotation>()
        .typ::<anlg_server_protocol::ViewLink>()
        .typ::<anlg_server_protocol::UsageWarning>()
        .typ::<anlg_server_protocol::CloudPlan>()
        .typ::<anlg_server_protocol::MinutePack>()
        .typ::<anlg_server_protocol::BuyMinutes>()
        .typ::<anlg_server_protocol::Event>()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init<R: tauri::Runtime>(db: Arc<anlg_db_core::Db>) -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _| {
            specta_builder.mount_events(app);
            let dir = app.path().app_data_dir()?;
            let service = format!("{}.servers", app.config().identifier);
            app.manage(Arc::new(State {
                db,
                store: store::Store::new(dir.join("servers.json"), service),
                syncing: tokio::sync::Mutex::new(()),
            }));
            let handle = app.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(SYNC_EVERY);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    sync_all(&handle).await;
                }
            });
            Ok(())
        })
        .build()
}

/// Syncs every connection bound to a space, quietly: errors are kept on the
/// connection for the app to show.
async fn sync_all<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(state) = app.try_state::<Arc<State>>() else {
        return;
    };
    let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() else {
        return;
    };
    if runtime.wait_until_ready().await.is_err() {
        return;
    }
    let state = Arc::clone(&state);
    let Ok(connections) = state.store.list() else {
        return;
    };
    for connection in connections {
        if !commands::syncs(&state, &connection).await {
            continue;
        }
        match commands::sync_connection(app, &state, &connection.id).await {
            Ok(outcome) => {
                let _ = outcome.emit(app);
            }
            Err(error) => tracing::warn!(%error, "server sync failed"),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn command_manifest_is_single_source() {
        let mut manifest_commands: Vec<String> = crate::manifest::COMMANDS
            .iter()
            .map(|command| command.to_string())
            .collect();
        manifest_commands.sort_unstable();

        let bindings_path = std::env::temp_dir().join(format!(
            "anlg-{PLUGIN_NAME}-manifest-sync-{}.ts",
            std::process::id()
        ));
        make_specta_builder::<tauri::Wry>()
            .export(
                specta_typescript::Typescript::default()
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                &bindings_path,
            )
            .unwrap();
        let bindings = std::fs::read_to_string(&bindings_path).unwrap();
        let _ = std::fs::remove_file(&bindings_path);
        let prefix = format!("plugin:{PLUGIN_NAME}|");
        let mut binding_commands: Vec<String> = bindings
            .split(prefix.as_str())
            .skip(1)
            .filter_map(|rest| rest.split('"').next().map(str::to_string))
            .collect();
        binding_commands.sort_unstable();
        binding_commands.dedup();
        assert_eq!(
            binding_commands, manifest_commands,
            "generated bindings drifted from src/manifest.rs"
        );

        let mut permission_commands: Vec<String> =
            std::fs::read_dir("./permissions/autogenerated/commands")
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
                .filter_map(|path| {
                    path.file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                })
                .collect();
        permission_commands.sort_unstable();
        assert_eq!(
            permission_commands, manifest_commands,
            "generated permissions drifted from src/manifest.rs"
        );
    }

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "./js/bindings.gen.ts";

        make_specta_builder::<tauri::Wry>()
            .export(
                specta_typescript::Typescript::default()
                    .formatter(specta_typescript::formatter::prettier)
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                OUTPUT_FILE,
            )
            .unwrap();

        let content = std::fs::read_to_string(OUTPUT_FILE).unwrap();
        std::fs::write(OUTPUT_FILE, format!("// @ts-nocheck\n{content}")).unwrap();
    }
}
