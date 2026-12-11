use tauri_plugin_store2::ScopedStoreKey;

#[derive(serde::Deserialize, specta::Type, PartialEq, Eq, Hash, strum::Display)]
pub enum StoreKey {
    AutomaticUpdatesEnabled,
    LastSeenVersion,
    /// The newest database migration the last run's build knew.
    LastSeenSchema,
    /// The version this one replaced, which "Go back" reinstalls.
    PreviousVersion,
    /// The newest database migration that version knew, if it said.
    PreviousSchema,
}

impl ScopedStoreKey for StoreKey {}
