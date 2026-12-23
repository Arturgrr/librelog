use std::io::Read;
use std::path::Path;

use anlg_agent_access::{CreateNoteInput, MeetingListItem};

use crate::cli::{NoteCommand, RequiredNoteBody};
use crate::{Error, Result};

pub enum Written {
    Note(Box<MeetingListItem>),
    Folder(anlg_agent_access::CreatedFolder),
    LiveNote(anlg_agent_access::LiveNote),
    LiveItem(anlg_agent_access::LiveItem),
    LiveMeeting(Box<anlg_agent_access::LiveMeeting>),
}

pub fn operation(command: &NoteCommand) -> &'static str {
    match command {
        NoteCommand::Create { .. } => "notes.create",
        NoteCommand::Append { .. } => "notes.append",
        NoteCommand::Rename { .. } => "notes.rename",
        NoteCommand::Move { .. } => "notes.move",
        NoteCommand::CreateFolder { .. } => "notes.create_folder",
        NoteCommand::Live { .. } => "notes.live",
        NoteCommand::Propose { .. } => "notes.propose",
        NoteCommand::LiveDocument { .. } => "notes.live_document",
    }
}

fn read_body(body: Option<String>, file: Option<&Path>) -> Result<Option<String>> {
    let Some(file) = file else {
        return Ok(body);
    };
    let failed = |error: std::io::Error| {
        Error::InvalidRequest(format!("could not read {}: {error}", file.display()))
    };
    if file == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map_err(failed)?;
        return Ok(Some(text));
    }
    std::fs::read_to_string(file).map(Some).map_err(failed)
}

pub async fn write(db: &anlg_db_core::Db, command: NoteCommand) -> Result<Written> {
    let pool = db.pool();
    Ok(match command {
        NoteCommand::Create {
            title,
            body,
            folder,
        } => Written::Note(Box::new(
            anlg_agent_access::create_note(
                pool,
                CreateNoteInput {
                    title,
                    markdown: read_body(body.body, body.body_file.as_deref())?,
                    folder_path: folder,
                },
            )
            .await?,
        )),
        NoteCommand::Append {
            id,
            body: RequiredNoteBody { body, body_file },
        } => {
            let markdown = read_body(body, body_file.as_deref())?.unwrap_or_default();
            Written::Note(Box::new(
                anlg_agent_access::append_to_note(pool, &id, &markdown).await?,
            ))
        }
        NoteCommand::Rename { id, title } => Written::Note(Box::new(
            anlg_agent_access::rename_note(pool, &id, &title).await?,
        )),
        NoteCommand::Move { id, folder } => Written::Note(Box::new(
            anlg_agent_access::move_note(pool, &id, folder.as_deref().unwrap_or_default()).await?,
        )),
        NoteCommand::CreateFolder { path } => {
            Written::Folder(anlg_agent_access::create_folder(pool, &path).await?)
        }
        NoteCommand::Live { text, author } => Written::LiveNote(
            anlg_agent_access::add_live_note(
                pool,
                anlg_agent_access::LiveNoteInput { text, author },
            )
            .await?,
        ),
        NoteCommand::Propose { text, kind, author } => Written::LiveItem(
            anlg_agent_access::propose_live_item(
                pool,
                anlg_agent_access::ProposeLiveItemInput {
                    kind: Some(kind.into()),
                    text,
                    author,
                },
            )
            .await?,
        ),
        NoteCommand::LiveDocument { after } => Written::LiveMeeting(Box::new(
            anlg_agent_access::live_meeting(
                pool,
                anlg_agent_access::LiveMeetingInput { after_ms: after },
            )
            .await?,
        )),
    })
}

fn live_document(live: &anlg_agent_access::LiveMeeting) -> String {
    let title = if live.title.trim().is_empty() {
        "Untitled meeting"
    } else {
        live.title.trim()
    };
    let mut text = format!("# {title}\n\n## Note\n\n{}\n", live.note.trim());
    if !live.items.is_empty() {
        text.push_str("\n## Proposed by agents\n\n");
        for item in &live.items {
            text.push_str(&format!(
                "{} ({}{})\n",
                anlg_agent_access::live_item_markdown(item),
                item.status,
                if item.author.is_empty() {
                    String::new()
                } else {
                    format!(", {}", item.author)
                }
            ));
        }
    }
    text.push_str("\n## Transcript\n\n");
    text.push_str(&anlg_agent_access::render_turns(&live.turns));
    text
}

pub fn render(written: &Written) -> String {
    match written {
        Written::Note(note) => {
            let title = if note.title.is_empty() {
                "Untitled"
            } else {
                &note.title
            };
            match &note.folder_path {
                Some(folder) => format!("{title}  ({folder})  {}", note.id),
                None => format!("{title}  {}", note.id),
            }
        }
        Written::Folder(folder) if folder.created => format!("Created {}", folder.path),
        Written::Folder(folder) => format!("{} already exists", folder.path),
        Written::LiveNote(note) => format!("{}\n  {}", note.markdown, note.meeting_id),
        Written::LiveItem(item) => format!(
            "{}\n  {} ({})",
            anlg_agent_access::live_item_markdown(item),
            item.id,
            item.status
        ),
        Written::LiveMeeting(live) => live_document(live),
    }
}

pub fn to_json(written: &Written) -> Result<serde_json::Value> {
    match written {
        Written::Note(note) => serde_json::to_value(note),
        Written::Folder(folder) => serde_json::to_value(folder),
        Written::LiveNote(note) => serde_json::to_value(note),
        Written::LiveItem(item) => serde_json::to_value(item),
        Written::LiveMeeting(live) => serde_json::to_value(live),
    }
    .map_err(|error| Error::operation("serialize output", error.to_string()))
}
