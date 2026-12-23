//! The wire contract between the Librelog app and a Librelog server.
//!
//! Both server binaries (`librelog-server` and `librelog-cloud`) speak this
//! contract, and the app's client only ever talks to a server through these
//! types. Times are Unix milliseconds; ids are opaque strings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bumped on a breaking change. The app refuses a server whose major differs.
pub const API_MAJOR: u32 = 1;
/// Bumped when the server gains something the app may use.
pub const API_MINOR: u32 = 1;

pub const HEADER_SIGNATURE: &str = "x-librelog-signature";
pub const HEADER_EVENT: &str = "x-librelog-event";
pub const HEADER_DELIVERY: &str = "x-librelog-delivery";

macro_rules! wire {
    ($($item:item)*) => {
        $(
            #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
            #[cfg_attr(feature = "specta", derive(specta::Type))]
            #[serde(rename_all = "camelCase")]
            $item
        )*
    };
}

macro_rules! wire_enum {
    ($($item:item)*) => {
        $(
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
            #[cfg_attr(feature = "specta", derive(specta::Type))]
            #[serde(rename_all = "snake_case")]
            $item
        )*
    };
}

wire_enum! {
    pub enum ServerKind {
        SelfHosted,
        Cloud,
    }

    pub enum UserRole {
        Owner,
        Admin,
        Member,
    }

    pub enum SpaceRole {
        Owner,
        Admin,
        Editor,
        Commenter,
        Viewer,
    }

    pub enum Permission {
        View,
        Comment,
        Edit,
    }

    pub enum ResourceKind {
        Folder,
        Note,
    }

    pub enum TokenScope {
        Read,
        Write,
        Mcp,
        Admin,
    }

    pub enum FileKind {
        Audio,
        Attachment,
        Capture,
        JobInput,
        /// One file of an annotation bundle; its name is the path inside the bundle.
        Annotation,
    }

    /// What an account may do on a server that charges for it.
    pub enum AccountAccess {
        /// Everything its plan allows.
        Full,
        /// Read and download only: the payment failed and the grace period runs.
        ReadOnly,
        /// Sign in and subscribe only.
        None,
    }

    /// Who opens a published link.
    pub enum Audience {
        /// Anyone with the link.
        Anyone,
        /// Members of the link's space, signed in.
        Members,
    }

    pub enum McpActivityKind {
        Read,
        Write,
    }

    pub enum AnnotationStatus {
        Open,
        Resolved,
    }

    pub enum UsageKind {
        Storage,
        GpuMinutes,
        Devices,
        Publications,
    }

    pub enum FileStatus {
        Uploading,
        Ready,
    }

    pub enum JobKind {
        Transcribe,
        Summarize,
        Chat,
        Embed,
        Video,
        Captions,
    }

    pub enum JobStatus {
        Queued,
        Running,
        Done,
        Failed,
        Canceled,
    }

    pub enum ModelKind {
        Transcription,
        Llm,
        Embedding,
    }

    pub enum ModelState {
        Available,
        Downloading,
        Installed,
    }

    pub enum ExecutorKind {
        Local,
        RunPod,
    }

    pub enum PublicationKind {
        Image,
        Video,
        Gif,
        Audio,
    }

    pub enum PublicationStatus {
        Uploading,
        Processing,
        Ready,
        Failed,
        TakenDown,
    }

    pub enum ReportStatus {
        Open,
        Dismissed,
        Removed,
    }

    pub enum Plan {
        Personal,
        Team,
    }

    pub enum WebhookEvent {
        TranscriptionCompleted,
        SummaryCompleted,
        JobFailed,
        PublicationReady,
        NoteChanged,
        MeetingEnded,
    }

    pub enum DestinationKind {
        Obsidian,
        Notion,
        Calendar,
    }

    pub enum CommentTarget {
        Note,
        Publication,
    }
}

wire! {
    /// `GET /v1/info`, readable without a token.
    pub struct ServerInfo {
        pub name: String,
        pub kind: ServerKind,
        pub version: String,
        pub api_major: u32,
        pub api_minor: u32,
        /// New spaces are end-to-end encrypted unless the app asks otherwise.
        pub e2ee_default: bool,
        /// Where a published link points. `None` until the owner sets an address.
        pub public_url: Option<String>,
        /// Whether a device still has to pair as the owner.
        pub needs_owner: bool,
        pub features: Vec<String>,
        /// What this server can read, said in words the app shows as is.
        pub privacy: PrivacyStatement,
    }

    pub struct PrivacyStatement {
        pub reads_plaintext_spaces: bool,
        pub reads_encrypted_spaces: bool,
        pub processing_location: String,
        pub data_region: Option<String>,
    }

    /// `POST /v1/pair`: a device trades a pairing code for a token.
    pub struct PairRequest {
        pub code: String,
        pub device_name: String,
        pub platform: String,
        /// The device's X25519 public key, used to hand it keys sealed for it.
        pub public_key: Option<String>,
        /// Only for a code that creates a new person (invite or first owner).
        pub user_name: Option<String>,
    }

    pub struct PairResponse {
        pub token: String,
        pub device: Device,
        pub user: User,
        pub server: ServerInfo,
    }

    pub struct PairingCode {
        pub code: String,
        pub expires_at: i64,
        /// A `librelog://pair?...` link the app can show as a QR code.
        pub link: String,
    }

    pub struct CreatePairingCode {
        /// `None` pairs another device of the caller; `Some` invites a new person.
        pub new_user: Option<NewUserInvite>,
    }

    pub struct NewUserInvite {
        pub role: UserRole,
        pub quota_bytes: Option<i64>,
    }

    pub struct User {
        pub id: String,
        pub name: String,
        pub email: Option<String>,
        pub role: UserRole,
        pub quota_bytes: Option<i64>,
        pub used_bytes: i64,
        pub identity_public_key: Option<String>,
        pub created_at: i64,
        pub disabled: bool,
    }

    pub struct UpdateUser {
        pub name: Option<String>,
        pub role: Option<UserRole>,
        /// `Some(None)` clears the quota.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub quota_bytes: Option<Option<i64>>,
        pub disabled: Option<bool>,
        pub identity_public_key: Option<String>,
    }

    pub struct Device {
        pub id: String,
        pub user_id: String,
        pub name: String,
        pub platform: String,
        pub public_key: Option<String>,
        pub created_at: i64,
        pub last_seen_at: Option<i64>,
        pub current: bool,
    }

    pub struct ApiToken {
        pub id: String,
        pub name: String,
        pub scopes: Vec<TokenScope>,
        pub created_at: i64,
        pub last_used_at: Option<i64>,
        pub expires_at: Option<i64>,
    }

    pub struct CreateApiToken {
        pub name: String,
        pub scopes: Vec<TokenScope>,
        pub expires_at: Option<i64>,
    }

    pub struct CreatedApiToken {
        pub token: String,
        pub info: ApiToken,
    }

    /// An MCP client that asked to connect through OAuth.
    pub struct McpClient {
        pub id: String,
        pub name: String,
        pub redirect_uris: Vec<String>,
        pub created_at: i64,
        pub approved: bool,
        pub scopes: Vec<TokenScope>,
        pub last_used_at: Option<i64>,
        /// Off pauses the agent without forgetting its approval.
        pub enabled: bool,
        /// What the agent reads. `None` only for agents approved before scopes existed: they read nothing.
        pub scope: Option<McpScope>,
    }

    /// What one MCP connection may read. Chosen when it is approved, changed later in the app.
    pub struct McpScope {
        /// The spaces it reads; at least one.
        pub space_ids: Vec<String>,
        /// Every meeting of those spaces. When false, only meetings in `folders` or with one of `tags`.
        #[serde(default)]
        pub all_meetings: bool,
        /// Folder paths; a folder includes its subfolders.
        #[serde(default)]
        pub folders: Vec<String>,
        /// Tag names.
        #[serde(default)]
        pub tags: Vec<String>,
        /// The annotations of those spaces, with their frames and videos.
        #[serde(default)]
        pub annotations: bool,
        /// Create and edit notes in those folders. Off unless the person turns it on.
        #[serde(default)]
        pub write_notes: bool,
    }

    /// One thing an agent did through MCP, for the access history.
    pub struct McpActivity {
        pub id: String,
        pub client_id: Option<String>,
        pub client_name: String,
        pub tool: String,
        pub kind: McpActivityKind,
        pub space_id: Option<String>,
        /// What it touched: a meeting, a note or an annotation id.
        pub target: Option<String>,
        pub summary: String,
        /// A write that can still be undone.
        pub can_undo: bool,
        pub undone_at: Option<i64>,
        pub created_at: i64,
    }

    /// The private data agents read as labels, such as `[CPF 1]`, over remote MCP.
    pub struct McpPrivacy {
        /// `cards`, `documents`, `emails`, `phones` and `secrets`; empty hides nothing.
        pub hide: Vec<String>,
    }

    pub struct UpdateMcpClient {
        pub enabled: Option<bool>,
        pub scope: Option<McpScope>,
    }

    /// An authorization the browser is waiting on, shown in the app to approve.
    pub struct McpApproval {
        pub id: String,
        pub client_id: String,
        pub client_name: String,
        pub requested_scopes: Vec<TokenScope>,
        pub user_code: String,
        pub created_at: i64,
        pub expires_at: i64,
    }

    pub struct ApproveMcp {
        pub approve: bool,
        /// Narrow the grant to read only even when write was asked.
        pub scopes: Vec<TokenScope>,
        /// Required to approve: what the agent may read.
        #[serde(default)]
        pub scope: Option<McpScope>,
    }

    /// The server's own settings, changed by its owner from the app.
    pub struct ServerSettings {
        pub name: String,
        pub public_url: Option<String>,
        pub default_quota_bytes: Option<i64>,
        /// Delete audio from the server after this many days, keeping the transcript.
        pub audio_retention_days: Option<i64>,
        /// Let paired devices on a private network (LAN, Tailscale) use MCP with their token.
        pub mcp_private_network: bool,
        pub stt_model: Option<String>,
        pub llm_model: Option<String>,
        pub embedding_model: Option<String>,
        pub executor: ExecutorKind,
        pub max_jobs_per_user: i64,
        pub version_retention: i64,
        /// A RunPod API key is set (from the app or the environment); the key itself is never sent back.
        #[serde(default)]
        pub runpod_configured: bool,
        #[serde(default)]
        pub runpod_stt_endpoint: Option<String>,
        #[serde(default)]
        pub runpod_llm_endpoint: Option<String>,
        #[serde(default)]
        pub runpod_embedding_endpoint: Option<String>,
        /// speaches (or another OpenAI-compatible transcription server) on a GPU machine of the owner's.
        #[serde(default)]
        pub gpu_stt_url: Option<String>,
        /// Ollama on a GPU machine of the owner's, for summaries, chat and search by meaning.
        #[serde(default)]
        pub gpu_llm_url: Option<String>,
        #[serde(default)]
        pub backup: Option<BackupSettings>,
    }

    /// Copies of the database and files in an S3-compatible bucket.
    pub struct BackupSettings {
        pub enabled: bool,
        pub endpoint: Option<String>,
        pub region: Option<String>,
        pub bucket: String,
        pub prefix: Option<String>,
        pub access_key_id: Option<String>,
        /// Write only: never sent back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub secret_access_key: Option<String>,
        /// Backups kept; older ones are deleted.
        pub keep: i64,
        pub last_backup_at: Option<i64>,
        pub last_error: Option<String>,
    }

    pub struct Backup {
        pub id: String,
        pub created_at: i64,
        pub size_bytes: i64,
        pub files: i64,
    }

    pub struct UpdateServerSettings {
        pub name: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub public_url: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub default_quota_bytes: Option<Option<i64>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub audio_retention_days: Option<Option<i64>>,
        pub mcp_private_network: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub stt_model: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub llm_model: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub embedding_model: Option<Option<String>>,
        pub executor: Option<ExecutorKind>,
        pub max_jobs_per_user: Option<i64>,
        pub version_retention: Option<i64>,
        /// `Some(None)` removes the key.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub runpod_api_key: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub runpod_stt_endpoint: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub runpod_llm_endpoint: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub runpod_embedding_endpoint: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub gpu_stt_url: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub gpu_llm_url: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub backup: Option<Option<BackupSettings>>,
    }

    /// `GET /v1/status`: what the app's server panel shows.
    pub struct ServerStatus {
        pub info: ServerInfo,
        pub disk: DiskUsage,
        pub queue: QueueStatus,
        pub models: Vec<Model>,
        pub last_sync_at: Option<i64>,
        pub recent_errors: Vec<RecentError>,
        pub update: Option<UpdateStatus>,
        pub uptime_secs: i64,
    }

    pub struct DiskUsage {
        pub used_bytes: i64,
        pub audio_bytes: i64,
        pub published_bytes: i64,
        pub free_bytes: Option<i64>,
        pub quota_bytes: Option<i64>,
    }

    pub struct QueueStatus {
        pub queued: i64,
        pub running: i64,
        pub failed_last_day: i64,
        pub executor: ExecutorKind,
    }

    pub struct RecentError {
        pub at: i64,
        pub source: String,
        pub message: String,
    }

    pub struct UpdateStatus {
        pub current: String,
        pub latest: Option<String>,
        /// The server can replace itself (it runs under Docker with the update hook).
        pub can_self_update: bool,
        /// Shown when it cannot.
        pub command: String,
    }

    pub struct Model {
        pub id: String,
        pub kind: ModelKind,
        pub name: String,
        pub size_bytes: Option<i64>,
        pub state: ModelState,
        pub in_use: bool,
        /// Whether the machine has the memory for it. `None` when unknown (remote).
        pub fits: Option<bool>,
        pub progress: Option<f64>,
        pub executor: ExecutorKind,
    }

    pub struct Space {
        pub id: String,
        pub name: String,
        pub encrypted: bool,
        /// The owner let the server read this space to transcribe, summarize and index it.
        pub processing_allowed: bool,
        pub role: SpaceRole,
        pub head_seq: i64,
        pub member_count: i64,
        pub created_at: i64,
        pub key_id: Option<String>,
        /// Devices send meeting recordings (audio and screen) to the server. Off by default.
        #[serde(default)]
        pub upload_recordings: bool,
        /// Devices send meeting attachments (images, videos, documents) to the server.
        #[serde(default)]
        pub upload_attachments: bool,
        /// Holds the notes of a company or group. A space that is not a team's
        /// holds one person's library and takes no other members.
        #[serde(default)]
        pub team: bool,
    }

    pub struct CreateSpace {
        pub name: String,
        /// A space for a company or group, which others can join. Its devices
        /// send recordings and attachments unless an admin turns that off.
        #[serde(default)]
        pub team: bool,
        /// Defaults to the server's `e2ee_default`.
        pub encrypted: Option<bool>,
        pub key_id: Option<String>,
    }

    pub struct UpdateSpace {
        pub name: Option<String>,
        pub processing_allowed: Option<bool>,
        pub owner_user_id: Option<String>,
        pub upload_recordings: Option<bool>,
        pub upload_attachments: Option<bool>,
    }

    pub struct Member {
        pub user_id: String,
        pub name: String,
        pub email: Option<String>,
        pub role: SpaceRole,
        pub identity_public_key: Option<String>,
        pub joined_at: i64,
    }

    pub struct UpdateMember {
        pub role: SpaceRole,
    }

    pub struct Invitation {
        pub id: String,
        pub space_id: String,
        pub email: Option<String>,
        pub role: SpaceRole,
        pub created_at: i64,
        pub expires_at: i64,
        pub accepted_at: Option<i64>,
        pub revoked_at: Option<i64>,
    }

    pub struct CreateInvitation {
        pub email: Option<String>,
        pub role: SpaceRole,
    }

    pub struct CreatedInvitation {
        pub invitation: Invitation,
        /// Secret, shown once: what the link or e-mail carries.
        pub token: String,
        pub link: String,
        pub emailed: bool,
    }

    pub struct AcceptInvitation {
        pub token: String,
    }

    /// The space key sealed for one member, as `librelog-e2ee` writes it.
    pub struct KeyGrant {
        pub user_id: String,
        pub key_id: String,
        pub grant: Value,
        pub created_at: i64,
        pub retired_at: Option<i64>,
    }

    pub struct PutKeyGrants {
        pub key_id: String,
        pub grants: Vec<MemberGrant>,
    }

    pub struct MemberGrant {
        pub user_id: String,
        pub grant: Value,
    }

    pub struct ResourceShare {
        pub id: String,
        pub space_id: String,
        pub kind: ResourceKind,
        pub resource_id: String,
        pub user_id: String,
        pub permission: Permission,
        pub created_at: i64,
    }

    pub struct CreateResourceShare {
        pub kind: ResourceKind,
        pub resource_id: String,
        pub user_id: String,
        pub permission: Permission,
    }

    /// One row of the app database, or its sealed form in an encrypted space.
    pub struct SyncChange {
        /// `table/row_id` in a plain space; the blind field id in an encrypted one.
        pub record_id: String,
        /// Plain spaces only: the app table and row the change touches.
        pub table: Option<String>,
        pub row_id: Option<String>,
        pub deleted: bool,
        /// The row as JSON in a plain space; the sealed envelope in an encrypted one.
        pub payload: String,
        /// When the device wrote it, so replicas can order concurrent edits.
        pub edited_at: i64,
    }

    pub struct PushChanges {
        /// The sequence the device last pulled; used to report conflicts.
        pub base_seq: i64,
        pub changes: Vec<SyncChange>,
    }

    pub struct PushResult {
        pub head_seq: i64,
        pub accepted: Vec<AcceptedChange>,
    }

    pub struct AcceptedChange {
        pub record_id: String,
        pub seq: i64,
    }

    pub struct PulledChange {
        pub seq: i64,
        pub change: SyncChange,
        pub device_id: Option<String>,
        pub created_at: i64,
    }

    pub struct PullResult {
        pub changes: Vec<PulledChange>,
        pub head_seq: i64,
        pub has_more: bool,
    }

    pub struct RecordVersion {
        pub seq: i64,
        pub deleted: bool,
        pub payload: String,
        pub device_id: Option<String>,
        pub created_at: i64,
    }

    pub struct DeletedRecord {
        pub record_id: String,
        pub table: Option<String>,
        pub row_id: Option<String>,
        pub deleted_at: i64,
        /// The payload before the delete, to restore it.
        pub last_payload: String,
    }

    pub struct FileInfo {
        pub id: String,
        pub space_id: Option<String>,
        pub kind: FileKind,
        pub name: String,
        pub mime: String,
        pub size_bytes: i64,
        pub sha256: Option<String>,
        pub encrypted: bool,
        pub status: FileStatus,
        pub part_size: i64,
        pub created_at: i64,
        pub expires_at: Option<i64>,
        /// The meeting (session id) or annotation the file belongs to.
        #[serde(default)]
        pub parent_id: Option<String>,
    }

    pub struct CreateFile {
        pub space_id: Option<String>,
        pub kind: FileKind,
        pub name: String,
        pub mime: String,
        pub size_bytes: i64,
        pub sha256: Option<String>,
        pub encrypted: bool,
        #[serde(default)]
        pub parent_id: Option<String>,
    }

    /// An annotation kept on the server: the bundle's manifest plus its files.
    pub struct AnnotationInfo {
        pub id: String,
        pub space_id: String,
        pub created_at: i64,
        pub duration_ms: i64,
        pub app: Option<String>,
        pub window_title: Option<String>,
        pub narration: String,
        pub summary: String,
        pub files: Vec<FileInfo>,
        pub uploaded_at: i64,
        pub status: AnnotationStatus,
        pub resolved_at: Option<i64>,
        /// Who resolved it: a person's name or an agent's.
        pub resolved_by: Option<String>,
        pub replies: Vec<AnnotationReply>,
    }

    /// A reply on an annotation, from a person in the app or an agent through MCP.
    pub struct AnnotationReply {
        pub id: String,
        pub author_name: String,
        /// Written by an agent.
        pub agent: bool,
        pub body: String,
        /// A link the reply points to, such as a pull request.
        pub link: Option<String>,
        pub created_at: i64,
    }

    pub struct UpdateAnnotation {
        pub status: Option<AnnotationStatus>,
    }

    pub struct CreateAnnotationReply {
        pub body: String,
        pub link: Option<String>,
    }

    /// `POST /v1/annotations`: the bundle's `annotation.json` and `summary.md`; files follow through `/v1/files`.
    pub struct CreateAnnotation {
        pub space_id: String,
        pub manifest: Value,
        pub summary: String,
    }

    pub struct Job {
        pub id: String,
        pub kind: JobKind,
        pub status: JobStatus,
        pub space_id: Option<String>,
        pub file_id: Option<String>,
        pub input: Value,
        pub result: Option<Value>,
        pub error: Option<String>,
        pub priority: i64,
        pub progress: Option<f64>,
        pub executor: Option<ExecutorKind>,
        pub created_at: i64,
        pub started_at: Option<i64>,
        pub finished_at: Option<i64>,
    }

    pub struct CreateJob {
        pub kind: JobKind,
        pub space_id: Option<String>,
        pub file_id: Option<String>,
        #[serde(default)]
        pub input: Value,
        pub priority: Option<i64>,
        /// Delete the input file and the result once the app fetched it.
        #[serde(default)]
        pub ephemeral: bool,
    }

    /// The result of a transcription job.
    pub struct Transcript {
        pub text: String,
        pub language: Option<String>,
        pub duration_ms: Option<i64>,
        pub segments: Vec<TranscriptSegment>,
        pub model: Option<String>,
    }

    pub struct TranscriptSegment {
        pub start_ms: i64,
        pub end_ms: i64,
        pub text: String,
        pub speaker: Option<String>,
        pub words: Vec<TranscriptWord>,
    }

    pub struct TranscriptWord {
        pub start_ms: i64,
        pub end_ms: i64,
        pub text: String,
    }

    pub struct SearchRequest {
        pub space_id: String,
        pub query: String,
        pub limit: Option<i64>,
        pub from: Option<String>,
        pub to: Option<String>,
        pub folder_path: Option<String>,
    }

    pub struct Publication {
        pub id: String,
        pub slug: String,
        pub url: Option<String>,
        pub kind: PublicationKind,
        pub status: PublicationStatus,
        pub title: Option<String>,
        pub summary: Option<String>,
        pub size_bytes: i64,
        pub duration_ms: Option<i64>,
        pub has_password: bool,
        pub expires_at: Option<i64>,
        pub max_views: Option<i64>,
        pub views: i64,
        pub allow_download: bool,
        pub allow_comments: bool,
        pub revoked_at: Option<i64>,
        pub created_at: i64,
        pub chapters: Vec<Chapter>,
        pub error: Option<String>,
        #[serde(default = "default_audience")]
        pub audience: Audience,
        /// The space whose members open a members-only link.
        #[serde(default)]
        pub space_id: Option<String>,
    }

    pub struct Chapter {
        pub start_ms: i64,
        pub title: String,
    }

    /// Start a publication; the file follows in parts as `/v1/files` takes it,
    /// so a screen recording can upload while it is still recording.
    pub struct CreatePublication {
        pub kind: PublicationKind,
        pub name: String,
        pub mime: String,
        /// Unknown while a recording is still going.
        pub size_bytes: Option<i64>,
        pub title: Option<String>,
        pub space_id: Option<String>,
        /// Run captions, chapters, title and summary with the server's models.
        #[serde(default = "default_true")]
        pub enrich: bool,
        #[serde(default = "default_audience")]
        pub audience: Audience,
        /// Publish a file already on the server (a recording sent to the cloud) instead of a new upload.
        #[serde(default)]
        pub source_file_id: Option<String>,
    }

    pub struct CreatedPublication {
        pub publication: Publication,
        pub file: FileInfo,
    }

    pub struct UpdatePublication {
        pub title: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub password: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub expires_at: Option<Option<i64>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "clearable"
        )]
        pub max_views: Option<Option<i64>>,
        pub allow_download: Option<bool>,
        pub allow_comments: Option<bool>,
        /// Swap the file while keeping the link: a finished upload's id.
        pub replace_file_id: Option<String>,
        pub revoked: Option<bool>,
        pub audience: Option<Audience>,
        /// The space whose members open a members-only link.
        #[serde(default)]
        pub space_id: Option<String>,
    }

    /// A short-lived link: to a members-only publication for a signed-in
    /// member, or to a file for whoever may read it.
    pub struct ViewLink {
        pub url: String,
        pub expires_at: i64,
    }

    pub struct Comment {
        pub id: String,
        pub target: CommentTarget,
        pub target_id: String,
        pub author_name: String,
        pub author_user_id: Option<String>,
        /// A moment on the recording's or transcript's timeline.
        pub at_ms: Option<i64>,
        pub body: String,
        pub created_at: i64,
        pub resolved: bool,
    }

    pub struct CreateComment {
        pub at_ms: Option<i64>,
        pub body: String,
        /// Public page only: how the viewer signs the comment.
        pub author_name: Option<String>,
    }

    pub struct Report {
        pub id: String,
        pub publication_id: String,
        pub reason: String,
        pub details: Option<String>,
        pub reporter_email: Option<String>,
        pub status: ReportStatus,
        pub created_at: i64,
        pub resolved_at: Option<i64>,
    }

    pub struct CreateReport {
        pub reason: String,
        pub details: Option<String>,
        pub reporter_email: Option<String>,
    }

    pub struct ResolveReport {
        pub status: ReportStatus,
    }

    pub struct Webhook {
        pub id: String,
        pub url: String,
        pub space_id: Option<String>,
        pub events: Vec<WebhookEvent>,
        pub enabled: bool,
        pub created_at: i64,
        pub last_delivery_at: Option<i64>,
        pub last_error: Option<String>,
    }

    pub struct CreateWebhook {
        pub url: String,
        pub space_id: Option<String>,
        pub events: Vec<WebhookEvent>,
    }

    pub struct CreatedWebhook {
        pub webhook: Webhook,
        /// Secret, shown once, that signs each delivery (HMAC-SHA256).
        pub secret: String,
    }

    pub struct UpdateWebhook {
        pub url: Option<String>,
        pub events: Option<Vec<WebhookEvent>>,
        pub enabled: Option<bool>,
    }

    pub struct WebhookDelivery {
        pub id: String,
        pub event: WebhookEvent,
        pub status: Option<i64>,
        pub attempts: i64,
        pub delivered_at: Option<i64>,
        pub last_error: Option<String>,
        pub created_at: i64,
    }

    /// What a delivery's body holds.
    pub struct WebhookPayload {
        pub id: String,
        pub event: WebhookEvent,
        pub created_at: i64,
        pub data: Value,
    }

    pub struct Destination {
        pub id: String,
        pub kind: DestinationKind,
        pub space_id: String,
        pub name: String,
        pub config: Value,
        pub enabled: bool,
        pub last_run_at: Option<i64>,
        pub last_error: Option<String>,
        /// The calendar feed's address, for `calendar`.
        pub feed_url: Option<String>,
    }

    pub struct CreateDestination {
        pub kind: DestinationKind,
        pub space_id: String,
        pub name: String,
        /// `obsidian`: `{ "folder": "..." }` on the server; `notion`:
        /// `{ "token": "...", "parentPageId": "..." }`; `calendar`: `{}`.
        pub config: Value,
    }

    /// One Yjs update relayed for live editing.
    pub struct LiveUpdate {
        pub seq: i64,
        /// Base64 of the Yjs update bytes; opaque to the server, sealed in an encrypted space.
        pub update: String,
        pub device_id: Option<String>,
        pub created_at: i64,
    }

    pub struct ApiError {
        pub error: ApiErrorBody,
    }

    pub struct ApiErrorBody {
        pub code: String,
        pub message: String,
    }

    // Librelog Cloud

    pub struct StartLogin {
        pub email: String,
    }

    pub struct VerifyLogin {
        pub email: String,
        pub code: String,
        pub device_name: String,
        pub platform: String,
        pub public_key: Option<String>,
    }

    pub struct Subscription {
        /// `None` until the account pays for a plan: there is no free plan.
        pub plan: Option<Plan>,
        /// `none`, `pending`, `active`, `past_due`, `canceled`.
        pub status: String,
        pub access: AccountAccess,
        /// The team whose plan covers this account, when it has none of its own.
        #[serde(default)]
        pub covered_by: Option<String>,
        pub current_period_end: Option<i64>,
        pub cancel_at_period_end: bool,
        /// Until when a failed payment keeps read and download access.
        pub grace_until: Option<i64>,
        /// `None` without a plan.
        pub limits: Option<PlanLimits>,
        pub usage: PlanUsage,
        /// Processing minutes bought this month on top of the plan.
        pub extra_gpu_minutes: i64,
        /// Limits at 80% or more.
        pub warnings: Vec<UsageWarning>,
    }

    pub struct UsageWarning {
        pub kind: UsageKind,
        pub used: i64,
        pub limit: i64,
    }

    /// A plan with its price, for the app to compare.
    pub struct CloudPlan {
        pub plan: Plan,
        pub limits: PlanLimits,
        /// Monthly price in cents of the currency; `None` when the operator set none.
        pub price_cents: Option<i64>,
        pub currency: String,
    }

    /// Extra processing minutes bought once, on top of the plan, for the current month.
    pub struct MinutePack {
        pub id: String,
        pub minutes: i64,
        pub price_cents: i64,
        pub currency: String,
    }

    pub struct BuyMinutes {
        pub pack_id: String,
        #[serde(default)]
        pub tax_id: Option<String>,
    }

    pub struct PlanLimits {
        pub storage_bytes: i64,
        pub devices: i64,
        pub gpu_minutes: i64,
        pub publications: i64,
        pub publication_bytes: i64,
        pub team_members: i64,
        pub custom_domain: bool,
    }

    pub struct PlanUsage {
        pub storage_bytes: i64,
        pub devices: i64,
        pub gpu_minutes: i64,
        pub publications: i64,
    }

    pub struct StartCheckout {
        pub plan: Plan,
        /// CPF or CNPJ, which the payment service asks for the first time.
        #[serde(default)]
        pub tax_id: Option<String>,
    }

    pub struct CheckoutSession {
        /// Opened in the browser: the payment processor's own page.
        pub url: String,
    }

    pub struct CustomDomain {
        pub domain: String,
        pub verified: bool,
        /// The TXT record the owner adds to prove the domain is theirs.
        pub verification_record: String,
        pub brand_name: Option<String>,
        pub brand_color: Option<String>,
    }

    pub struct SetCustomDomain {
        pub domain: String,
        pub brand_name: Option<String>,
        pub brand_color: Option<String>,
    }
}

/// Events the app hears on `GET /v1/events` (WebSocket).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Sync {
        space_id: String,
        head_seq: i64,
    },
    Job {
        job: Job,
    },
    Publication {
        publication: Publication,
    },
    Space {
        space_id: String,
    },
    Devices,
    McpApproval {
        approval: Option<McpApproval>,
    },
    Models,
    Live {
        doc_id: String,
    },
    /// An annotation gained a reply or was resolved or reopened.
    Annotation {
        space_id: String,
        annotation_id: String,
        /// The agent that did it, for the app's notice; `None` when a person did.
        agent: Option<String>,
        status: AnnotationStatus,
        reply: Option<AnnotationReply>,
    },
}

/// Tells a field set to `null`, which clears it, from one left out.
fn clearable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

fn default_audience() -> Audience {
    Audience::Anyone
}

fn default_true() -> bool {
    true
}

impl SpaceRole {
    pub fn can_write(self) -> bool {
        matches!(self, Self::Owner | Self::Admin | Self::Editor)
    }

    pub fn can_comment(self) -> bool {
        !matches!(self, Self::Viewer)
    }

    pub fn can_manage(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

impl Permission {
    pub fn allows(self, needed: Permission) -> bool {
        self.rank() >= needed.rank()
    }

    fn rank(self) -> u8 {
        match self {
            Self::View => 0,
            Self::Comment => 1,
            Self::Edit => 2,
        }
    }
}

impl TokenScope {
    /// Whether a token holding `self` covers `needed`.
    pub fn covers(self, needed: TokenScope) -> bool {
        match (self, needed) {
            (Self::Admin, _) => true,
            (Self::Write, Self::Read | Self::Write) => true,
            (a, b) => a == b,
        }
    }
}

/// `"1.0"` style version check the app runs before trusting a server.
pub fn compatible(server_major: u32) -> bool {
    server_major == API_MAJOR
}

/// The value of a stringly typed enum, as it travels and as it is stored.
pub fn enum_str<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(value)) => value,
        _ => String::new(),
    }
}

/// The reverse of [`enum_str`].
pub fn parse_enum<T: for<'de> Deserialize<'de>>(value: &str) -> Option<T> {
    serde_json::from_value(Value::String(value.to_string())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_travel_as_snake_case_strings() {
        assert_eq!(enum_str(&JobKind::Transcribe), "transcribe");
        assert_eq!(enum_str(&ExecutorKind::RunPod), "run_pod");
        assert_eq!(
            parse_enum::<WebhookEvent>("publication_ready"),
            Some(WebhookEvent::PublicationReady)
        );
        assert_eq!(parse_enum::<JobKind>("nope"), None);
    }

    #[test]
    fn events_are_tagged() {
        let event = Event::Sync {
            space_id: "s".into(),
            head_seq: 3,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "sync");
        assert_eq!(json["head_seq"], 3);
    }

    #[test]
    fn write_scope_covers_read_but_not_mcp() {
        assert!(TokenScope::Write.covers(TokenScope::Read));
        assert!(!TokenScope::Write.covers(TokenScope::Mcp));
        assert!(TokenScope::Admin.covers(TokenScope::Mcp));
        assert!(!TokenScope::Read.covers(TokenScope::Write));
    }

    #[test]
    fn clearing_an_optional_field_differs_from_leaving_it() {
        let clear: UpdateUser = serde_json::from_str(r#"{"quotaBytes":null}"#).unwrap();
        assert_eq!(clear.quota_bytes, Some(None));
        let left: UpdateUser = serde_json::from_str("{}").unwrap();
        assert_eq!(left.quota_bytes, None);
        let set: UpdateUser = serde_json::from_str(r#"{"quotaBytes":5}"#).unwrap();
        assert_eq!(set.quota_bytes, Some(Some(5)));
    }
}
