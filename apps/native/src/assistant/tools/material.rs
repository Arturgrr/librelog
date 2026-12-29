use std::path::Path;

use serde::Deserialize;
use serde_json::json;

use super::{Outcome, Toolbox, error, failed};
use crate::{assistant::message::READ_TEXT, store::folder_materials};

const LENGTH: usize = 16_000;
const SHORTEST: usize = 1_000;
const LONGEST: usize = 30_000;
const TEXTS: &[&str] = &[
    "txt", "md", "markdown", "csv", "json", "xml", "html", "css", "js", "ts", "tsx",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReadMaterial {
    material_id: String,
    #[serde(default)]
    max_chars: Option<usize>,
}

impl Toolbox {
    pub(super) async fn read_material(&self, input: ReadMaterial) -> Outcome {
        if self.folders.is_empty() {
            return Ok(error("No folder is selected"));
        }
        let mut found = None;
        for folder in &self.folders {
            let materials = folder_materials(&self.db, folder).await.map_err(failed)?;
            let material = materials.into_iter().find(|it| it.id == input.material_id);
            if let Some(material) = material {
                found = Some((folder.clone(), material));
                break;
            }
        }
        let Some((folder, material)) = found else {
            let mut output = error(&format!(
                "Could not find folder material {}",
                input.material_id
            ));
            output["materialId"] = input.material_id.into();
            return Ok(output);
        };
        let path = &material.relative_path;
        let file = path.rsplit('/').next().unwrap_or(path).to_owned();
        let extension = Path::new(&material.filename)
            .extension()
            .map(|it| it.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let kind = &*material.content_type;
        let is_pdf = kind == "application/pdf" || extension == "pdf";
        let is_text = kind.starts_with("text/")
            || matches!(
                kind,
                "application/json" | "application/xml" | "application/javascript"
            )
            || TEXTS.contains(&&*extension);
        let files = self.files.clone();
        let read = tokio::task::spawn_blocking(move || {
            let bytes = files
                .folder_attachment_read(&folder, &file)
                .map_err(failed)?;
            let text = if is_pdf {
                // It panics on some broken files.
                std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes))
                    .ok()
                    .and_then(Result::ok)
            } else {
                is_text.then(|| String::from_utf8_lossy(&bytes).into_owned())
            };
            Ok::<_, String>(text.filter(|text| !is_pdf || !text.trim().is_empty()))
        });
        let mut output = json!({"materialId": material.id, "filename": material.filename});
        let text = match read.await.map_err(failed)? {
            Ok(text) => text,
            Err(message) => {
                output["status"] = "error".into();
                output["message"] = message.into();
                return Ok(output);
            }
        };
        output["status"] = "ok".into();
        output["contentType"] = material.content_type.into();
        output["sizeBytes"] = material.size_bytes.into();
        output["readable"] = text.is_some().into();
        match text {
            Some(text) => {
                let most = input.max_chars.unwrap_or(LENGTH).clamp(SHORTEST, LONGEST);
                let end = text.char_indices().nth(most).map(|(end, _)| end);
                output["truncated"] = end.is_some().into();
                output[READ_TEXT] = match end {
                    Some(end) => format!("{}\n\n[Content truncated]", text[..end].trim_end()),
                    None => text,
                }
                .into();
            }
            None if is_pdf => {
                output["message"] =
                    "Could not extract text from this PDF. Use the filename and folder notes."
                        .into();
            }
            None => {
                output["message"] = "This file is binary. Text extraction is not available yet; use the filename and folder notes.".into();
            }
        }
        Ok(output)
    }
}
