const COMMANDS: &[&str] = &[
    "models_dir",
    "is_model_downloaded",
    "is_model_downloading",
    "download_model",
    "cancel_download",
    "delete_model",
    "start_server",
    "stop_server",
    "get_server_for_model",
    "get_servers",
    "list_supported_models",
    "list_supported_languages",
    "inspect_custom_model_path",
    "find_cached_models",
    "use_cached_model",
    "start_server_for_path",
    "start_feature_server",
    "list_stt_devices",
    "forget_stt_gpu_failures",
    "hold_model",
    "release_model_hold",
    "set_model_unload",
    "set_network_proxy",
    "foundry_local_endpoint",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
