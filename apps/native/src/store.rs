mod annotate;
mod captures;
mod chats;
mod contacts;
mod dictation;
mod dictations;
mod edits;
mod export;
mod files;
pub mod folders;
mod imports;
mod insights;
mod intelligence;
mod learning;
mod materials;
mod meetings;
mod mentions;
mod met;
mod note_types;
mod note_words;
mod outside_dictations;
mod participants;
mod pictures;
mod presets;
mod reading;
mod recordings;
mod separate;
mod settings;
mod source_apps;
mod speech;
mod spreadsheet;
mod summary;
mod tasks;
mod templates;
mod transcript;
mod transcript_edit;
mod transcription;
mod trash;
mod unfinished;
mod workflows;

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
};

use anlg_audio_retention::SessionAudioLocks;
use anlg_backup::Roots;
use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_tiptap::merge::{MergeSide, merge_documents};
use anyhow::Context as _;
use chrono::{DateTime, SecondsFormat, Utc};
use gpui::Global;
use serde_json::Value;
use sqlx::Row as _;
use tokio::{
    runtime::{Handle, Runtime},
    sync::broadcast,
    task::JoinHandle,
};

use crate::{clock::Zone, identity};

pub use annotate::{AnnotateChoices, AnnotateKeys, AnnotateMicrophone, Kept};
pub use captures::{
    CaptureChoices, CaptureKeys, add_capture_folder, capture_folders, meeting_capture_lines,
    meeting_captures, remove_capture_folder, remove_meeting_capture, save_capture_options,
};
pub use chats::{
    Chat, Chats, archive_chat, branch_chat, delete_chat, load_chats, load_messages, name_chat,
    save_message,
};
pub use contacts::{
    Contact, ContactEdit, ContactKind, Contacts, Organization, Person, create_contact,
    delete_contact, edit_contact, load_contacts, merge_people, order_pins, set_photo, toggle_pin,
};
pub use dictation::{
    Destination, DictationChoices, DictationKeys, MicrophoneRules, Mode, MoreContext,
    PROMPT_ACTION, Prompt, Refining, Script, SoundRules, VOICE_CHAT, WAKE_MODELS, WakeWord,
    dictation_prompts, dictation_scripts, wake_model,
};
pub(crate) use dictation::{excluded_of, shortcuts_of};
pub use dictations::{
    Dictation, DictationQuery, DictationVersion, Dictations, FinishedDictation, NewText,
    RecentDictation, add_dictation_folder, clear_dictations, delete_dictations, dictation_audio,
    dictation_note, dictations_in, keep_dictation_text, last_kept_dictation, load_dictation,
    load_dictations, pin_dictation, purge_dictations, recent_dictations, record_dictation,
    remove_dictation_folder, replace_dictation_text, restore_dictation,
};
pub use edits::{
    Correction, EditOf, MoveRefusal, Moved, Proposal, ShownEdit, SummaryEdit, TranscriptText,
    Undone, apply_edit, correct_note, decline_edit, edit_summary, keep_summary_edit, move_contents,
    propose_edit, shown_summary_edit, transcript_texts, undo_summary_edit, undoable_edits,
};
pub use export::{Export, FileKind, export_note, file_name};
pub use files::{AddedFile, NewFile, NoteFiles, add_file, load_files};
pub use folders::{
    FolderDefaults, add_note_folder, create_folder, delete_folder, filed, folder_defaults,
    folder_instructions, folder_paths, folders_with_defaults, just_filed, move_folder, move_note,
    remove_note_folder, set_folder_defaults, set_folder_icon, set_folder_instructions,
};
pub use imports::{Import, keep_importing, next_import, set_import, watched_folder};
pub use insights::{SpokenHistory, load_conversations, load_spoken};
pub use intelligence::{
    AssistantModel, AudioWriter, DictationWriters, ModelError, TextModel, Writers, greeting,
    has_assistant_model, has_text_model, hears_audio, http_client, is_cleanup_only,
    is_local_server, load_assistant, load_recap_writer, load_writers, recaps_stay_here,
    runs_a_program, text_address, text_takes_no_key,
};
pub use learning::{
    dismissed_terms, learn_from_correction, learn_used_terms, settle_suggestion, suggested_terms,
};
pub use materials::{Material, add_material, folder_materials, remove_material};
pub use meetings::{
    MOST_MEETINGS, MeetingReading, Recorded, last_transcripts, meetings_since, read_meeting,
};
pub use mentions::{file_by_tag, folder_of_tag, suggest_mentions, suggest_tags};
pub use met::{MeetingText, Met, load_met, meeting_text, save_contact_summary};
pub use note_types::{
    NoteType, NoteTypes, create_note_type, delete_note_type, load_note_types, rename_note_type,
    same_name, set_note_type,
};
pub use outside_dictations::{
    Blocked, DictationImport, import_dictations, preview_dictation_import,
};
pub use participants::{
    Joining, MeetingInfo, Origin, Participant, add_person, load_meeting_info, only_new,
    remove_participant, set_note_date,
};
pub use pictures::{Picture, pictures_in, pictures_in_text, read_pictures};
pub use presets::{Preset, preset_in_use, presets, presets_of_layouts, use_preset};
pub use reading::{
    NoteReading, SummaryText, locked_notes, memo_page, notes_in_folder, read_lines, read_note,
    read_transcript, sensitive_notes,
};
pub use recordings::{
    Change, change_recording, delete_recording, discard_silence, export_clip, import_recording,
    is_trimmed, list_missing_recordings, microphones, recorded_before, recording, settle_recording,
};
pub use separate::{Unseparated, has_two_voices, load_unseparated};
pub use settings::{SETTINGS_TABLES, Settings, forget_provider, is_managed_row, set_settings};
pub use source_apps::{SourceApp, add_source_apps};
pub use speech::{
    Keys, LiveModel, LiveSpeech, Speech, SpeechChoice, SpeechError, SpeechModel, dictation_model,
    dictionary_terms, load_annotate_speech, load_dictation_speech, load_live_speech, load_speech,
    local_annotate_speech, local_speech, only_recordings, reaches_speech, replacements,
    speech_address, speech_takes_no_key, spoken_codes, transcribes, unknown_languages,
};
pub use spreadsheet::{Sheet, spreadsheet};
pub use summary::{
    Ask, Draft, Length, Refusal, SummaryState, Tasks, answer_text, auto_summary, has_summary,
    is_untitled, keep_summary, list_promised, load_summary_states, prepare_summary, save_summary,
    set_summary_language, summary_template, text_page, title_of,
};
pub use tasks::{
    Place, Task, TaskEdit, add_task, delete_task, move_task, remove_task_folder, set_task_done,
    update_task,
};
pub use templates::{
    ImportError, Section, Template, TemplateIcon, TemplateText, Templates, add_template_folder,
    create_template, default_format, delete_template, export_template, import_template,
    load_templates, remove_template_folder, save_format, save_template, set_default_template,
    template_file_name, toggle_favorite,
};
pub use transcript::{
    Chapter, Doubt, HIDE_HESITATIONS, Line, Mark, SHOW_DOUBTS, Said, Speaker, Spoken,
    StoredChapters, Transcript, TranscriptVersion, Turn, Voice, add_mark, clear_transcript,
    delete_version, just_named, load_chapters, load_said, load_transcript, remove_mark,
    restore_version, save_chapters, speaker_label,
};
pub use transcript_edit::{
    Candidate, Part, Person as Spoke, Reach, join_voices, load_candidates, name_voice,
    rewrite_words, speaker_contact, split_turn,
};
pub use transcription::{
    Capture, SEPARATOR, Saved, has_transcript, import_subtitles, live_transcript, save_separation,
    save_transcription, settle_live, text_is_complete,
};
pub use trash::{
    TrashedNote, delete_forever, empty_trash, purge_expired, restore_note, trash_note,
};
pub use unfinished::{Stage, Unfinished, dismiss_unfinished, unfinished};

pub use workflows::{
    Action, Conditions, Period, Step, Trigger, Workflow, change_workflows, delete_workflow,
    exports_something, has_ran, is_filed_in, is_time, mark_ran, save_workflow, type_of_note,
    workflows,
};

pub const EMPTY_NOTE: &str = r#"{"type":"doc","content":[{"type":"paragraph"}]}"#;
const DATABASE: &str = "app.db";
/// Who owns what is written before the profile has an owner, as the current app
/// names them.
const DEFAULT_OWNER: &str = "00000000-0000-0000-0000-000000000000";

#[derive(Clone, Debug, PartialEq)]
pub struct NoteItem {
    pub id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    /// Its main folder first, then the others it is in.
    pub folders: Vec<String>,
    pub locked: bool,
    /// Kept from agents and without its recording.
    pub sensitive: bool,
}

impl NoteItem {
    /// When it was made, by the clock the person chose.
    pub fn at(&self) -> DateTime<Zone> {
        self.created_at.with_timezone(&Zone)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub notes: Vec<NoteItem>,
    pub folders: Vec<String>,
    /// The folders with an icon that isn't the usual one.
    pub folder_icons: HashMap<String, TemplateIcon>,
    pub tasks: Vec<Task>,
    pub trash: Vec<TrashedNote>,
    pub owner_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageKind {
    Note,
    Summary,
}

/// One text of a note: what the person wrote, or a summary.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub id: String,
    pub note_id: String,
    pub kind: PageKind,
    pub title: String,
    pub body: Arc<str>,
}

impl Page {
    /// The app keeps an empty summary while it waits to write one, sometimes with
    /// the note's title already in it.
    pub fn has_text(&self, note_title: &str) -> bool {
        fn collect(node: &Value, text: &mut String) {
            if let Some(value) = node["text"].as_str() {
                text.push_str(value);
            } else if node["type"].as_str().is_some_and(is_media) {
                text.push('\u{fffc}');
            }
            for child in node["content"].as_array().into_iter().flatten() {
                collect(child, text);
            }
        }
        fn is_media(kind: &str) -> bool {
            matches!(
                kind,
                "image" | "fileAttachment" | "table" | "mathBlock" | "embed"
            )
        }
        let mut text = String::new();
        if let Ok(document) = serde_json::from_str(&self.body) {
            collect(&document, &mut text);
        }
        let text = text.trim();
        !text.is_empty() && text != note_title.trim()
    }
}

/// A note as it opens. Without pages when it is locked: unlocking it needs the
/// device's authentication, which this app doesn't have yet.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteText {
    pub title: String,
    /// Kept from agents.
    pub sensitive: bool,
    pub pages: Option<Vec<Page>>,
}

#[derive(Clone)]
pub struct Store {
    runtime: Arc<Runtime>,
    db: Arc<Db>,
    files: Arc<FsSyncCore>,
    recordings: Arc<SessionAudioLocks>,
    profile: Arc<Path>,
}

impl Global for Store {}

impl Store {
    /// The files of the notes stay beside the database.
    pub fn open(profile: &Path) -> anyhow::Result<Self> {
        let database = &profile.join(DATABASE);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("librelog-store")
            .enable_all()
            .build()?;
        let db = runtime.block_on(async {
            let db = Db::connect_local_plain(database).await?;
            anlg_db_app::prepare_schema(&db)
                .await
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            anyhow::Ok(db)
        });
        Ok(Self {
            runtime: Arc::new(runtime),
            db: Arc::new(db.with_context(|| format!("open {}", database.display()))?),
            files: Arc::new(FsSyncCore::new(profile.to_owned())),
            recordings: Arc::default(),
            profile: profile.into(),
        })
    }

    pub fn profile(&self) -> &Path {
        &self.profile
    }

    /// Where what goes in a backup is.
    pub fn roots(&self) -> Roots {
        Roots {
            dictations: identity::own_files(&self.profile).join("dictation-history"),
            ..Roots::beside(&self.profile)
        }
    }

    pub fn database(&self) -> PathBuf {
        self.profile.join(DATABASE)
    }

    pub fn files(&self) -> Arc<FsSyncCore> {
        self.files.clone()
    }

    /// What reads a recording waits here for the one that deletes it.
    pub fn recording_locks(&self) -> Arc<SessionAudioLocks> {
        self.recordings.clone()
    }

    /// Where the shape of a note's recording is kept, to draw it at once.
    pub fn waveform(&self, note: &str) -> PathBuf {
        self.profile
            .join("cache/audio-peaks")
            .join(format!("{note}.json"))
    }

    /// For work that has threads of its own.
    pub fn db(&self) -> Arc<Db> {
        self.db.clone()
    }

    pub fn runtime(&self) -> Handle {
        self.runtime.handle().clone()
    }

    pub fn spawn<T, F>(&self, work: impl FnOnce(Arc<Db>) -> F) -> JoinHandle<T>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        self.runtime.spawn(work(self.db.clone()))
    }

    /// The tables that changed, a burst of writes at a time.
    pub fn changes(&self) -> tokio::sync::mpsc::UnboundedReceiver<BTreeSet<String>> {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        let mut changes = self.db.change_notifier().subscribe();
        self.runtime.spawn(async move {
            loop {
                let mut tables = BTreeSet::new();
                match changes.recv().await {
                    Ok(change) => tables.insert(change.table),
                    Err(broadcast::error::RecvError::Lagged(_)) => tables.insert(String::new()),
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                loop {
                    match changes.try_recv() {
                        Ok(change) => tables.insert(change.table),
                        Err(broadcast::error::TryRecvError::Lagged(_)) => {
                            tables.insert(String::new())
                        }
                        Err(_) => break,
                    };
                }
                if sender.send(tables).is_err() {
                    return;
                }
            }
        });
        receiver
    }

    /// For the start of the app, before there is a window to keep responsive.
    pub fn block_on<T, F>(&self, work: impl FnOnce(Arc<Db>) -> F) -> T
    where
        F: Future<Output = T>,
    {
        self.runtime.block_on(work(self.db.clone()))
    }
}

pub(crate) fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn paths(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

fn sorted(mut paths: Vec<String>) -> Vec<String> {
    paths.sort_by_cached_key(|path| folders::sort_key(path));
    paths
}

pub async fn load(db: &Db) -> anyhow::Result<Contents> {
    let notes = sqlx::query(
        "SELECT id, title, created_at, folder_path, locked, sensitive,
           (SELECT json_group_array(folder_path) FROM session_extra_folders
            WHERE session_id = sessions.id) AS extra
         FROM sessions
         WHERE deleted_at IS NULL
         ORDER BY created_at DESC, id",
    )
    .fetch_all(db.pool())
    .await?
    .into_iter()
    .map(|row| {
        let created: String = row.try_get("created_at")?;
        let main: String = row.try_get("folder_path")?;
        let extra: String = row.try_get("extra")?;
        let mut folders = paths(&extra);
        folders.retain(|path| *path != main);
        folders.sort();
        if !main.is_empty() {
            folders.insert(0, main);
        }
        Ok(NoteItem {
            id: row.try_get("id")?,
            title: row.try_get("title")?,
            created_at: DateTime::parse_from_rfc3339(&created)
                .map(|date| date.with_timezone(&Utc))
                .unwrap_or_default(),
            folders,
            locked: row.try_get::<i64, _>("locked")? != 0,
            sensitive: row.try_get::<i64, _>("sensitive")? != 0,
        })
    })
    .collect::<Result<_, sqlx::Error>>()?;

    let tasks = sqlx::query(
        "SELECT item.id, COALESCE(note.id, '') AS note_id,
           COALESCE(note.title, '') AS note_title,
           COALESCE(NULLIF(note.started_at, ''), note.created_at, item.created_at) AS date,
           item.text, item.status, item.source_type, item.due_at, item.assignee_human_id,
           COALESCE(NULLIF(human.name, ''), item.assignee_name) AS owner_name,
           (SELECT json_group_array(path) FROM (
              SELECT folder_path AS path FROM item_folders
              WHERE item_type = 'task' AND item_id = item.id
              UNION SELECT note.folder_path WHERE note.folder_path <> ''
              UNION SELECT folder_path FROM session_extra_folders WHERE session_id = note.id
            )) AS folders,
           (SELECT json_group_array(folder_path) FROM item_folders
            WHERE item_type = 'task' AND item_id = item.id) AS own_folders
         FROM action_items AS item
         LEFT JOIN sessions AS note
           ON note.id = item.session_id AND note.deleted_at IS NULL AND note.sensitive = 0
         LEFT JOIN humans AS human
           ON human.id = item.assignee_human_id AND human.deleted_at IS NULL
         WHERE item.deleted_at IS NULL
           AND ((item.source_type = 'meeting_summary' AND note.id IS NOT NULL)
             OR item.source_type = 'user')
         ORDER BY date DESC, item.source_order, item.id",
    )
    .fetch_all(db.pool())
    .await?
    .into_iter()
    .map(|row| {
        Ok(Task {
            id: row.try_get("id")?,
            note_id: row.try_get("note_id")?,
            note_title: row.try_get("note_title")?,
            text: row.try_get("text")?,
            done: row.try_get::<String, _>("status")? == "done",
            due: row.try_get("due_at")?,
            date: row.try_get("date")?,
            owner_id: row.try_get("assignee_human_id")?,
            owner_name: row.try_get("owner_name")?,
            folders: sorted(paths(&row.try_get::<String, _>("folders")?)),
            own_folders: sorted(paths(&row.try_get::<String, _>("own_folders")?)),
            movable: row.try_get::<String, _>("source_type")? == "user",
        })
    })
    .collect::<Result<_, sqlx::Error>>()?;

    let mut folders = BTreeSet::new();
    for path in anlg_db_app::list_folder_paths(db.pool()).await? {
        for (end, _) in path.match_indices('/') {
            folders.insert(path[..end].to_owned());
        }
        folders.insert(path);
    }
    let folders = sorted(folders.into_iter().collect());

    Ok(Contents {
        notes,
        folders,
        folder_icons: folders::icons(db).await?,
        tasks,
        trash: trash::list(db).await?,
        owner_id: owner(db).await?,
    })
}

pub async fn owner(db: &Db) -> anyhow::Result<String> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT user_id FROM (
           SELECT owner_user_id AS user_id, updated_at, 0 AS priority FROM sessions
           WHERE owner_user_id <> '' AND deleted_at IS NULL
           UNION ALL
           SELECT id, updated_at, 1 FROM humans
           WHERE id = owner_user_id AND id <> '' AND deleted_at IS NULL
         ) ORDER BY priority, updated_at DESC, user_id LIMIT 1",
    )
    .fetch_optional(db.pool())
    .await?;
    Ok(id
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_OWNER.into()))
}

/// How many notes each folder reaches, its subfolders included.
pub fn folder_counts(notes: &[NoteItem]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for note in notes {
        let mut reached = BTreeSet::new();
        for path in &note.folders {
            for (end, _) in path.match_indices('/') {
                reached.insert(&path[..end]);
            }
            reached.insert(path.as_str());
        }
        for path in reached {
            *counts.entry(path.to_owned()).or_insert(0) += 1;
        }
    }
    counts
}

pub fn is_under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub async fn note_exists(db: &Db, id: &str) -> anyhow::Result<bool> {
    let found = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ? AND deleted_at IS NULL)",
    );
    Ok(found.bind(id).fetch_one(db.pool()).await?)
}

pub async fn create_note(db: &Db, folder: &str) -> anyhow::Result<String> {
    write_note(db, folder, "", EMPTY_NOTE).await
}

/// Makes a note with a title and what is written in it, in Markdown.
pub async fn create_written_note(
    db: &Db,
    folder: &str,
    title: &str,
    text: &str,
) -> anyhow::Result<String> {
    write_note(db, folder, title, &text_page(text)).await
}

async fn write_note(db: &Db, folder: &str, title: &str, body: &str) -> anyhow::Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let participant = uuid::Uuid::new_v4().to_string();
    let owner = owner(db).await?;
    let now = now();
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::insert_session(&mut transaction, &id, title, &owner, "", folder, &now).await?;
    anlg_db_app::insert_empty_session_note(&mut transaction, &id, body, &now).await?;
    anlg_db_app::upsert_session_owner_human(&mut transaction, &id, &now).await?;
    anlg_db_app::insert_owner_session_participant(&mut transaction, &participant, &id, &now)
        .await?;
    transaction.commit().await?;
    if !folder.is_empty()
        && let Err(error) = folders::add_default_folders(db, &id, folder).await
    {
        tracing::error!(%error, "could not add the folders that the folder gives");
    }
    Ok(id)
}

/// What a new person reads first.
pub struct WelcomeNote {
    pub title: String,
    pub about: String,
    pub text: String,
}

const WELCOME: &str = "librelog-onboarding-demo-v1";

/// Whether the note is there, and not in the Trash.
pub async fn has_note(db: &Db, id: &str) -> anyhow::Result<bool> {
    let found = "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ? AND deleted_at IS NULL)";
    Ok(sqlx::query_scalar(found)
        .bind(id)
        .fetch_one(db.pool())
        .await?)
}

pub async fn has_notes(db: &Db) -> anyhow::Result<bool> {
    let any = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sessions)");
    Ok(any.fetch_one(db.pool()).await?)
}

/// Made once: a second setup finds the first note.
pub async fn welcome_note(db: &Db, note: WelcomeNote) -> anyhow::Result<String> {
    let made: Option<String> = sqlx::query_scalar(
        "SELECT id FROM sessions
         WHERE deleted_at IS NULL
           AND CASE WHEN json_valid(event_json)
             THEN json_extract(event_json, '$.tracking_id') END = ?
         ORDER BY created_at, id LIMIT 1",
    )
    .bind(WELCOME)
    .fetch_optional(db.pool())
    .await?;
    if let Some(id) = made {
        return Ok(id);
    }
    let body = anlg_tiptap::md_to_tiptap_json(&note.text).map_err(anyhow::Error::msg)?;
    let id = write_note(db, "", &note.title, &body.to_string()).await?;
    let event = serde_json::json!({
        "tracking_id": WELCOME,
        "calendar_id": "",
        "title": note.title,
        "started_at": now(),
        "ended_at": "",
        "is_all_day": false,
        "has_recurrence_rules": false,
        "description": note.about,
    });
    sqlx::query("UPDATE sessions SET event_json = ? WHERE id = ?")
        .bind(event.to_string())
        .bind(&id)
        .execute(db.pool())
        .await?;
    Ok(id)
}

/// Changes the title, also where the summaries start with it.
pub async fn rename_note(db: &Db, id: &str, title: &str) -> anyhow::Result<()> {
    match summary::rename_with_headings(db, id, title).await {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "the summaries keep the old title"),
    }
    let renamed = sqlx::query(
        "UPDATE sessions SET title = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(title)
    .bind(now())
    .bind(id)
    .execute(db.pool())
    .await?;
    anyhow::ensure!(renamed.rows_affected() == 1, "the note is gone");
    Ok(())
}

pub async fn set_note_locked(db: &Db, id: &str, locked: bool) -> anyhow::Result<()> {
    let changed = sqlx::query(
        "UPDATE sessions SET locked = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(locked)
    .bind(now())
    .bind(id)
    .execute(db.pool())
    .await?;
    anyhow::ensure!(changed.rows_affected() == 1, "the note is gone");
    Ok(())
}

pub async fn set_note_sensitive(db: &Db, id: &str, sensitive: bool) -> anyhow::Result<()> {
    let changed = sqlx::query(
        "UPDATE sessions SET sensitive = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(sensitive)
    .bind(now())
    .bind(id)
    .execute(db.pool())
    .await?;
    anyhow::ensure!(changed.rows_affected() == 1, "the note is gone");
    Ok(())
}

/// The names and emails of who was in each note, in lowercase.
pub async fn load_people_of_notes(db: &Db) -> anyhow::Result<HashMap<String, String>> {
    let people: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.session_id,
           lower(group_concat(
             COALESCE(NULLIF(h.name, ''), p.display_name) || ' ' ||
             COALESCE(NULLIF(h.email, ''), p.email),
             ' '
           ))
         FROM session_participants p
         LEFT JOIN humans h ON h.id = p.human_id AND h.deleted_at IS NULL
         WHERE p.deleted_at IS NULL AND p.source <> 'excluded'
         GROUP BY p.session_id",
    )
    .fetch_all(db.pool())
    .await?;
    Ok(people.into_iter().collect())
}

/// The texts of a note, the person's own first. A locked one has them only when
/// it was `revealed`.
pub async fn load_note(db: &Db, note_id: &str, revealed: bool) -> anyhow::Result<NoteText> {
    let (title, locked, sensitive): (String, i64, i64) = sqlx::query_as(
        "SELECT title, locked, sensitive FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note_id)
    .fetch_optional(db.pool())
    .await?
    .context("the note is gone")?;
    let sensitive = sensitive != 0;
    if locked != 0 && !revealed {
        return Ok(NoteText {
            title,
            sensitive,
            pages: None,
        });
    }
    let mut pages: Vec<Page> = sqlx::query(
        "SELECT id, kind, title, body, body_format FROM session_documents
         WHERE session_id = ? AND deleted_at IS NULL
           AND ((kind = 'note' AND id = session_id) OR kind IN ('summary', 'template_output'))
         ORDER BY kind <> 'note', sort_order, id",
    )
    .bind(note_id)
    .fetch_all(db.pool())
    .await?
    .into_iter()
    .map(|row| {
        let kind: String = row.try_get("kind")?;
        let body: String = row.try_get("body")?;
        let format: String = row.try_get("body_format")?;
        anyhow::Ok(Page {
            id: row.try_get("id")?,
            note_id: note_id.to_owned(),
            kind: if kind == "note" {
                PageKind::Note
            } else {
                PageKind::Summary
            },
            title: row.try_get("title")?,
            body: document_json(&body, &format)?.into(),
        })
    })
    .collect::<Result<_, _>>()?;
    if pages.first().is_none_or(|page| page.kind != PageKind::Note) {
        pages.insert(
            0,
            Page {
                id: note_id.to_owned(),
                note_id: note_id.to_owned(),
                kind: PageKind::Note,
                title: String::new(),
                body: EMPTY_NOTE.into(),
            },
        );
    }
    Ok(NoteText {
        title,
        sensitive,
        pages: Some(pages),
    })
}

fn document_json(body: &str, format: &str) -> anyhow::Result<String> {
    if body.trim().is_empty() {
        return Ok(EMPTY_NOTE.into());
    }
    if format == "prosemirror_json" && body.trim_start().starts_with('{') {
        return Ok(body.to_owned());
    }
    let document = anlg_tiptap::md_to_tiptap_json(body).map_err(anyhow::Error::msg)?;
    Ok(document.to_string())
}

/// Saves a text that was edited from `base`. When something else changed the
/// stored one meanwhile, both changes are kept. Returns what is stored now.
pub async fn save_page(db: &Db, page: Page, base: Arc<str>) -> anyhow::Result<Arc<str>> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let stored: Option<(String, String)> = sqlx::query_as(
        "SELECT body, body_format FROM session_documents
         WHERE id = ? AND session_id = ? AND deleted_at IS NULL",
    )
    .bind(&page.id)
    .bind(&page.note_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let body = match &stored {
        Some((body, format)) => {
            let current = document_json(body, format)?;
            if current == *base {
                page.body
            } else {
                merged(&base, &page.body, &current)?
            }
        }
        None => page.body,
    };
    let now = now();
    let saved = if page.kind == PageKind::Note {
        sqlx::query(
            "INSERT INTO session_documents (
               id, workspace_id, session_id, kind, body_format, body,
               created_by, updated_by, created_at, updated_at, deleted_at)
             SELECT ?1, workspace_id, id, 'note', 'prosemirror_json', ?2,
               owner_user_id, owner_user_id, ?3, ?3, NULL
             FROM sessions WHERE id = ?1 AND deleted_at IS NULL
             ON CONFLICT(id) DO UPDATE SET
               body_format = excluded.body_format, body = excluded.body,
               updated_by = excluded.updated_by, updated_at = excluded.updated_at,
               deleted_at = NULL",
        )
        .bind(&page.id)
        .bind(&*body)
        .bind(&now)
        .execute(&mut *transaction)
        .await?
        .rows_affected()
    } else {
        let (current, format) = stored.context("the summary is gone")?;
        anlg_db_app::update_summary_document(
            &mut transaction,
            anlg_db_app::SessionDocumentBodyUpdate {
                id: &page.id,
                session_id: &page.note_id,
                current_body: &current,
                current_body_format: &format,
                next_body: &body,
                updated_at: &now,
            },
        )
        .await?
    };
    anyhow::ensure!(saved == 1, "the note is gone");
    transaction.commit().await?;
    Ok(body)
}

/// `local` and `stored`, both changed from `base`, in one text. Where they
/// changed the same block, the one on screen stays.
pub fn merged(base: &str, local: &str, stored: &str) -> anyhow::Result<Arc<str>> {
    let parse = |body: &str| serde_json::from_str::<Value>(body);
    let outcome = merge_documents(
        &parse(base)?,
        &parse(local)?,
        &parse(stored)?,
        MergeSide::Local,
    )
    .context("the texts can't be merged")?;
    Ok(outcome.doc.to_string().into())
}

pub async fn setting(db: &Db, key: &str) -> anyhow::Result<Option<Value>> {
    let synced: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM synced_preferences WHERE id = ?")
            .bind(key)
            .fetch_optional(db.pool())
            .await?;
    let json = match synced {
        Some(json) => Some(json),
        None => anlg_db_app::get_app_setting_json(db.pool(), key).await?,
    };
    Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
}

pub async fn set_setting(db: &Db, key: &str, value: Value) -> anyhow::Result<()> {
    set_settings(db, [(key.to_owned(), value)]).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        (folder, store)
    }

    fn document(lines: &[&str]) -> Arc<str> {
        let content: Vec<Value> = lines
            .iter()
            .map(|line| {
                serde_json::json!({
                    "type": "paragraph",
                    "content": [{"type": "text", "text": line}],
                })
            })
            .collect();
        serde_json::json!({"type": "doc", "content": content})
            .to_string()
            .into()
    }

    fn text(body: &str) -> Value {
        serde_json::from_str(body).unwrap()
    }

    #[test]
    fn a_note_is_made_renamed_and_written_in_its_folder() {
        let (_folder, store) = open();
        store.block_on(|db| async move {
            let id = create_note(&db, "work/clients").await.unwrap();
            rename_note(&db, &id, "Kickoff").await.unwrap();
            let note = load_note(&db, &id, false).await.unwrap();
            let page = note.pages.unwrap().remove(0);
            assert_eq!(note.title, "Kickoff");
            let written = Page {
                body: document(&["agenda"]),
                ..page.clone()
            };
            save_page(&db, written, page.body).await.unwrap();

            let contents = load(&db).await.unwrap();
            assert_eq!(contents.notes[0].title, "Kickoff");
            assert_eq!(contents.notes[0].folders, ["work/clients"]);
            assert_eq!(contents.folders, ["work", "work/clients"]);
            let note = load_note(&db, &id, false).await.unwrap();
            assert_eq!(
                text(&note.pages.unwrap()[0].body),
                text(&document(&["agenda"]))
            );
        });
    }

    #[test]
    fn a_save_over_a_text_that_changed_keeps_both_changes() {
        let (_folder, store) = open();
        store.block_on(|db| async move {
            let id = create_note(&db, "").await.unwrap();
            let page = load_note(&db, &id, false)
                .await
                .unwrap()
                .pages
                .unwrap()
                .remove(0);
            let write = |body: Arc<str>, base: Arc<str>| {
                let page = Page {
                    body,
                    ..page.clone()
                };
                save_page(&db, page, base)
            };
            let base = write(document(&["one", "two"]), page.body.clone())
                .await
                .unwrap();
            write(document(&["one", "two", "theirs"]), base.clone())
                .await
                .unwrap();
            let stored = write(document(&["mine", "two"]), base).await.unwrap();
            assert_eq!(text(&stored), text(&document(&["mine", "two", "theirs"])));
        });
    }

    #[test]
    fn a_deleted_note_is_not_written_back() {
        let (_folder, store) = open();
        store.block_on(|db| async move {
            let id = create_note(&db, "").await.unwrap();
            let page = load_note(&db, &id, false)
                .await
                .unwrap()
                .pages
                .unwrap()
                .remove(0);
            sqlx::query("UPDATE sessions SET deleted_at = '2026-01-01T00:00:00Z' WHERE id = ?")
                .bind(&id)
                .execute(db.pool())
                .await
                .unwrap();
            let base = page.body.clone();
            assert!(save_page(&db, page, base).await.is_err());
            assert!(load_note(&db, &id, false).await.is_err());
            assert!(rename_note(&db, &id, "back").await.is_err());
        });
    }

    #[test]
    fn a_locked_note_opens_without_its_text() {
        let (_folder, store) = open();
        store.block_on(|db| async move {
            let id = create_note(&db, "").await.unwrap();
            set_note_locked(&db, &id, true).await.unwrap();
            assert_eq!(load_note(&db, &id, false).await.unwrap().pages, None);
            assert!(load_note(&db, &id, true).await.unwrap().pages.is_some());
            assert!(load(&db).await.unwrap().notes[0].locked);
        });
    }

    #[test]
    fn a_task_is_added_for_today_and_marked_done() {
        let (_folder, store) = open();
        store.block_on(|db| async move {
            add_task(&db, "call the bank", &Place::Folder("home".into()))
                .await
                .unwrap();
            let task = load(&db).await.unwrap().tasks.remove(0);
            assert_eq!(task.text, "call the bank");
            assert_eq!(
                task.due,
                chrono::Local::now().format("%Y-%m-%d").to_string()
            );
            assert_eq!(task.folders, ["home"]);
            assert!(!task.done);
            set_task_done(&db, &task.id, true).await.unwrap();
            assert!(load(&db).await.unwrap().tasks[0].done);
        });
    }

    #[test]
    fn a_folder_counts_the_notes_of_its_subfolders_once() {
        let note = |folders: &[&str]| NoteItem {
            id: String::new(),
            title: String::new(),
            created_at: Utc::now(),
            folders: folders.iter().map(|path| (*path).to_owned()).collect(),
            locked: false,
            sensitive: false,
        };
        let counts = folder_counts(&[note(&["a/b", "a/c"]), note(&["a"]), note(&["ab"])]);
        assert_eq!((counts["a"], counts["a/b"], counts["ab"]), (2, 1, 1));
    }

    #[test]
    fn a_summary_that_is_only_the_title_has_no_text() {
        let page = |body| Page {
            id: String::new(),
            note_id: String::new(),
            kind: PageKind::Summary,
            title: String::new(),
            body,
        };
        assert!(!page(EMPTY_NOTE.into()).has_text("Kickoff"));
        assert!(!page(document(&["Kickoff"])).has_text("Kickoff "));
        assert!(page(document(&["Kickoff", "Done"])).has_text("Kickoff"));
    }
}
