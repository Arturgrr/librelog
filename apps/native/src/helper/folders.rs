//! The folders that a note would fit in, after its summary.

use std::{collections::BTreeSet, time::Duration};

use anlg_db_core::Db;
use serde::Deserialize;
use serde_json::json;

use super::{Brief, answer};
use crate::{
    store::{self, Settings, TextModel, is_under},
    summarizer::Failure,
};

const MOST_FOLDERS: usize = 300;
const MOST_SUGGESTED: usize = 4;
const LONGEST_SUMMARY: usize = 6_000;

#[derive(Deserialize)]
struct Answer {
    folders: Vec<String>,
}

/// Asks where the note fits. Puts it there when the person chose that, and
/// otherwise gives back the folders to suggest.
pub async fn suggest(
    db: &Db,
    http: &reqwest::Client,
    model: &TextModel,
    note: &str,
    summary: &str,
) -> Result<Vec<String>, Failure> {
    let settings = Settings::load(db).await?;
    if !settings.is_on("summary_suggest_tags") {
        return Ok(Vec::new());
    }
    let allow_new = settings.is_on("summary_suggest_new_tags");
    let (title, current, existing) = store::filed(db, note).await?;
    if existing.is_empty() && !allow_new {
        return Ok(Vec::new());
    }
    let listed: Vec<_> = existing.iter().take(MOST_FOLDERS).collect();
    let summary: String = summary.chars().take(LONGEST_SUMMARY).collect();
    let brief = Brief {
        system: system(allow_new),
        question: json!({
            "existing": listed,
            "current": current,
            "title": title,
            "summary": summary,
        })
        .to_string(),
        most_tokens: Some(256),
        within: Duration::from_secs(30),
        again: 1,
    };
    let answer: Answer = answer(http, model, &brief).await?;
    let folders = fitting(&answer.folders, &existing, &current, allow_new);
    if !settings.is_on("summary_accept_tags") {
        return Ok(folders);
    }
    for folder in folders {
        store::add_note_folder(db, note, &folder).await?;
    }
    Ok(Vec::new())
}

fn system(allow_new: bool) -> String {
    let new = if allow_new {
        "When no existing folder fits, you may name a short new one, in the note's language, inside an existing folder when it belongs there."
    } else {
        "Never invent a folder."
    };
    format!(
        "You file a meeting note into folders so the person can find it later. A note can be in several.

- Return at most {MOST_SUGGESTED} folders that clearly fit the title and summary, or none.
- Prefer the most specific of the existing folders, written exactly as listed. A \"/\" separates a folder from its subfolder.
- {new}
- Skip the folders the note is already in.

Answer with this JSON object only, without a code block or any other text:
{{\"folders\":[\"...\"]}}"
    )
}

/// The model's folders that may be offered: valid, and new to the note.
fn fitting(
    answer: &[String],
    existing: &BTreeSet<String>,
    current: &[String],
    allow_new: bool,
) -> Vec<String> {
    let mut folders = Vec::new();
    for name in answer {
        let Some(path) = anlg_db_app::folder_for_tag(existing, name) else {
            continue;
        };
        if (allow_new || existing.contains(&path))
            && !current.iter().any(|folder| is_under(folder, &path))
            && !folders.contains(&path)
        {
            folders.push(path);
        }
    }
    folders.truncate(MOST_SUGGESTED);
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_that_are_new_to_the_note_are_offered() {
        let texts = |list: &[&str]| -> Vec<String> { list.iter().map(|it| (*it).into()).collect() };
        let existing = texts(&["Work", "Work/Aurora", "Home"])
            .into_iter()
            .collect();
        let current = texts(&["Work/Aurora/Design"]);
        let answer = texts(&[
            "#work",
            "home",
            "Home",
            "Work/Aurora",
            "Work/New one",
            " / ",
        ]);
        assert_eq!(
            fitting(&answer, &existing, &current, true),
            ["Home", "Work/New one"]
        );
        assert_eq!(fitting(&answer, &existing, &current, false), ["Home"]);
        assert_eq!(
            fitting(&texts(&["a", "b", "c", "d", "e"]), &existing, &[], true).len(),
            4
        );
    }
}
