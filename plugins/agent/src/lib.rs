use tauri::Wry;

mod commands;
mod error;
mod ext;

pub use anlg_agent_core::*;
pub use error::{Error, Result};
pub use ext::AgentPluginExt;

const PLUGIN_NAME: &str = "agent";

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::health_check::<Wry>,
            commands::install_cli::<Wry>,
            commands::uninstall_cli::<Wry>,
            commands::run_prompt,
            commands::cancel_prompt,
            commands::antigravity_status,
            commands::antigravity_models,
            commands::mcp_list_tools,
            commands::mcp_call_tool,
            commands::mcp_disconnect,
            commands::mcp_import_servers,
            commands::coding_agents,
            commands::open_terminal::<Wry>,
            commands::write_terminal,
            commands::resize_terminal,
            commands::close_terminal,
        ])
        .typ::<anlg_agent_core::ProviderKind>()
        .typ::<anlg_agent_core::ProviderHealthStatus>()
        .typ::<anlg_agent_core::ProviderAuthStatus>()
        .typ::<anlg_agent_core::ProviderHealth>()
        .typ::<anlg_agent_core::HealthCheckResponse>()
        .typ::<anlg_agent_core::InstallCliRequest>()
        .typ::<anlg_agent_core::InstallCliResponse>()
        .typ::<anlg_agent_core::UninstallCliRequest>()
        .typ::<anlg_agent_core::UninstallCliResponse>()
        .typ::<anlg_agent_core::PromptRequest>()
        .typ::<anlg_mcp_client::McpServerConfig>()
        .typ::<anlg_mcp_client::McpTool>()
        .typ::<anlg_mcp_client::McpCallResult>()
        .typ::<anlg_mcp_client::ImportedServer>()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(|app, _api| {
            use tauri::Manager;
            anlg_agent_core::upgrade_hooks();
            app.manage(anlg_mcp_client::Manager::new());
            // What a crash left of the files agents were given.
            if let Ok(folder) = commands::context_folder(app) {
                let _ = std::fs::remove_dir_all(folder);
            }
            app.manage(anlg_agent_terminal::Terminals::default());
            Ok(())
        })
        .on_event(|app, event| {
            use tauri::Manager;
            if let tauri::RunEvent::Exit = event {
                app.state::<anlg_agent_terminal::Terminals>().close_all();
            }
        })
        .build()
}

#[cfg(test)]
mod test {
    use super::*;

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
