//! The Markdown files that steps write.

use std::path::Path;

use anlg_db_core::Db;
use anlg_meeting_files::{MarkdownExportFile, MarkdownExportOptions, export_meeting};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::store::{Settings, set_settings};

const FILES: &str = "automation_markdown_export_files";
const MOST_FILES: usize = 200;

#[derive(Deserialize, Serialize)]
struct Written {
    /// The automation, the step and the note.
    key: String,
    #[serde(flatten)]
    file: MarkdownExportFile,
}

/// Writes the note into the folder and says where. The file that the same step
/// wrote before goes when the title gave it another name, unless another step
/// writes it now.
pub async fn export(
    db: &Db,
    note: &str,
    directory: &Path,
    options: Option<&MarkdownExportOptions>,
    key: String,
) -> anyhow::Result<String> {
    let mut files: Vec<Written> = Settings::load(db)
        .await?
        .list(FILES)
        .into_iter()
        .filter_map(|file| serde_json::from_value(file).ok())
        .collect();
    let before = files.iter().position(|it| it.key == key);
    let before = before.map(|at| files.remove(at).file).filter(|before| {
        let path = before.path.to_lowercase();
        !files.iter().any(|it| it.file.path.to_lowercase() == path)
    });
    let file = export_meeting(
        db.pool(),
        note.to_owned(),
        directory,
        options,
        before.as_ref(),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    let path = file.path.clone();
    files.push(Written { key, file });
    let extra = files.len().saturating_sub(MOST_FILES);
    files.drain(..extra);
    set_settings(db, [(FILES.into(), json!(files).to_string().into())]).await?;
    Ok(path)
}
