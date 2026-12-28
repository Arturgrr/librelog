use std::io::IsTerminal;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anlg_backup::{
    Control, CreateOptions, Error as BackupError, Manifest, Progress, RestoreOptions, Roots,
};

use crate::cli::{BackupCommand, BackupLeaveOut};
use crate::{Args, Error, Result, db, output};

const NO_SECRETS: &str = "API keys and passwords are not in the file, and the file is not encrypted: keep it where only you can read it.";

pub async fn run(args: &Args, command: BackupCommand, json: bool) -> Result<u8> {
    match command {
        BackupCommand::Create {
            file,
            leave_out,
            force,
        } => create(args, &file, leave_out, force, json).await,
        BackupCommand::Inspect { file, verify } => {
            inspect(&file, verify, json).await?;
            Ok(0)
        }
        BackupCommand::Restore {
            file,
            dry_run,
            leave_out,
            no_settings,
        } => {
            let options = RestoreOptions {
                recordings: !leave_out.no_recordings,
                captures: !leave_out.no_captures,
                dictations: !leave_out.no_dictations,
                settings: !no_settings,
            };
            if dry_run {
                plan(args, &file, options, json).await?;
                Ok(0)
            } else {
                restore(args, &file, options, json).await
            }
        }
    }
}

/// The folders the app keeps its files in. Stable and Nightly share a
/// database but keep their recordings apart, and `librelog/` belongs to both.
fn roots(database: &Path) -> Roots {
    let base = database.parent().unwrap_or(Path::new("."));
    let mut roots = Roots::beside(base);
    if base.file_name().is_some_and(|name| name == "librelog")
        && let Some(data) = base.parent()
    {
        roots
            .vaults
            .push(data.join("com.arturgrr.librelog.nightly"));
        let dictations = data.join("com.arturgrr.librelog").join("dictation-history");
        if dictations.is_dir() || !roots.dictations.is_dir() {
            roots.dictations = dictations;
        }
    }
    roots
}

fn failed(action: &'static str) -> impl Fn(BackupError) -> Error {
    move |error| match error {
        BackupError::NotABackup | BackupError::NewerFormat { .. } => {
            Error::InvalidRequest(error.to_string())
        }
        error => Error::operation(action, error.to_string()),
    }
}

/// Shows the progress in a terminal, and stops at Ctrl+C: what is half
/// written goes away, and what was restored stays.
fn control() -> Control {
    let shown = AtomicU64::new(u64::MAX);
    let terminal = std::io::stderr().is_terminal();
    let control = Control::new(move |progress: Progress| {
        if !terminal || progress.total_bytes == 0 {
            return;
        }
        let percent = progress.done_bytes.saturating_mul(100) / progress.total_bytes;
        if shown.swap(percent, Ordering::Relaxed) != percent {
            eprint!("\r{percent:>3}%");
            if percent >= 100 {
                eprintln!();
            }
        }
    });
    let on_interrupt = control.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_interrupt.cancel();
        }
    });
    control
}

async fn create(
    args: &Args,
    file: &Path,
    leave_out: BackupLeaveOut,
    force: bool,
    json: bool,
) -> Result<u8> {
    let database = db::resolve_path(args)?;
    if !database.is_file() {
        return Err(Error::DatabaseNotFound(database));
    }
    if file.exists() && !force {
        return Err(Error::OutputExists(file.to_path_buf()));
    }
    let created = anlg_backup::create(
        &database,
        &roots(&database),
        file,
        CreateOptions {
            app_version: crate::VERSION.to_string(),
            recordings: !leave_out.no_recordings,
            captures: !leave_out.no_captures,
            dictations: !leave_out.no_dictations,
            sensitive: false,
        },
        control(),
    )
    .await
    .map_err(failed("create backup"))?;
    if json {
        let mut data = describe(&created.manifest);
        data["file"] = file.display().to_string().into();
        data["bytes"] = created.bytes.into();
        output::emit(&output::json("backup.create", &data, None)?);
    } else {
        output::emit(&format!(
            "Saved {} ({}).\n{}\n\n{NO_SECRETS}",
            file.display(),
            size(created.bytes),
            render(&created.manifest)
        ));
    }
    Ok(0)
}

async fn inspect(file: &Path, verify: bool, json: bool) -> Result<()> {
    let path = file.to_path_buf();
    let control = control();
    let manifest = tokio::task::spawn_blocking(move || {
        if verify {
            anlg_backup::verify(&path, &control)
        } else {
            anlg_backup::inspect(&path)
        }
    })
    .await
    .map_err(|error| Error::operation("read backup", error.to_string()))?
    .map_err(failed("read backup"))?;
    if json {
        let mut data = describe(&manifest);
        data["verified"] = verify.into();
        output::emit(&output::json("backup.inspect", &data, None)?);
    } else {
        output::emit(&format!(
            "Made {} by Librelog {} on {}.\n{}{}",
            manifest.created_at,
            manifest.app_version,
            manifest.platform,
            render(&manifest),
            if verify {
                "\n\nEverything in it is intact."
            } else {
                ""
            }
        ));
    }
    Ok(())
}

async fn plan(args: &Args, file: &Path, options: RestoreOptions, json: bool) -> Result<()> {
    // Reads only, but the database of the file is attached for comparing.
    let db = db::open_write(args).await?;
    let plan = anlg_backup::plan(
        db.pool(),
        &roots(&db::resolve_path(args)?),
        file,
        options,
        control(),
    )
    .await
    .map_err(failed("read backup"))?;
    if json {
        output::emit(&output::json("backup.plan", &plan, None)?);
        return Ok(());
    }
    let mut text = if plan.to_add.is_empty() {
        "Everything in this backup is already here.".to_string()
    } else {
        format!(
            "Would add ({}):\n{}",
            size(plan.bytes_to_add),
            counts(&plan.to_add)
        )
    };
    text.push_str(&deleted(plan.deleted_here));
    output::emit(&text);
    Ok(())
}

async fn restore(args: &Args, file: &Path, options: RestoreOptions, json: bool) -> Result<u8> {
    let db = db::open_write(args).await?;
    let restored = anlg_backup::restore(
        db.pool(),
        &roots(&db::resolve_path(args)?),
        file,
        options,
        control(),
    )
    .await;
    // A backup from before tags became folders brings tags. When this fails
    // the app does it when it opens.
    let filed = match &restored {
        Ok(_) => anlg_db_app::file_tags_into_folders(db.pool()).await,
        Err(_) => Ok(()),
    };
    db.pool().close().await;
    let restored = restored.map_err(failed("restore backup"))?;
    if let Err(error) = filed {
        eprintln!("The tags in the backup become folders when Librelog opens: {error}");
    }
    let live = if restored.added.is_empty() {
        true
    } else {
        crate::tell_app_data_changed(args, &anlg_backup::SHOWN_TABLES).await
    };
    if json {
        output::emit(&output::json(
            "backup.restore",
            &serde_json::json!({
                "added": restored.added,
                "deletedHere": restored.deleted_here,
                "failures": restored.failures,
                "cancelled": restored.cancelled,
                "applied_in_running_app": live,
            }),
            None,
        )?);
    } else {
        let mut text = if restored.added.is_empty() {
            "Nothing was missing.".to_string()
        } else {
            format!("Added:\n{}", counts(&restored.added))
        };
        text.push_str(&deleted(restored.deleted_here));
        if !restored.failures.is_empty() {
            text.push_str("\n\nNot restored:");
            for failure in &restored.failures {
                text.push_str(&format!("\n  {}: {}", failure.what, failure.reason));
            }
        }
        if restored.cancelled {
            text.push_str("\n\nStopped. Restore again to add the rest.");
        }
        if !live {
            text.push_str("\n\nRestart Librelog if it is open to see everything.");
        }
        output::emit(&text);
    }
    Ok(u8::from(
        restored.cancelled || !restored.failures.is_empty(),
    ))
}

fn describe(manifest: &Manifest) -> serde_json::Value {
    serde_json::json!({
        "format_version": manifest.format_version,
        "created_at": manifest.created_at,
        "app_version": manifest.app_version,
        "platform": manifest.platform,
        "counts": manifest.counts,
        "left_out": manifest.left_out,
        "content_bytes": manifest.total_bytes(),
    })
}

fn render(manifest: &Manifest) -> String {
    let mut text = counts(&manifest.counts);
    if !manifest.left_out.is_empty() {
        text.push_str("\nLeft out:");
        for left_out in &manifest.left_out {
            text.push_str(&format!(
                "\n  {:>7} {}",
                left_out.count,
                words(&left_out.what)
            ));
        }
    }
    text
}

fn counts(counts: &anlg_backup::Counts) -> String {
    counts
        .named()
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(name, count)| format!("  {count:>7} {}", name.replace('_', " ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `sensitiveNotes` as "sensitive notes".
fn words(name: &str) -> String {
    name.chars().fold(String::new(), |mut text, letter| {
        if letter.is_uppercase() {
            text.push(' ');
        }
        text.extend(letter.to_lowercase());
        text
    })
}

fn deleted(count: u32) -> String {
    if count == 0 {
        return String::new();
    }
    format!("\n\n{count} deleted here stay deleted. Restore those in the Trash from the app.")
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_and_nightly_recordings_are_both_found() {
        let dir = tempfile::tempdir().unwrap();
        let found = roots(&dir.path().join("librelog/app.db"));
        assert_eq!(
            found.vaults,
            [
                dir.path().join("librelog"),
                dir.path().join("com.arturgrr.librelog.nightly")
            ]
        );
        assert_eq!(
            found.dictations,
            dir.path().join("com.arturgrr.librelog/dictation-history")
        );
        assert_eq!(
            roots(&dir.path().join("other/app.db")).vaults,
            [dir.path().join("other")]
        );
    }

    #[tokio::test]
    async fn a_backup_made_by_the_cli_is_restored_once() {
        let dir = tempfile::tempdir().unwrap();
        let args = |name: &str| Args {
            base: Some(dir.path().join(name)),
            db_path: None,
            json: true,
            command: crate::cli::Command::Doctor,
        };
        for name in ["old", "new"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            let db = anlg_db_core::Db::connect_local_plain(&dir.path().join(name).join("app.db"))
                .await
                .unwrap();
            anlg_db_app::prepare_schema(&db).await.unwrap();
            db.pool().close().await;
        }
        let old = db::open_write(&args("old")).await.unwrap();
        anlg_agent_access::create_note(
            old.pool(),
            anlg_agent_access::CreateNoteInput {
                title: "Kickoff".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        old.pool().close().await;

        let file = dir.path().join("all.librelog-backup");
        let leave_out = BackupLeaveOut {
            no_recordings: false,
            no_captures: false,
            no_dictations: false,
        };
        let create = || BackupCommand::Create {
            file: file.clone(),
            leave_out,
            force: false,
        };
        assert_eq!(run(&args("old"), create(), true).await.unwrap(), 0);
        assert!(matches!(
            run(&args("old"), create(), true).await,
            Err(Error::OutputExists(_))
        ));
        for dry_run in [true, false, false] {
            let restore = BackupCommand::Restore {
                file: file.clone(),
                dry_run,
                leave_out,
                no_settings: false,
            };
            assert_eq!(run(&args("new"), restore, true).await.unwrap(), 0);
            let new = db::open(&args("new")).await.unwrap();
            let titles: Vec<String> = sqlx::query_scalar("SELECT title FROM sessions")
                .fetch_all(new.pool())
                .await
                .unwrap();
            assert_eq!(titles.len(), usize::from(!dry_run));
            new.pool().close().await;
        }
    }
}
