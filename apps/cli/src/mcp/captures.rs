//! What the person attached to a meeting from its capture cards, for agents.

use base64::Engine;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{ErrorData as McpError, tool, tool_router};

use anlg_agent_access as access;

use super::{LibrelogMcpServer, command_error, structured};
use crate::annotations::MAX_IMAGE_BYTES;
use crate::commands::doubtful::clock;

/// Of all the images of one answer.
const MAX_ANSWER_IMAGE_BYTES: u64 = 2 * MAX_IMAGE_BYTES;

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub(super) struct GetMeetingCapturesInput {
    #[serde(flatten)]
    captures: access::MeetingCapturesInput,
    #[schemars(description = "Whether to return the images; defaults to true")]
    images: Option<bool>,
}

/// The picture that shows a capture: itself, or a still of a movie or GIF.
fn picture(capture: &access::MeetingCapture) -> Option<&str> {
    match capture.kind.as_str() {
        "video" | "gif" => capture.thumbnail_file.as_deref(),
        _ => capture.file.as_deref(),
    }
}

fn image(path: &str, room: &mut u64) -> Result<ContentBlock, String> {
    let too_large = || {
        Err(format!(
            "Too large to return as an image; open it at {path}."
        ))
    };
    let mime = match path.rsplit('.').next().map(str::to_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        _ => return Err(format!("Open it at {path}.")),
    };
    let read = |error: std::io::Error| format!("Could not read {path}: {error}");
    let size = std::fs::metadata(path).map_err(read)?.len();
    if size > MAX_IMAGE_BYTES {
        return too_large();
    }
    let Some(left) = room.checked_sub(size) else {
        return Err(format!(
            "Left out to keep the answer small; ask for fewer captures, or open it at {path}."
        ));
    };
    let bytes = std::fs::read(path).map_err(read)?;
    *room = left;
    Ok(ContentBlock::image(
        base64::engine::general_purpose::STANDARD.encode(bytes),
        mime,
    ))
}

#[tool_router(router = captures_router, vis = "pub(super)")]
impl LibrelogMcpServer {
    #[tool(
        title = "Get meeting captures",
        description = "Get the screenshots, screen recordings, GIFs and annotations (the screen recorded with drawings and narration) the user attached to a Librelog meeting while it was recorded, oldest first: each with its image, its files on this computer, when it was taken in the meeting, what was being said around it, and an annotation's summary of what was said and marked. Use them with the transcript to write up what was shown or to list its tasks. A video or GIF comes as a still; open its file for the rest. Without meeting_id it reads the meeting being recorded now. Continue from pagination.next_offset.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingCaptures>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_meeting_captures(
        &self,
        Parameters(input): Parameters<GetMeetingCapturesInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let live = input.captures.meeting_id.is_none();
        if let Some(meeting_id) = &input.captures.meeting_id {
            self.require_meeting(meeting_id).await?;
        }
        // A connection given this one meeting was given all that is in it.
        let scope = self.conn().scope.unwrap_or_default();
        let annotations = scope.annotations || scope.meetings.only_meeting.is_some();
        let found =
            access::meeting_captures_hiding(self.db.pool(), input.captures, annotations, |words| {
                self.redact(|redactor| redactor.redact_json(words))
            })
            .await
            .map_err(command_error)?;
        if live {
            self.require_live(&found.meeting_id).await?;
        }
        let mut result = structured(&found)?;
        if found.annotations_left_out > 0 {
            result.content.push(ContentBlock::text(format!(
                "{} attached annotation(s) are left out: this connection doesn't read annotations; the person can allow it in Librelog, in Settings > Agents and integrations.",
                found.annotations_left_out
            )));
        }
        if input.images.unwrap_or(true) {
            let blocks = tokio::task::spawn_blocking(move || {
                let mut room = MAX_ANSWER_IMAGE_BYTES;
                let mut blocks = Vec::new();
                for capture in &found.captures {
                    let Some(path) = picture(capture) else {
                        continue;
                    };
                    let title = match capture.offset_ms {
                        Some(offset) => format!("{} at {}", capture.kind, clock(offset)),
                        None => format!("{} at {}", capture.kind, capture.captured_at),
                    };
                    match image(path, &mut room) {
                        Ok(image) => {
                            blocks.push(ContentBlock::text(format!("{title} ({}):", capture.id)));
                            blocks.push(image);
                        }
                        Err(why) => blocks.push(ContentBlock::text(format!(
                            "{title} ({}): {why}",
                            capture.id
                        ))),
                    }
                }
                blocks
            })
            .await
            .map_err(super::internal_error)?;
            result.content.extend(blocks);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_past_the_answers_room_are_left_to_their_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, [0; 10]).unwrap();
        let path = path.to_string_lossy();
        let mut room = 15;
        assert!(image(&path, &mut room).is_ok());
        assert_eq!(room, 5);
        assert!(image(&path, &mut room).unwrap_err().contains(&*path));
        assert!(image("/a/clip.gif", &mut room).is_err());
    }
}
