//! `meetings clip`: saves a stretch of a meeting's recording as an MP3,
//! leaving the recording itself untouched.

use std::path::Path;

use crate::cli::Args;
use crate::{Error, Result, db, output};

/// "12:30", "1:02:03" or "750" (seconds, decimals allowed) in milliseconds.
fn parse_clock(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut seconds = 0.0_f64;
    for (index, part) in parts.iter().enumerate() {
        let valid = !part.is_empty()
            && part.chars().all(|c| c.is_ascii_digit() || c == '.')
            && part.matches('.').count() <= 1
            // Only the last part may carry decimals.
            && (index + 1 == parts.len() || !part.contains('.'));
        if !valid {
            return None;
        }
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some((seconds * 1000.0).round() as u64)
}

pub fn run(
    args: &Args,
    id: &str,
    start: &str,
    end: &str,
    target: &Path,
    force: bool,
    json: bool,
) -> Result<()> {
    let invalid =
        |what: &str| Error::InvalidRequest(format!("{what}: write times like 12:30 or 750"));
    let start_ms = parse_clock(start).ok_or_else(|| invalid("invalid --start"))?;
    let end_ms = parse_clock(end).ok_or_else(|| invalid("invalid --end"))?;
    if end_ms <= start_ms {
        return Err(Error::InvalidRequest(
            "--end must come after --start".into(),
        ));
    }
    if !force && target.exists() {
        return Err(Error::OutputExists(target.to_path_buf()));
    }
    let base = db::resolve_path(args)?
        .parent()
        .map(|parent| parent.join("sessions"))
        .ok_or_else(|| Error::operation("clip recording", "storage unavailable"))?;
    let session_dir = anlg_fs_sync_core::find_session_dir(&base, id)
        .map_err(|error| Error::InvalidRequest(error.to_string()))?;
    if anlg_fs_sync_core::audio::path(&session_dir).is_none() {
        return Err(Error::NotFound(format!("recording of meeting {id}")));
    }
    anlg_fs_sync_core::audio::export_clip(&session_dir, start_ms, end_ms, target)
        .map_err(|error| Error::operation("clip recording", error.to_string()))?;

    let saved = target.display().to_string();
    output::emit(&if json {
        output::json(
            "meetings.clip",
            &serde_json::json!({ "path": saved, "start_ms": start_ms, "end_ms": end_ms }),
            None,
        )?
    } else {
        format!("Saved {saved}")
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_clock;

    #[test]
    fn clock_times_read_as_milliseconds() {
        assert_eq!(parse_clock("12:30"), Some(750_000));
        assert_eq!(parse_clock("1:02:03"), Some(3_723_000));
        assert_eq!(parse_clock("90.5"), Some(90_500));
        assert_eq!(parse_clock("1:2.5"), Some(62_500));
        assert_eq!(parse_clock("1.5:00"), None);
        assert_eq!(parse_clock("a:10"), None);
        assert_eq!(parse_clock(""), None);
    }
}
