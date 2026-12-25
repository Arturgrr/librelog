#![forbid(unsafe_code)]

mod annotations;
mod cli;
mod commands;
mod db;
mod error;
mod local_api;
mod mcp;
mod mcp_http;
mod mcpb;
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
            if let cli::MeetingCommand::Dashboard { interval } = command {
                let db = db::open_write(&args).await?;
                commands::meeting_dashboard::run(&db, std::time::Duration::from_secs(interval))
                    .await?;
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
            if let cli::MeetingCommand::Doubtful {
                id,
                limit,
                offset,
                clips,
                force,
            } = command
            {
                let input = anlg_agent_access::DoubtfulSegmentsInput {
                    meeting_id: id,
                    offset: Some(offset),
                    limit: Some(limit),
                };
                // Asked for first, so a closed app is said before anything else.
                let clips = clips
                    .map(|dir| local_api::connect(&args).map(|api| (api, dir, force)))
                    .transpose()?;
                commands::doubtful::run(&db, input, clips, json).await?;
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
        cli::Command::Record { command } => commands::record::run(&args, command, json).await?,
        cli::Command::Mcp {
            bundle: Some(out), ..
        } => {
            // The app names the installed command, which outlives its updates.
            let cli = match std::env::var_os("LIBRELOG_CLI") {
                Some(cli) => cli.into(),
                None => std::env::current_exe()
                    .map_err(|error| Error::operation("find the CLI", error.to_string()))?,
            };
            mcpb::write(&out, &cli)?;
            output::emit(&if json {
                output::json("mcp.bundle", &serde_json::json!({ "file": out }), None)?
            } else {
                format!("Wrote {}.", out.display())
            });
        }
        cli::Command::Mcp {
            connection,
            choose_access,
            bundle: None,
            http,
            port,
            token,
            until_stdin_closes,
        } => {
            let db = std::sync::Arc::new(db::open_write(&args).await?);
            let database = db::resolve_path(&args)?;
            let annotations = annotations::root_for(&database);
            mcp::serve(
                db,
                annotations,
                semantic::models_base(&database),
                local_api::discovery_path(&args)?,
                connection.clone(),
                choose_access,
                http.then_some(mcp::Http {
                    port,
                    token,
                    until_stdin_closes,
                }),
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
        cli::Command::Settings { command } => app_settings(&args, command, json).await?,
        cli::Command::Annotations { command } => annotations_command(&args, command, json).await?,
        cli::Command::Backup { command } => {
            return commands::backup::run(&args, command, json).await;
        }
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
        let keys = [
            commands::vocabulary::TERMS,
            commands::vocabulary::SOUNDS_LIKE,
            commands::vocabulary::REPLACEMENTS,
        ];
        (result, Some(tell_app_settings_changed(args, &keys).await))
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
            "\n\nSaved. Librelog uses it the next time it reads its settings: restart it, or turn on Settings > Agents and integrations > Local transcription API so changes apply at once.",
        );
    }
    output::emit(&text);
    Ok(())
}

async fn annotations_command(
    args: &Args,
    command: cli::AnnotationCommand,
    json: bool,
) -> Result<()> {
    let root = annotations::root_for(&db::resolve_path(args)?);
    let failed = |error: annotations::Error| match error {
        annotations::Error::None | annotations::Error::NotFound(_) => {
            Error::NotFound(error.to_string())
        }
        annotations::Error::Invalid(reason) => Error::InvalidRequest(reason),
        annotations::Error::Read(reason) => Error::operation("read annotation", reason),
    };
    match command {
        cli::AnnotationCommand::List { limit } => {
            let list = annotations::list(&root, Some(limit), None);
            output::emit(&if json {
                output::json("annotations.list", &list, None)?
            } else if list.annotations.is_empty() {
                "No annotations.".to_string()
            } else {
                list.annotations
                    .iter()
                    .map(|item| {
                        let place = item.window_title.as_deref().or(item.app.as_deref());
                        match place {
                            Some(place) => {
                                format!("{}  {}s  {place}", item.id, item.duration_ms / 1_000)
                            }
                            None => format!("{}  {}s", item.id, item.duration_ms / 1_000),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        cli::AnnotationCommand::Get { id } => {
            let (detail, _) = annotations::get(&root, id.as_deref()).map_err(failed)?;
            output::emit(&if json {
                output::json("annotations.get", &detail, None)?
            } else {
                format!(
                    "{}\n\nContact sheet: {}\nKey frames:\n{}",
                    detail.summary.trim_end(),
                    detail.contact_sheet,
                    detail.key_frames.join("\n")
                )
            });
        }
        cli::AnnotationCommand::Frame {
            id,
            frame,
            region,
            out,
            force,
        } => {
            let (frame, png) =
                annotations::frame(&root, Some(&id), frame, region).map_err(failed)?;
            create_output(&out, force).and_then(|mut file| {
                std::io::Write::write_all(&mut file, &png)
                    .map_err(|error| Error::operation("write frame", error.to_string()))
            })?;
            output::emit(&if json {
                output::json("annotations.frame", &frame, None)?
            } else {
                format!(
                    "Saved frame {} ({}) to {}",
                    frame.frame,
                    frame.event,
                    out.display()
                )
            });
        }
        cli::AnnotationCommand::Request {
            message,
            from,
            wait,
        } => {
            let (mut status, id) = annotations::request(
                &local_api::connect(args)?,
                Some(&message),
                from.as_deref(),
                None,
                std::time::Duration::from_secs(wait),
            )
            .await?;
            if let Some(id) = id {
                status.annotation = Some(annotations::get(&root, Some(&id)).map_err(failed)?.0);
            }
            output::emit(&if json {
                output::json("annotations.request", &status, None)?
            } else if let Some(detail) = &status.annotation {
                format!(
                    "{}\n\nContact sheet: {}",
                    detail.summary.trim_end(),
                    detail.contact_sheet
                )
            } else {
                match &status.message {
                    Some(message) => format!("{}: {message}", status.state),
                    None => status.state.clone(),
                }
            });
        }
        cli::AnnotationCommand::Bundle { id, out, force } => {
            let (id, files, zip) = annotations::bundle(&root, Some(&id)).map_err(failed)?;
            create_output(&out, force).and_then(|mut file| {
                std::io::Write::write_all(&mut file, &zip)
                    .map_err(|error| Error::operation("write bundle", error.to_string()))
            })?;
            let data = serde_json::json!({ "id": id, "files": files, "path": out });
            output::emit(&if json {
                output::json("annotations.bundle", &data, None)?
            } else {
                format!("Packed {files} files of {id} into {}", out.display())
            });
        }
    }
    Ok(())
}

/// A new file at `path`, or the existing one emptied with `force`.
fn create_output(path: &std::path::Path, force: bool) -> Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::OutputExists(path.to_path_buf())
        } else {
            Error::operation("write output", error.to_string())
        }
    })
}

async fn app_settings(args: &Args, command: cli::SettingCommand, json: bool) -> Result<()> {
    use commands::app_settings;
    match command {
        cli::SettingCommand::List => {
            let values = app_settings::list(&db::open(args).await?).await?;
            output::emit(&if json {
                output::json("settings.list", &values, None)?
            } else {
                app_settings::render(&values)
            });
        }
        cli::SettingCommand::Get { key } => {
            let value = app_settings::get(&db::open(args).await?, &key).await?;
            output::emit(&if json {
                output::json("settings.get", &value, None)?
            } else {
                app_settings::render(std::slice::from_ref(&value))
            });
        }
        cli::SettingCommand::Set { key, value } => {
            let db = db::open_write(args).await?;
            let written = app_settings::set(&db, &key, &value).await;
            db.pool().close().await;
            let written = written?;
            let live = tell_app_settings_changed(args, &[written.setting.key.as_str()]).await;
            if json {
                let mut data = serde_json::to_value(&written)
                    .map_err(|error| Error::operation("serialize output", error.to_string()))?;
                data["applied_in_running_app"] = live.into();
                output::emit(&output::json("settings.set", &data, None)?);
                return Ok(());
            }
            let mut text = app_settings::render(std::slice::from_ref(&written));
            if !live {
                text.push_str(
                    "\n\nSaved. Librelog uses it the next time it reads its settings: restart it, or turn on Settings > Agents and integrations > Local transcription API so changes apply at once.",
                );
            }
            output::emit(&text);
        }
    }
    Ok(())
}

async fn notes(args: &Args, command: cli::NoteCommand, json: bool) -> Result<()> {
    let operation = commands::notes::operation(&command);
    let db = db::open_write(args).await?;
    let written = commands::notes::write(&db, command).await;
    db.pool().close().await;
    let written = written?;
    let live = match &written {
        commands::notes::Written::LiveMeeting(_) => {
            output::emit(&if json {
                output::json(operation, &commands::notes::to_json(&written)?, None)?
            } else {
                commands::notes::render(&written)
            });
            return Ok(());
        }
        commands::notes::Written::LiveItem(_) => {
            tell_app_data_changed(args, &anlg_agent_access::LIVE_ITEM_TABLES).await
        }
        _ => tell_app_data_changed(args, &anlg_agent_access::NOTE_TABLES).await,
    };
    if json {
        let mut data = commands::notes::to_json(&written)?;
        data["applied_in_running_app"] = live.into();
        output::emit(&output::json(operation, &data, None)?);
        return Ok(());
    }
    let mut text = commands::notes::render(&written);
    if !live {
        text.push_str(
            "\n\nSaved. Librelog shows it the next time it loads the list: restart it, or turn on Settings > Agents and integrations > Local transcription API so changes show at once.",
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

/// Whether the running app was told to read these settings again.
async fn tell_app_settings_changed(args: &Args, keys: &[&str]) -> bool {
    let Ok(api) = local_api::connect(args) else {
        return false;
    };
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
