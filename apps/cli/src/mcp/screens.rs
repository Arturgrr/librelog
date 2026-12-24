//! What was on a meeting's shared screen, for agents.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::{ErrorData as McpError, model::CallToolResult, tool, tool_router};

use anlg_agent_access as access;

use super::{LibrelogMcpServer, command_error, structured};

#[tool_router(router = screens_router, vis = "pub(super)")]
impl LibrelogMcpServer {
    #[tool(
        title = "Get meeting screens",
        description = "Get what was on the shared screen of a Librelog meeting, oldest first: when each new slide or screen appeared and, when the user turned descriptions on, a vision model's description of it. Without meeting_id it reads the meeting being recorded now. Continue from pagination.next_offset.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingScreens>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_meeting_screens(
        &self,
        Parameters(input): Parameters<access::MeetingScreensInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let live = input.meeting_id.is_none();
        let screens = access::meeting_screens(self.db.pool(), input)
            .await
            .map_err(command_error)?;
        if live {
            self.require_live(&screens.meeting_id).await?;
        } else {
            self.require_meeting(&screens.meeting_id).await?;
        }
        structured(&screens)
    }
}
