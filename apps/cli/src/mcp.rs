mod captures;
mod doubtful;
mod screens;

use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler, ServiceExt, prompt, prompt_handler,
    prompt_router, service::RequestContext, tool, tool_handler, tool_router,
};
use serde::Serialize;

use crate::{Error, annotations};
use anlg_agent_access as access;

#[derive(Clone)]
struct LibrelogMcpServer {
    db: Arc<anlg_db_core::Db>,
    /// The desktop app's annotations folder.
    annotations: std::path::PathBuf,
    semantic: crate::semantic::QueryEmbedder,
    /// The running app's discovery file, to tell it about writes it shows.
    local_api: Option<std::path::PathBuf>,
    /// The name given with `--connection`; the agent's own name otherwise.
    connection_key: Option<String>,
    /// The calling agent's connection, read again before every call so a
    /// change in the app applies at once. Fixed in tests.
    connection: Arc<std::sync::Mutex<Option<access::AgentConnection>>>,
    fixed_connection: bool,
    /// Over stdio, where agents were set up before connections had a scope.
    earlier_agents: bool,
    /// Hides private data in what agents read, since they send it to their own service, and
    /// knows the values again when an agent writes a label back.
    redactor: Arc<std::sync::Mutex<anlg_pii::Redactor>>,
}

/// How `librelog mcp --http` listens.
pub struct Http {
    pub port: u16,
    pub token: Option<String>,
    pub until_stdin_closes: bool,
}

/// Tools that need the annotations permission.
const ANNOTATION_TOOLS: &[&str] = &[
    "list_annotations",
    "get_annotation",
    "get_annotation_frame",
    "request_annotation",
    "resolve_annotation",
    "reply_to_annotation",
];
/// Tools that change notes, and need the permission to write them.
const NOTE_WRITE_TOOLS: &[&str] = &[
    "add_live_note",
    "create_note",
    "append_to_note",
    "complete_next_step",
    "import_recording",
    "move_note",
    "propose_live_item",
    "rename_note",
];
/// Tools that start, pause and stop recordings, and need their own permission.
const RECORDING_TOOLS: &[&str] = &["control_recording"];
/// Tools that log their own writes, with how to undo them.
const SELF_LOGGED_TOOLS: &[&str] = &[
    "add_live_note",
    "create_note",
    "append_to_note",
    "complete_next_step",
    "resolve_annotation",
    "reply_to_annotation",
    "whats_new",
    "move_note",
    "propose_live_item",
    "rename_note",
    "control_recording",
];
/// Tools whose answers draw on every meeting at once.
const ALL_MEETINGS_TOOLS: &[&str] = &["get_agent_profile", "search_knowledge_base"];

/// All that a connection given a single meeting may call. Every other tool is
/// refused to it, so a new one stays closed until it is added here, and each
/// of these keeps to the meeting itself.
const ONE_MEETING_TOOLS: &[&str] = &[
    "export_meeting",
    "get_doubtful_segments",
    "get_live_meeting",
    "get_live_transcript",
    "get_meeting",
    "get_meeting_captures",
    "get_meeting_screens",
    "get_meeting_transcript",
    "get_proposal",
    "list_meeting_speakers",
    "list_meetings",
    "list_next_steps",
    "list_proposals",
    "propose_first_summary",
];

const KEEP_ACTIVITY_DAYS: i64 = 90;

#[derive(Debug, PartialEq, Eq)]
enum ResourceRequest {
    Meeting {
        meeting_id: String,
    },
    Transcript {
        meeting_id: String,
        offset: u32,
        limit: u32,
    },
    Series {
        series_id: String,
    },
}

impl LibrelogMcpServer {
    #[cfg(test)]
    fn new(db: Arc<anlg_db_core::Db>) -> Self {
        Self::with_annotations(db, std::path::PathBuf::from("annotations"))
            .with_fixed_connection(access::AgentScope::everything())
    }

    #[cfg(test)]
    fn with_fixed_connection(self, scope: access::AgentScope) -> Self {
        *self.connection.lock().unwrap() = Some(access::AgentConnection {
            id: "test".into(),
            name: "Test".into(),
            enabled: true,
            scope: Some(scope),
            last_checked_at: None,
            last_used_at: None,
            created_at: String::new(),
        });
        Self {
            fixed_connection: true,
            ..self
        }
    }

    fn with_annotations(db: Arc<anlg_db_core::Db>, annotations: std::path::PathBuf) -> Self {
        Self {
            db,
            annotations,
            semantic: crate::semantic::QueryEmbedder::new("models".into()),
            local_api: None,
            connection_key: None,
            connection: Arc::new(std::sync::Mutex::new(None)),
            fixed_connection: false,
            earlier_agents: false,
            redactor: Arc::default(),
        }
    }

    fn with_connection_key(self, key: Option<String>) -> Self {
        Self {
            connection_key: key.filter(|key| !key.trim().is_empty()),
            ..self
        }
    }

    /// Its own connection, for a client that shares the process with others.
    fn for_client(&self) -> Self {
        Self {
            connection: Arc::new(std::sync::Mutex::new(None)),
            ..self.clone()
        }
    }

    /// The running app's local API, which recording goes through.
    fn app(&self) -> std::result::Result<crate::local_api::LocalApi, McpError> {
        self.local_api
            .as_deref()
            .ok_or_else(|| internal_error("Librelog's local API is not known here"))
            .and_then(|path| crate::local_api::LocalApi::from_discovery(path).map_err(app_error))
    }

    /// The calling agent's connection, or an error that tells the person
    /// where to give it access.
    async fn authorize(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> std::result::Result<access::AgentConnection, McpError> {
        if self.fixed_connection {
            return Ok(self.conn());
        }
        let client = context.client_info();
        // Over HTTP the name comes with each request instead of a flag.
        let named = self.connection_key.clone().or_else(|| {
            context
                .extensions
                .get::<axum::http::request::Parts>()
                .and_then(|parts| parts.headers.get(crate::mcp_http::CONNECTION_HEADER))
                .and_then(|name| name.to_str().ok())
                .map(|name| name.trim().chars().take(100).collect::<String>())
                .filter(|name| !name.is_empty())
        });
        let key = named
            .clone()
            .or_else(|| client.as_ref().map(|c| c.name.clone()))
            .filter(|key| !key.trim().is_empty())
            .unwrap_or_else(|| "agent".into());
        let name = named
            .clone()
            .or_else(|| client.as_ref().and_then(|c| c.title.clone()))
            .unwrap_or_else(|| key.clone());
        let mut connection = access::open_connection(self.db.pool(), &key, &name)
            .await
            .map_err(command_error)?;
        if self.earlier_agents && named.is_none() && connection.scope.is_none() {
            connection = access::inherit_earlier_access(self.db.pool(), connection)
                .await
                .map_err(command_error)?;
        }
        *self.connection.lock().unwrap() = Some(connection.clone());
        if !connection.enabled {
            return Err(McpError::invalid_request(
                format!(
                    "{} is turned off in Librelog: the person can turn it on again in Settings > Agents and integrations.",
                    connection.name
                ),
                None,
            ));
        }
        if connection.scope.is_none() {
            self.tell_app_data_changed(&["agent_connections"]).await;
            return Err(McpError::invalid_request(
                format!(
                    "{} has no access yet: in the Librelog app, open Settings > Agents and integrations, find it under Agents and choose which folders, tags or meetings it may read. Then call this again.",
                    connection.name
                ),
                None,
            ));
        }
        Ok(connection)
    }

    /// Brings what to hide up to date with the app's setting; nothing is answered without it.
    async fn refresh_redactor(&self) -> std::result::Result<(), McpError> {
        let kinds = access::private_data_kinds(self.db.pool())
            .await
            .map_err(command_error)?;
        self.redact(|redactor| redactor.set_kinds(kinds));
        Ok(())
    }

    fn redact<T>(&self, change: impl FnOnce(&mut anlg_pii::Redactor) -> T) -> T {
        change(&mut self.redactor.lock().unwrap())
    }

    /// `error` as the agent may see it: what it asked for was put back in the arguments, and
    /// errors quote them.
    fn redact_error(&self, mut error: McpError, put_back: &[anlg_pii::Replacement]) -> McpError {
        self.redact(|redactor| {
            let mut message = serde_json::Value::String(std::mem::take(&mut error.message).into());
            redactor.redact_json_after(&mut message, put_back);
            if let serde_json::Value::String(message) = message {
                error.message = message.into();
            }
            if let Some(data) = &mut error.data {
                redactor.redact_json_after(data, put_back);
            }
        });
        error
    }

    /// `result` as the agent may see it. Images and audio are returned as they are.
    fn redact_result(
        &self,
        mut result: CallToolResult,
        put_back: &[anlg_pii::Replacement],
    ) -> CallToolResult {
        self.redact(|redactor| {
            for block in &mut result.content {
                if let ContentBlock::Text(content) = block {
                    let mut text = serde_json::Value::String(std::mem::take(&mut content.text));
                    redactor.redact_json_after(&mut text, put_back);
                    if let serde_json::Value::String(text) = text {
                        content.text = text;
                    }
                }
            }
            if let Some(value) = &mut result.structured_content {
                redactor.redact_json_after(value, put_back);
            }
        });
        result
    }

    /// The connection of the current call.
    fn conn(&self) -> access::AgentConnection {
        self.connection
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| access::AgentConnection {
                id: String::new(),
                name: String::new(),
                enabled: false,
                scope: None,
                last_checked_at: None,
                last_used_at: None,
                created_at: String::new(),
            })
    }

    fn scope(&self) -> access::MeetingScope {
        self.conn().meetings()
    }

    async fn meeting(&self, meeting_id: &str) -> std::result::Result<access::Meeting, McpError> {
        access::get_meeting(
            self.db.pool(),
            access::GetMeetingInput {
                meeting_id: meeting_id.to_owned(),
            },
        )
        .await
        .map_err(command_error)
    }

    /// The meeting being recorded, when this connection reads it.
    async fn require_live_meeting(&self) -> std::result::Result<(), McpError> {
        let live = access::live_transcript(
            self.db.pool(),
            access::LiveTranscriptInput { minutes: Some(1) },
        )
        .await
        .map_err(command_error)?;
        self.require_live(&live.meeting_id).await
    }

    /// Fails as when nothing is being recorded, or the error would say that
    /// something is, and what.
    async fn require_live(&self, meeting_id: &str) -> std::result::Result<(), McpError> {
        self.require_meeting(meeting_id)
            .await
            .map_err(|_| command_error(access::Error::NotFound("meeting being recorded".into())))
    }

    /// A staged proposal, not found when its meeting is out of scope.
    async fn proposal(
        &self,
        proposal_id: String,
    ) -> std::result::Result<access::Proposal, McpError> {
        let missing = command_error(access::Error::NotFound(format!("proposal '{proposal_id}'")));
        let proposal =
            access::get_proposal(self.db.pool(), access::GetProposalInput { proposal_id })
                .await
                .map_err(command_error)?;
        self.require_meeting(&proposal.meeting_id)
            .await
            .map_err(|_| missing)?;
        Ok(proposal)
    }

    /// The only page of meetings there is for a connection given one meeting,
    /// which says nothing of how many others there are.
    async fn only_page(
        &self,
        meeting_id: &str,
    ) -> std::result::Result<access::MeetingPage, McpError> {
        let meetings = match access::get_meeting(
            self.db.pool(),
            access::GetMeetingInput {
                meeting_id: meeting_id.to_owned(),
            },
        )
        .await
        {
            Ok(meeting) => vec![access::MeetingListItem::from(&meeting)],
            Err(access::Error::NotFound(_)) => Vec::new(),
            Err(error) => return Err(command_error(error)),
        };
        Ok(access::MeetingPage {
            pagination: access::Pagination {
                offset: 0,
                limit: 1,
                returned: meetings.len(),
                total: Some(meetings.len()),
                next_offset: None,
            },
            meetings,
        })
    }

    /// `meeting_id`, unless it is sensitive, gone or out of scope.
    async fn readable(
        &self,
        meeting_id: Option<String>,
    ) -> std::result::Result<Option<String>, McpError> {
        let Some(id) = meeting_id else {
            return Ok(None);
        };
        Ok(
            (self.require_meeting(&id).await.is_ok() && self.meeting(&id).await.is_ok())
                .then_some(id),
        )
    }

    async fn require_meeting(&self, meeting_id: &str) -> std::result::Result<(), McpError> {
        self.scope()
            .require_meeting(self.db.pool(), meeting_id)
            .await
            .map_err(command_error)
    }

    /// Records one call in the agent's history, which the app shows.
    async fn log(
        &self,
        tool: &str,
        kind: access::AgentActivityKind,
        target: Option<&str>,
        summary: &str,
        undo: Option<&access::AgentUndo>,
    ) {
        let connection = self.conn();
        if connection.id.is_empty() {
            return;
        }
        let write = kind == access::AgentActivityKind::Write;
        let _ = access::log_activity(
            self.db.pool(),
            &connection,
            tool,
            kind,
            target,
            summary,
            undo,
        )
        .await;
        if write {
            self.tell_app_data_changed(&["agent_activity"]).await;
        }
    }

    async fn wrote(
        &self,
        tool: &str,
        target: Option<&str>,
        summary: &str,
        undo: Option<access::AgentUndo>,
    ) {
        self.log(
            tool,
            access::AgentActivityKind::Write,
            target,
            summary,
            undo.as_ref(),
        )
        .await;
    }

    fn with_semantic(self, semantic: crate::semantic::QueryEmbedder) -> Self {
        Self { semantic, ..self }
    }

    fn with_local_api(self, discovery: std::path::PathBuf) -> Self {
        Self {
            local_api: Some(discovery),
            ..self
        }
    }

    /// Tells the running app, when there is one, to show what a tool wrote.
    async fn tell_app_data_changed(&self, tables: &[&str]) {
        let Some(api) = self
            .local_api
            .as_deref()
            .and_then(|path| crate::local_api::LocalApi::from_discovery(path).ok())
        else {
            return;
        };
        let _ = api
            .post_json(
                "/v1/data/changed",
                Some(serde_json::json!({ "tables": tables })),
                Some(crate::local_api::QUICK_TIMEOUT),
            )
            .await;
    }
}

#[tool_router]
impl LibrelogMcpServer {
    #[tool(
        title = "List annotations",
        description = "List the screen annotations recorded with Librelog's Show shortcut (screen recording, red ink and narration), newest first, with id, created time, duration, the app and window in front, and the folder. Pass an id to get_annotation.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<annotations::AnnotationList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_annotations(
        &self,
        Parameters(input): Parameters<annotations::ListAnnotationsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let root = self.annotations.clone();
        let list = tokio::task::spawn_blocking(move || {
            annotations::list(&root, input.limit, input.status.as_deref())
        })
        .await
        .map_err(internal_error)?;
        structured(&list)
    }

    #[tool(
        title = "Get annotation frame",
        description = "Get one numbered key frame of a screen annotation at full size as an image, or only a region of it (fractions of the frame from its top-left) to look closer at what was marked than the contact sheet shows, with when it was on screen and what was said.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<annotations::AnnotationFrame>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_annotation_frame(
        &self,
        Parameters(input): Parameters<annotations::GetAnnotationFrameInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let root = self.annotations.clone();
        let (frame, png) = tokio::task::spawn_blocking(move || {
            annotations::frame(&root, input.id.as_deref(), input.frame, input.region)
        })
        .await
        .map_err(internal_error)?
        .map_err(|error| match error {
            annotations::Error::Read(_) => internal_error(error),
            _ => McpError::invalid_params(error.to_string(), None),
        })?;
        let mut result = structured(&frame)?;
        result.content.push(if png.len() as u64 <= annotations::MAX_IMAGE_BYTES {
            ContentBlock::image(annotations::base64_png(&png), "image/png")
        } else {
            ContentBlock::text(format!(
                "The frame is too large to return as an image; pass a region, or open it at {}.",
                frame.file
            ))
        });
        Ok(result)
    }

    #[tool(
        title = "Get annotation",
        description = "Get one screen annotation, the newest when id is omitted: its summary (what was said, marked, clicked and pointed at on each numbered key frame), the transcript, the contact sheet as an image, the key frame paths, the gestures with the names of what was clicked, what was not captured, and the video and audio paths while retention keeps them. Read the summary beside the image.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<annotations::AnnotationDetail>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_annotation(
        &self,
        Parameters(input): Parameters<annotations::GetAnnotationInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let root = self.annotations.clone();
        let (detail, sheet) =
            tokio::task::spawn_blocking(move || annotations::get(&root, input.id.as_deref()))
                .await
                .map_err(internal_error)?
                .map_err(|error| match error {
                    annotations::Error::Read(_) => internal_error(error),
                    _ => McpError::invalid_params(error.to_string(), None),
                })?;
        let mut result = structured(&detail)?;
        result.content.push(sheet_content(sheet, &detail));
        Ok(result)
    }

    #[tool(
        title = "Request annotation",
        description = "Ask the person at this computer to show you something: Librelog notifies them with your message, and they record their screen with drawings, clicks and narration, or decline. Nothing records unless they start it. Use it when seeing the problem would settle what words don't, such as a visual bug or a flow you can't reproduce, and not for what you can check yourself. Waits up to wait_seconds; when it returns before the annotation is done, call it again with request_id to keep waiting. Needs the Librelog app running with Show and the local transcription API turned on.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<annotations::AnnotationRequestStatus>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn request_annotation(
        &self,
        Parameters(input): Parameters<annotations::RequestAnnotationInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let failed = |error: Error| match error {
            Error::InvalidRequest(_) => McpError::invalid_params(error.to_string(), None),
            _ => internal_error(error),
        };
        let discovery = self
            .local_api
            .as_deref()
            .ok_or_else(|| internal_error("Librelog's local API is not known here"))?;
        let api = crate::local_api::LocalApi::from_discovery(discovery).map_err(failed)?;
        let wait = input
            .wait_seconds
            .unwrap_or(annotations::DEFAULT_REQUEST_WAIT_SECS)
            .min(annotations::MAX_REQUEST_WAIT_SECS);
        let (mut status, id) = annotations::request(
            &api,
            input.message.as_deref(),
            input.from.as_deref(),
            input.request_id.as_deref(),
            std::time::Duration::from_secs(wait),
        )
        .await
        .map_err(failed)?;
        let mut sheet = None;
        if let Some(id) = id {
            let root = self.annotations.clone();
            let (detail, image) =
                tokio::task::spawn_blocking(move || annotations::get(&root, Some(&id)))
                    .await
                    .map_err(internal_error)?
                    .map_err(internal_error)?;
            sheet = Some(sheet_content(image, &detail));
            status.annotation = Some(detail);
        }
        let mut result = structured(&status)?;
        result.content.extend(sheet);
        Ok(result)
    }

    #[tool(
        title = "Import recording",
        description = "Create a meeting from a local audio file using the running Librelog desktop app and its configured providers. May send audio to the configured transcription provider and use paid quota. file_path is on this computer, not a remote host. Returns durable job and meeting IDs. Reuse request_key on retries; poll get_recording_import until done or failed.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::RecordingImport>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = true)
    )]
    async fn import_recording(
        &self,
        Parameters(input): Parameters<access::ImportRecordingInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.scope()
            .require_writable_folder(input.folder_path.as_deref())
            .map_err(command_error)?;
        structured(
            &access::import_recording(self.db.pool(), input)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "Get recording import",
        description = "Get durable recording import processing_status, summary_status and error. A failed summary preserves the meeting and transcript. queued requires the desktop app to run.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::RecordingImport>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_recording_import(
        &self,
        Parameters(input): Parameters<access::GetRecordingImportInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        structured(
            &access::get_recording_import(self.db.pool(), &input.job_id)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "List meetings",
        description = "List recent Librelog meetings with pagination metadata. Use query to narrow by title or meeting id and folder_path to scope to a folder and its subfolders, then pass next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_meetings(
        &self,
        Parameters(input): Parameters<access::ListMeetingsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        if let Some(id) = &self.scope().only_meeting {
            return structured(&self.only_page(id).await?);
        }
        let mut page = access::list_meetings(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.scope()
            .retain(self.db.pool(), &mut page.meetings, |m| &m.id)
            .await
            .map_err(command_error)?;
        page.pagination.returned = page.meetings.len();
        structured(&page)
    }

    #[tool(
        title = "Search meetings",
        description = "Find Librelog meetings by words in their title, notes, summaries or transcript (every word must appear), by a participant or speaker name or email (person), and by date (from and to, YYYY-MM-DD in UTC; to includes the whole day). Combine filters freely and scope with folder_path. Each result says where it matched and quotes the text around the first word. Pass next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingSearchPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn search_meetings(
        &self,
        Parameters(input): Parameters<access::SearchMeetingsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let mut page = access::search_meetings(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.scope()
            .retain(self.db.pool(), &mut page.meetings, |m| &m.meeting.id)
            .await
            .map_err(command_error)?;
        page.pagination.returned = page.meetings.len();
        structured(&page)
    }

    #[tool(
        title = "Search meetings by meaning",
        description = "Find Librelog meetings by meaning rather than exact words: notes, summaries and transcript passages close to query in meaning, in any language, best first. Each result lists its closest passages with source (note, summary or transcript), start_ms on the meeting's transcript timeline for transcript passages, an excerpt and a score. Narrow with from and to (YYYY-MM-DD in UTC; to includes the whole day) and folder_path. Works once Search by meaning is turned on in the desktop app; index says how many meetings were searched. Use search_meetings for exact words, people or dates alone.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::SemanticSearchPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn semantic_search(
        &self,
        Parameters(input): Parameters<access::SemanticSearchInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let mut page = self
            .semantic
            .search(self.db.pool(), input)
            .await
            .map_err(|error| match error {
                Error::InvalidRequest(reason) | Error::SemanticSearchUnavailable(reason) => {
                    McpError::invalid_params(reason, None)
                }
                other => internal_error(other),
            })?;
        self.scope()
            .retain(self.db.pool(), &mut page.meetings, |m| &m.meeting.id)
            .await
            .map_err(command_error)?;
        structured(&page)
    }

    #[tool(
        title = "List folders",
        description = "List Librelog meeting folders, including empty and parent folders, with pagination metadata. Pass a returned path as list_meetings folder_path. Query matches a case-insensitive path substring.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::FolderPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_folders(
        &self,
        Parameters(input): Parameters<access::ListFoldersInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let mut page = access::list_folders(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        let scope = self.scope();
        page.folders.retain(|f| scope.shows_folder(&f.path));
        page.pagination.returned = page.folders.len();
        structured(&page)
    }

    #[tool(
        title = "Get meeting",
        description = "Get one Librelog meeting with its canonical note, summaries, participants, action items, chapters (topics with a start offset in milliseconds), and highlights (transcript moments the user marked, with their comments). Use get_meeting_transcript separately for transcript words.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LocalMeeting>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_meeting(
        &self,
        Parameters(input): Parameters<access::GetMeetingInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let meeting = access::get_meeting(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        let meeting = access::local_meeting(self.db.pool(), meeting)
            .await
            .map_err(command_error)?;
        structured(&meeting)
    }

    #[tool(
        title = "Get meeting transcript",
        description = "Get a bounded page of transcript words and readable text for an Librelog meeting. Pass pagination.next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::TranscriptPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_meeting_transcript(
        &self,
        Parameters(input): Parameters<access::GetMeetingTranscriptInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let page = access::get_meeting_transcript(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        structured(&page)
    }

    #[tool(
        title = "Get live transcript",
        description = "Get the last minutes (default 5) of the meeting Librelog is recording right now, as speaker turns with Unix millisecond times, read from what the app has saved so far. Errors when no meeting is being recorded; sensitive meetings are never returned. Call again to see newer words; last_word_end_ms says how fresh it is.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LiveTranscript>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_live_transcript(
        &self,
        Parameters(input): Parameters<access::LiveTranscriptInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let live = access::live_transcript(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.require_live(&live.meeting_id).await?;
        structured(&live)
    }

    #[tool(
        title = "Add live note",
        description = "Add one line to the note of the meeting Librelog is recording right now, stamped with the time into the recording (such as **[12:34]** text _(author)_). Use it to write down decisions, questions or action items while following get_live_transcript, only when the user asked you to take notes. Errors when no meeting is being recorded.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LiveNote>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn add_live_note(
        &self,
        Parameters(input): Parameters<access::LiveNoteInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let live = access::live_transcript(
            self.db.pool(),
            access::LiveTranscriptInput { minutes: Some(1) },
        )
        .await
        .map_err(command_error)?;
        self.require_live(&live.meeting_id).await?;
        let note = access::add_live_note(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.tell_app_data_changed(&access::NOTE_TABLES).await;
        self.wrote(
            "add_live_note",
            Some(&note.meeting_id),
            "Added a live note",
            None,
        )
        .await;
        structured(&note)
    }

    #[tool(
        title = "Get recurring meeting history",
        description = "List meetings in the same recurring series as the supplied meeting, newest first, with pagination metadata.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_recurring_meeting_history(
        &self,
        Parameters(input): Parameters<access::GetRecurringMeetingHistoryInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let mut page = access::get_recurring_meeting_history(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.scope()
            .retain(self.db.pool(), &mut page.meetings, |m| &m.id)
            .await
            .map_err(command_error)?;
        page.pagination.returned = page.meetings.len();
        structured(&page)
    }

    #[tool(
        title = "Export meeting",
        description = "Get a complete Librelog meeting export with notes, summaries, participants, action items, and transcripts.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingExport>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn export_meeting(
        &self,
        Parameters(input): Parameters<access::GetMeetingInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let export = access::get_meeting_export(self.db.pool(), input.meeting_id)
            .await
            .map_err(command_error)?;
        structured(&export)
    }

    #[tool(
        title = "List meeting speakers",
        description = "List who spoke in an Librelog meeting, most words first: the name the transcript shows, whether a person confirmed it, any proposed or suggested name, word count and the first words they said. Use speaker_id or number with propose_speaker_name.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingSpeakers>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_meeting_speakers(
        &self,
        Parameters(input): Parameters<access::ListMeetingSpeakersInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let speakers = access::list_meeting_speakers(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        structured(&speakers)
    }

    #[tool(
        title = "Propose speaker name",
        description = "Propose who a meeting speaker is, by name or by an existing contact's human_id. The transcript shows the proposal as the speaker's name, marked proposed, until a person confirms or discards it in Librelog or with `librelog speakers confirm`; it never replaces a name a person chose. A name with no matching contact creates one.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingSpeakers>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn propose_speaker_name(
        &self,
        Parameters(input): Parameters<access::NameMeetingSpeakerInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let speakers =
            access::name_meeting_speaker(self.db.pool(), input, access::SpeakerNaming::Proposed)
                .await
                .map_err(command_error)?;
        self.tell_app_data_changed(&access::SPEAKER_TABLES).await;
        structured(&speakers)
    }

    #[tool(
        title = "Propose summary edit",
        description = "Propose a complete summary replacement. The proposal stays pending until a human applies it in the Librelog desktop app. Specify target_id when the meeting has multiple summaries.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Proposal>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn propose_summary_edit(
        &self,
        Parameters(input): Parameters<ProposeSummaryInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let proposal = access::create_proposal(
            self.db.pool(),
            access::CreateProposalInput {
                meeting_id: input.meeting_id,
                kind: "summary_replace".to_string(),
                target_id: input.target_id,
                content: input.content,
                source: Some("mcp".to_string()),
            },
        )
        .await
        .map_err(command_error)?;
        structured(&proposal)
    }

    #[tool(
        title = "Propose first summary",
        description = "Propose the first summary of a meeting that has none yet, as Markdown: what was discussed, what was decided, and the next steps with who owns them, drawn only from its transcript and note. It stays pending until a human adds it in the Librelog desktop app, and a newer one replaces one still waiting. It never replaces an existing summary: use propose_summary_edit for that.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Proposal>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn propose_first_summary(
        &self,
        Parameters(input): Parameters<ProposeMemoInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let proposal = access::create_proposal(
            self.db.pool(),
            access::CreateProposalInput {
                meeting_id: input.meeting_id,
                kind: "summary_create".to_string(),
                target_id: None,
                content: input.content,
                source: Some("mcp".to_string()),
            },
        )
        .await
        .map_err(command_error)?;
        structured(&proposal)
    }

    #[tool(
        title = "Propose memo edit",
        description = "Propose a complete memo replacement. The proposal stays pending until a human applies it in the Librelog desktop app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Proposal>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn propose_memo_edit(
        &self,
        Parameters(input): Parameters<ProposeMemoInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let proposal = access::create_proposal(
            self.db.pool(),
            access::CreateProposalInput {
                meeting_id: input.meeting_id,
                kind: "memo_replace".to_string(),
                target_id: None,
                content: input.content,
                source: Some("mcp".to_string()),
            },
        )
        .await
        .map_err(command_error)?;
        structured(&proposal)
    }

    #[tool(
        title = "List proposals",
        description = "List staged Librelog meeting proposals. Defaults to pending proposals. Pass status all to include applied and declined rows, and next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::ProposalPage>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_proposals(
        &self,
        Parameters(mut input): Parameters<access::ListProposalsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        if let Some(id) = self.scope().only_meeting {
            input.meeting_id = Some(id);
        }
        let mut page = access::list_proposals(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.scope()
            .retain(self.db.pool(), &mut page.proposals, |p| &p.meeting_id)
            .await
            .map_err(command_error)?;
        page.pagination.returned = page.proposals.len();
        structured(&page)
    }

    #[tool(
        title = "Get proposal",
        description = "Get one staged Librelog proposal, including its unified diff. The proposal is not applied.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Proposal>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_proposal(
        &self,
        Parameters(input): Parameters<access::GetProposalInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        structured(&self.proposal(input.proposal_id).await?)
    }

    #[tool(
        title = "Decline proposal",
        description = "Decline a pending proposal without changing the meeting. Applied proposals cannot be declined.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Proposal>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn decline_proposal(
        &self,
        Parameters(input): Parameters<access::DeclineProposalInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.proposal(input.proposal_id.clone()).await?;
        let proposal = access::decline_proposal(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        structured(&proposal)
    }

    #[tool(
        title = "List next steps",
        description = "List next steps (action items) from the meetings this connection reads, newest meeting first: open ones by default, or done or all. Narrow to one meeting or by words.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::NextStepList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_next_steps(
        &self,
        Parameters(input): Parameters<access::ListNextStepsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        structured(
            &access::list_next_steps(self.db.pool(), &self.scope(), input)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "Complete next step",
        description = "Mark a next step done, or open again with done=false. Needs the person's permission to edit notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn complete_next_step(
        &self,
        Parameters(input): Parameters<CompleteNextStepInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let scope = self.scope();
        let id = input.next_step_id;
        let done = input.done.unwrap_or(true);
        access::get_next_step(self.db.pool(), &scope, &id)
            .await
            .map_err(command_error)?;
        let before = access::next_step_done(self.db.pool(), &id)
            .await
            .map_err(command_error)?;
        let step = access::set_next_step_done(self.db.pool(), &scope, &id, done)
            .await
            .map_err(command_error)?;
        self.tell_app_data_changed(&["action_items"]).await;
        let summary = if done {
            "Marked a next step done"
        } else {
            "Opened a next step again"
        };
        self.wrote(
            "complete_next_step",
            Some(&id),
            summary,
            Some(access::AgentUndo::NextStep {
                id: id.clone(),
                done: before,
            }),
        )
        .await;
        write_result(&step)
    }

    #[tool(
        title = "Create note",
        description = "Create a note from Markdown in one of this connection's folders. Needs the person's permission to create notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn create_note(
        &self,
        Parameters(input): Parameters<CreateNoteInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.scope()
            .require_writable_folder(input.folder_path.as_deref())
            .map_err(command_error)?;
        if let Some(folder) = input
            .folder_path
            .as_deref()
            .filter(|f| !f.trim().is_empty())
        {
            access::create_folder(self.db.pool(), folder)
                .await
                .map_err(command_error)?;
        }
        let title = input.title.clone();
        let note = access::create_note(
            self.db.pool(),
            access::CreateNoteInput {
                title: input.title,
                markdown: input.markdown,
                folder_path: input.folder_path,
            },
        )
        .await
        .map_err(command_error)?;
        self.tell_app_data_changed(&access::NOTE_TABLES).await;
        self.wrote(
            "create_note",
            Some(&note.id),
            &format!("Created the note {title}"),
            Some(access::AgentUndo::DeleteNote {
                meeting_id: note.id.clone(),
            }),
        )
        .await;
        write_result(&note)
    }

    #[tool(
        title = "Add to note",
        description = "Add Markdown to the end of a note or meeting note this connection reads. Needs the person's permission to edit notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn append_to_note(
        &self,
        Parameters(input): Parameters<AppendInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.require_meeting(&input.meeting_id).await?;
        let before = access::note_snapshot(self.db.pool(), &input.meeting_id)
            .await
            .map_err(command_error)?;
        let note = access::append_to_note(self.db.pool(), &input.meeting_id, &input.markdown)
            .await
            .map_err(command_error)?;
        let after = access::note_snapshot(self.db.pool(), &input.meeting_id)
            .await
            .map_err(command_error)?;
        let undo = access::undo_of_addition(before, after);
        self.tell_app_data_changed(&access::NOTE_TABLES).await;
        self.wrote(
            "append_to_note",
            Some(&input.meeting_id),
            "Added to a note",
            undo,
        )
        .await;
        write_result(&note)
    }

    #[tool(
        title = "Rename note",
        description = "Rename a note or meeting this connection reads. Needs the person's permission to edit notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn rename_note(
        &self,
        Parameters(input): Parameters<RenameNoteInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.require_meeting(&input.meeting_id).await?;
        let before = self.meeting(&input.meeting_id).await?;
        let note = access::rename_note(self.db.pool(), &input.meeting_id, &input.title)
            .await
            .map_err(command_error)?;
        self.tell_app_data_changed(&access::NOTE_TABLES).await;
        self.wrote(
            "rename_note",
            Some(&input.meeting_id),
            &format!("Renamed a note to {}", note.title),
            Some(access::AgentUndo::RenameNote {
                meeting_id: input.meeting_id.clone(),
                title: before.title,
            }),
        )
        .await;
        write_result(&note)
    }

    #[tool(
        title = "Move note",
        description = "Move a note or meeting this connection reads to another folder, which is created when missing. Needs the person's permission to edit notes on this connection; a connection limited to folders moves notes only within them. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn move_note(
        &self,
        Parameters(input): Parameters<MoveNoteInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.require_meeting(&input.meeting_id).await?;
        self.scope()
            .require_writable_folder(Some(&input.folder_path))
            .map_err(command_error)?;
        let before = self.meeting(&input.meeting_id).await?;
        if !input.folder_path.trim().is_empty() {
            access::create_folder(self.db.pool(), &input.folder_path)
                .await
                .map_err(command_error)?;
        }
        let note = access::move_note(self.db.pool(), &input.meeting_id, &input.folder_path)
            .await
            .map_err(command_error)?;
        self.tell_app_data_changed(&access::NOTE_TABLES).await;
        self.wrote(
            "move_note",
            Some(&input.meeting_id),
            &match &note.folder_path {
                Some(folder) => format!("Moved a note to {folder}"),
                None => "Moved a note out of its folder".into(),
            },
            Some(access::AgentUndo::MoveNote {
                meeting_id: input.meeting_id.clone(),
                folder_path: before.folder_path.unwrap_or_default(),
            }),
        )
        .await;
        write_result(&note)
    }

    #[tool(
        title = "Get live meeting",
        description = "Get the meeting Librelog is recording right now as one document: its title, participants, the note as the person has it, the items agents proposed and what the person did with each, and what was said as speaker turns with Unix millisecond times. Pass the last answer's last_word_end_ms as after_ms to follow it. Errors when no meeting is being recorded; sensitive meetings are never returned.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LiveMeeting>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_live_meeting(
        &self,
        Parameters(input): Parameters<access::LiveMeetingInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let live = access::live_meeting(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.require_live(&live.meeting_id).await?;
        structured(&live)
    }

    #[tool(
        title = "Propose live item",
        description = "Propose a note, decision, question or action item for the meeting being recorded, stamped with the time into the recording. It shows beside the note, where the person adds it to the note or dismisses it. Prefer it to add_live_note for anything the person did not ask you to write down. Needs the person's permission to edit notes on this connection.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LiveItem>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn propose_live_item(
        &self,
        Parameters(mut input): Parameters<access::ProposeLiveItemInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.require_live_meeting().await?;
        input.author.get_or_insert_with(|| self.conn().name.clone());
        let item = access::propose_live_item(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        self.tell_app_data_changed(&access::LIVE_ITEM_TABLES).await;
        self.wrote(
            "propose_live_item",
            Some(&item.meeting_id),
            "Proposed an item in a live meeting",
            None,
        )
        .await;
        structured(&item)
    }

    #[tool(
        title = "Get recording status",
        description = "Whether the Librelog app is recording a meeting now: the phase (inactive, starting, recording or finalizing), whether it is paused, the seconds recorded, and the meeting when this connection reads it. Needs the app running with its local API turned on.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<RecordingStatus>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_recording_status(&self) -> std::result::Result<CallToolResult, McpError> {
        let (phase, meeting_id, status) = crate::commands::record::phase(&self.app()?)
            .await
            .map_err(app_error)?;
        structured(&RecordingStatus {
            phase,
            paused: status["paused"].as_bool().unwrap_or(false),
            seconds: status["seconds"].as_u64().unwrap_or(0),
            meeting_id: self.readable(meeting_id).await?,
        })
    }

    #[tool(
        title = "Control recording",
        description = "Start, pause, resume or stop recording a meeting in the Librelog app, only when the person asked for it. start records the microphone and the computer's sound into a new note (title and folder_path are optional; a connection limited to folders must name one). The app shows that this connection did it. Needs the person's permission to control the recording on this connection, and the app running with its local API turned on.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<crate::commands::record::Recording>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn control_recording(
        &self,
        Parameters(input): Parameters<ControlRecordingInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        use crate::commands::record;
        let api = self.app()?;
        let name = self.conn().name;
        let (summary, mut done) = match input.action {
            RecordingAction::Start => {
                self.scope()
                    .require_writable_folder(input.folder_path.as_deref())
                    .map_err(command_error)?;
                (
                    "Started recording",
                    record::start_new(
                        &api,
                        self.db.pool(),
                        input.title,
                        input.folder_path,
                        Some(&name),
                    )
                    .await,
                )
            }
            action => {
                let (_, recording, _) = record::phase(&api).await.map_err(app_error)?;
                // A meeting out of scope is not this agent's to stop.
                if recording.is_some() && self.readable(recording).await?.is_none() {
                    return Err(McpError::invalid_params(
                        "the meeting being recorded is outside what this connection reads",
                        None,
                    ));
                }
                let (path, summary) = match action {
                    RecordingAction::Pause => ("pause", "Paused the recording"),
                    RecordingAction::Resume => ("resume", "Resumed the recording"),
                    _ => ("stop", "Stopped the recording"),
                };
                (summary, record::ask(&api, path, None, Some(&name)).await)
            }
        };
        if let Ok(recording) = &mut done
            && recording.changed
        {
            self.wrote(
                "control_recording",
                recording.meeting_id.as_deref(),
                summary,
                None,
            )
            .await;
        }
        structured(&done.map_err(app_error)?)
    }

    #[tool(
        title = "Get context",
        description = "Everything about a person or a project at once: their meetings newest first with participants and the start of each summary, and the next steps still open. Name a person, a folder_path (the project) or a tag; several narrow it.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Context>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_context(
        &self,
        Parameters(input): Parameters<access::GetContextInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        structured(
            &access::get_context(self.db.pool(), &self.scope(), input)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "What's new",
        description = "What changed since this connection last asked (or since a time): new or edited meetings and, when allowed, new or answered annotations. Call it at the start of a session to catch up without reading everything.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WhatsNew>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn whats_new(
        &self,
        Parameters(input): Parameters<WhatsNewInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let connection = self.conn();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let since = input
            .since
            .filter(|since| !since.trim().is_empty())
            .or(connection.last_checked_at.clone())
            .unwrap_or_else(|| access::iso_from_ms(now_ms - 7 * 24 * 60 * 60 * 1000));
        let meetings =
            access::meetings_changed_since(self.db.pool(), &connection.meetings(), &since, 100)
                .await
                .map_err(command_error)?;
        let annotations = if connection.reads_annotations() {
            let root = self.annotations.clone();
            let since = since.clone();
            tokio::task::spawn_blocking(move || {
                annotations::list(&root, Some(annotations::MAX_LIMIT), None)
                    .annotations
                    .into_iter()
                    .filter(|a| {
                        access::iso_from_ms(a.created_at_ms as i64) > since
                            || a.replies.iter().any(|r| r.created_at > since)
                    })
                    .collect()
            })
            .await
            .map_err(internal_error)?
        } else {
            Vec::new()
        };
        let checked_at = access::iso_from_ms(now_ms);
        if !connection.id.is_empty() {
            access::set_last_checked(self.db.pool(), &connection.id, &checked_at)
                .await
                .map_err(command_error)?;
        }
        self.log(
            "whats_new",
            access::AgentActivityKind::Read,
            None,
            &format!(
                "Caught up: {} meetings, {} annotations",
                meetings.len(),
                annotations.len()
            ),
            None,
        )
        .await;
        structured(&WhatsNew {
            since,
            checked_at,
            meetings,
            annotations,
        })
    }

    #[tool(
        title = "Resolve annotation",
        description = "Mark an annotation resolved once its task is done, with an optional reply saying what was done (and a link, such as the pull request); resolved=false opens it again. The person sees it in the app and can undo it.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::AnnotationReview>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn resolve_annotation(
        &self,
        Parameters(input): Parameters<ResolveAnnotationInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let folder = access::annotation_folder(&self.annotations, &input.annotation_id)
            .map_err(command_error)?;
        let name = self.conn().name;
        let before = access::read_review(&folder);
        if let Some(comment) = input.comment.as_deref().filter(|c| !c.trim().is_empty()) {
            access::add_annotation_reply(&folder, &name, true, comment, input.link.clone())
                .map_err(command_error)?;
        }
        let resolved = input.resolved.unwrap_or(true);
        access::set_annotation_resolved(&folder, resolved, &name).map_err(command_error)?;
        self.wrote(
            "resolve_annotation",
            Some(&input.annotation_id),
            if resolved {
                "Resolved an annotation"
            } else {
                "Opened an annotation again"
            },
            Some(access::AgentUndo::AnnotationReview {
                annotation_id: input.annotation_id.clone(),
                previous: before,
            }),
        )
        .await;
        structured(&access::read_review(&folder).unwrap_or_default())
    }

    #[tool(
        title = "Reply to annotation",
        description = "Reply on an annotation with what you found or did, optionally with a link (a pull request, an issue). The person sees it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::AnnotationReviewReply>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn reply_to_annotation(
        &self,
        Parameters(input): Parameters<ReplyInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let folder = access::annotation_folder(&self.annotations, &input.annotation_id)
            .map_err(command_error)?;
        let (reply, before) =
            access::add_annotation_reply(&folder, &self.conn().name, true, &input.body, input.link)
                .map_err(command_error)?;
        self.wrote(
            "reply_to_annotation",
            Some(&input.annotation_id),
            "Replied to an annotation",
            Some(access::AgentUndo::AnnotationReview {
                annotation_id: input.annotation_id.clone(),
                previous: before,
            }),
        )
        .await;
        structured(&reply)
    }

    #[tool(
        title = "Get agent profile",
        description = "Get the user's profile for AI agents: their priorities, the people they work with, active projects, a glossary of their terms and their preferences, as Markdown written by Librelog from their recent meetings and possibly edited by them. Read it first to understand who you are working for. Empty until the user writes it in Librelog's Automations settings.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<AgentProfile>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_agent_profile(&self) -> std::result::Result<CallToolResult, McpError> {
        let mut connection = self.db.pool().acquire().await.map_err(internal_error)?;
        let profile = crate::settings::text(
            &mut connection,
            "agent_profile_doc",
            &["automations", "agent_profile_doc"],
        )
        .await
        .map_err(internal_error)?
        .unwrap_or_default();
        let updated_at = crate::settings::text(
            &mut connection,
            "agent_profile_updated_at",
            &["automations", "agent_profile_updated_at"],
        )
        .await
        .map_err(internal_error)?
        .filter(|value| !value.is_empty());
        structured(&AgentProfile {
            profile,
            updated_at,
        })
    }

    #[tool(
        title = "Search knowledge base",
        description = "Search the user's knowledge base: topic pages (projects, clients, decisions, processes) of facts Librelog's AI kept from their meetings, newest facts first, each with the meeting it came from. Give words to find topics whose title or facts hold all of them, or leave the query out to list the most recently updated topics. Empty until the user turns the knowledge base on in Librelog's Automations settings.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<KnowledgeBase>(),
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn search_knowledge_base(
        &self,
        Parameters(input): Parameters<SearchKnowledgeBaseInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let mut connection = self.db.pool().acquire().await.map_err(internal_error)?;
        let stored = crate::settings::text(
            &mut connection,
            "knowledge_base_topics",
            &["automations", "knowledge_base_topics"],
        )
        .await
        .map_err(internal_error)?
        .unwrap_or_default();
        let topics: Vec<KnowledgeTopic> = serde_json::from_str(&stored).unwrap_or_default();
        structured(&KnowledgeBase {
            topics: search_knowledge(
                topics,
                input.query.as_deref().unwrap_or_default(),
                input.limit.unwrap_or(8).clamp(1, 20),
            ),
        })
    }
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct SearchKnowledgeBaseInput {
    /// Words the topic's title or facts contain; leave out to list topics.
    query: Option<String>,
    /// How many topics to return, 1 to 20; 8 by default.
    limit: Option<usize>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct KnowledgeBase {
    topics: Vec<KnowledgeTopic>,
}

/// A topic page as the desktop app stores it (`automations/knowledge-base.ts`).
#[derive(Debug, Clone, Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct KnowledgeTopic {
    title: String,
    /// Newest first.
    facts: Vec<KnowledgeFact>,
    updated_at: String,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct KnowledgeFact {
    text: String,
    /// The meeting it came from, for get_meeting.
    session_id: String,
    meeting_title: String,
    date: String,
    /// The words of the meeting it comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quote: Option<String>,
    /// Whether the quote is in the meeting: `found` in the transcript or the notes,
    /// `summary_only` when only the AI's summary says it, or `not_found`. Treat a fact without
    /// `found` as unconfirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check: Option<String>,
}

/// The topics whose title or facts hold every word of `query`, with only the facts that do,
/// best first; the first `limit` topics, most recently updated first, for an empty query.
fn search_knowledge(topics: Vec<KnowledgeTopic>, query: &str, limit: usize) -> Vec<KnowledgeTopic> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return topics.into_iter().take(limit).collect();
    }
    let mut found: Vec<(usize, KnowledgeTopic)> = topics
        .into_iter()
        .filter_map(|mut topic| {
            let title = topic.title.to_lowercase();
            topic.facts.retain(|fact| {
                let text = format!("{title} {}", fact.text.to_lowercase());
                words.iter().all(|word| text.contains(word.as_str()))
            });
            let score = words
                .iter()
                .filter(|word| title.contains(word.as_str()))
                .count()
                * 10
                + topic.facts.len();
            (!topic.facts.is_empty()).then_some((score, topic))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
        .into_iter()
        .take(limit)
        .map(|(_, topic)| topic)
        .collect()
}

/// The profile of the user's work that the desktop app writes from their meetings.
#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AgentProfile {
    /// Markdown with the user's priorities, people, projects, glossary and preferences; empty
    /// until it is written.
    profile: String,
    /// When it was last written, as an RFC 3339 time; null until then.
    updated_at: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
struct ProposeSummaryInput {
    meeting_id: String,
    content: String,
    target_id: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
struct ProposeMemoInput {
    meeting_id: String,
    content: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ResolveAnnotationInput {
    #[schemars(description = "Annotation id from list_annotations")]
    annotation_id: String,
    #[schemars(description = "true (default) marks it resolved; false opens it again")]
    resolved: Option<bool>,
    #[schemars(description = "Optional reply saying what was done")]
    comment: Option<String>,
    #[schemars(description = "Optional link for the reply, such as the pull request")]
    link: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ReplyInput {
    #[schemars(description = "Annotation id from list_annotations")]
    annotation_id: String,
    #[schemars(description = "The reply, in Markdown: what you found or did")]
    body: String,
    #[schemars(description = "Optional link, such as a pull request or issue")]
    link: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct CompleteNextStepInput {
    #[schemars(description = "Next step id from list_next_steps")]
    next_step_id: String,
    #[schemars(description = "true (default) marks it done; false opens it again")]
    done: Option<bool>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct CreateNoteInput {
    #[schemars(description = "The note's title")]
    title: String,
    #[schemars(description = "The note's text in Markdown")]
    markdown: Option<String>,
    #[schemars(description = "Folder path for the note, inside this connection's folders")]
    folder_path: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AppendInput {
    #[schemars(description = "Meeting or note id")]
    meeting_id: String,
    #[schemars(description = "Markdown added to the end of the note")]
    markdown: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct RenameNoteInput {
    #[schemars(description = "Meeting or note id")]
    meeting_id: String,
    #[schemars(description = "The new title")]
    title: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct MoveNoteInput {
    #[schemars(description = "Meeting or note id")]
    meeting_id: String,
    #[schemars(
        description = "The folder's path, such as Clients/Acme; empty takes the note out of its folder"
    )]
    folder_path: String,
}

#[derive(Debug, Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum RecordingAction {
    Start,
    Pause,
    Resume,
    Stop,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ControlRecordingInput {
    #[schemars(description = "start, pause, resume or stop")]
    action: RecordingAction,
    #[schemars(description = "Title of the note a start creates")]
    title: Option<String>,
    #[schemars(
        description = "Folder of the note a start creates, inside this connection's folders"
    )]
    folder_path: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct RecordingStatus {
    /// inactive, starting, recording or finalizing.
    phase: String,
    paused: bool,
    seconds: u64,
    /// The meeting being recorded, when this connection reads it.
    meeting_id: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct WhatsNewInput {
    #[schemars(
        description = "ISO 8601 time; defaults to this connection's last whats_new call, or seven days ago"
    )]
    since: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct WhatsNew {
    since: String,
    checked_at: String,
    #[schemars(with = "Vec<serde_json::Value>")]
    meetings: Vec<access::MeetingListItem>,
    annotations: Vec<annotations::AnnotationListItem>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct WriteResult {
    #[schemars(with = "serde_json::Value")]
    result: serde_json::Value,
    /// The person can undo this from the agent's history in the Librelog app.
    undoable: bool,
}

fn write_result(value: &impl Serialize) -> std::result::Result<CallToolResult, McpError> {
    structured(&WriteResult {
        result: serde_json::to_value(value).map_err(internal_error)?,
        undoable: true,
    })
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct FixAnnotationArgs {
    /// The annotation to fix; the newest open one when left out.
    annotation_id: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct PrepareMeetingArgs {
    /// Who the meeting is with, or what it is about.
    with: String,
}

#[prompt_router]
impl LibrelogMcpServer {
    #[prompt(
        name = "fix_annotation",
        description = "Fix the bug or change a screen annotation shows, then reply on it and resolve it."
    )]
    async fn fix_annotation(
        &self,
        Parameters(args): Parameters<FixAnnotationArgs>,
    ) -> Vec<PromptMessage> {
        let which = match args.annotation_id {
            Some(id) => format!("the annotation {id} (get_annotation)"),
            None => "the newest open annotation (list_annotations with status open, then get_annotation)".into(),
        };
        vec![PromptMessage::new_text(
            Role::User,
            format!(
                "Read {which} from Librelog: its summary, the contact sheet and any key frame you need (get_annotation_frame). \
                 Work out what I pointed at and said, find it in this project's code and fix it. \
                 When done, call resolve_annotation with a short comment on what changed and the link to the pull request or commit. \
                 If you cannot fix it, reply_to_annotation with what you found and leave it open."
            ),
        )]
    }

    #[prompt(
        name = "review_open_annotations",
        description = "Go through every open annotation, fix what you can and answer each one."
    )]
    async fn review_open_annotations(&self) -> Vec<PromptMessage> {
        vec![PromptMessage::new_text(
            Role::User,
            "List my open annotations in Librelog (list_annotations with status open). For each one, read it (get_annotation), \
             group the ones about the same problem, and fix them in this project one at a time. \
             Resolve each fixed annotation with a comment and the link to the change; reply on the others with what is blocking them."
                .to_string(),
        )]
    }

    #[prompt(
        name = "prepare_meeting",
        description = "Prepare for a meeting with a person or about a project from earlier meetings."
    )]
    async fn prepare_meeting(
        &self,
        Parameters(args): Parameters<PrepareMeetingArgs>,
    ) -> Vec<PromptMessage> {
        vec![PromptMessage::new_text(
            Role::User,
            format!(
                "I have a meeting with or about \"{}\". Use get_context in Librelog (as a person, then as a folder or tag if that finds nothing) \
                 and read the latest meetings it returns. Give me: what we decided before, the open next steps and who owns them, \
                 questions still unanswered, and three points to raise. Cite each meeting by title and date.",
                args.with
            ),
        )]
    }

    #[prompt(
        name = "catch_up",
        description = "Summarize what changed in my meetings and annotations since the last time."
    )]
    async fn catch_up(&self) -> Vec<PromptMessage> {
        vec![PromptMessage::new_text(
            Role::User,
            "Call whats_new in Librelog. Summarize the new and edited meetings (decisions and next steps) and any new or answered annotations, \
             newest first, and list the next steps that are now mine (list_next_steps)."
                .to_string(),
        )]
    }
}

/// Whether a tool writes the text it is given.
fn writes(tool: &str) -> bool {
    NOTE_WRITE_TOOLS.contains(&tool)
        || tool.starts_with("propose_")
        || matches!(tool, "resolve_annotation" | "reply_to_annotation")
}

impl LibrelogMcpServer {
    /// Runs a tool this connection may use, with the real values in its arguments.
    async fn call_restored(
        &self,
        connection: access::AgentConnection,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, McpError> {
        let tool = request.name.to_string();
        let scope = connection.scope.clone().unwrap_or_default();
        if scope.meetings.only_meeting.is_some() && !ONE_MEETING_TOOLS.contains(&tool.as_str()) {
            return Err(McpError::invalid_params(
                format!(
                    "this connection reads one meeting, and {tool} is not part of that; it may use {}",
                    ONE_MEETING_TOOLS.join(", ")
                ),
                None,
            ));
        }
        if ANNOTATION_TOOLS.contains(&tool.as_str()) && !scope.annotations {
            return Err(McpError::invalid_params(
                "this connection doesn't read annotations; the person can allow it in Librelog, in Settings > Agents and integrations",
                None,
            ));
        }
        if NOTE_WRITE_TOOLS.contains(&tool.as_str()) && !scope.write_notes {
            return Err(McpError::invalid_params(
                "this connection reads only; the person can let it create and edit notes in Librelog, in Settings > Agents and integrations",
                None,
            ));
        }
        if RECORDING_TOOLS.contains(&tool.as_str()) && !scope.control_recording {
            return Err(McpError::invalid_params(
                "this connection may not control the recording; the person can allow it in Librelog, in Settings > Agents and integrations",
                None,
            ));
        }
        if ALL_MEETINGS_TOOLS.contains(&tool.as_str()) && !scope.meetings.reads_all() {
            return Err(McpError::invalid_params(
                "this draws on every meeting, and this connection reads only some of them",
                None,
            ));
        }
        let target = request.arguments.as_ref().and_then(|args| {
            [
                "meeting_id",
                "annotation_id",
                "id",
                "proposal_id",
                "next_step_id",
            ]
            .iter()
            .find_map(|key| args.get(*key).and_then(|v| v.as_str()).map(str::to_string))
        });
        if let Some(meeting_id) = request
            .arguments
            .as_ref()
            .and_then(|args| args.get("meeting_id"))
            .and_then(|v| v.as_str())
        {
            self.require_meeting(meeting_id).await?;
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        let result = (Self::tool_router()
            + Self::screens_router()
            + Self::doubtful_router()
            + Self::captures_router())
        .call(tcc)
        .await;
        if result.is_ok() && !SELF_LOGGED_TOOLS.contains(&tool.as_str()) {
            let write = NOTE_WRITE_TOOLS.contains(&tool.as_str())
                || tool.starts_with("propose_")
                || tool == "decline_proposal";
            self.log(
                &tool,
                if write {
                    access::AgentActivityKind::Write
                } else {
                    access::AgentActivityKind::Read
                },
                target.as_deref(),
                "",
                None,
            )
            .await;
        }
        result
    }
}

#[tool_handler(router = (Self::tool_router() + Self::screens_router() + Self::doubtful_router() + Self::captures_router()))]
#[prompt_handler]
impl ServerHandler for LibrelogMcpServer {
    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, McpError> {
        let connection = self.authorize(&context).await?;
        self.refresh_redactor().await?;
        let mut put_back = Vec::new();
        if let Some(arguments) = request.arguments.take() {
            let mut arguments = serde_json::Value::Object(arguments);
            let written = arguments.to_string();
            if writes(&request.name)
                && let Some(label) = self.redact(|redactor| redactor.unknown_label(&written))
            {
                return Err(McpError::invalid_params(
                    format!(
                        "{label} stands for no value in this session, so it would be written as it is. Labels last as long as the connection: read the text again to get the current one, or write it without the brackets if it is not a label"
                    ),
                    None,
                ));
            }
            self.redact(|redactor| {
                put_back = redactor.labels_in(&written);
                redactor.restore_json(&mut arguments);
            });
            if let serde_json::Value::Object(arguments) = arguments {
                request.arguments = Some(arguments);
            }
        }
        match self.call_restored(connection, request, context).await {
            Ok(CallToolResponse::Complete(result)) => {
                Ok(self.redact_result(result, &put_back).into())
            }
            Ok(other) => Ok(other),
            Err(error) => Err(self.redact_error(error, &put_back)),
        }
    }

    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .enable_resources()
                .build(),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
        .with_server_info(Implementation::new("librelog", crate::VERSION))
        .with_instructions(
            "Local access to Librelog meeting data. Start with list_meetings to resolve a meeting_id, or search_meetings to find meetings by what was said or written, by person, or by date range, or semantic_search to find them by meaning when the exact words are unknown; to scope work to a project or client, call list_folders and pass a returned path as folder_path. Then call get_meeting for notes, summaries, participants, and action items. Request transcript pages with get_meeting_transcript and continue with pagination.next_offset; each page is capped at 500 words. get_meeting_captures returns the screenshots, recordings and annotations the user attached to a meeting while it was recorded, with their images and what was being said: read them with the transcript when you write up the meeting or its tasks. get_doubtful_segments lists what the transcript's model was unsure of, with its audio, to check a name or number before relying on it. Use get_recurring_meeting_history for series context. During a meeting being recorded, get_live_transcript returns its last minutes, get_live_meeting returns the whole of it with its note, add_live_note writes a timestamped line in its note when the user asks you to take notes, and propose_live_item suggests a note, decision, question or action item for the user to accept. control_recording starts, pauses and stops the recording, only when the user asks. Use export_meeting only when the task needs the complete record including transcripts. To persist an edit, call propose_summary_edit or propose_memo_edit, or propose_first_summary for a meeting without a summary; the result stays pending until a human applies it in the desktop app. List or inspect staged work with list_proposals and get_proposal. decline_proposal discards a pending proposal without changing the meeting. Never invent meeting titles, dates, or ids. If list_meetings returns no meetings, say so. Never access SQLite directly, or claim a proposal was applied. For screen annotations the user recorded (screen, red ink, narration), call get_annotation, or list_annotations to choose one; reply_to_annotation or resolve_annotation when you have worked on it. When the user would explain something better by showing it, request_annotation asks them to record one. Call whats_new to catch up, get_context for everything about a person or project, and list_next_steps for open action items. The user chooses which folders, tags or meetings this connection reads and whether it may write notes (create_note, append_to_note, rename_note, move_note, complete_next_step) or control the recording; respect a refusal and tell them where to change it instead of looking for another way in. Labels such as [CPF 1] or [EMAIL 2] stand for private values the user hides from you: keep them exactly as written, also when you write to a note, where they become the real values again. Documentation: https://github.com/Arturgrr/librelog/blob/main/docs/reference/mcp.mdx",
        )
    }

    async fn list_resources(
        &self,
        params: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<ListResourcesResult, McpError> {
        self.authorize(&context).await?;
        self.refresh_redactor().await?;
        let offset = params
            .and_then(|params| params.cursor)
            .map(|cursor| {
                cursor.parse::<u32>().map_err(|_| {
                    McpError::invalid_params("resource cursor must be an integer", None)
                })
            })
            .transpose()?
            .unwrap_or(0);
        let mut page = match &self.scope().only_meeting {
            Some(id) => self.only_page(id).await?,
            None => access::list_meetings(
                self.db.pool(),
                access::ListMeetingsInput {
                    query: None,
                    series_id: None,
                    folder_path: None,
                    limit: Some(access::DEFAULT_LIST_LIMIT),
                    offset: Some(offset),
                },
            )
            .await
            .map_err(command_error)?,
        };
        self.scope()
            .retain(self.db.pool(), &mut page.meetings, |m| &m.id)
            .await
            .map_err(command_error)?;
        let next_cursor = page.pagination.next_offset.map(|offset| offset.to_string());
        let resources = page
            .meetings
            .into_iter()
            .map(|meeting| {
                let name = if meeting.title.trim().is_empty() {
                    "Untitled meeting".to_string()
                } else {
                    self.redact(|redactor| redactor.redact(&meeting.title))
                };
                Resource::new(format!("librelog://meetings/{}", meeting.id), name)
                    .with_description("Librelog meeting context")
                    .with_mime_type("text/markdown")
            })
            .collect();

        let mut result = ListResourcesResult::with_all_items(resources);
        result.next_cursor = next_cursor;
        Ok(result)
    }

    async fn list_resource_templates(
        &self,
        _params: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<ListResourceTemplatesResult, McpError> {
        Ok(ListResourceTemplatesResult::with_all_items(vec![
            ResourceTemplate::new("librelog://meetings/{meeting_id}", "Librelog meeting")
                .with_description("Meeting metadata, note, summaries, people, and action items")
                .with_mime_type("text/markdown"),
            ResourceTemplate::new(
                "librelog://meetings/{meeting_id}/transcript{?offset,limit}",
                "Librelog meeting transcript",
            )
            .with_description("A bounded page of meeting transcript text")
            .with_mime_type("text/plain"),
            ResourceTemplate::new("librelog://series/{series_id}", "Librelog meeting series")
                .with_description("Recurring meeting history")
                .with_mime_type("text/markdown"),
        ]))
    }

    async fn read_resource(
        &self,
        params: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<ReadResourceResponse, McpError> {
        self.authorize(&context).await?;
        self.refresh_redactor().await?;
        let request = parse_resource_uri(&params.uri)?;
        match &request {
            ResourceRequest::Meeting { meeting_id }
            | ResourceRequest::Transcript { meeting_id, .. } => {
                self.require_meeting(meeting_id).await?;
            }
            ResourceRequest::Series { .. } if self.scope().only_meeting.is_some() => {
                return Err(McpError::invalid_params(
                    "this connection reads one meeting, not its series",
                    None,
                ));
            }
            ResourceRequest::Series { .. } => {}
        }
        let mut contents = match request {
            ResourceRequest::Meeting { meeting_id } => {
                let meeting =
                    access::get_meeting(self.db.pool(), access::GetMeetingInput { meeting_id })
                        .await
                        .map_err(command_error)?;
                ResourceContents::text(meeting.to_markdown(), params.uri)
                    .with_mime_type("text/markdown")
            }
            ResourceRequest::Transcript {
                meeting_id,
                offset,
                limit,
            } => {
                let page = access::get_meeting_transcript(
                    self.db.pool(),
                    access::GetMeetingTranscriptInput {
                        meeting_id,
                        offset: Some(offset),
                        limit: Some(limit),
                    },
                )
                .await
                .map_err(command_error)?;
                ResourceContents::text(page.text, params.uri).with_mime_type("text/plain")
            }
            ResourceRequest::Series { series_id } => {
                let mut page = access::list_meetings(
                    self.db.pool(),
                    access::ListMeetingsInput {
                        query: None,
                        series_id: Some(series_id),
                        folder_path: None,
                        limit: Some(100),
                        offset: Some(0),
                    },
                )
                .await
                .map_err(command_error)?;
                self.scope()
                    .retain(self.db.pool(), &mut page.meetings, |m| &m.id)
                    .await
                    .map_err(command_error)?;
                let text = page
                    .meetings
                    .into_iter()
                    .map(|meeting| {
                        let title = if meeting.title.is_empty() {
                            "Untitled"
                        } else {
                            &meeting.title
                        };
                        let date = if meeting.started_at.is_empty() {
                            &meeting.created_at
                        } else {
                            &meeting.started_at
                        };
                        format!("- {date} — [{title}](librelog://meetings/{})", meeting.id)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                ResourceContents::text(text, params.uri).with_mime_type("text/markdown")
            }
        };

        if let ResourceContents::TextResourceContents { text, .. } = &mut contents {
            *text = self.redact(|redactor| redactor.redact(text));
        }
        Ok(ReadResourceResult::new(vec![contents]).into())
    }
}

pub async fn serve(
    db: Arc<anlg_db_core::Db>,
    annotations: std::path::PathBuf,
    models_base: std::path::PathBuf,
    local_api: std::path::PathBuf,
    connection: Option<String>,
    choose_access: bool,
    http: Option<Http>,
) -> crate::Result<()> {
    let _ = access::prune_activity(db.pool(), KEEP_ACTIVITY_DAYS).await;
    // An agent that goes on with an earlier conversation still has the labels of that session.
    let first_label = 1000 + (uuid::Uuid::new_v4().as_u128() % 9000) as u32;
    let server = LibrelogMcpServer {
        redactor: Arc::new(std::sync::Mutex::new(
            anlg_pii::Redactor::default().numbered_from(first_label),
        )),
        ..LibrelogMcpServer::with_annotations(db, annotations)
    }
    .with_semantic(crate::semantic::QueryEmbedder::new(models_base))
    .with_local_api(local_api)
    .with_connection_key(connection);
    if let Some(http) = http {
        return crate::mcp_http::serve(http.port, http.token, http.until_stdin_closes, move || {
            server.for_client()
        })
        .await;
    }
    let running = LibrelogMcpServer {
        earlier_agents: !choose_access,
        ..server
    }
    .serve(rmcp::transport::stdio())
    .await
    .map_err(|error| Error::operation("start MCP server", error.to_string()))?;
    running
        .waiting()
        .await
        .map_err(|error| Error::operation("run MCP server", error.to_string()))?;
    Ok(())
}

/// What the app answered, or that it is not there.
fn app_error(error: Error) -> McpError {
    match error {
        Error::LocalApiUnavailable(_) | Error::InvalidRequest(_) | Error::Api { .. } => {
            McpError::invalid_params(error.to_string(), None)
        }
        other => internal_error(other),
    }
}

fn sheet_content(sheet: Option<Vec<u8>>, detail: &annotations::AnnotationDetail) -> ContentBlock {
    match sheet {
        Some(sheet) => ContentBlock::image(annotations::base64_png(&sheet), "image/png"),
        None => ContentBlock::text(format!(
            "The contact sheet is too large to return as an image; open it at {}.",
            detail.contact_sheet
        )),
    }
}

fn parse_resource_uri(uri: &str) -> std::result::Result<ResourceRequest, McpError> {
    let url = url::Url::parse(uri)
        .map_err(|_| McpError::invalid_params("invalid Librelog resource URI", None))?;
    if url.scheme() != "librelog" {
        return Err(McpError::invalid_params(
            "resource URI must use the librelog scheme",
            None,
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| McpError::invalid_params("resource URI is missing a type", None))?;
    let segments = url
        .path_segments()
        .map(|segments| {
            segments
                .filter(|segment| !segment.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    match (host, segments.as_slice()) {
        ("meetings", [meeting_id]) => Ok(ResourceRequest::Meeting {
            meeting_id: (*meeting_id).to_string(),
        }),
        ("meetings", [meeting_id, "transcript"]) => {
            let mut offset = 0;
            let mut limit = access::DEFAULT_TRANSCRIPT_LIMIT;
            for (key, value) in url.query_pairs() {
                match key.as_ref() {
                    "offset" => {
                        offset = value.parse().map_err(|_| {
                            McpError::invalid_params("transcript offset must be an integer", None)
                        })?;
                    }
                    "limit" => {
                        limit = value.parse::<u32>().map_err(|_| {
                            McpError::invalid_params("transcript limit must be an integer", None)
                        })?;
                    }
                    _ => {}
                }
            }
            Ok(ResourceRequest::Transcript {
                meeting_id: (*meeting_id).to_string(),
                offset,
                limit: limit.clamp(1, access::MAX_TRANSCRIPT_LIMIT),
            })
        }
        ("series", [series_id]) => Ok(ResourceRequest::Series {
            series_id: (*series_id).to_string(),
        }),
        _ => Err(McpError::invalid_params(
            "unsupported Librelog resource URI",
            None,
        )),
    }
}

fn structured(value: &impl Serialize) -> std::result::Result<CallToolResult, McpError> {
    serde_json::to_value(value)
        .map(CallToolResult::structured)
        .map_err(internal_error)
}

fn internal_error(error: impl std::fmt::Display) -> McpError {
    McpError::internal_error(error.to_string(), None)
}

fn command_error(error: access::Error) -> McpError {
    match error {
        access::Error::NotFound(what) => {
            McpError::invalid_params(format!("{what} not found"), None)
        }
        access::Error::Invalid(reason) => McpError::invalid_params(reason, None),
        other => internal_error(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::transport::{IntoTransport, Transport};
    use serde_json::Value;

    #[test]
    fn the_knowledge_base_finds_topics_by_title_or_fact_with_only_the_matching_facts() {
        let fact = |text: &str| KnowledgeFact {
            text: text.into(),
            session_id: "m1".into(),
            meeting_title: "Sync".into(),
            date: "2026-12-20".into(),
            quote: None,
            check: None,
        };
        let topics = vec![
            KnowledgeTopic {
                title: "Hiring".into(),
                facts: vec![
                    fact("Two designers start in January."),
                    fact("Budget is fixed."),
                ],
                updated_at: "2026-12-21".into(),
            },
            KnowledgeTopic {
                title: "Acme launch".into(),
                facts: vec![fact("Launch moved to May.")],
                updated_at: "2026-12-20".into(),
            },
        ];
        let found = search_knowledge(topics.clone(), "Designers", 5);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facts.len(), 1);
        assert_eq!(
            search_knowledge(topics.clone(), "acme", 5)[0].title,
            "Acme launch"
        );
        assert_eq!(search_knowledge(topics.clone(), "", 1).len(), 1);
        assert!(search_knowledge(topics, "nothing", 5).is_empty());
    }

    #[test]
    fn parses_supported_resource_uris_and_bounds_transcript_limit() {
        assert_eq!(
            parse_resource_uri("librelog://meetings/meeting-1").unwrap(),
            ResourceRequest::Meeting {
                meeting_id: "meeting-1".to_string()
            }
        );
        assert_eq!(
            parse_resource_uri("librelog://meetings/meeting-1/transcript?offset=4&limit=900")
                .unwrap(),
            ResourceRequest::Transcript {
                meeting_id: "meeting-1".to_string(),
                offset: 4,
                limit: access::MAX_TRANSCRIPT_LIMIT,
            }
        );
        assert!(parse_resource_uri("file:///tmp/meeting").is_err());
    }

    #[tokio::test]
    async fn list_tool_returns_structured_meeting_data() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at, folder_path)
             VALUES
             ('meeting-1', 'Planning', '2026-07-13', 'Clients/ACME'),
             ('meeting-2', 'Planning retro', '2026-07-12', '')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let server = LibrelogMcpServer::new(Arc::new(db));

        let result = server
            .list_meetings(Parameters(access::ListMeetingsInput {
                query: Some("plan".to_string()),
                series_id: None,
                folder_path: Some("Clients".to_string()),
                limit: None,
                offset: None,
            }))
            .await
            .unwrap();

        let meetings = result.structured_content.unwrap();
        assert_eq!(meetings["meetings"][0]["id"], "meeting-1");
        assert_eq!(meetings["meetings"][0]["title"], "Planning");
        assert_eq!(meetings["meetings"][0]["folder_path"], "Clients/ACME");
        assert_eq!(meetings["pagination"]["returned"], 1);
        assert!(meetings["pagination"]["next_offset"].is_null());

        let unfiled = server
            .get_meeting(Parameters(access::GetMeetingInput {
                meeting_id: "meeting-2".to_string(),
            }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert!(unfiled["folder_path"].is_null());

        let folders = server
            .list_folders(Parameters(access::ListFoldersInput::default()))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(folders["folders"][1]["path"], "Clients/ACME");
        assert_eq!(folders["folders"][1]["name"], "ACME");
        assert_eq!(folders["folders"][1]["parent_path"], "Clients");
        assert!(folders["folders"][0]["parent_path"].is_null());

        let invalid = server
            .list_meetings(Parameters(access::ListMeetingsInput {
                folder_path: Some("/Clients".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(invalid.is_err());
    }

    fn annotation(root: &std::path::Path, created_at_ms: u64) -> std::path::PathBuf {
        use anlg_annotate_core as core;
        let dir = root.join(core::new_bundle_id());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(core::AUDIO_FILE), b"wav").unwrap();
        let gray = |t: u64| core::RgbaFrame::new(t, 64, 40, [90, 90, 90, 255].repeat(64 * 40));
        let recording = core::Recording {
            created_at_ms,
            duration_ms: 3_000,
            target: core::Target {
                width: 1512.0,
                height: 982.0,
                scale: 2.0,
                app: Some("Terminal".into()),
                window_title: Some("zsh".into()),
            },
            transcript: core::Transcript {
                source: "test".into(),
                text: "This button is broken.".into(),
                ..Default::default()
            },
            strokes: Vec::new(),
            ink_color: None,
            pointer: core::PointerTrack {
                clicks: vec![core::PointerClick {
                    t: 1_000,
                    x: 700.0,
                    y: 400.0,
                    secondary: false,
                    label: Some("Save".into()),
                    role: Some("button".into()),
                }],
                ..Default::default()
            },
            gaps: vec!["The microphone was off.".into()],
            candidates: (0..6).map(|i| gray(i * 500)).collect(),
            video_offset_ms: 0,
        };
        core::finalize(&dir, recording, &mut |_: &[u64]| Vec::new()).unwrap();
        dir
    }

    #[tokio::test]
    async fn annotation_tools_list_newest_first_and_return_the_contact_sheet_image() {
        let root = tempfile::tempdir().unwrap();
        let older = annotation(root.path(), 1_000);
        let newer = annotation(root.path(), 2_000);
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        let server = LibrelogMcpServer::with_annotations(Arc::new(db), root.path().to_path_buf());

        let list = server
            .list_annotations(Parameters(annotations::ListAnnotationsInput {
                limit: None,
                status: None,
            }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        let ids: Vec<_> = list["annotations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["id"].as_str().unwrap().to_owned())
            .collect();
        let name = |dir: &std::path::Path| dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(ids, [name(&newer), name(&older)]);
        assert_eq!(list["annotations"][0]["app"], "Terminal");

        let latest = server
            .get_annotation(Parameters(annotations::GetAnnotationInput { id: None }))
            .await
            .unwrap();
        let detail = latest.structured_content.clone().unwrap();
        assert_eq!(detail["id"], name(&newer).as_str());
        assert_eq!(detail["transcript"], "This button is broken.");
        assert!(
            detail["summary"]
                .as_str()
                .unwrap()
                .contains("This button is broken.")
        );
        assert_eq!(detail["gestures"][0]["kind"], "click");
        assert_eq!(detail["gestures"][0]["label"], "Save");
        assert_eq!(detail["not_captured"][0], "The microphone was off.");
        assert!(detail["video"].is_null());
        assert!(detail["audio"].as_str().unwrap().ends_with("audio.wav"));
        assert!(!detail["key_frames"].as_array().unwrap().is_empty());
        let image = serde_json::to_value(&latest.content).unwrap();
        assert!(
            image
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["type"] == "image" && c["mimeType"] == "image/png")
        );

        let older_detail = server
            .get_annotation(Parameters(annotations::GetAnnotationInput {
                id: Some(name(&older)),
            }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(older_detail["created_at_ms"], 1_000);
        for id in ["../etc", "annotation-missing"] {
            assert!(
                server
                    .get_annotation(Parameters(annotations::GetAnnotationInput {
                        id: Some(id.into()),
                    }))
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn an_annotation_is_requested_waited_on_and_returned_with_its_image() {
        use crate::local_api::tests::{mock_server, write_discovery};
        let root = tempfile::tempdir().unwrap();
        let dir = annotation(root.path(), 1_000);
        let id = dir.file_name().unwrap().to_string_lossy().into_owned();
        let reply = |state: serde_json::Value| {
            let mut state = state;
            state["id"] = "ab-12".into();
            serde_json::json!({ "request": state }).to_string()
        };
        let (url, received) = mock_server(vec![
            (201, reply(serde_json::json!({ "state": "asked" }))),
            (200, reply(serde_json::json!({ "state": "recording" }))),
            (
                200,
                reply(serde_json::json!({ "state": "done", "annotation_id": id })),
            ),
            (200, reply(serde_json::json!({ "state": "asked" }))),
        ])
        .await;
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        let server = LibrelogMcpServer::with_annotations(Arc::new(db), root.path().to_path_buf())
            .with_local_api(write_discovery(root.path(), &url, "llt_x"));

        let done = server
            .request_annotation(Parameters(annotations::RequestAnnotationInput {
                message: Some("Show me the bug".into()),
                from: Some("Claude Code".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        let status = done.structured_content.clone().unwrap();
        assert_eq!(status["state"], "done");
        assert_eq!(status["annotation"]["id"], id.as_str());
        let content = serde_json::to_value(&done.content).unwrap();
        assert!(
            content
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["type"] == "image")
        );
        {
            let received = received.lock().unwrap();
            assert!(received[0].0.starts_with("POST /v1/annotations/requests "));
            assert!(
                received[1]
                    .0
                    .starts_with("GET /v1/annotations/requests/ab-12?wait=")
            );
        }

        // Keeps following an earlier one, and returns while it still waits.
        let waiting = |request_id: &str| annotations::RequestAnnotationInput {
            request_id: Some(request_id.into()),
            wait_seconds: Some(0),
            ..Default::default()
        };
        let still = server
            .request_annotation(Parameters(waiting("ab-12")))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(still["state"], "asked");
        assert!(still["annotation"].is_null());
        for bad in [waiting("../health"), Default::default()] {
            assert!(server.request_annotation(Parameters(bad)).await.is_err());
        }
    }

    #[tokio::test]
    async fn client_server_handshake_lists_tools_and_resources() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at) VALUES ('meeting-1', 'Planning', '2026-07-13')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
        let server = LibrelogMcpServer::new(Arc::new(db));
        let info = server.get_info();
        let server_handle = tokio::spawn(async move { server.serve(server_transport).await });

        let client = ().serve(client_transport).await.unwrap();
        let tools = client.list_all_tools().await.unwrap();
        let templates = client.list_all_resource_templates().await.unwrap();
        let resources = client.list_all_resources().await.unwrap();
        insta::assert_json_snapshot!(
            "mcp_contract",
            canonicalize_json(serde_json::json!({
                "protocol_version": info.protocol_version,
                "instructions": info.instructions,
                "tools": tools,
                "resource_templates": templates,
            }))
        );

        let mut tool_names = tools
            .iter()
            .map(|tool| tool.name.to_string())
            .collect::<Vec<_>>();
        tool_names.sort();
        assert_eq!(
            tool_names,
            [
                "add_live_note",
                "append_to_note",
                "complete_next_step",
                "control_recording",
                "create_note",
                "decline_proposal",
                "export_meeting",
                "get_agent_profile",
                "get_annotation",
                "get_annotation_frame",
                "get_context",
                "get_doubtful_segments",
                "get_live_meeting",
                "get_live_transcript",
                "get_meeting",
                "get_meeting_captures",
                "get_meeting_screens",
                "get_meeting_transcript",
                "get_proposal",
                "get_recording_import",
                "get_recording_status",
                "get_recurring_meeting_history",
                "import_recording",
                "list_annotations",
                "list_folders",
                "list_meeting_speakers",
                "list_meetings",
                "list_next_steps",
                "list_proposals",
                "move_note",
                "propose_first_summary",
                "propose_live_item",
                "propose_memo_edit",
                "propose_speaker_name",
                "propose_summary_edit",
                "rename_note",
                "reply_to_annotation",
                "request_annotation",
                "resolve_annotation",
                "search_knowledge_base",
                "search_meetings",
                "semantic_search",
                "whats_new",
            ]
        );
        let mcp_docs = include_str!("../../../docs/reference/mcp.mdx");
        let mcp_skill = include_str!("../../../skills/librelog/references/mcp.md");
        for tool_name in &tool_names {
            assert!(
                mcp_docs.contains(tool_name),
                "MCP docs are missing `{tool_name}`"
            );
            assert!(
                mcp_skill.contains(tool_name),
                "Librelog skill is missing `{tool_name}`"
            );
        }
        for tool in tools {
            let properties = tool
                .input_schema
                .get("properties")
                .and_then(Value::as_object)
                .expect("tool input properties");
            for parameter in properties.keys() {
                assert!(
                    mcp_docs.contains(&format!("`{parameter}`")),
                    "MCP docs are missing `{parameter}`"
                );
            }
            assert_eq!(
                tool.output_schema
                    .as_ref()
                    .and_then(|schema| schema.get("type"))
                    .and_then(Value::as_str),
                Some("object")
            );
            let annotations = tool.annotations.expect("tool annotations");
            let write_tool = matches!(
                tool.name.as_ref(),
                "propose_summary_edit"
                    | "propose_first_summary"
                    | "add_live_note"
                    | "propose_memo_edit"
                    | "decline_proposal"
                    | "propose_speaker_name"
                    | "import_recording"
                    | "request_annotation"
                    | "create_note"
                    | "append_to_note"
                    | "complete_next_step"
                    | "rename_note"
                    | "move_note"
                    | "propose_live_item"
                    | "control_recording"
                    | "resolve_annotation"
                    | "reply_to_annotation"
            );
            let idempotent = match tool.name.as_ref() {
                "complete_next_step" | "resolve_annotation" | "rename_note" | "move_note"
                | "propose_live_item" => true,
                "whats_new" => false,
                _ => !write_tool,
            };
            assert_eq!(annotations.read_only_hint, Some(!write_tool));
            assert_eq!(annotations.destructive_hint, Some(false));
            assert_eq!(annotations.idempotent_hint, Some(idempotent));
            assert_eq!(
                annotations.open_world_hint,
                Some(tool.name == "import_recording")
            );
        }

        let mut template_contract = templates
            .iter()
            .map(|template| {
                (
                    template.name.clone(),
                    template.uri_template.clone(),
                    template.annotations.clone(),
                )
            })
            .collect::<Vec<_>>();
        template_contract.sort_by(|left, right| left.1.cmp(&right.1));
        assert_eq!(
            template_contract,
            [
                (
                    "Librelog meeting".to_string(),
                    "librelog://meetings/{meeting_id}".to_string(),
                    None,
                ),
                (
                    "Librelog meeting transcript".to_string(),
                    "librelog://meetings/{meeting_id}/transcript{?offset,limit}".to_string(),
                    None,
                ),
                (
                    "Librelog meeting series".to_string(),
                    "librelog://series/{series_id}".to_string(),
                    None,
                ),
            ]
        );
        for (_, uri, _) in &template_contract {
            assert!(mcp_docs.contains(uri), "MCP docs are missing `{uri}`");
            assert!(mcp_skill.contains(uri), "Librelog skill is missing `{uri}`");
        }
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].name, "Planning");
        assert_eq!(resources[0].uri, "librelog://meetings/meeting-1");
        assert!(resources[0].annotations.is_none());

        client.cancel().await.unwrap();
        let server = server_handle.await.unwrap().unwrap();
        server.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn an_agent_reads_labels_and_writes_the_values_back() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO sessions (id, title) VALUES ('m', 'CPF 529.982.247-25')")
            .execute(db.pool())
            .await
            .unwrap();
        let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
        let server = LibrelogMcpServer::new(db.clone());
        let server_handle = tokio::spawn(async move { server.serve(server_transport).await });
        let client = ().serve(client_transport).await.unwrap();
        let call = |name: &'static str, arguments: serde_json::Value| {
            client.call_tool(
                CallToolRequestParams::new(name)
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
        };

        let page = call("list_meetings", serde_json::json!({})).await.unwrap();
        assert!(!serde_json::to_string(&page).unwrap().contains("529.982"));
        assert_eq!(
            page.structured_content.unwrap()["meetings"][0]["title"],
            "CPF [CPF 1]"
        );
        assert_eq!(
            client.list_all_resources().await.unwrap()[0].name,
            "CPF [CPF 1]"
        );
        call(
            "rename_note",
            serde_json::json!({ "meeting_id": "m", "title": "Client [CPF 1]" }),
        )
        .await
        .unwrap();
        let title: String = sqlx::query_scalar("SELECT title FROM sessions WHERE id = 'm'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(title, "Client 529.982.247-25");

        // An error quotes the arguments, where the value was put back.
        let error = call(
            "get_meeting",
            serde_json::json!({ "meeting_id": "[CPF 1]" }),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("'[CPF 1]' not found"), "{error}");
        // A label of an earlier session is not written into a note.
        let error = call(
            "rename_note",
            serde_json::json!({ "meeting_id": "m", "title": "Client [CPF 8]" }),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("[CPF 8] stands for no value"), "{error}");

        // A choice that can't be read stops everything.
        sqlx::query(
            "INSERT INTO app_settings (id, value_json) VALUES ('privacy_redact_kinds', '1')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        assert!(call("list_meetings", serde_json::json!({})).await.is_err());
        client.cancel().await.unwrap();
        server_handle.abort();
    }

    #[tokio::test]
    async fn an_agent_reads_and_writes_only_what_the_person_chose() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        for (id, folder) in [("in", "Clients/Acme"), ("out", "Private")] {
            sqlx::query(
                "INSERT INTO sessions (id, title, started_at, folder_path) VALUES (?, 'Planning', '2026-07-13', ?)",
            )
            .bind(id)
            .bind(folder)
            .execute(db.pool())
            .await
            .unwrap();
        }
        let root = tempfile::tempdir().unwrap();
        let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
        let server = LibrelogMcpServer::with_annotations(db.clone(), root.path().to_path_buf())
            .with_connection_key(Some("Claude Code".into()));
        let server_handle = tokio::spawn(async move { server.serve(server_transport).await });
        let client = ().serve(client_transport).await.unwrap();
        let call = |name: &'static str, arguments: serde_json::Value| {
            client.call_tool(
                CallToolRequestParams::new(name)
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
        };

        let denied = call("list_meetings", serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(denied.to_string().contains("no access yet"));
        assert!(client.list_all_resources().await.is_err());

        let choose = |write_notes: bool| access::UpdateAgentConnection {
            scope: Some(access::AgentScope {
                meetings: access::MeetingScope {
                    folders: vec!["Clients".into()],
                    ..Default::default()
                },
                annotations: false,
                write_notes,
                control_recording: false,
            }),
            ..Default::default()
        };
        access::update_connection(db.pool(), "claude-code", choose(false))
            .await
            .unwrap();
        let page = call("list_meetings", serde_json::json!({}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(page["meetings"].as_array().unwrap().len(), 1);
        assert_eq!(page["meetings"][0]["id"], "in");
        let resources = client.list_all_resources().await.unwrap();
        assert_eq!(resources.len(), 1);
        for (tool, arguments) in [
            ("get_meeting", serde_json::json!({ "meeting_id": "out" })),
            ("export_meeting", serde_json::json!({ "meeting_id": "out" })),
            ("list_annotations", serde_json::json!({})),
            ("search_knowledge_base", serde_json::json!({})),
            (
                "append_to_note",
                serde_json::json!({ "meeting_id": "in", "markdown": "Hi" }),
            ),
            (
                "rename_note",
                serde_json::json!({ "meeting_id": "in", "title": "Mine now" }),
            ),
            (
                "control_recording",
                serde_json::json!({ "action": "start", "folder_path": "Clients" }),
            ),
        ] {
            assert!(call(tool, arguments).await.is_err(), "{tool} was allowed");
        }
        access::update_connection(db.pool(), "claude-code", choose(true))
            .await
            .unwrap();
        assert!(
            call(
                "create_note",
                serde_json::json!({ "title": "Plan", "folder_path": "Private" })
            )
            .await
            .is_err()
        );
        for (tool, arguments) in [
            (
                "move_note",
                serde_json::json!({ "meeting_id": "in", "folder_path": "Private" }),
            ),
            (
                "rename_note",
                serde_json::json!({ "meeting_id": "out", "title": "Mine now" }),
            ),
            // Writing notes does not include recording.
            (
                "control_recording",
                serde_json::json!({ "action": "start", "folder_path": "Clients" }),
            ),
        ] {
            assert!(call(tool, arguments).await.is_err(), "{tool} was allowed");
        }
        for (tool, arguments) in [
            (
                "rename_note",
                serde_json::json!({ "meeting_id": "in", "title": "Renamed" }),
            ),
            (
                "move_note",
                serde_json::json!({ "meeting_id": "in", "folder_path": "Clients/New" }),
            ),
        ] {
            call(tool, arguments).await.unwrap();
        }
        let filed = async || -> (String, String) {
            sqlx::query_as("SELECT title, folder_path FROM sessions WHERE id = 'in'")
                .fetch_one(db.pool())
                .await
                .unwrap()
        };
        assert_eq!(filed().await, ("Renamed".into(), "Clients/New".into()));
        for change in access::list_activity(
            db.pool(),
            access::ListAgentActivityInput {
                writes: true,
                ..Default::default()
            },
        )
        .await
        .unwrap()
        {
            access::undo_activity(db.pool(), root.path(), &change.id)
                .await
                .unwrap();
        }
        assert_eq!(filed().await, ("Planning".into(), "Clients/Acme".into()));

        call(
            "create_note",
            serde_json::json!({ "title": "Plan", "markdown": "One", "folder_path": "Clients/Acme" }),
        )
        .await
        .unwrap();
        let count = async || -> i64 {
            sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE deleted_at IS NULL")
                .fetch_one(db.pool())
                .await
                .unwrap()
        };
        assert_eq!(count().await, 3);
        let writes = access::list_activity(
            db.pool(),
            access::ListAgentActivityInput {
                writes: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(writes.len(), 3);
        access::undo_activity(db.pool(), root.path(), &writes[0].id)
            .await
            .unwrap();
        assert_eq!(count().await, 2);

        access::update_connection(
            db.pool(),
            "claude-code",
            access::UpdateAgentConnection {
                enabled: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let off = call("list_meetings", serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(off.to_string().contains("turned off"));

        client.cancel().await.unwrap();
        server_handle
            .await
            .unwrap()
            .unwrap()
            .cancel()
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn an_agent_given_one_meeting_reaches_nothing_else_through_any_tool() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        // "hidden" stands in everything that is not the meeting it was given,
        // which is the one being recorded.
        sqlx::raw_sql(
            r#"INSERT INTO folders (id, path) VALUES ('f', 'hidden');
             INSERT INTO sessions (id, title, started_at, folder_path, series_id) VALUES
               ('mine', 'Planning', '2026-07-13', 'hidden', 'weekly'),
               ('out-hidden', 'Planning hidden', '2026-07-14', 'hidden', 'weekly');
             INSERT INTO session_documents (id, session_id, kind, body_format, body) VALUES
               ('n1', 'mine', 'note', 'markdown', 'Launch on Friday'),
               ('n2', 'out-hidden', 'note', 'markdown', 'Planning hidden');
             INSERT INTO transcripts (id, session_id, started_at_ms, words_json) VALUES
               ('t1', 'mine', 0, '[{"id":"w1","text":"visible","start_ms":0,"end_ms":900,"channel":0,"metadata":{"confidence":0.2}}]'),
               ('t2', 'out-hidden', 0, '[{"id":"w2","text":"hidden","start_ms":0,"end_ms":900,"channel":0,"metadata":{"confidence":0.2}}]');
             INSERT INTO action_items (id, session_id, text, status) VALUES
               ('a1', 'mine', 'Send the plan', 'todo'), ('a2', 'out-hidden', 'hidden', 'todo');
             INSERT INTO session_proposals (id, session_id, kind, proposed_markdown) VALUES
               ('p2', 'out-hidden', 'memo_replace', 'hidden');
             INSERT INTO app_settings (id, value_json) VALUES
               ('agent_profile_doc', '"hidden"'),
               ('knowledge_base_topics', '"[{\"title\":\"hidden\",\"facts\":[],\"updatedAt\":\"\"}]"'),
               ('capture_lifecycle_pending:out-hidden', '{"transcriptId":"t2","phase":"capturing"}');"#,
        )
        .execute(db.pool())
        .await
        .unwrap();
        let connection = access::connect_meeting(db.pool(), "mine").await.unwrap();
        assert_eq!(
            access::connect_meeting(db.pool(), "mine").await.unwrap().id,
            connection.id
        );
        // Nothing can be added to such an access.
        let mut wider = connection.scope.clone().unwrap();
        wider.write_notes = true;
        wider.meetings.all_meetings = true;
        assert!(
            access::update_connection(
                db.pool(),
                &connection.id,
                access::UpdateAgentConnection {
                    scope: Some(wider),
                    ..Default::default()
                },
            )
            .await
            .is_err()
        );

        let root = tempfile::tempdir().unwrap();
        let (server_transport, client_transport) = tokio::io::duplex(1024 * 1024);
        let server = LibrelogMcpServer::with_annotations(db.clone(), root.path().to_path_buf())
            .with_connection_key(Some(connection.id));
        let handle = tokio::spawn(async move { server.serve(server_transport).await });
        let client = ().serve(client_transport).await.unwrap();
        let others = async || -> Vec<String> {
            sqlx::query_scalar(
                "SELECT id || title || folder_path || COALESCE(deleted_at, '') FROM sessions WHERE id <> 'mine'
                 UNION ALL SELECT id || body FROM session_documents WHERE session_id <> 'mine'
                 UNION ALL SELECT id || status FROM action_items
                 UNION ALL SELECT id || status FROM session_proposals WHERE session_id <> 'mine'
                 UNION ALL SELECT id FROM local_recording_import_jobs
                 UNION ALL SELECT path FROM folders",
            )
            .fetch_all(db.pool())
            .await
            .unwrap()
        };
        let before = others().await;
        let mut answered = std::collections::BTreeSet::new();
        for tool in client.list_all_tools().await.unwrap() {
            for target in [Some("out-hidden"), Some("mine"), None] {
                let mut arguments = serde_json::json!({
                    "proposal_id": "p2", "next_step_id": "a2", "job_id": "j", "query": "planning",
                    "status": "all", "content": "Text", "markdown": "Text", "text": "Text",
                    "title": "Title", "folder_path": "hidden", "speaker": "1", "name": "Ana",
                    "person": "Ana", "action": "stop", "file_path": "/tmp/a.wav",
                    "annotation_id": "a", "body": "Text", "frame": 1, "message": "Show me",
                    "since": "2020-01-01T00:00:00Z",
                });
                if let Some(target) = target {
                    arguments["meeting_id"] = target.into();
                }
                let answer = match client
                    .call_tool(
                        CallToolRequestParams::new(tool.name.clone())
                            .with_arguments(arguments.as_object().unwrap().clone()),
                    )
                    .await
                {
                    Ok(answer) => {
                        answered.insert(tool.name.to_string());
                        serde_json::to_string(&answer).unwrap()
                    }
                    Err(error) => error.to_string().replace("'out-hidden'", ""),
                };
                let answer = answer.replace(r#""folder_path":"hidden""#, "");
                let answer = answer.replace(r#"\"folder_path\":\"hidden\""#, "");
                assert!(!answer.contains("hidden"), "{} said {answer}", tool.name);
            }
        }
        assert_eq!(others().await, before);
        for tool in &answered {
            assert!(
                ONE_MEETING_TOOLS.contains(&tool.as_str()),
                "{tool} answered"
            );
        }
        for tool in [
            "get_doubtful_segments",
            "get_meeting",
            "list_meetings",
            "propose_first_summary",
        ] {
            assert!(answered.contains(tool), "{tool} did not answer");
        }

        let resources = client.list_all_resources().await.unwrap();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].uri, "librelog://meetings/mine");
        let read = |uri: &str| client.read_resource(ReadResourceRequestParams::new(uri));
        assert!(read("librelog://meetings/mine/transcript").await.is_ok());
        for uri in [
            "librelog://meetings/out-hidden",
            "librelog://meetings/out-hidden/transcript",
            "librelog://series/weekly",
        ] {
            assert!(read(uri).await.is_err(), "{uri}");
        }
        client.cancel().await.unwrap();
        handle.await.unwrap().unwrap().cancel().await.unwrap();
    }

    #[tokio::test]
    async fn agents_set_up_before_scopes_keep_reading_but_do_not_write() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO sessions (id, title) VALUES ('old', 'Planning')")
            .execute(db.pool())
            .await
            .unwrap();
        // What the migration does in a library that already held notes.
        sqlx::raw_sql(include_str!(
            "../../../crates/db-app/migrations/20261223090000_earlier_agents.sql"
        ))
        .execute(db.pool())
        .await
        .unwrap();
        let call = async |key: Option<&str>, tool: &'static str, arguments: serde_json::Value| {
            let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
            let server = LibrelogMcpServer {
                earlier_agents: true,
                ..LibrelogMcpServer::with_annotations(db.clone(), "annotations".into())
            }
            .with_connection_key(key.map(str::to_owned));
            let handle = tokio::spawn(async move { server.serve(server_transport).await });
            let client = ().serve(client_transport).await.unwrap();
            let result = client
                .call_tool(
                    CallToolRequestParams::new(tool)
                        .with_arguments(arguments.as_object().unwrap().clone()),
                )
                .await;
            client.cancel().await.unwrap();
            handle.await.unwrap().unwrap().cancel().await.unwrap();
            result
        };
        let list = || serde_json::json!({});
        assert!(call(None, "list_meetings", list()).await.is_ok());
        let write = serde_json::json!({ "meeting_id": "old", "markdown": "Hi" });
        assert!(call(None, "append_to_note", write).await.is_err());
        // One set up now is named, and waits for the person's choice.
        assert!(call(Some("New"), "list_meetings", list()).await.is_err());
        // Removing one does not hand it the same access again.
        for agent in access::list_connections(db.pool()).await.unwrap() {
            if agent.id != access::EARLIER_AGENTS {
                access::delete_connection(db.pool(), &agent.id)
                    .await
                    .unwrap();
            }
        }
        assert!(call(None, "list_meetings", list()).await.is_err());
    }

    #[tokio::test]
    async fn http_answers_only_its_token_on_this_host_and_never_a_web_page() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server =
            LibrelogMcpServer::with_annotations(db.clone(), std::path::PathBuf::from("none"));
        let router = crate::mcp_http::router(port, "secret", move || server.for_client());
        let serving = tokio::spawn(async move { axum::serve(listener, router).await });

        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let send = async |token: &str, extra: &[(&str, &str)], body: serde_json::Value| {
            let mut request = http
                .post(format!("http://127.0.0.1:{port}/mcp"))
                .header("accept", "application/json, text/event-stream")
                .header("content-type", "application/json")
                .bearer_auth(token);
            for (name, value) in extra {
                request = request.header(*name, *value);
            }
            let response = request.body(body.to_string()).send().await.unwrap();
            let session = response
                .headers()
                .get("mcp-session-id")
                .map(|id| id.to_str().unwrap().to_owned());
            (response.status().as_u16(), session, response.text().await)
        };
        let hello = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "Cursor", "version": "1" }
            }
        });
        assert_eq!(send("wrong", &[], hello.clone()).await.0, 401);
        assert_eq!(
            send("secret", &[("origin", "http://localhost")], hello.clone())
                .await
                .0,
            403
        );
        assert_eq!(
            send("secret", &[("host", "evil.example")], hello.clone())
                .await
                .0,
            403
        );
        let (status, session, _) = send("secret", &[], hello).await;
        assert_eq!(status, 200);
        let session = session.unwrap();
        let asked = [
            ("mcp-session-id", session.as_str()),
            ("mcp-protocol-version", "2025-06-18"),
        ];
        let _ = send(
            "secret",
            &asked,
            serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
        let list = serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "list_meetings", "arguments": {} }
        });
        let (_, _, denied) = send("secret", &asked, list).await;
        assert!(denied.unwrap().contains("no access yet"));
        let agents = access::list_connections(db.pool()).await.unwrap();
        assert_eq!(agents[0].id, "cursor");
        serving.abort();
    }

    #[tokio::test]
    async fn current_client_discovers_and_lists_tools_without_initialize() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
        let server = LibrelogMcpServer::new(db);
        let server_task =
            tokio::spawn(async move { server.serve(server_transport).await.unwrap() });
        let mut client = IntoTransport::<rmcp::RoleClient, _, _>::into_transport(client_transport);

        let mut discover = DiscoverRequest::new(DiscoverRequestParams {});
        discover.extensions.insert(current_client_meta());
        client
            .send(ClientJsonRpcMessage::request(
                ClientRequest::DiscoverRequest(discover),
                RequestId::Number(1),
            ))
            .await
            .unwrap();
        let discover = client.receive().await.unwrap();
        let discover = serde_json::to_value(discover).unwrap();
        assert!(
            discover["result"]["supportedVersions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|version| version == "2026-07-28")
        );

        let mut list_tools = ListToolsRequest {
            method: Default::default(),
            params: None,
            extensions: Default::default(),
        };
        list_tools.extensions.insert(current_client_meta());
        client
            .send(ClientJsonRpcMessage::request(
                ClientRequest::ListToolsRequest(list_tools),
                RequestId::Number(2),
            ))
            .await
            .unwrap();
        let tools = client.receive().await.unwrap();
        let tools = serde_json::to_value(tools).unwrap();
        assert_eq!(tools["result"]["resultType"], "complete");
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 43);

        drop(client);
        server_task.await.unwrap().cancel().await.unwrap();
    }

    fn current_client_meta() -> RequestMetaObject {
        RequestMetaObject::with_client_context(
            ProtocolVersion::V_2026_07_28,
            Implementation::new("librelog-test", "1.0.0"),
            ClientCapabilities::default(),
        )
    }

    fn canonicalize_json(value: Value) -> Value {
        match value {
            Value::Object(object) => Value::Object(
                object
                    .into_iter()
                    .map(|(key, value)| (key, canonicalize_json(value)))
                    .collect::<std::collections::BTreeMap<_, _>>()
                    .into_iter()
                    .collect(),
            ),
            Value::Array(values) => {
                Value::Array(values.into_iter().map(canonicalize_json).collect())
            }
            value => value,
        }
    }
}
