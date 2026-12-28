use std::collections::{BTreeSet, HashMap, HashSet};

use anlg_summary::{Source, Sources, strip_markers};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use uuid::Uuid;

use crate::transaction_utils::js_iso8601_timestamp;

const FROM_SUMMARY: &str = "meeting_summary";
const SELF_ALIASES: &[&str] = &["me", "i", "you", "myself", "eu", "você"];

pub const ACTION_ITEMS_PROMPT: &str = r#"You list the action items of a meeting from its summary.

- An action item is a task someone agreed to do after the meeting. Leave out decisions, topics and things already done.
- Write each item as one short imperative sentence in the summary's language, without the owner's name.
- owner: the person responsible, written exactly as in the participant list, "me" for the note's owner, or null when nobody is named.
- due: the due date as YYYY-MM-DD only when the summary states one; resolve relative dates against the meeting date. Otherwise null.
- sources: the source ids such as "s4" that end the item's line in the summary, or [].
- addressed: the ids of previous open items this meeting completed or settled. Leave the others out.
- Return an empty list when there are no action items.

Answer with this JSON object only, without a code block or any other text:
{"items":[{"text":"...","owner":"..." or null,"due":"YYYY-MM-DD" or null,"sources":["s4"]}],"addressed":["p1"]}"#;

/// Someone an action item can belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub human_id: String,
    pub name: String,
    /// The person whose note it is.
    pub is_self: bool,
}

/// An action item that the meeting before left open. `label` is what the model calls it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenItem {
    pub label: String,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionItem {
    pub text: String,
    pub owner_name: String,
    pub owner_human_id: String,
    pub due_at: String,
    pub source_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionItems {
    pub items: Vec<ActionItem>,
    /// The ids of the open items that this meeting settled.
    pub settled: Vec<String>,
}

pub fn action_items_request(
    summary: &str,
    meeting_date: &str,
    owners: &[Owner],
    open: &[OpenItem],
) -> String {
    let participants: Vec<String> = owners
        .iter()
        .map(|owner| match (owner.is_self, owner.name.as_str()) {
            (true, "") => "me (me)".into(),
            (true, name) => format!("{name} (me)"),
            (false, name) => name.into(),
        })
        .collect();
    let open: Vec<Value> = open
        .iter()
        .map(|item| json!({ "id": item.label, "text": item.text }))
        .collect();
    json!({
        "meeting_date": meeting_date,
        "participants": participants,
        "previous_open_items": open,
        "summary": summary,
    })
    .to_string()
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    items: Vec<AnsweredItem>,
    #[serde(default)]
    addressed: Vec<String>,
}

#[derive(Deserialize)]
struct AnsweredItem {
    #[serde(default)]
    text: String,
    owner: Option<String>,
    due: Option<String>,
    #[serde(default)]
    sources: Vec<String>,
}

/// Reads the model's answer without empty and repeated items, impossible dates and unknown ids.
/// `None` when it is not the object that was asked for.
pub fn read_action_items(
    answer: &str,
    owners: &[Owner],
    open: &[OpenItem],
    sources: &Sources,
) -> Option<ActionItems> {
    let object = answer.get(answer.find('{')?..=answer.rfind('}')?)?;
    let answer: Answer = serde_json::from_str(object).ok()?;
    let mut seen = HashSet::new();
    let items = answer
        .items
        .into_iter()
        .filter_map(|item| {
            let text = one_line(&strip_markers(&item.text));
            let key = key_of(&text);
            if key.is_empty() || !seen.insert(key) {
                return None;
            }
            let (owner_name, owner_human_id) =
                resolve_owner(item.owner.as_deref().unwrap_or_default(), owners);
            Some(ActionItem {
                text,
                owner_name,
                owner_human_id,
                due_at: due_date(item.due.as_deref().unwrap_or_default()),
                source_ms: item
                    .sources
                    .iter()
                    .find_map(|id| said_at(id.trim().trim_matches(['[', ']']).trim(), sources)),
            })
        })
        .collect();
    let settled = open
        .iter()
        .filter(|item| answer.addressed.contains(&item.label))
        .map(|item| item.id.clone())
        .collect();
    Some(ActionItems { items, settled })
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn resolve_owner(name: &str, owners: &[Owner]) -> (String, String) {
    let name = one_line(name);
    let bare = name
        .to_lowercase()
        .strip_suffix("(me)")
        .map(|_| name[..name.len() - "(me)".len()].trim().to_owned());
    let says_self = bare.is_some();
    let name = bare.unwrap_or(name);
    if name.is_empty() {
        return Default::default();
    }
    let lower = name.to_lowercase();
    let found = |owner: &Owner| (owner.name.clone(), owner.human_id.clone());
    if (says_self || SELF_ALIASES.contains(&&*lower))
        && let Some(owner) = owners.iter().find(|owner| owner.is_self)
    {
        return found(owner);
    }
    let only = |matches: &dyn Fn(&str) -> bool| {
        let mut named = owners
            .iter()
            .filter(|owner| matches(&owner.name.to_lowercase()));
        named.next().filter(|_| named.next().is_none())
    };
    only(&|full| full == lower)
        .or_else(|| only(&|full| full.split(' ').next() == Some(&*lower)))
        .map(found)
        .unwrap_or((name, String::new()))
}

fn due_date(text: &str) -> String {
    let text = text.trim();
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .map(|date| date.format("%Y-%m-%d").to_string())
        .ok()
        .filter(|date| date == text)
        .unwrap_or_default()
}

fn said_at(id: &str, sources: &Sources) -> Option<i64> {
    match sources.get(id)? {
        Source::Transcript { start_ms, .. } => *start_ms,
        Source::Note => None,
    }
}

/// What two items have in common when they say the same.
fn key_of(text: &str) -> String {
    let letters: String = text
        .nfkd()
        .filter(|letter| !is_combining_mark(*letter))
        .flat_map(char::to_lowercase)
        .map(|letter| {
            if letter.is_alphanumeric() {
                letter
            } else {
                ' '
            }
        })
        .collect();
    one_line(&letters)
}

struct Stored {
    id: String,
    done: bool,
    edited: bool,
    deleted: bool,
    keys: BTreeSet<String>,
}

enum Change<'a> {
    Insert(&'a ActionItem, usize),
    Update(&'a str, &'a ActionItem, usize),
    Remove(&'a str),
}

/// Matches the items to the stored ones by their text, so that a new summary doubles nothing and
/// keeps what the person finished, changed or deleted.
fn plan<'a>(stored: &'a [Stored], items: &'a [ActionItem]) -> Vec<Change<'a>> {
    let mut by_key: HashMap<&str, Vec<&Stored>> = HashMap::new();
    for item in stored {
        for key in item.keys.iter().filter(|key| !key.is_empty()) {
            by_key.entry(key).or_default().push(item);
        }
    }
    let mut matched = HashSet::new();
    let mut changes = Vec::new();
    for (order, item) in items.iter().enumerate() {
        let known = by_key
            .get(&*key_of(&item.text))
            .and_then(|known| known.iter().find(|known| !matched.contains(&*known.id)));
        match known {
            None => changes.push(Change::Insert(item, order)),
            Some(known) => {
                matched.insert(&*known.id);
                if !known.deleted && !known.edited {
                    changes.push(Change::Update(&known.id, item, order));
                }
            }
        }
    }
    let gone = stored
        .iter()
        .filter(|item| !matched.contains(&*item.id) && !item.deleted && !item.edited && !item.done);
    changes.extend(gone.map(|item| Change::Remove(&item.id)));
    changes
}

pub async fn save_action_items(
    pool: &SqlitePool,
    session_id: &str,
    found: &ActionItems,
) -> Result<(), sqlx::Error> {
    let now = js_iso8601_timestamp();
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let rows: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, status, text, metadata_json, deleted_at FROM action_items
         WHERE source_type = ? AND source_id = ?",
    )
    .bind(FROM_SUMMARY)
    .bind(session_id)
    .fetch_all(&mut *transaction)
    .await?;
    let stored: Vec<Stored> = rows
        .into_iter()
        .map(|(id, status, text, metadata, deleted)| {
            let metadata: Value = serde_json::from_str(&metadata).unwrap_or_default();
            let written = metadata["extracted_text"].as_str().unwrap_or(&text);
            Stored {
                id,
                done: status == "done",
                edited: metadata["edited"] == true,
                deleted: deleted.is_some(),
                keys: [key_of(written), key_of(&text)].into(),
            }
        })
        .collect();

    for change in plan(&stored, &found.items) {
        match change {
            Change::Insert(item, order) => sqlx::query(
                "INSERT INTO action_items (
                       id, workspace_id, session_id, source_type, source_id, source_order,
                       assignee_human_id, assignee_name, status, text, body_json, due_at,
                       source_ms, created_by, updated_by, metadata_json, created_at, updated_at)
                     SELECT ?1, workspace_id, id, ?2, id, ?3, ?4, ?5, 'todo', ?6, '{}', ?7, ?8,
                       owner_user_id, owner_user_id, ?9, ?10, ?10
                     FROM sessions WHERE id = ?11 AND deleted_at IS NULL",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(FROM_SUMMARY)
            .bind(order as i64)
            .bind(&item.owner_human_id)
            .bind(&item.owner_name)
            .bind(&item.text)
            .bind(&item.due_at)
            .bind(item.source_ms)
            .bind(json!({ "extracted_text": item.text }).to_string())
            .bind(&now)
            .bind(session_id),
            Change::Update(id, item, order) => sqlx::query(
                "UPDATE action_items
                 SET source_order = ?1, assignee_human_id = ?2, assignee_name = ?3, text = ?4,
                   due_at = ?5, source_ms = ?6, updated_at = ?7,
                   metadata_json = json_set(
                     CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
                     '$.extracted_text', ?4)
                 WHERE id = ?8",
            )
            .bind(order as i64)
            .bind(&item.owner_human_id)
            .bind(&item.owner_name)
            .bind(&item.text)
            .bind(&item.due_at)
            .bind(item.source_ms)
            .bind(&now)
            .bind(id),
            Change::Remove(id) => sqlx::query(
                "UPDATE action_items SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
            )
            .bind(&now)
            .bind(id),
        }
        .execute(&mut *transaction)
        .await?;
    }
    for id in &found.settled {
        sqlx::query(
            "UPDATE action_items
             SET status = 'done', completed_at = ?1, updated_at = ?1,
               metadata_json = json_set(
                 CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
                 '$.closed_by', ?2)
             WHERE id = ?3 AND status <> 'done' AND deleted_at IS NULL",
        )
        .bind(&now)
        .bind(session_id)
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

#[cfg(test)]
mod tests {
    use anlg_db_core::Db;

    use super::*;

    fn owners() -> Vec<Owner> {
        [
            ("me", "Rui Costa", true),
            ("ana", "Ana Lima", false),
            ("bea", "Bea Reis", false),
        ]
        .map(|(id, name, is_self)| Owner {
            human_id: id.into(),
            name: name.into(),
            is_self,
        })
        .into()
    }

    fn item(text: &str) -> ActionItem {
        ActionItem {
            text: text.into(),
            owner_name: String::new(),
            owner_human_id: String::new(),
            due_at: String::new(),
            source_ms: None,
        }
    }

    #[test]
    fn an_answer_is_cleaned_before_it_is_used() {
        let sources = Sources::from([(
            "s4".into(),
            Source::Transcript {
                start_ms: Some(4000),
                excerpt: String::new(),
            },
        )]);
        let open = [OpenItem {
            label: "p1".into(),
            id: "old".into(),
            text: "Book a room".into(),
        }];
        let answer = json!({
            "items": [
                { "text": "Send the  plan [s4]", "owner": "ana", "due": "2026-02-30", "sources": ["note", "[s4]"] },
                { "text": "send the plan.", "owner": null, "due": null, "sources": [] },
                { "text": " ", "owner": null, "due": null, "sources": [] },
                { "text": "Review it", "owner": "Você", "due": "2026-03-02", "sources": ["s9"] },
                { "text": "Pay", "owner": "Rui (me)", "due": null, "sources": [] },
                { "text": "Call", "owner": "Zoe", "due": null, "sources": [] },
            ],
            "addressed": ["p1", "p7"],
        });
        let found = read_action_items(
            &format!("```json\n{answer}\n```"),
            &owners(),
            &open,
            &sources,
        )
        .unwrap();
        assert_eq!(found.settled, ["old"]);
        let read: Vec<_> = found
            .items
            .iter()
            .map(|item| {
                (
                    &*item.text,
                    &*item.owner_human_id,
                    &*item.due_at,
                    item.source_ms,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("Send the plan", "ana", "", Some(4000)),
                ("Review it", "me", "2026-03-02", None),
                ("Pay", "me", "", None),
                ("Call", "", "", None),
            ]
        );
        assert_eq!(found.items[3].owner_name, "Zoe");
        assert_eq!(
            read_action_items("I can't.", &owners(), &open, &sources),
            None
        );
    }

    #[tokio::test]
    async fn a_new_summary_keeps_what_the_person_did_with_the_tasks() {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO sessions (id, owner_user_id) VALUES ('note', 'me')")
            .execute(db.pool())
            .await
            .unwrap();
        let save = async |texts: &[&str], settled: &[&str]| {
            let found = ActionItems {
                items: texts.iter().copied().map(item).collect(),
                settled: settled.iter().map(|id| (*id).to_owned()).collect(),
            };
            save_action_items(db.pool(), "note", &found).await.unwrap();
        };
        let shown = async || -> Vec<(String, String)> {
            sqlx::query_as(
                "SELECT text, status FROM action_items WHERE deleted_at IS NULL ORDER BY text",
            )
            .fetch_all(db.pool())
            .await
            .unwrap()
        };
        save(&["Call", "Pay", "Plan", "Ship"], &[]).await;
        for change in [
            "UPDATE action_items SET status = 'done' WHERE text = 'Call'",
            "UPDATE action_items SET deleted_at = 'x' WHERE text = 'Pay'",
            "UPDATE action_items SET text = 'Plan more',
               metadata_json = json_set(metadata_json, '$.edited', json('true'))
             WHERE text = 'Plan'",
        ] {
            sqlx::query(change).execute(db.pool()).await.unwrap();
        }
        save(&["Pay!", "Plan", "New"], &[]).await;
        let row = |text: &str, status: &str| (text.to_owned(), status.to_owned());
        let expected = [
            row("Call", "done"),
            row("New", "todo"),
            row("Plan more", "todo"),
        ];
        assert_eq!(shown().await, expected);

        let id: String = sqlx::query_scalar("SELECT id FROM action_items WHERE text = 'New'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        save(&["New"], &[&id]).await;
        assert!(shown().await.contains(&row("New", "done")));
    }
}
