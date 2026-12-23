//! What each table of the app's database is to a backup. Every table is in
//! one of the two lists; the tests fail when a migration adds one that isn't.

/// How a row finds the note it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    /// A column with the note's id.
    Note(&'static str),
    /// A column with a transcript's id.
    Transcript(&'static str),
}

pub(crate) struct NoteTable {
    pub name: &'static str,
    pub owner: Owner,
    /// JSON and text columns that can name people and the library's owner.
    pub mentions: &'static [&'static str],
}

const fn note(name: &'static str, mentions: &'static [&'static str]) -> NoteTable {
    NoteTable {
        name,
        owner: Owner::Note("session_id"),
        mentions,
    }
}

/// Rows that belong to a note and go in with it, or not at all. In the order
/// they are inserted.
pub(crate) const NOTE_TABLES: &[NoteTable] = &[
    NoteTable {
        name: "sessions",
        owner: Owner::Note("id"),
        mentions: &["metadata_json", "event_json"],
    },
    // The note's space, from the version with team servers on. It has to be
    // there before anything reads the note, so a team's note is never taken
    // for a personal one.
    note("session_spaces", &[]),
    note("session_documents", &["body"]),
    note("session_document_versions", &["body"]),
    note("transcripts", &["speaker_hints_json", "metadata_json"]),
    note("transcript_versions", &["transcripts_json"]),
    NoteTable {
        name: "transcript_live_state",
        owner: Owner::Transcript("transcript_id"),
        mentions: &[],
    },
    NoteTable {
        name: "transcript_live_deltas",
        owner: Owner::Transcript("transcript_id"),
        mentions: &["delta_json"],
    },
    note("transcript_highlights", &[]),
    note("session_participants", &["metadata_json"]),
    note("session_participant_consent", &["participant_key"]),
    note("session_disclosure_attempts", &[]),
    note("session_attachments", &[]),
    note("attachment_local_state", &[]),
    note("session_tags", &[]),
    note("session_extra_folders", &[]),
    note("session_proposals", &[]),
    note("session_app_log", &[]),
    note("live_agent_items", &[]),
    note("action_items", &["metadata_json", "body_json"]),
];

/// The rest of what a backup holds, in the order it is inserted.
pub(crate) const LIBRARY_TABLES: &[&str] = &[
    "folders",
    "folder_attachments",
    "note_types",
    "organizations",
    "humans",
    "tags",
    "templates",
    "daily_notes",
    "chat_groups",
    "chat_messages",
    "dictation_history",
    "app_settings",
    "synced_preferences",
];

/// Tables a backup leaves out, and why. One in neither list was made by a
/// newer version sharing the database; the backup says so.
pub(crate) const LEFT_OUT: &[(&str, &[&str])] = &[
    (
        "Secrets, addresses data is sent to, and what agents may do.",
        &["webhook_endpoints", "agent_connections", "agent_activity"],
    ),
    (
        "Which teams this computer is in, and what their servers have.",
        &["team_spaces", "space_rows", "space_retractions"],
    ),
    (
        "Useless without the key in this computer's credential store.",
        &["voiceprint_exemplars", "voiceprint_candidates"],
    ),
    (
        "Read again from the computer's calendars; notes keep their event.",
        &["calendars", "events"],
    ),
    (
        "Made again from the notes.",
        &[
            "search_index_dirty",
            "search_index_state",
            "semantic_chunks",
            "semantic_index_state",
            "entity_mentions",
        ],
    ),
    (
        "This computer's own state.",
        &[
            "local_recording_import_jobs",
            "local_recording_import_worker",
            "local_meeting_purges",
            "managed_app_settings",
            "migration_import_items",
            "migration_import_runs",
            "migration_import_targets",
            "storage_migration_state",
            "_anlg_schema_compat",
            "_sqlx_migrations",
        ],
    ),
    (
        "Left by the sync that was removed.",
        &[
            "attachment_transfer_jobs",
            "cloudsync_session_evictions",
            "cloudsync_writable_workspaces",
            "enterprise_session_completion_outbox",
            "enterprise_session_delivery_receipts",
            "enterprise_session_delivery_state",
            "e2ee_apply_guard",
            "e2ee_ciphertext_archive",
            "e2ee_cloud_authority",
            "e2ee_cloud_batches",
            "e2ee_cloud_outbox",
            "e2ee_dirty_rows",
            "e2ee_field_conflicts",
            "e2ee_local_device",
            "e2ee_local_state",
            "e2ee_parked_records",
            "e2ee_records",
            "e2ee_replica_payload_hashes",
            "e2ee_replica_pending",
            "e2ee_witness_pending",
            "e2ee_witness_records",
            "e2ee_witness_repair_pending",
            "e2ee_witness_state",
            "local_library_attachment_state",
            "local_library_connections",
            "session_share_activation",
            "session_share_sync_state",
            "shared_session_attachment_cache",
            "shared_session_cache",
            "workspace_memberships",
            "workspaces",
        ],
    ),
];

/// Columns left out of the tables that are copied: state of the removed
/// sync, and where a deleted note was.
pub(crate) const LEFT_OUT_COLUMNS: &[&str] =
    &["share_activation_json", "deletion_context", "trashed_at"];

/// Columns holding the id of a person, a tag, a note type, an organization or
/// the library's owner, which can differ in the library restored to.
pub(crate) const ID_COLUMNS: &[&str] = &[
    "workspace_id",
    "owner_user_id",
    "created_by",
    "updated_by",
    "human_id",
    "assignee_human_id",
    "organization_id",
    "tag_id",
    "note_type_id",
    "note_subtype_id",
    "parent_id",
];

pub(crate) fn is_known(table: &str) -> bool {
    NOTE_TABLES.iter().any(|known| known.name == table) || LIBRARY_TABLES.contains(&table)
}

pub(crate) fn is_left_out(table: &str) -> bool {
    table.starts_with("sqlite_") || LEFT_OUT.iter().any(|(_, tables)| tables.contains(&table))
}

pub(crate) fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
