use tauri::Manager;

macro_rules! contacts_command {
    ($name:ident, $request:ty, $call:expr) => {
        #[tauri::command]
        #[specta::specta]
        pub async fn $name<R: tauri::Runtime>(
            app: tauri::AppHandle<R>,
            request: $request,
        ) -> Result<(), String> {
            let runtime = app
                .try_state::<tauri_plugin_db::ManagedState>()
                .map(|state| state.inner().clone())
                .ok_or_else(|| "database is not ready yet".to_string())?;
            $call(runtime.pool(), request).await
        }
    };
}

contacts_command!(
    create_human,
    anlg_note_library::contacts::CreateHumanRequest,
    anlg_note_library::contacts::create_human
);
contacts_command!(
    create_organization,
    anlg_note_library::contacts::CreateOrganizationRequest,
    anlg_note_library::contacts::create_organization
);
contacts_command!(
    update_human,
    anlg_note_library::contacts::UpdateHumanRequest,
    anlg_note_library::contacts::update_human
);
contacts_command!(
    update_organization,
    anlg_note_library::contacts::UpdateOrganizationRequest,
    anlg_note_library::contacts::update_organization
);
contacts_command!(
    soft_delete_contact,
    anlg_note_library::contacts::SoftDeleteContactRequest,
    anlg_note_library::contacts::soft_delete_contact
);
contacts_command!(
    update_contact_avatar,
    anlg_note_library::contacts::UpdateContactAvatarRequest,
    anlg_note_library::contacts::update_contact_avatar
);
contacts_command!(
    update_human_contact_summary,
    anlg_note_library::contacts::UpdateHumanContactSummaryRequest,
    anlg_note_library::contacts::update_human_contact_summary
);
contacts_command!(
    toggle_contact_pin,
    anlg_note_library::contacts::ToggleContactPinRequest,
    anlg_note_library::contacts::toggle_contact_pin
);
contacts_command!(
    reorder_pinned_contacts,
    anlg_note_library::contacts::ReorderPinnedContactsRequest,
    anlg_note_library::contacts::reorder_pinned_contacts
);
contacts_command!(
    merge_humans,
    anlg_note_library::contacts::MergeHumansRequest,
    anlg_note_library::contacts::merge_humans
);

/// People in the macOS Contacts app whose name matches `query`, for adding
/// participants; macOS asks for access the first time. Finds nobody elsewhere.
#[tauri::command]
#[specta::specta]
pub async fn search_system_contacts(
    query: String,
) -> Result<Vec<anlg_system_contacts::SystemContact>, String> {
    tauri::async_runtime::spawn_blocking(move || anlg_system_contacts::search(&query))
        .await
        .map_err(|error| error.to_string())?
}
