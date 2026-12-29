use anlg_db_core::Db;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{now, owner};
use crate::assistant::{Message, Role, Topic};

/// A conversation as the list of recent ones shows it.
#[derive(Clone, Debug, PartialEq, sqlx::FromRow)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub created_at: String,
}

/// The conversations of a topic, the archived ones apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chats {
    pub recent: Vec<Chat>,
    pub archived: Vec<Chat>,
}

const MOST_ARCHIVED: usize = 20;

/// The messages say which topic a conversation is about.
fn about(topic: Topic) -> String {
    let says = |topic: &str| {
        format!(
            "EXISTS (SELECT 1 FROM chat_messages AS m
             WHERE m.chat_group_id = g.id AND m.deleted_at IS NULL
               AND CASE WHEN json_valid(m.metadata_json)
                 THEN json_extract(m.metadata_json, '$.chatScope') END = '{topic}')"
        )
    };
    match topic {
        Topic::General => format!("NOT {} AND NOT {}", says("automations"), says("help")),
        topic => says(topic.name()),
    }
}

pub async fn load_chats(db: &Db, topic: Topic, limit: usize) -> anyhow::Result<Chats> {
    let list = |archived: bool, limit: usize| {
        let (is, order) = if archived {
            ("NOT NULL", "archived_at")
        } else {
            ("NULL", "created_at")
        };
        let about = about(topic);
        sqlx::AssertSqlSafe(format!(
            "SELECT g.id, g.title, g.created_at FROM chat_groups AS g
             WHERE g.deleted_at IS NULL AND g.archived_at IS {is} AND {about}
             ORDER BY g.{order} DESC, g.id DESC LIMIT {limit}"
        ))
    };
    Ok(Chats {
        recent: sqlx::query_as(list(false, limit))
            .fetch_all(db.pool())
            .await?,
        archived: sqlx::query_as(list(true, MOST_ARCHIVED))
            .fetch_all(db.pool())
            .await?,
    })
}

pub async fn load_messages(db: &Db, chat: &str) -> anyhow::Result<Vec<Message>> {
    let rows: Vec<(String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, role, content, metadata_json, parts_json, created_at FROM chat_messages
         WHERE chat_group_id = ? AND deleted_at IS NULL
         ORDER BY created_at, id",
    )
    .bind(chat)
    .fetch_all(db.pool())
    .await?;
    let messages =
        rows.into_iter()
            .filter_map(|(id, role, content, metadata, parts, created_at)| {
                let mut metadata: Value = serde_json::from_str(&metadata)
                    .ok()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({}));
                if !metadata["createdAt"].is_number() {
                    let created = chrono::DateTime::parse_from_rfc3339(&created_at).ok();
                    metadata["createdAt"] = json!(created.map(|at| at.timestamp_millis()));
                }
                let message = Message {
                    id,
                    role: Role::read(&role)?,
                    parts: serde_json::from_str(&parts).unwrap_or_default(),
                    metadata,
                };
                let hidden = message.role == Role::Assistant
                    && !message.says_something()
                    && content.trim().is_empty();
                (!hidden).then_some(message)
            });
    Ok(messages.collect())
}

/// Keeps a message, and makes the conversation when it has a `title`, which is
/// for the first message. An answer that is made again takes the place of the
/// one `instead_of` it.
pub async fn save_message(
    db: &Db,
    chat: &str,
    message: &Message,
    title: Option<&str>,
    instead_of: Option<&str>,
) -> anyhow::Result<()> {
    let owner = owner(db).await?;
    let created_at = message.created_at();
    let message = message.clone().without_what_tools_read();
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    if let Some(title) = title {
        sqlx::query(
            "INSERT INTO chat_groups (
               id, workspace_id, owner_user_id, title, created_at, updated_at, deleted_at)
             VALUES (?, '', ?, ?, ?, ?, NULL)
             ON CONFLICT(id) DO UPDATE SET
               owner_user_id = excluded.owner_user_id, title = excluded.title,
               updated_at = excluded.updated_at, deleted_at = NULL",
        )
        .bind(chat)
        .bind(&owner)
        .bind(title)
        .bind(&created_at)
        .bind(now())
        .execute(&mut *write)
        .await?;
    }
    sqlx::query(
        "INSERT INTO chat_messages (
           id, workspace_id, chat_group_id, owner_user_id, role, content,
           metadata_json, parts_json, status, created_at, updated_at, deleted_at)
         VALUES (?, '', ?, ?, ?, ?, ?, ?, 'ready', ?, ?, NULL)
         ON CONFLICT(id) DO UPDATE SET
           chat_group_id = excluded.chat_group_id, owner_user_id = excluded.owner_user_id,
           role = excluded.role, content = excluded.content,
           metadata_json = excluded.metadata_json, parts_json = excluded.parts_json,
           status = excluded.status, updated_at = excluded.updated_at, deleted_at = NULL",
    )
    .bind(&message.id)
    .bind(chat)
    .bind(&owner)
    .bind(message.role.name())
    .bind(message.text())
    .bind(message.metadata.to_string())
    .bind(Value::Array(message.parts.clone()).to_string())
    .bind(created_at)
    .bind(now())
    .execute(&mut *write)
    .await?;
    if let Some(old) = instead_of.filter(|old| *old != message.id) {
        sqlx::query(
            "UPDATE chat_messages SET deleted_at = ?1, updated_at = ?1
             WHERE id = ?2 AND chat_group_id = ?3 AND deleted_at IS NULL",
        )
        .bind(now())
        .bind(old)
        .bind(chat)
        .execute(&mut *write)
        .await?;
    }
    write.commit().await?;
    Ok(())
}

/// Gives a conversation its title, unless it got another one meanwhile.
pub async fn name_chat(db: &Db, chat: &str, from: &str, title: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE chat_groups SET title = ?, updated_at = ?
         WHERE id = ? AND title = ? AND deleted_at IS NULL",
    )
    .bind(title)
    .bind(now())
    .bind(chat)
    .bind(from)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn delete_chat(db: &Db, chat: &str) -> anyhow::Result<()> {
    let now = now();
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    for change in [
        "UPDATE chat_groups SET deleted_at = ?1, updated_at = ?1
         WHERE id = ?2 AND deleted_at IS NULL",
        "UPDATE chat_messages SET deleted_at = ?1, updated_at = ?1
         WHERE chat_group_id = ?2 AND deleted_at IS NULL",
    ] {
        sqlx::query(change)
            .bind(&now)
            .bind(chat)
            .execute(&mut *write)
            .await?;
    }
    write.commit().await?;
    Ok(())
}

pub async fn archive_chat(db: &Db, chat: &str, archived: bool) -> anyhow::Result<()> {
    let now = now();
    sqlx::query(
        "UPDATE chat_groups SET archived_at = ?, updated_at = ?
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(archived.then_some(&now))
    .bind(&now)
    .bind(chat)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// A new conversation with copies of the messages up to `message`.
pub async fn branch_chat(
    db: &Db,
    chat: &str,
    message: &str,
    title: &str,
) -> anyhow::Result<String> {
    let id = Uuid::new_v4().to_string();
    let now = now();
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let made = sqlx::query(
        "INSERT INTO chat_groups (
           id, workspace_id, owner_user_id, title, created_at, updated_at, deleted_at)
         SELECT ?1, workspace_id, owner_user_id, ?2, ?3, ?3, NULL FROM chat_groups
         WHERE id = ?4 AND deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM chat_messages
             WHERE id = ?5 AND chat_group_id = ?4 AND deleted_at IS NULL)",
    )
    .bind(&id)
    .bind(title)
    .bind(&now)
    .bind(chat)
    .bind(message)
    .execute(&mut *write)
    .await?;
    anyhow::ensure!(made.rows_affected() == 1, "the message is gone");
    sqlx::query(
        "INSERT INTO chat_messages (
           id, workspace_id, chat_group_id, owner_user_id, role, content,
           metadata_json, parts_json, status, created_at, updated_at, deleted_at)
         SELECT lower(hex(randomblob(16))), m.workspace_id, ?1, m.owner_user_id, m.role,
           m.content, m.metadata_json, m.parts_json, m.status, m.created_at, ?2, NULL
         FROM chat_messages AS m
         JOIN chat_messages AS target
           ON target.id = ?3 AND target.chat_group_id = m.chat_group_id
         WHERE m.chat_group_id = ?4 AND m.deleted_at IS NULL AND target.deleted_at IS NULL
           AND (m.created_at < target.created_at
             OR (m.created_at = target.created_at AND m.id <= target.id))",
    )
    .bind(&id)
    .bind(&now)
    .bind(message)
    .bind(chat)
    .execute(&mut *write)
    .await?;
    write.commit().await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn message(id: &str, role: Role, at: i64, topic: &str, text: &str) -> Message {
        Message {
            id: id.into(),
            role,
            parts: vec![json!({"type": "text", "text": text})],
            metadata: json!({"createdAt": at, "chatScope": topic}),
        }
    }

    #[test]
    fn a_conversation_is_kept_archived_and_branched() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let asked = message("a", Role::User, 1_000, "general", "Hi?");
            let mut answer = message("b", Role::Assistant, 2_000, "general", "Hello");
            answer.parts.push(json!({
                "type": "tool-search_meetings", "toolCallId": "c", "state": "output-available",
                "input": {}, "output": {"results": [], "contextText": "the whole note"},
            }));
            save_message(&db, "one", &asked, Some("Hi?"), None)
                .await
                .unwrap();
            save_message(&db, "one", &answer, None, None).await.unwrap();
            let kept = load_messages(&db, "one").await.unwrap();
            assert_eq!(kept.len(), 2);
            assert_eq!(kept[1].parts[1]["output"], json!({"results": []}));

            let again = message("d", Role::Assistant, 3_000, "general", "Hello again");
            save_message(&db, "one", &again, None, Some("b"))
                .await
                .unwrap();
            let texts: Vec<_> = load_messages(&db, "one")
                .await
                .unwrap()
                .iter()
                .map(Message::text)
                .collect();
            assert_eq!(texts, ["Hi?", "Hello again"]);

            name_chat(&db, "one", "another", "No").await.unwrap();
            name_chat(&db, "one", "Hi?", "Greeting").await.unwrap();
            let branch = branch_chat(&db, "one", "a", "Greeting (branch)")
                .await
                .unwrap();
            assert_eq!(load_messages(&db, &branch).await.unwrap().len(), 1);

            archive_chat(&db, "one", true).await.unwrap();
            let chats = load_chats(&db, Topic::General, 5).await.unwrap();
            assert_eq!(chats.recent[0].title, "Greeting (branch)");
            assert_eq!(chats.archived[0].title, "Greeting");
            assert_eq!(
                load_chats(&db, Topic::Help, 5).await.unwrap(),
                Chats::default()
            );
        });
    }
}
