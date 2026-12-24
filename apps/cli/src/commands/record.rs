use anlg_agent_access as access;

use crate::cli::RecordCommand;
use crate::local_api::{LocalApi, QUICK_TIMEOUT};
use crate::{Args, Error, Result, db, output};

/// What a request to the recorder did.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct Recording {
    /// False when there was nothing to do, such as pausing what is paused.
    pub changed: bool,
    /// The note being recorded, or the one just stopped.
    pub meeting_id: Option<String>,
}

/// `inactive`, `starting`, `recording` or `finalizing`, and the note it is.
pub async fn phase(api: &LocalApi) -> Result<(String, Option<String>, serde_json::Value)> {
    let answer = api.get_json("/v1/meeting/status").await?;
    let meeting = answer["meeting"].clone();
    Ok((
        meeting["phase"].as_str().unwrap_or("inactive").to_owned(),
        meeting["sessionId"].as_str().map(str::to_owned),
        meeting,
    ))
}

/// Asks the app for `start`, `pause`, `resume`, `mute`, `unmute` or `stop`.
pub async fn ask(
    api: &LocalApi,
    action: &str,
    session_id: Option<&str>,
    from: Option<&str>,
) -> Result<Recording> {
    let answer = api
        .post_json(
            &format!("/v1/meeting/{action}"),
            Some(serde_json::json!({ "session_id": session_id, "from": from })),
            Some(QUICK_TIMEOUT),
        )
        .await?;
    Ok(Recording {
        changed: answer["changed"].as_bool().unwrap_or(false),
        meeting_id: answer["session_id"].as_str().map(str::to_owned),
    })
}

/// Records into a new note, made only once the app says it is free to record.
pub async fn start_new(
    api: &LocalApi,
    pool: &sqlx::SqlitePool,
    title: Option<String>,
    folder: Option<String>,
    from: Option<&str>,
) -> Result<Recording> {
    if phase(api).await?.0 != "inactive" {
        return Err(Error::InvalidRequest(
            "Librelog is already recording a meeting.".into(),
        ));
    }
    let folder = folder.filter(|folder| !folder.trim().is_empty());
    if let Some(folder) = &folder {
        access::create_folder(pool, folder).await?;
    }
    let note = access::create_note(
        pool,
        access::CreateNoteInput {
            title: title.unwrap_or_default(),
            markdown: None,
            folder_path: folder,
        },
    )
    .await?;
    let _ = api
        .post_json(
            "/v1/data/changed",
            Some(serde_json::json!({ "tables": access::NOTE_TABLES })),
            Some(QUICK_TIMEOUT),
        )
        .await;
    ask(api, "start", Some(&note.id), from).await
}

pub async fn run(args: &Args, command: RecordCommand, json: bool) -> Result<()> {
    let api = crate::local_api::connect(args)?;
    let (operation, done) = match command {
        RecordCommand::Start {
            note: Some(note), ..
        } => ("record.start", ask(&api, "start", Some(&note), None).await?),
        RecordCommand::Start { title, folder, .. } => {
            let db = db::open_write(args).await?;
            (
                "record.start",
                start_new(&api, db.pool(), title, folder, None).await?,
            )
        }
        RecordCommand::Pause => ("record.pause", ask(&api, "pause", None, None).await?),
        RecordCommand::Resume => ("record.resume", ask(&api, "resume", None, None).await?),
        RecordCommand::Mute => ("record.mute", ask(&api, "mute", None, None).await?),
        RecordCommand::Unmute => ("record.unmute", ask(&api, "unmute", None, None).await?),
        RecordCommand::Stop => ("record.stop", ask(&api, "stop", None, None).await?),
    };
    output::emit(&if json {
        output::json(operation, &done, None)?
    } else {
        let note = done.meeting_id.as_deref().unwrap_or_default();
        match (operation, done.changed) {
            (_, false) => "Nothing to do.".into(),
            ("record.start", _) => format!("Recording {note}."),
            ("record.pause", _) => "Recording paused.".into(),
            ("record.resume", _) => "Recording again.".into(),
            ("record.mute", _) => "Your microphone is muted in the recording.".into(),
            ("record.unmute", _) => "Your microphone is recorded again.".into(),
            _ => "Recording stopped.".to_string(),
        }
    });
    Ok(())
}
