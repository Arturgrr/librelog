#![forbid(unsafe_code)]

mod annotations;
mod cli;
mod commands;
mod db;
mod error;
mod local_api;
mod mcp;
mod output;
mod semantic;
mod settings;

pub use cli::Args;
pub use error::{Error, Result};
pub use output::JSON_SCHEMA_VERSION;

pub const VERSION: &str = match option_env!("APP_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

pub async fn run(mut args: Args) -> Result<u8> {
    if matches!(&args.command, cli::Command::Doctor) {
        let ready = commands::doctor::run(&args, args.json).await?;
        return Ok(if ready { 0 } else { 1 });
    }

    let json = args.json;
    let command = std::mem::replace(&mut args.command, cli::Command::Doctor);
    match command {
        cli::Command::Doctor => unreachable!("doctor returns before opening the database"),
        cli::Command::Meetings { command } => {
            if let cli::MeetingCommand::Delete {
                id,
                if_export_sha256,
                require_transcription_complete,
            } = &command
            {
                if !require_transcription_complete {
                    return Err(Error::operation(
                        "delete meeting",
                        "completion check required",
                    ));
                }
                commands::meeting_delete::run(&args, id, if_export_sha256, json).await?;
                return Ok(0);
            }
            if let cli::MeetingCommand::Status { follow } = command {
                let api = local_api::connect(&args)?;
                commands::meeting_status::run(&api, follow, json).await?;
                return Ok(0);
            }
            if matches!(&command, cli::MeetingCommand::InitializeManaged) {
                commands::meeting_delete::initialize_managed(&args, json).await?;
                return Ok(0);
            }
            if matches!(&command, cli::MeetingCommand::Capabilities) {
                output::emit(&output::json(
                    "meetings.capabilities",
                    &serde_json::json!({"recorder_version":VERSION,"managed_initialization":1,"managed_settings":1,"intelligence_disabled":true,"conditional_delete":1,"attachment_export":1,"calendar_identity_export":1,"hold_inventory_export":1,"hold_orphan_inventory":1,"hold_filesystem_inventory":1,"hold_resumable_filesystem_inventory":1,"capture_completion":1,"pilot_usage":1}),
                    None,
                )?);
                return Ok(0);
            }
            if matches!(
                &command,
                cli::MeetingCommand::Import { .. } | cli::MeetingCommand::ImportStatus { .. }
            ) {
                return commands::recording_import::run(&args, command, json).await;
            }
            let db = db::open(&args).await?;
            if let cli::MeetingCommand::Search {
                meaning: true,
                query,
                from,
                to,
                folder,
                limit,
                ..
            } = command
            {
                let embedder =
                    semantic::QueryEmbedder::new(semantic::models_base(&db::resolve_path(&args)?));
                let input = anlg_agent_access::SemanticSearchInput {
                    query: query.unwrap_or_default(),
                    from,
                    to,
                    folder_path: folder,
                    limit: Some(limit),
                };
                commands::meetings::search_by_meaning(&db, &embedder, input, json).await?;
                return Ok(0);
            }
            commands::meetings::run(&db, command, json).await?
        }
        cli::Command::Notes { command } => notes(&args, command, json).await?,
        cli::Command::Proposals { command } => {
            let db = db::open_write(&args).await?;
            commands::proposals::run(&db, command, json).await?
        }
        cli::Command::Speakers { command } => speakers(&args, command, json).await?,
        cli::Command::Mcp => {
            let db = std::sync::Arc::new(db::open_write(&args).await?);
            let database = db::resolve_path(&args)?;
            let annotations = annotations::root_for(&database);
            mcp::serve(
                db,
                annotations,
                semantic::models_base(&database),
                local_api::discovery_path(&args)?,
            )
            .await?
        }
        cli::Command::Dictation {
            command:
                cli::DictationCommand::History {
                    query,
                    app,
                    limit,
                    offset,
                },
        } => {
            let db = db::open(&args).await?;
            let (dictations, pagination) =
                commands::dictation::history(&db, query, app, limit, offset).await?;
            output::emit(&if json {
                output::json("dictation.history", &dictations, Some(&pagination))?
            } else {
                commands::dictation::render_history(&dictations)
            });
        }
        cli::Command::Dictation { command } => {
            let api = local_api::connect(&args)?;
            commands::dictation::control(&api, command, json).await?
        }
        cli::Command::Vocabulary { command } => vocabulary(&args, command, json).await?,
        cli::Command::Transcribe {
            file,
            language,
            format,
            words,
            processing,
            engine,
            out,
            force,
        } => {
            commands::transcribe::run(
                &args,
                &engine,
                commands::transcribe::Request {
                    file,
                    language,
                    format,
                    words,
                    processing,
                    out,
                    force,
                },
                json,
            )
            .await?
        }
        cli::Command::Process {
            text,
            processing,
            language,
        } => {
            let api = local_api::connect(&args)?;
            commands::process::run(&api, text, processing, language, json).await?
        }
        cli::Command::Summarize {
            file,
            language,
            engine,
            llm,
            out,
            force,
        } => {
            commands::summarize::run(
                &args,
                &engine,
                &llm,
                commands::summarize::Request {
                    file,
                    language,
                    out,
                    force,
                },
                json,
                std::env::var(commands::summarize::API_KEY_ENV).ok(),
            )
            .await?
        }
    }

    Ok(0)
}

async fn vocabulary(args: &Args, command: cli::VocabularyCommand, json: bool) -> Result<()> {
    use commands::vocabulary;
    let (operation, writes) = vocabulary::operation(&command);
    let replacements_only = matches!(command, cli::VocabularyCommand::Replacements { .. });
    let (result, live) = if writes {
        let db = db::open_write(args).await?;
        let result = vocabulary::edit(&db, &command).await?;
        db.pool().close().await;
        (result, Some(tell_app_settings_changed(args).await))
    } else {
        (vocabulary::read(&db::open(args).await?).await?, None)
    };
    if json {
        let mut data = serde_json::to_value(&result)
            .map_err(|error| Error::operation("serialize output", error.to_string()))?;
        if let Some(live) = live {
            data["applied_in_running_app"] = live.into();
        }
        output::emit(&output::json(operation, &data, None)?);
        return Ok(());
    }
    let mut text = vocabulary::render(&result, replacements_only);
    if live == Some(false) {
        text.push_str(
            "\n\nSaved. Librelog uses it the next time it reads its settings: restart it, or turn on Settings > Developers > Local transcription API so changes apply at once.",
        );
    }
    output::emit(&text);
    Ok(())
}

async fn notes(args: &Args, command: cli::NoteCommand, json: bool) -> Result<()> {
    let operation = commands::notes::operation(&command);
    let db = db::open_write(args).await?;
    let written = commands::notes::write(&db, command).await;
    db.pool().close().await;
    let written = written?;
    let live = tell_app_data_changed(args, &anlg_agent_access::NOTE_TABLES).await;
    if json {
        let mut data = commands::notes::to_json(&written)?;
        data["applied_in_running_app"] = live.into();
        output::emit(&output::json(operation, &data, None)?);
        return Ok(());
    }
    let mut text = commands::notes::render(&written);
    if !live {
        text.push_str(
            "\n\nSaved. Librelog shows it the next time it loads the list: restart it, or turn on Settings > Developers > Local transcription API so changes show at once.",
        );
    }
    output::emit(&text);
    Ok(())
}

async fn speakers(args: &Args, command: cli::SpeakerCommand, json: bool) -> Result<()> {
    let operation = commands::speakers::operation(&command);
    if let cli::SpeakerCommand::List { .. } = command {
        let speakers = commands::speakers::run(&db::open(args).await?, command).await?;
        return commands::speakers::emit(operation, &speakers, json);
    }
    let db = db::open_write(args).await?;
    let written = commands::speakers::run(&db, command).await;
    db.pool().close().await;
    let written = written?;
    // The app shows the new names at once when it is told; otherwise the
    // next time it loads the meeting.
    tell_app_data_changed(args, &anlg_agent_access::SPEAKER_TABLES).await;
    commands::speakers::emit(operation, &written, json)
}

/// Whether the running app was told to show what the CLI wrote.
async fn tell_app_data_changed(args: &Args, tables: &[&str]) -> bool {
    let Ok(api) = local_api::connect(args) else {
        return false;
    };
    api.post_json(
        "/v1/data/changed",
        Some(serde_json::json!({ "tables": tables })),
        Some(local_api::QUICK_TIMEOUT),
    )
    .await
    .is_ok()
}

/// Whether the running app was told to read the vocabulary again.
async fn tell_app_settings_changed(args: &Args) -> bool {
    let Ok(api) = local_api::connect(args) else {
        return false;
    };
    let keys = [
        commands::vocabulary::TERMS,
        commands::vocabulary::SOUNDS_LIKE,
        commands::vocabulary::REPLACEMENTS,
    ];
    api.post_json(
        "/v1/settings/changed",
        Some(serde_json::json!({ "keys": keys })),
        Some(local_api::QUICK_TIMEOUT),
    )
    .await
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn import_wait_timeout_keeps_the_durable_job_for_status_polling() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("app.db");
        let db = anlg_db_core::Db::connect_local_plain(&db_path)
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO local_recording_import_worker (id, vault_path, updated_at) VALUES ('desktop', ?, unixepoch())")
            .bind(dir.path().to_string_lossy().as_ref())
            .execute(db.pool())
            .await
            .unwrap();
        let file = dir.path().join("meeting.wav");
        std::fs::write(&file, b"audio").unwrap();
        let status = run(Args {
            base: None,
            db_path: Some(db_path.clone()),
            json: true,
            command: cli::Command::Meetings {
                command: cli::MeetingCommand::Import {
                    file,
                    title: None,
                    folder: None,
                    request_key: Some("request".into()),
                    wait: true,
                    timeout: 1,
                },
            },
        })
        .await
        .unwrap();
        assert_eq!(status, 2);
        let job_id: String = sqlx::query_scalar(
            "SELECT id FROM local_recording_import_jobs WHERE processing_status = 'queued'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        sqlx::query("UPDATE local_recording_import_jobs SET processing_status = 'done', summary_status = 'skipped_no_model'").execute(db.pool()).await.unwrap();
        let status = run(Args {
            base: None,
            db_path: Some(db_path),
            json: true,
            command: cli::Command::Meetings {
                command: cli::MeetingCommand::ImportStatus { id: job_id },
            },
        })
        .await
        .unwrap();
        assert_eq!(status, 0);
        db.pool().close().await;
    }

    #[tokio::test]
    async fn doctor_returns_nonzero_status_when_database_is_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        let status = run(Args {
            base: None,
            db_path: Some(dir.path().join("missing.db")),
            json: true,
            command: cli::Command::Doctor,
        })
        .await
        .unwrap();

        assert_eq!(status, 1);
    }

    #[tokio::test]
    async fn export_command_reads_existing_database_without_migrating_it() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("app.db");
        let output_path = dir.path().join("meeting.md");
        let db = anlg_db_core::Db::connect_local_plain(&db_path)
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at) VALUES ('meeting-1', 'Planning', '2026-07-13')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO session_documents (id, session_id, kind, body_format, body)
             VALUES ('meeting-1', 'meeting-1', 'note', 'markdown', 'Decide the launch date.')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        run(Args {
            base: None,
            db_path: Some(db_path),
            json: false,
            command: cli::Command::Meetings {
                command: cli::MeetingCommand::Export {
                    id: "meeting-1".to_string(),
                    format: cli::ExportFormat::Markdown,
                    output: Some(output_path.clone()),
                    force: false,
                    no_frontmatter: false,
                },
            },
        })
        .await
        .unwrap();

        let exported = std::fs::read_to_string(output_path).unwrap();
        assert!(exported.starts_with("---\ntitle: \"Planning\"\n"));
        assert!(exported.contains("# Planning"));
        assert!(exported.contains("Decide the launch date."));
    }

    #[tokio::test]
    async fn proposal_create_lists_and_declines_without_changing_the_note() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("app.db");
        let db = anlg_db_core::Db::connect_local_plain(&db_path)
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, started_at) VALUES ('meeting-1', 'Planning', '2026-07-13')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO session_documents (id, session_id, kind, body_format, body)
             VALUES
             ('meeting-1', 'meeting-1', 'note', 'markdown', 'Original memo'),
             ('summary-1', 'meeting-1', 'summary', 'markdown', 'Original summary')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        run(Args {
            base: None,
            db_path: Some(db_path.clone()),
            json: true,
            command: cli::Command::Proposals {
                command: cli::ProposalCommand::Create {
                    meeting_id: "meeting-1".to_string(),
                    kind: cli::ProposalKind::Summary,
                    target_id: None,
                    content: Some("Revised summary".to_string()),
                    content_file: None,
                },
            },
        })
        .await
        .unwrap();

        let read = anlg_db_core::Db::connect_local_read_only(&db_path)
            .await
            .unwrap();
        let pending: Vec<(String, String)> =
            sqlx::query_as("SELECT status, proposed_markdown FROM session_proposals")
                .fetch_all(read.pool())
                .await
                .unwrap();
        let note: String =
            sqlx::query_scalar("SELECT body FROM session_documents WHERE id = 'summary-1'")
                .fetch_one(read.pool())
                .await
                .unwrap();
        read.pool().close().await;

        assert_eq!(
            pending,
            vec![("pending".to_string(), "Revised summary".to_string())]
        );
        assert_eq!(note, "Original summary");
    }
}
