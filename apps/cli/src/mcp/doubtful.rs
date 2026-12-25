//! What a transcript's model was unsure of, with its audio, for agents.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{ErrorData as McpError, tool, tool_router};

use anlg_agent_access as access;

use super::{LibrelogMcpServer, command_error, structured};
use crate::commands::doubtful::{clock, range};

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub(super) struct GetDoubtfulSegmentsInput {
    #[serde(flatten)]
    segments: access::DoubtfulSegmentsInput,
    #[schemars(description = "Whether to return each segment's audio; defaults to true")]
    audio: Option<bool>,
}

#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(super) struct DoubtfulAnswer {
    #[serde(flatten)]
    found: access::DoubtfulSegments,
    /// Why some or all of the audio asked for is missing.
    audio_unavailable: Option<String>,
}

#[tool_router(router = doubtful_router, vis = "pub(super)")]
impl LibrelogMcpServer {
    #[tool(
        title = "Get doubtful segments",
        description = "Get the parts of a Librelog meeting's transcript its model was unsure of, in order, each with the doubtful words, their confidence, a few words around them and, while Librelog is open, the audio of that part as an MP3, up to 20 seconds. Listen before relying on a name, number or term in them. confidence_available is false when the transcription model reports none. Continue from pagination.next_offset.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<DoubtfulAnswer>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_doubtful_segments(
        &self,
        Parameters(input): Parameters<GetDoubtfulSegmentsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        self.require_meeting(&input.segments.meeting_id).await?;
        let hides = !access::private_data_kinds(self.db.pool())
            .await
            .map_err(command_error)?
            .is_empty();
        let found = access::doubtful_segments_hiding(self.db.pool(), input.segments, |words| {
            self.redact(|redactor| redactor.redact_json(words));
        })
        .await
        .map_err(command_error)?;

        // Audio can't be redacted, so what may say a hidden value is not cut at all. Digits
        // count too: a number the model misheard no longer looks like what it is.
        let heard: Vec<_> = found
            .segments
            .iter()
            .filter(|segment| {
                !hides || !(segment.private || segment.text.contains(|c: char| c.is_numeric()))
            })
            .collect();
        let mut audio_unavailable = None;
        let mut blocks = Vec::new();
        if input.audio.unwrap_or(true) {
            if heard.len() < found.segments.len() {
                audio_unavailable = Some(
                    "Segments that may say a number or a private value have no audio, because the person hides private data from agents.".to_string(),
                );
            }
            if !heard.is_empty() {
                let ranges: Vec<_> = heard.iter().map(|segment| range(segment)).collect();
                let cut = match self.app() {
                    Ok(api) => api
                        .meeting_clips(&found.meeting_id, &ranges)
                        .await
                        .map_err(super::app_error),
                    Err(error) => Err(error),
                };
                match cut {
                    Ok(clips) => {
                        for (segment, clip) in heard.iter().zip(clips) {
                            if let Some(clip) = clip {
                                blocks.push(ContentBlock::text(format!(
                                    "Audio at {} (start_ms {}):",
                                    clock(segment.start_ms),
                                    segment.start_ms
                                )));
                                blocks.push(ContentBlock::audio(clip, "audio/mpeg"));
                            }
                        }
                    }
                    Err(error) => audio_unavailable = Some(error.message.into_owned()),
                }
            }
        }
        let mut result = structured(&DoubtfulAnswer {
            found,
            audio_unavailable,
        })?;
        result.content.extend(blocks);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_api::tests::{mock_server, write_discovery};
    use std::sync::Arc;

    #[tokio::test]
    async fn audio_comes_from_the_app_except_where_it_may_say_what_is_hidden() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO sessions (id, title) VALUES ('m', 'Planning');
             INSERT INTO app_settings (id, value_json) VALUES ('privacy_redact_kinds', '"[\"documents\"]"');
             INSERT INTO transcripts (id, session_id, started_at_ms, words_json) VALUES ('t', 'm', 0,
               '[{"id":"w1","text":" Acme","start_ms":0,"end_ms":900,"channel":0,"metadata":{"confidence":0.2}},
                 {"id":"w2","text":" CPF","start_ms":60000,"end_ms":60200,"channel":0,"metadata":{"confidence":0.9}},
                 {"id":"w3","text":" 529.982","start_ms":60300,"end_ms":60900,"channel":0,"metadata":{"confidence":0.3}},
                 {"id":"w4","text":" .247-25","start_ms":61000,"end_ms":61900,"channel":0,"metadata":{"confidence":0.3}}]');"#,
        )
        .execute(db.pool())
        .await
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let clip = r#"{"clips":[{"data":"bXAz"}]}"#.to_string();
        let (url, received) = mock_server(vec![(200, clip)]).await;
        let server =
            LibrelogMcpServer::new(db).with_local_api(write_discovery(dir.path(), &url, "llt_x"));
        server.refresh_redactor().await.unwrap();
        let ask = async |audio: Option<bool>| {
            let answer = server
                .get_doubtful_segments(Parameters(GetDoubtfulSegmentsInput {
                    segments: access::DoubtfulSegmentsInput {
                        meeting_id: "m".into(),
                        offset: None,
                        limit: None,
                    },
                    audio,
                }))
                .await
                .unwrap();
            serde_json::to_value(&answer).unwrap()
        };
        let audio = |answer: &serde_json::Value| {
            answer["content"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|block| block["type"] == "audio")
                .count()
        };

        let answer = ask(None).await;
        assert_eq!(audio(&answer), 1);
        let said = &answer["structuredContent"];
        assert_eq!(said["segments"].as_array().unwrap().len(), 2, "{said}");
        assert!(!said.to_string().contains("529") && !said.to_string().contains("247"));
        assert!(said["audio_unavailable"].is_string());
        // Only the first was asked of the app.
        let asked = String::from_utf8(received.lock().unwrap()[0].1.clone()).unwrap();
        assert_eq!(asked.matches("start_ms").count(), 1);

        // The app is closed: the segments still come, with why there is no audio.
        let answer = ask(None).await;
        assert_eq!(audio(&answer), 0);
        let why = answer["structuredContent"]["audio_unavailable"].to_string();
        assert!(why.contains("Open Librelog"), "{why}");

        let answer = ask(Some(false)).await;
        assert!(answer["structuredContent"]["audio_unavailable"].is_null());
    }
}
