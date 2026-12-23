const COMMANDS: &[&str] = &[
    "health_check",
    "install_cli",
    "uninstall_cli",
    "run_prompt",
    "cancel_prompt",
    "antigravity_status",
    "antigravity_models",
    "mcp_list_tools",
    "mcp_call_tool",
    "mcp_disconnect",
    "mcp_import_servers",
    "coding_agents",
    "open_terminal",
    "write_terminal",
    "resize_terminal",
    "close_terminal",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
