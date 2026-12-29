use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Outcome, Toolbox, error, failed};
use crate::store::{MoveRefusal, create_folder, folders::typed_path, move_contents, move_note};

const MOST_MOVED: usize = 200;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct ListFolders {
    query: String,
    limit: Option<usize>,
    offset: usize,
}

#[derive(Deserialize)]
pub(super) struct Folder {
    folder_path: String,
}

#[derive(Deserialize)]
pub(super) struct MoveNotes {
    meeting_ids: Vec<String>,
    folder_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MoveContents {
    #[serde(default)]
    source_meeting_id: Option<String>,
    target_meeting_id: String,
}

const NOT_A_PATH: &str = "Use a relative folder path without empty, . or .. segments";

impl Toolbox {
    async fn folder_paths(&self) -> Result<Vec<String>, String> {
        let contents = crate::store::load(&self.db).await.map_err(failed)?;
        Ok(contents.folders)
    }

    pub(super) async fn list_folders(&self, input: ListFolders) -> Outcome {
        let needle = input.query.trim().to_lowercase();
        let mut paths = self.folder_paths().await?;
        paths.retain(|path| path.to_lowercase().contains(&needle));
        let total = paths.len();
        let limit = input.limit.unwrap_or(100).clamp(1, 200);
        let folders: Vec<_> = paths.into_iter().skip(input.offset).take(limit).collect();
        let next = input.offset + folders.len();
        Ok(json!({
            "folders": folders,
            "total": total,
            "next_offset": (next < total).then_some(next),
        }))
    }

    pub(super) async fn create_folder(&self, input: Folder) -> Outcome {
        let path = typed_path(&input.folder_path)
            .filter(|path| !path.is_empty())
            .ok_or(NOT_A_PATH)?;
        let path = create_folder(&self.db, &self.files, &path).await;
        Ok(json!({"status": "ok", "folder_path": path.map_err(failed)?}))
    }

    pub(super) async fn move_to_folder(&self, input: MoveNotes) -> Outcome {
        let path = if input.folder_path.trim().is_empty() {
            Some(String::new())
        } else {
            typed_path(&input.folder_path)
        };
        let known = self.folder_paths().await?;
        let Some(path) = path.filter(|path| path.is_empty() || known.contains(path)) else {
            return Ok(json!({
                "status": "error",
                "message": "Destination folder does not exist. Use list_folders or create_folder first.",
                "results": [],
            }));
        };
        if !(1..=MOST_MOVED).contains(&input.meeting_ids.len()) {
            return Err(format!("Move from 1 to {MOST_MOVED} meetings at a time."));
        }
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for id in &input.meeting_ids {
            if !seen.insert(id) {
                continue;
            }
            results.push(match self.move_one(id, &path).await {
                Ok(moved) => moved,
                Err(message) => json!({"meeting_id": id, "status": "error", "message": message}),
            });
        }
        let count = |status: &str| results.iter().filter(|it| it["status"] == status).count();
        let failures = count("error");
        Ok(json!({
            "status": match failures {
                0 => "ok",
                all if all == results.len() => "error",
                _ => "partial",
            },
            "folder_path": path,
            "moved": count("moved"),
            "unchanged": count("unchanged"),
            "failed": failures,
            "results": results,
        }))
    }

    async fn move_one(&self, id: &str, path: &str) -> Outcome {
        if let Some(refusal) = self.reach.refusal(id) {
            return Err(refusal.into());
        }
        let note: Option<(String, String)> = sqlx::query_as(
            "SELECT title, folder_path FROM sessions WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(failed)?;
        let (title, before) = note.ok_or("Meeting not found or deleted")?;
        if before != path {
            move_note(&self.db, id, path).await.map_err(failed)?;
        }
        Ok(json!({
            "meeting_id": id,
            "title": title,
            "previous_folder_path": before,
            "status": if before == path { "unchanged" } else { "moved" },
        }))
    }

    pub(super) async fn move_contents(&self, input: MoveContents) -> Outcome {
        let source = match self.note(input.source_meeting_id) {
            Ok(Some(source)) => source,
            Ok(None) => {
                return Ok(error(
                    "No source meeting selected. Provide sourceMeetingId explicitly when calling move_meeting_contents.",
                ));
            }
            Err(refusal) => return Ok(error(refusal)),
        };
        let target = input.target_meeting_id;
        let with_ids = |mut output: Value| {
            output["sourceMeetingId"] = json!(source);
            output["targetMeetingId"] = json!(target);
            Ok(output)
        };
        if let Some(refusal) = self.reach.refusal(&target) {
            return with_ids(error(refusal));
        }
        if source == target {
            return with_ids(error("Choose two different meetings."));
        }
        for note in [&source, &target] {
            if self.ask(super::Question::IsBusy(note.clone())).await {
                return with_ids(error(
                    "Wait until recording and transcription finish on both meetings, then try again.",
                ));
            }
        }
        match move_contents(&self.db, &self.files, &source, &target).await {
            Ok(moved) => with_ids(json!({
                "status": "moved",
                "sourceTitle": moved.from,
                "targetTitle": moved.to,
                "moved": {
                    "recording": moved.recording,
                    "transcripts": moved.transcripts,
                    "summaries": moved.summaries,
                    "notes": moved.notes,
                    "actionItems": moved.tasks,
                },
            })),
            Err(refusal) => {
                if let MoveRefusal::Failed(error) = &refusal {
                    tracing::error!(%error, "the contents of a meeting were not moved");
                }
                let mut output = error(&refusal.to_string());
                if matches!(refusal, MoveRefusal::Nothing) {
                    output["status"] = "nothing_to_move".into();
                }
                with_ids(output)
            }
        }
    }
}
