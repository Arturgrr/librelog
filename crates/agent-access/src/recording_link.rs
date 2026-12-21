//! Recordings imported from a link: a direct link to an audio or video file is
//! downloaded, and a video page (YouTube and the like) goes through yt-dlp
//! when it is installed. Either way the file then joins the same import queue
//! as a file picked from disk, and the download is deleted once queued.

use std::path::{Path, PathBuf};
use std::process::Command;

use schemars::JsonSchema;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::{Error, ImportRecordingInput, RECORDING_EXTENSIONS, RecordingImport, Result};

/// Large enough for a long meeting recorded as video, small enough that a
/// wrong link cannot fill the disk.
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

struct Downloaded {
    dir: PathBuf,
    file: PathBuf,
    title: Option<String>,
}

impl Drop for Downloaded {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn parse_link(link: &str) -> Result<url::Url> {
    let url = url::Url::parse(link.trim())
        .map_err(|_| Error::Invalid("This is not a valid link.".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::Invalid(
            "Only http and https links can be imported.".into(),
        ));
    }
    Ok(url)
}

/// Pages that hold a video rather than being the file itself, which only a
/// page extractor can turn into audio.
fn is_video_page(url: &url::Url) -> bool {
    let host = url.host_str().unwrap_or("").trim_start_matches("www.");
    [
        "youtube.com",
        "m.youtube.com",
        "music.youtube.com",
        "youtu.be",
        "vimeo.com",
        "loom.com",
    ]
    .contains(&host)
}

/// The extension a downloaded file gets: the link's own when it names a
/// recording, otherwise the server's content type.
fn download_extension(url: &url::Url, content_type: Option<&str>) -> Option<String> {
    let from_path = Path::new(url.path())
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| RECORDING_EXTENSIONS.contains(&extension.as_str()));
    if from_path.is_some() {
        return from_path;
    }
    let mime = content_type?.split(';').next()?.trim().to_ascii_lowercase();
    let extension = match mime.as_str() {
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => "wav",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/ogg" => "ogg",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/webm" | "video/webm" => "webm",
        "audio/aac" | "audio/x-aac" => "aac",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        "video/x-matroska" => "mkv",
        _ => return None,
    };
    Some(extension.to_string())
}

/// The file name in the link, without its extension, as the meeting title.
fn title_from_link(url: &url::Url) -> Option<String> {
    let segment = url.path_segments()?.filter(|s| !s.is_empty()).next_back()?;
    let decoded = percent_decode(segment);
    let stem = Path::new(&decoded)
        .file_stem()?
        .to_string_lossy()
        .trim()
        .to_string();
    (!stem.is_empty()).then_some(stem)
}

fn io_error(error: std::io::Error) -> Error {
    Error::Invalid(format!("Downloaded recording: {error}"))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ImportRecordingLinkInput {
    pub url: String,
    pub folder_path: Option<String>,
}

/// Downloads the recording a link points to and queues it like a file picked
/// from disk, so it becomes its own meeting.
pub async fn import_recording_link(
    pool: &SqlitePool,
    input: ImportRecordingLinkInput,
) -> Result<RecordingImport> {
    let downloaded = download(&input.url).await?;
    let title = downloaded.title.clone().or_else(|| {
        parse_link(&input.url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
    });
    crate::import_recording(
        pool,
        ImportRecordingInput {
            file_path: downloaded.file.to_string_lossy().into_owned(),
            title,
            folder_path: input.folder_path,
            request_key: None,
        },
    )
    .await
}

fn percent_decode(value: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", value.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, decoded)| decoded.into_owned())
        .unwrap_or_else(|| value.to_string())
}

fn scratch_dir() -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("librelog-link-import-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).map_err(io_error)?;
    Ok(dir)
}

async fn download(link: &str) -> Result<Downloaded> {
    let url = parse_link(link)?;
    if is_video_page(&url) {
        return extract_with_yt_dlp(url).await;
    }

    let mut response = anlg_file::request_with_range(url.clone(), None)
        .await
        .map_err(|error| Error::Invalid(format!("Could not download the link: {error}")))?;
    if !response.status().is_success() {
        return Err(Error::Invalid(format!(
            "Could not download the link: the server answered {}.",
            response.status()
        )));
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let extension = download_extension(response.url(), content_type.as_deref())
        .or_else(|| download_extension(&url, content_type.as_deref()))
        .ok_or_else(|| {
            Error::Invalid("The link is not an audio or video file Librelog can read.".into())
        })?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_DOWNLOAD_BYTES)
    {
        return Err(Error::Invalid("The file is larger than 4 GB.".into()));
    }

    let dir = scratch_dir()?;
    let downloaded = Downloaded {
        file: dir.join(format!("download.{extension}")),
        title: title_from_link(response.url()),
        dir,
    };
    let mut output = std::fs::File::create(&downloaded.file).map_err(io_error)?;
    let mut written = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| Error::Invalid(format!("The download stopped: {error}")))?
    {
        written += chunk.len() as u64;
        if written > MAX_DOWNLOAD_BYTES {
            return Err(Error::Invalid("The file is larger than 4 GB.".into()));
        }
        std::io::Write::write_all(&mut output, &chunk).map_err(io_error)?;
    }
    if written == 0 {
        return Err(Error::Invalid("The link returned an empty file.".into()));
    }
    Ok(downloaded)
}

async fn extract_with_yt_dlp(url: url::Url) -> Result<Downloaded> {
    let dir = scratch_dir()?;
    let downloaded_dir = dir.clone();
    // Keep the dir owned by a guard from here on, so a failure cleans it up.
    let guard = Downloaded {
        file: PathBuf::new(),
        title: None,
        dir,
    };
    let output = tokio::task::spawn_blocking(move || {
        Command::new("yt-dlp")
            // Audio only, in a container the import decodes without ffmpeg.
            .args(["-f", "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio"])
            .args(["--no-playlist", "--no-progress", "--quiet", "--no-warnings"])
            .args(["--max-filesize", "4G"])
            .args(["--print", "before_dl:%(title)s"])
            .args(["--print", "after_move:filepath"])
            .arg("-o")
            .arg(downloaded_dir.join("download.%(ext)s"))
            .arg("--")
            .arg(url.as_str())
            .output()
    })
    .await
    .map_err(|_| Error::Invalid("yt-dlp was interrupted.".into()))?
    .map_err(|error| {
        Error::Invalid(if error.kind() == std::io::ErrorKind::NotFound {
            "Links to video sites need yt-dlp. Install it, then try again.".into()
        } else {
            format!("Could not run yt-dlp: {error}")
        })
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("");
        return Err(Error::Invalid(
            format!("yt-dlp could not download the video. {reason}")
                .trim()
                .to_string(),
        ));
    }
    let (title, file) = parse_yt_dlp_output(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| Error::Invalid("yt-dlp did not say where it saved the audio.".into()))?;
    let extension = file
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !RECORDING_EXTENSIONS.contains(&extension.as_str()) {
        return Err(Error::Invalid(format!(
            "yt-dlp saved a .{extension} file, which Librelog cannot read."
        )));
    }
    let mut guard = guard;
    guard.file = file;
    guard.title = title;
    Ok(guard)
}

/// yt-dlp prints the title before downloading and the saved path after.
fn parse_yt_dlp_output(stdout: &str) -> Option<(Option<String>, PathBuf)> {
    let lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let file = PathBuf::from(*lines.last()?);
    let title = (lines.len() > 1)
        .then(|| lines[0].to_string())
        .filter(|title| title != "NA");
    Some((title, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(value: &str) -> url::Url {
        parse_link(value).unwrap()
    }

    #[test]
    fn only_web_links_are_accepted() {
        assert!(parse_link("file:///etc/passwd").is_err());
        assert!(parse_link("not a link").is_err());
        assert!(parse_link(" https://example.com/a.mp3 ").is_ok());
    }

    #[test]
    fn video_pages_go_to_the_extractor() {
        assert!(is_video_page(&url("https://www.youtube.com/watch?v=abc")));
        assert!(is_video_page(&url("https://youtu.be/abc")));
        assert!(!is_video_page(&url("https://cdn.example.com/talk.mp4")));
    }

    #[test]
    fn the_extension_comes_from_the_link_then_the_content_type() {
        assert_eq!(
            download_extension(
                &url("https://x.test/a/Call.MOV?sig=1"),
                Some("application/octet-stream")
            ),
            Some("mov".into())
        );
        assert_eq!(
            download_extension(
                &url("https://x.test/download?id=7"),
                Some("audio/mpeg; charset=binary")
            ),
            Some("mp3".into())
        );
        assert_eq!(
            download_extension(&url("https://x.test/page"), Some("text/html")),
            None
        );
        assert_eq!(
            download_extension(&url("https://x.test/page.html"), None),
            None
        );
    }

    #[test]
    fn the_title_is_the_file_name_in_the_link() {
        assert_eq!(
            title_from_link(&url("https://x.test/files/Team%20sync.m4a")),
            Some("Team sync".into())
        );
        assert_eq!(title_from_link(&url("https://x.test/")), None);
    }

    #[test]
    fn reads_the_title_and_path_yt_dlp_prints() {
        assert_eq!(
            parse_yt_dlp_output("Quarterly review\n/tmp/x/download.m4a\n"),
            Some((
                Some("Quarterly review".into()),
                PathBuf::from("/tmp/x/download.m4a")
            ))
        );
        assert_eq!(
            parse_yt_dlp_output("/tmp/x/download.webm\n"),
            Some((None, PathBuf::from("/tmp/x/download.webm")))
        );
        assert_eq!(parse_yt_dlp_output(""), None);
    }
}
