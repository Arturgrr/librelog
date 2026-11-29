//! The Dictionary and replacements dictation uses, edited where the app
//! keeps them: `personalization_dictionary_terms` (a list of terms, which
//! every build reads), `personalization_dictionary_sounds_like`
//! (`[{term, soundsLike}]`) and `personalization_dictionary_replacements`
//! (`[{from, to}]`). Entries this CLI doesn't touch keep every field, and the
//! bounds are the app's (`apps/desktop/src/stt/keywords.ts`, dictation-core).

use serde::Serialize;
use serde_json::{Value, json};

use crate::cli::{ReplacementCommand, VocabularyCommand};
use crate::{Error, Result};

pub const TERMS: &str = "personalization_dictionary_terms";
pub const SOUNDS_LIKE: &str = "personalization_dictionary_sounds_like";
pub const REPLACEMENTS: &str = "personalization_dictionary_replacements";

const MAX_TERM_CHARS: usize = 64;
const MAX_TERMS: usize = 500;
const MAX_SOUNDS_LIKE: usize = 16;
const MAX_REPLACEMENTS: usize = 100;
const MAX_FROM_CHARS: usize = 100;
const MAX_TO_CHARS: usize = 2_000;

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Vocabulary {
    pub terms: Vec<Term>,
    pub replacements: Vec<Replacement>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Term {
    pub term: String,
    pub sounds_like: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

/// The stored lists, as JSON values so unknown fields survive a write.
#[derive(Debug, Default)]
pub struct Stored {
    terms: Vec<Value>,
    sounds_like: Vec<Value>,
    replacements: Vec<Value>,
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn key(text: &str) -> String {
    collapse(text).to_lowercase()
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// A term's text, whether stored as a string or as an entry object.
fn term_of(value: &Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.get("term").and_then(Value::as_str))
}

fn spellings_of(value: &Value) -> impl Iterator<Item = &str> {
    value
        .get("soundsLike")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

impl Stored {
    pub async fn load(connection: &mut sqlx::SqliteConnection) -> Result<Self> {
        Ok(Self {
            terms: crate::settings::array(
                connection,
                TERMS,
                &["personalization", "dictionary_terms"],
                true,
            )
            .await?,
            sounds_like: crate::settings::array(
                connection,
                SOUNDS_LIKE,
                &["personalization", "dictionary_sounds_like"],
                true,
            )
            .await?,
            replacements: crate::settings::array(
                connection,
                REPLACEMENTS,
                &["personalization", "dictionary_replacements"],
                false,
            )
            .await?,
        })
    }

    pub async fn save(&self, connection: &mut sqlx::SqliteConnection) -> Result<()> {
        crate::settings::set_array(connection, TERMS, &self.terms).await?;
        crate::settings::set_array(connection, SOUNDS_LIKE, &self.sounds_like).await?;
        crate::settings::set_array(connection, REPLACEMENTS, &self.replacements).await
    }

    /// The Dictionary as the app reads it: each term once, in order, with the
    /// spellings stored for it.
    pub fn vocabulary(&self) -> Vocabulary {
        let mut terms: Vec<Term> = Vec::new();
        for name in self.terms.iter().filter_map(term_of) {
            let name = collapse(name);
            if chars(&name) < 2 || terms.iter().any(|term| key(&term.term) == key(&name)) {
                continue;
            }
            let sounds_like = clean_spellings(
                &name,
                self.terms
                    .iter()
                    .chain(&self.sounds_like)
                    .filter(|entry| {
                        entry.is_object() && term_of(entry).map(key) == Some(key(&name))
                    })
                    .flat_map(spellings_of),
            );
            terms.push(Term {
                term: name,
                sounds_like,
            });
        }
        let replacements = self
            .replacements
            .iter()
            .filter_map(|entry| {
                let from = entry.get("from")?.as_str()?;
                let to = entry.get("to")?.as_str()?;
                (!from.trim().is_empty()).then(|| Replacement {
                    from: from.to_string(),
                    to: to.to_string(),
                })
            })
            .collect();
        Vocabulary {
            terms,
            replacements,
        }
    }

    pub fn add_term(&mut self, term: &str, spellings: &[String]) -> Result<()> {
        let term = collapse(term);
        let length = chars(&term);
        if !(2..=MAX_TERM_CHARS).contains(&length) {
            return Err(Error::InvalidRequest(format!(
                "a Dictionary term has 2 to {MAX_TERM_CHARS} characters"
            )));
        }
        let wanted = key(&term);
        let existing = self.vocabulary().terms;
        let known = existing.iter().find(|entry| key(&entry.term) == wanted);
        if known.is_none() {
            if existing.len() >= MAX_TERMS {
                return Err(Error::InvalidRequest(format!(
                    "the Dictionary already has {MAX_TERMS} terms"
                )));
            }
            self.terms.push(Value::String(term.clone()));
        }
        if spellings.is_empty() {
            return Ok(());
        }
        for spelling in spellings {
            if collapse(spelling).is_empty() || chars(&collapse(spelling)) > MAX_TERM_CHARS {
                return Err(Error::InvalidRequest(format!(
                    "a misheard spelling has 1 to {MAX_TERM_CHARS} characters"
                )));
            }
        }
        let name = known.map_or(term, |entry| entry.term.clone());
        let current = known
            .map(|entry| entry.sounds_like.clone())
            .unwrap_or_default();
        let merged = clean_spellings(
            &name,
            current
                .iter()
                .map(String::as_str)
                .chain(spellings.iter().map(String::as_str)),
        );
        if too_many_spellings(&name, &current, spellings) {
            return Err(Error::InvalidRequest(format!(
                "a term has at most {MAX_SOUNDS_LIKE} misheard spellings"
            )));
        }
        self.set_spellings(&name, merged);
        Ok(())
    }

    /// Removes `term`, or only `spellings` of it when some are given.
    pub fn remove_term(&mut self, term: &str, spellings: &[String]) -> Result<()> {
        let wanted = key(term);
        let Some(known) = self
            .vocabulary()
            .terms
            .into_iter()
            .find(|entry| key(&entry.term) == wanted)
        else {
            return Err(Error::NotFound(format!(
                "Dictionary term '{}'",
                collapse(term)
            )));
        };
        if spellings.is_empty() {
            let other = |entry: &Value| term_of(entry).map(key) != Some(wanted.clone());
            self.terms.retain(other);
            self.sounds_like.retain(other);
            return Ok(());
        }
        let removed: Vec<String> = spellings.iter().map(|spelling| key(spelling)).collect();
        let kept: Vec<String> = known
            .sounds_like
            .iter()
            .filter(|spelling| !removed.contains(&key(spelling)))
            .cloned()
            .collect();
        if kept.len() == known.sounds_like.len() {
            return Err(Error::NotFound(format!(
                "misheard spelling of '{}'",
                known.term
            )));
        }
        self.set_spellings(&known.term, kept);
        Ok(())
    }

    /// Stores `spellings` as `term`'s only ones, in its first spellings entry,
    /// and drops them from entry objects in the terms list.
    fn set_spellings(&mut self, term: &str, spellings: Vec<String>) {
        let wanted = key(term);
        for entry in &mut self.terms {
            if entry.is_object() && term_of(entry).map(key) == Some(wanted.clone()) {
                entry["soundsLike"] = json!([]);
            }
        }
        let mut written = false;
        self.sounds_like.retain_mut(|entry| {
            if term_of(entry).map(key) != Some(wanted.clone()) || !entry.is_object() {
                return true;
            }
            if written || spellings.is_empty() {
                return false;
            }
            entry["soundsLike"] = json!(spellings);
            written = true;
            true
        });
        if !written && !spellings.is_empty() {
            self.sounds_like
                .push(json!({ "term": term, "soundsLike": spellings }));
        }
    }

    pub fn add_replacement(&mut self, from: &str, to: &str) -> Result<()> {
        let trimmed = from.trim();
        if trimmed.is_empty() || chars(trimmed) > MAX_FROM_CHARS {
            return Err(Error::InvalidRequest(format!(
                "a replacement's phrase has 1 to {MAX_FROM_CHARS} characters"
            )));
        }
        if chars(to.trim()) > MAX_TO_CHARS {
            return Err(Error::InvalidRequest(format!(
                "a replacement types at most {MAX_TO_CHARS} characters"
            )));
        }
        let wanted = trimmed.to_lowercase();
        if let Some(entry) = self.replacements.iter_mut().find(|entry| {
            entry
                .get("from")
                .and_then(Value::as_str)
                .map(|from| from.trim().to_lowercase())
                == Some(wanted.clone())
        }) {
            entry["to"] = to.into();
            return Ok(());
        }
        if self.vocabulary().replacements.len() >= MAX_REPLACEMENTS {
            return Err(Error::InvalidRequest(format!(
                "there are already {MAX_REPLACEMENTS} replacements"
            )));
        }
        self.replacements.push(json!({ "from": trimmed, "to": to }));
        Ok(())
    }

    pub fn remove_replacement(&mut self, from: &str) -> Result<()> {
        let wanted = from.trim().to_lowercase();
        let before = self.replacements.len();
        self.replacements.retain(|entry| {
            entry
                .get("from")
                .and_then(Value::as_str)
                .map(|from| from.trim().to_lowercase())
                != Some(wanted.clone())
        });
        if self.replacements.len() == before {
            return Err(Error::NotFound(format!(
                "replacement for '{}'",
                from.trim()
            )));
        }
        Ok(())
    }
}

/// Whether adding `new` to `current` would pass the bound, counting each
/// spelling once.
fn too_many_spellings(term: &str, current: &[String], new: &[String]) -> bool {
    let mut seen: Vec<String> = vec![key(term)];
    let mut count = 0;
    for spelling in current.iter().chain(new) {
        let spelling = key(spelling);
        if spelling.is_empty() || seen.contains(&spelling) {
            continue;
        }
        seen.push(spelling);
        count += 1;
    }
    count > MAX_SOUNDS_LIKE
}

/// Each spelling once, never the term itself, within the bounds.
fn clean_spellings<'a>(term: &str, spellings: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = vec![key(term)];
    let mut result = Vec::new();
    for spelling in spellings {
        let cleaned = collapse(spelling);
        let lowered = cleaned.to_lowercase();
        if cleaned.is_empty() || seen.contains(&lowered) || chars(&cleaned) > MAX_TERM_CHARS {
            continue;
        }
        seen.push(lowered);
        result.push(cleaned);
    }
    result.truncate(MAX_SOUNDS_LIKE);
    result
}

/// The command's JSON operation name, and whether it writes.
pub fn operation(command: &VocabularyCommand) -> (&'static str, bool) {
    match command {
        VocabularyCommand::List => ("vocabulary.list", false),
        VocabularyCommand::Add { .. } => ("vocabulary.add", true),
        VocabularyCommand::Remove { .. } => ("vocabulary.remove", true),
        VocabularyCommand::Replacements { command } => match command {
            ReplacementCommand::List => ("vocabulary.replacements.list", false),
            ReplacementCommand::Add { .. } => ("vocabulary.replacements.add", true),
            ReplacementCommand::Remove { .. } => ("vocabulary.replacements.remove", true),
        },
    }
}

/// Applies `command`'s edit to `stored`.
pub fn apply(stored: &mut Stored, command: &VocabularyCommand) -> Result<()> {
    match command {
        VocabularyCommand::List => Ok(()),
        VocabularyCommand::Add { term, sounds_like } => stored.add_term(term, sounds_like),
        VocabularyCommand::Remove { term, sounds_like } => stored.remove_term(term, sounds_like),
        VocabularyCommand::Replacements { command } => match command {
            ReplacementCommand::List => Ok(()),
            ReplacementCommand::Add { from, to } => stored.add_replacement(from, to),
            ReplacementCommand::Remove { from } => stored.remove_replacement(from),
        },
    }
}

/// Reads, edits and writes the lists in one transaction that holds the
/// database's write lock, so an edit in the app can't interleave.
pub async fn edit(db: &anlg_db_core::Db, command: &VocabularyCommand) -> Result<Vocabulary> {
    let failed = |error: sqlx::Error| Error::operation("edit the vocabulary", error.to_string());
    let mut connection = db.pool().acquire().await.map_err(failed)?;
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *connection)
        .await
        .map_err(failed)?;
    let edited = async {
        let mut stored = Stored::load(&mut connection).await?;
        apply(&mut stored, command)?;
        stored.save(&mut connection).await?;
        Ok::<_, Error>(stored.vocabulary())
    }
    .await;
    let end = if edited.is_ok() { "COMMIT" } else { "ROLLBACK" };
    sqlx::query(end)
        .execute(&mut *connection)
        .await
        .map_err(failed)?;
    edited
}

pub async fn read(db: &anlg_db_core::Db) -> Result<Vocabulary> {
    let mut connection = db
        .pool()
        .acquire()
        .await
        .map_err(|error| Error::operation("read the vocabulary", error.to_string()))?;
    Ok(Stored::load(&mut connection).await?.vocabulary())
}

pub fn render(vocabulary: &Vocabulary, replacements_only: bool) -> String {
    let mut lines = Vec::new();
    if !replacements_only {
        if vocabulary.terms.is_empty() {
            lines.push("The Dictionary is empty.".to_string());
        }
        for term in &vocabulary.terms {
            lines.push(if term.sounds_like.is_empty() {
                term.term.clone()
            } else {
                format!(
                    "{}  (misheard as {})",
                    term.term,
                    term.sounds_like.join(", ")
                )
            });
        }
    }
    if replacements_only || !vocabulary.replacements.is_empty() {
        if !replacements_only {
            lines.push(String::new());
            lines.push("Replacements:".into());
        }
        if vocabulary.replacements.is_empty() {
            lines.push("No replacements.".into());
        }
        for replacement in &vocabulary.replacements {
            lines.push(format!("{} -> {}", replacement.from, replacement.to));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> (tempfile::TempDir, anlg_db_core::Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = anlg_db_core::Db::connect_local_plain(&dir.path().join("app.db"))
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        (dir, db)
    }

    fn add(term: &str, sounds_like: &[&str]) -> VocabularyCommand {
        VocabularyCommand::Add {
            term: term.into(),
            sounds_like: sounds_like.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[tokio::test]
    async fn edits_round_trip_in_the_apps_format_and_keep_what_they_do_not_touch() {
        let (_dir, db) = database().await;
        sqlx::query(
            "INSERT INTO app_settings (id, value_json) VALUES
             ('personalization_dictionary_terms', ?),
             ('personalization_dictionary_sounds_like', ?)",
        )
        .bind(json!(r#"["Kubernetes","Librelog"]"#).to_string())
        .bind(
            json!(r#"[{"term":"Librelog","soundsLike":["libre log"],"note":"kept"}]"#).to_string(),
        )
        .execute(db.pool())
        .await
        .unwrap();

        edit(&db, &add("  Next.js ", &["next js", "NEXT JS", "Next.js"]))
            .await
            .unwrap();
        edit(&db, &add("librelog", &["libra log"])).await.unwrap();
        edit(
            &db,
            &VocabularyCommand::Remove {
                term: "kubernetes".into(),
                sounds_like: vec![],
            },
        )
        .await
        .unwrap();
        edit(
            &db,
            &VocabularyCommand::Replacements {
                command: ReplacementCommand::Add {
                    from: "my email".into(),
                    to: "me@example.com".into(),
                },
            },
        )
        .await
        .unwrap();

        let vocabulary = read(&db).await.unwrap();
        assert_eq!(
            vocabulary.terms,
            [
                Term {
                    term: "Librelog".into(),
                    sounds_like: vec!["libre log".into(), "libra log".into()],
                },
                Term {
                    term: "Next.js".into(),
                    sounds_like: vec!["next js".into()],
                },
            ]
        );
        assert_eq!(vocabulary.replacements[0].to, "me@example.com");

        let stored = |id: &'static str| {
            let pool = db.pool().clone();
            async move {
                let value: String =
                    sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
                        .bind(id)
                        .fetch_one(&pool)
                        .await
                        .unwrap();
                serde_json::from_str::<Value>(
                    serde_json::from_str::<String>(&value).unwrap().as_str(),
                )
                .unwrap()
            }
        };
        assert_eq!(stored(TERMS).await, json!(["Librelog", "Next.js"]));
        assert_eq!(
            stored(SOUNDS_LIKE).await,
            json!([
                {"term": "Librelog", "soundsLike": ["libre log", "libra log"], "note": "kept"},
                {"term": "Next.js", "soundsLike": ["next js"]},
            ])
        );

        edit(
            &db,
            &VocabularyCommand::Remove {
                term: "Next.js".into(),
                sounds_like: vec!["Next JS".into()],
            },
        )
        .await
        .unwrap();
        assert_eq!(
            read(&db).await.unwrap().terms[1].sounds_like,
            Vec::<String>::new()
        );
    }

    #[tokio::test]
    async fn edits_past_the_apps_bounds_are_refused_and_change_nothing() {
        let (_dir, db) = database().await;
        assert!(edit(&db, &add(&"x".repeat(65), &[])).await.is_err());
        let many: Vec<String> = (0..17).map(|i| format!("spelling {i}")).collect();
        let error = edit(
            &db,
            &VocabularyCommand::Add {
                term: "Librelog".into(),
                sounds_like: many,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("16"));
        assert_eq!(read(&db).await.unwrap(), Vocabulary::default());
        assert_eq!(
            edit(
                &db,
                &VocabularyCommand::Remove {
                    term: "missing".into(),
                    sounds_like: vec![],
                },
            )
            .await
            .unwrap_err()
            .code(),
            "not_found"
        );
    }
}
