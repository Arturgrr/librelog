const COMMANDS: &[&str] = &[
    "foundation_model_availability",
    "foundation_model_begin",
    "foundation_model_cancel",
    "foundation_model_generate",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
