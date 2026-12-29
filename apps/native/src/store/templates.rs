use std::{collections::HashMap, path::Path};

use anlg_db_core::Db;
use anlg_template_app::{EditableTemplate, EnhanceSystem, Template as Prompt, template_source};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{folders, set_setting, setting};
use crate::ui::template_icon::{TEMPLATE_ICONS, color_of};

const DEFAULT: &str = "selected_template_id";
const FORMAT: &str = "auto_summary_prompt";
const FILE_FORMAT: &str = "librelog-summary-template";
const FILE_VERSION: f64 = 1.;
const MAX_FILE: u64 = 256 * 1024;
const MAX_SECTIONS: usize = 50;
const MAX_FILE_NAME: usize = 80;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TemplateIcon {
    Icon { value: String, color: String },
    Emoji { value: String },
}

impl Default for TemplateIcon {
    fn default() -> Self {
        Self::Icon {
            value: "notebook-tabs".into(),
            color: "#808080".into(),
        }
    }
}

impl TemplateIcon {
    /// The icon when both apps can show it, or the usual one.
    fn parse(value: Value) -> Self {
        Self::known(value).unwrap_or_default()
    }

    pub(super) fn known(value: Value) -> Option<Self> {
        let known = |icon: &Self| match icon {
            Self::Icon { value, color } => {
                color_of(color).is_some() && TEMPLATE_ICONS.iter().any(|(name, _)| name == value)
            }
            Self::Emoji { value } => !value.trim().is_empty(),
        };
        serde_json::from_value(value).ok().filter(known)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    #[serde(default)]
    pub description: String,
}

/// What a template says, which is what a file of it has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateText {
    pub title: String,
    pub description: String,
    pub category: Option<String>,
    pub icon: TemplateIcon,
    /// Who the summary is for.
    pub targets: Vec<String>,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Template {
    pub id: String,
    pub text: TemplateText,
    pub pin: Option<i64>,
    /// The folders whose notes use it.
    pub folders: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Templates {
    pub list: Vec<Template>,
    /// Empty when it is the automatic format.
    pub default: String,
    /// The automatic format, when the person changed it.
    pub format: String,
}

pub async fn load_templates(db: &Db) -> anyhow::Result<Templates> {
    let filed: Vec<(String, String)> = sqlx::query_as(
        "SELECT item_id, folder_path FROM item_folders WHERE item_type = 'template'
         ORDER BY folder_path",
    )
    .fetch_all(db.pool())
    .await?;
    let mut in_folders: HashMap<String, Vec<String>> = HashMap::new();
    for (id, path) in filed {
        in_folders.entry(id).or_default().push(path);
    }
    let list = anlg_db_app::list_templates(db.pool())
        .await?
        .into_iter()
        .map(|row| Template {
            text: TemplateText {
                title: row.title,
                description: row.description,
                category: row.category,
                icon: TemplateIcon::parse(json(&row.icon_json)),
                targets: targets(row.targets_json.as_deref().map(json).unwrap_or_default()),
                sections: sections(json(&row.sections_json)),
            },
            pin: row.pinned.then(|| row.pin_order.unwrap_or(i64::MAX)),
            folders: in_folders.remove(&row.id).unwrap_or_default(),
            id: row.id,
        })
        .collect();
    let text = |value: Option<Value>| {
        value
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    Ok(Templates {
        list,
        default: text(setting(db, DEFAULT).await?),
        format: text(setting(db, FORMAT).await?),
    })
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_default()
}

/// Older versions kept one audience as a text of its own.
fn targets(value: Value) -> Vec<String> {
    let list = match value {
        Value::Array(list) => list,
        other => vec![other],
    };
    list.iter()
        .filter_map(Value::as_str)
        .map(|target| target.trim().to_owned())
        .filter(|target| !target.is_empty())
        .collect()
}

/// And a section as its title alone.
fn sections(value: Value) -> Vec<Section> {
    let Value::Array(list) = value else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|section| match section {
            Value::String(title) => Some(Section {
                title,
                description: String::new(),
            }),
            section => serde_json::from_value(section).ok(),
        })
        .collect()
}

/// The columns of a template's text, for a statement that starts with them.
fn columns(text: &TemplateText) -> anyhow::Result<[Option<String>; 6]> {
    let sections: Vec<_> = text
        .sections
        .iter()
        .map(|section| Section {
            title: section.title.trim().to_owned(),
            description: section.description.clone(),
        })
        .collect();
    let targets = (!text.targets.is_empty())
        .then(|| serde_json::to_string(&text.targets))
        .transpose()?;
    Ok([
        Some(text.title.clone()),
        Some(text.description.clone()),
        text.category.clone(),
        Some(serde_json::to_string(&text.icon)?),
        targets,
        Some(serde_json::to_string(&sections)?),
    ])
}

pub async fn create_template(db: &Db, text: &TemplateText) -> anyhow::Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut insert = sqlx::query(
        "INSERT INTO templates
           (title, description, category, icon_json, targets_json, sections_json, id, pinned)
         VALUES (?, ?, ?, ?, ?, ?, ?, 0)",
    );
    for column in columns(text)? {
        insert = insert.bind(column);
    }
    insert.bind(&id).execute(db.pool()).await?;
    Ok(id)
}

pub async fn save_template(db: &Db, id: &str, text: &TemplateText) -> anyhow::Result<()> {
    let mut update = sqlx::query(
        "UPDATE templates SET
           title = ?, description = ?, category = ?, icon_json = ?, targets_json = ?,
           sections_json = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    );
    for column in columns(text)? {
        update = update.bind(column);
    }
    update.bind(id).execute(db.pool()).await?;
    Ok(())
}

pub async fn delete_template(db: &Db, id: &str) -> anyhow::Result<()> {
    anlg_db_app::delete_template(db.pool(), id).await?;
    Ok(())
}

/// Leaves the date of the template alone, which says when its text changed.
pub async fn toggle_favorite(db: &Db, id: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE templates SET
           pin_order = CASE WHEN pinned = 1 THEN 0 ELSE (
             SELECT COALESCE(MAX(other.pin_order), 0) + 1 FROM templates AS other
             WHERE other.id <> templates.id) END,
           pinned = 1 - pinned
         WHERE id = ?",
    )
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// An empty id stands for the automatic format.
pub async fn set_default_template(db: &Db, id: &str) -> anyhow::Result<()> {
    set_setting(db, DEFAULT, id.into()).await
}

pub async fn add_template_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let path = folders::ensure(&mut transaction, path).await?;
    anlg_db_app::file_item_in_folder(&mut transaction, "template", id, &path).await?;
    transaction.commit().await?;
    folders::tell(db);
    Ok(())
}

pub async fn remove_template_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM item_folders
         WHERE item_type = 'template' AND item_id = ? AND folder_path = ?",
    )
    .bind(id)
    .bind(path)
    .execute(db.pool())
    .await?;
    folders::tell(db);
    Ok(())
}

/// What the automatic format is when nobody changed it.
pub fn default_format() -> &'static str {
    template_source(EditableTemplate::EnhanceFormat).trim()
}

/// Stores the automatic format after trying it, so that a summary never finds
/// one that doesn't work. The usual one is stored as nothing.
pub async fn save_format(db: &Db, format: &str) -> anyhow::Result<()> {
    let format = format.replace("\r\n", "\n");
    let format = match format.trim() {
        same if same == default_format().replace("\r\n", "\n") => "",
        other => other,
    };
    anlg_template_app::render(Prompt::EnhanceSystem(EnhanceSystem {
        language: Some("en".into()),
        format_override: format.to_owned(),
    }))?;
    set_setting(db, FORMAT, format.into()).await
}

#[derive(Serialize)]
struct TemplateFile<'a> {
    format: &'a str,
    version: u8,
    title: &'a str,
    description: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'a str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    targets: &'a [String],
    icon: &'a TemplateIcon,
    sections: &'a [Section],
}

/// A template as the file both apps import.
pub fn export_template(text: &TemplateText, file: &Path) -> anyhow::Result<()> {
    let content = serde_json::to_string_pretty(&TemplateFile {
        format: FILE_FORMAT,
        version: 1,
        title: &text.title,
        description: &text.description,
        category: text.category.as_deref(),
        targets: &text.targets,
        icon: &text.icon,
        sections: &text.sections,
    })?;
    std::fs::write(file, format!("{content}\n"))?;
    Ok(())
}

pub fn template_file_name(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|letter| {
            if letter.is_control() || r#"\/:*?"<>|"#.contains(letter) {
                ' '
            } else {
                letter
            }
        })
        .collect();
    let name: String = clean
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_FILE_NAME)
        .collect();
    let name = if name.is_empty() { "Template" } else { &name };
    format!("{name}.json")
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ImportError {
    #[error("the file is too large")]
    TooLarge,
    #[error("the file is not a template")]
    NotTemplate,
    #[error("a newer version made the file")]
    Newer,
    #[error("{0}")]
    Failed(String),
}

/// Adds the template of a file, numbering its title when another has it.
pub async fn import_template(db: &Db, file: &Path) -> Result<String, ImportError> {
    let failed = |error: String| ImportError::Failed(error);
    let size = std::fs::metadata(file).map_err(|error| failed(error.to_string()))?;
    if size.len() > MAX_FILE {
        return Err(ImportError::TooLarge);
    }
    let content = std::fs::read(file).map_err(|error| failed(error.to_string()))?;
    let content = String::from_utf8(content).map_err(|_| ImportError::NotTemplate)?;
    let mut text = parse_file(&content)?;
    let taken: Vec<String> = sqlx::query_scalar("SELECT title FROM templates")
        .fetch_all(db.pool())
        .await
        .map_err(|error| failed(error.to_string()))?;
    text.title = unique_title(&text.title, &taken);
    create_template(db, &text)
        .await
        .map_err(|error| failed(error.to_string()))
}

fn parse_file(content: &str) -> Result<TemplateText, ImportError> {
    #[derive(Deserialize)]
    struct Parsed {
        title: String,
        #[serde(default)]
        description: String,
        category: Option<String>,
        #[serde(default)]
        targets: Vec<String>,
        #[serde(default)]
        icon: Value,
        sections: Vec<Section>,
    }
    let not_template = |_| ImportError::NotTemplate;
    let content = content.trim_start_matches('\u{feff}');
    let value: Value = serde_json::from_str(content).map_err(not_template)?;
    let version = value["version"].as_f64().unwrap_or_default();
    if value["format"] != FILE_FORMAT || version < 1. {
        return Err(ImportError::NotTemplate);
    }
    if version > FILE_VERSION {
        return Err(ImportError::Newer);
    }
    let parsed: Parsed = serde_json::from_value(value).map_err(not_template)?;
    let trimmed = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    let sections: Option<Vec<_>> = parsed
        .sections
        .into_iter()
        .map(|section| {
            Some(Section {
                title: trimmed(&section.title)?,
                description: section.description,
            })
        })
        .collect();
    Ok(TemplateText {
        title: trimmed(&parsed.title).ok_or(ImportError::NotTemplate)?,
        description: parsed.description,
        category: parsed.category.as_deref().and_then(trimmed),
        icon: TemplateIcon::parse(parsed.icon),
        targets: parsed
            .targets
            .iter()
            .filter_map(|target| trimmed(target))
            .collect(),
        sections: sections
            .filter(|sections| sections.len() <= MAX_SECTIONS)
            .ok_or(ImportError::NotTemplate)?,
    })
}

fn unique_title(title: &str, taken: &[String]) -> String {
    let free = |title: &str| {
        !taken
            .iter()
            .any(|other| other.trim().to_lowercase() == title.trim().to_lowercase())
    };
    if free(title) {
        return title.to_owned();
    }
    (2..)
        .map(|number| format!("{title} ({number})"))
        .find(|title| free(title))
        .unwrap_or_else(|| title.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn text() -> TemplateText {
        TemplateText {
            title: "Weekly: team".into(),
            description: "For the team".into(),
            category: Some("Work".into()),
            icon: TemplateIcon::Emoji {
                value: "🎉".into()
            },
            targets: vec!["Managers".into()],
            sections: vec![Section {
                title: "Decisions".into(),
                description: "What was decided".into(),
            }],
        }
    }

    #[test]
    fn a_template_is_kept_favored_filed_and_taken_to_a_file_and_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let file = folder.path().join(template_file_name(&text().title));
        assert!(file.ends_with("Weekly team.json"));
        store.block_on(|db| async move {
            let id = create_template(&db, &TemplateText::default())
                .await
                .unwrap();
            save_template(&db, &id, &text()).await.unwrap();
            toggle_favorite(&db, &id).await.unwrap();
            add_template_folder(&db, &id, "work/team").await.unwrap();
            set_default_template(&db, &id).await.unwrap();
            let templates = load_templates(&db).await.unwrap();
            assert_eq!(templates.default, id);
            let kept = templates.list.iter().find(|template| template.id == id);
            assert_eq!(
                kept,
                Some(&Template {
                    id: id.clone(),
                    text: text(),
                    pin: Some(1),
                    folders: vec!["work/team".into()],
                })
            );

            export_template(&text(), &file).unwrap();
            let copy = import_template(&db, &file).await.unwrap();
            remove_template_folder(&db, &id, "work/team").await.unwrap();
            delete_template(&db, &id).await.unwrap();
            let templates = load_templates(&db).await.unwrap();
            assert!(templates.list.iter().all(|template| template.id != id));
            let copy = templates.list.iter().find(|template| template.id == copy);
            let copy = &copy.unwrap().text;
            assert_eq!(copy.title, "Weekly: team (2)");
            assert_eq!(copy.sections, text().sections);
        });
    }

    #[test]
    fn only_a_format_that_works_is_stored() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let stored = async || load_templates(&db).await.unwrap().format;
            save_format(&db, "Three lines in {{ language }}.")
                .await
                .unwrap();
            assert_eq!(stored().await, "Three lines in {{ language }}.");
            assert!(save_format(&db, "{{ who }}").await.is_err());
            assert!(save_format(&db, "{% if %}").await.is_err());
            save_format(&db, default_format()).await.unwrap();
            assert_eq!(stored().await, "");
        });
    }

    #[test]
    fn what_is_not_a_template_is_refused() {
        let file = |change: &str| {
            let base = r#"{"format":"librelog-summary-template","version":1,"title":"A","sections":[{"title":"B"}]}"#;
            parse_file(&base.replace(
                change.split('>').next().unwrap(),
                change.split('>').nth(1).unwrap_or(""),
            ))
        };
        assert!(file("none").is_ok());
        assert_eq!(file("\"version\":1>\"version\":2"), Err(ImportError::Newer));
        assert_eq!(file("librelog->other-"), Err(ImportError::NotTemplate));
        assert_eq!(file("\"A\">\" \""), Err(ImportError::NotTemplate));
        assert_eq!(file("{\"title\":\"B\"}>3"), Err(ImportError::NotTemplate));
        assert_eq!(parse_file("no"), Err(ImportError::NotTemplate));
    }

    #[test]
    fn what_older_versions_stored_is_read() {
        assert_eq!(targets(json(r#"" Team ""#)), ["Team"]);
        assert_eq!(sections(json(r#"["Next",{"title":"Done"},3]"#)).len(), 2);
        let icon = |text| TemplateIcon::parse(json(text));
        assert_eq!(icon("no"), TemplateIcon::default());
        let unknown = r##"{"type":"icon","value":"nothing","color":"#000000"}"##;
        assert_eq!(icon(unknown), TemplateIcon::default());
        let known = r##"{"type":"icon","value":"rocket","color":"#112233"}"##;
        assert_ne!(icon(known), TemplateIcon::default());
    }
}
