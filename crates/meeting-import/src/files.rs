//! Files, folders and ZIP files, each document or transcript a meeting.

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use crate::{
    Error, ImportedMeeting, Result, Stop, document, folder_path, language_of, macwhisper, spoken,
    subtitle, text,
};

/// What the file picker offers.
pub const EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "docx", "pdf", "srt", "vtt", "html", "json", "zip",
];

const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 16;

#[derive(Debug, Default)]
pub struct ReadFiles {
    pub meetings: Vec<ImportedMeeting>,
    /// A file's name and why it could not be read.
    pub failures: Vec<(String, String)>,
    /// Files of other kinds found in folders and ZIP files.
    pub skipped: u32,
}

/// Reads the files, and those inside the folders and ZIP files, among
/// `paths`. `progress` hears how many are done out of how many.
pub fn read_files(
    paths: &[PathBuf],
    stop: &Stop,
    mut progress: impl FnMut(usize, usize),
) -> Result<ReadFiles> {
    let mut reader = Reader {
        found: ReadFiles::default(),
        summaries: HashMap::new(),
        transcripts: HashMap::new(),
        left: MAX_TOTAL_BYTES,
        stop,
    };
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            reader.walk(path, &mut Vec::new(), &mut files);
        } else {
            files.push((path.clone(), String::new()));
        }
    }
    let total = files.len();
    for (done, (path, folder)) in files.into_iter().enumerate() {
        stop.check()?;
        progress(done, total);
        reader.file(&path, &folder)?;
    }
    progress(total, total);
    reader.pair();
    Ok(reader.found)
}

struct Reader<'a> {
    found: ReadFiles,
    /// Otter's bulk export writes `name_summary.txt` beside
    /// `name_transcript.txt`: the text by place and name.
    summaries: HashMap<(String, String), ImportedMeeting>,
    transcripts: HashMap<(String, String), usize>,
    left: u64,
    stop: &'a Stop,
}

impl Reader<'_> {
    fn walk(&mut self, dir: &Path, below: &mut Vec<String>, files: &mut Vec<(PathBuf, String)>) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => return self.fail(&dir.to_string_lossy(), &error.into()),
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            // A link can lead out of the folder, or around in it.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if below.len() < MAX_DEPTH {
                    below.push(name);
                    self.walk(&entry.path(), below, files);
                    below.pop();
                }
            } else if EXTENSIONS.contains(&extension(&name).as_str()) {
                let folder = folder_path(below.iter().map(String::as_str));
                files.push((entry.path(), folder));
            } else {
                self.found.skipped += 1;
            }
        }
    }

    fn file(&mut self, path: &Path, folder: &str) -> Result<()> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if extension(&name) == "zip" {
            return match self.zip(path, folder) {
                Err(Error::Cancelled) => Err(Error::Cancelled),
                Err(error) => {
                    self.fail(&name, &error);
                    Ok(())
                }
                Ok(()) => Ok(()),
            };
        }
        let place = path.parent().unwrap_or(path).to_string_lossy().into_owned();
        let modified = std::fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|time| i64::try_from(time.as_millis()).ok());
        match std::fs::File::open(path)
            .map_err(Error::from)
            .and_then(|file| self.bytes(file))
        {
            Ok(bytes) => self.document(&name, &place, folder, modified, &bytes),
            Err(error) => self.fail(&name, &error),
        }
        Ok(())
    }

    fn zip(&mut self, path: &Path, folder: &str) -> Result<()> {
        let file = std::io::BufReader::new(std::fs::File::open(path)?);
        self.archive(file, &path.to_string_lossy(), folder, true)
    }

    /// `outer` for one not inside another: Notion splits a large export into
    /// ZIP files inside the one it sends.
    fn archive(
        &mut self,
        file: impl Read + Seek,
        path: &str,
        folder: &str,
        outer: bool,
    ) -> Result<()> {
        let damaged = |error: zip::result::ZipError| Error::Damaged(error.to_string());
        let mut archive = zip::ZipArchive::new(file).map_err(damaged)?;
        if archive.len() > MAX_ZIP_ENTRIES {
            return Err(Error::TooLarge);
        }
        for index in 0..archive.len() {
            self.stop.check()?;
            let entry = match archive.by_index(index) {
                Ok(entry) => entry,
                Err(error) => {
                    self.fail(path, &damaged(error));
                    continue;
                }
            };
            if entry.is_dir() {
                continue;
            }
            // Nothing is written by these names; they only become folders.
            let full = entry.name().replace('\\', "/");
            let mut parts: Vec<&str> = full.split('/').filter(|part| !part.is_empty()).collect();
            let name = parts.pop().unwrap_or_default().to_owned();
            if name.starts_with('.') || parts.first() == Some(&"__MACOSX") {
                continue;
            }
            let kind = extension(&name);
            if (kind == "zip" && !outer) || !EXTENSIONS.contains(&kind.as_str()) {
                self.found.skipped += 1;
                continue;
            }
            let modified = entry.last_modified().and_then(|time| {
                document::local_ms(
                    chrono::NaiveDate::from_ymd_opt(
                        time.year().into(),
                        time.month().into(),
                        time.day().into(),
                    )?
                    .and_hms_opt(
                        time.hour().into(),
                        time.minute().into(),
                        time.second().into(),
                    )?,
                )
            });
            let place = format!("{path}/{}", parts.join("/"));
            // Notion puts everything in a folder of its own.
            let own = usize::from(
                parts
                    .first()
                    .is_some_and(|part| part.starts_with("Export-")),
            );
            let folder = folder_path(
                folder
                    .split('/')
                    .chain(parts.iter().skip(own).map(|part| notion_name(part).0)),
            );
            match self.bytes(entry) {
                Ok(bytes) if kind == "zip" => {
                    match self.archive(Cursor::new(bytes), &place, &folder, false) {
                        Err(Error::Cancelled) => return Err(Error::Cancelled),
                        Err(error) => self.fail(&name, &error),
                        Ok(()) => {}
                    }
                }
                Ok(bytes) => self.document(&name, &place, &folder, modified, &bytes),
                Err(error) => self.fail(&name, &error),
            }
        }
        Ok(())
    }

    fn bytes(&mut self, file: impl Read) -> Result<Vec<u8>> {
        let limit = MAX_FILE_BYTES.min(self.left);
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(Error::TooLarge);
        }
        self.left -= bytes.len() as u64;
        Ok(bytes)
    }

    fn document(
        &mut self,
        name: &str,
        place: &str,
        folder: &str,
        modified: Option<i64>,
        bytes: &[u8],
    ) {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let (stem, notion_id) = notion_name(stem);
        let mut meeting = ImportedMeeting {
            source: "file".into(),
            started_at: modified,
            ..Default::default()
        };
        let read = match extension(name).as_str() {
            "txt" => {
                text::read(&text::decode(bytes), &mut meeting);
                Ok(())
            }
            "md" | "markdown" => {
                document::markdown(&text::decode(bytes), &mut meeting);
                Ok(())
            }
            "srt" | "vtt" => {
                if subtitle::read(&text::decode(bytes), &mut meeting) {
                    Ok(())
                } else {
                    Err(Error::NoText)
                }
            }
            "html" => document::html(&text::decode(bytes), &mut meeting),
            "json" => {
                // Other apps keep their settings and lists in files like it.
                if !macwhisper::read(bytes, &mut meeting) {
                    self.found.skipped += 1;
                    return;
                }
                Ok(())
            }
            "docx" => document::docx(bytes, &mut meeting),
            "pdf" => document::pdf(bytes, &mut meeting),
            _ => Err(Error::Unsupported),
        };
        if let Err(error) = read {
            return self.fail(name, &error);
        }
        if meeting.turns.is_empty() && meeting.note.trim().is_empty() {
            return self.fail(name, &Error::NoText);
        }

        let (title, part) = Part::of(stem);
        if meeting.title.is_empty() {
            meeting.title = title.clone();
        }
        meeting.folders = std::iter::once(folder)
            .filter(|folder| !folder.is_empty())
            .map(str::to_owned)
            .chain(std::mem::take(&mut meeting.folders))
            .collect();
        meeting.language = language_of(&if meeting.turns.is_empty() {
            meeting.note.clone()
        } else {
            spoken(&meeting)
        });
        meeting.source_id = match notion_id {
            Some(id) => {
                // Before 0.24 a page was only a file.
                meeting.former_key = Some(format!("file:{}", digest(&meeting)));
                meeting.source = "notion".into();
                id.to_owned()
            }
            None => digest(&meeting),
        };
        let pair = (place.to_owned(), title.to_lowercase());
        match part {
            Some(Part::Summary) => {
                self.summaries.insert(pair, meeting);
            }
            Some(Part::Transcript) => {
                self.transcripts.insert(pair, self.found.meetings.len());
                self.found.meetings.push(meeting);
            }
            None => self.found.meetings.push(meeting),
        }
    }

    /// Gives each transcript its summary. A summary alone is still a note.
    fn pair(&mut self) {
        let mut summaries: Vec<_> = self.summaries.drain().collect();
        summaries.sort_by(|(a, _), (b, _)| a.cmp(b));
        for (pair, summary) in summaries {
            match self.transcripts.get(&pair) {
                Some(index) => self.found.meetings[*index].summary = summary.note,
                None => self.found.meetings.push(summary),
            }
        }
    }

    fn fail(&mut self, name: &str, error: &Error) {
        self.found
            .failures
            .push((name.to_owned(), error.to_string()));
    }
}

enum Part {
    Transcript,
    Summary,
}

impl Part {
    /// A file's name without what the exporter added to it.
    fn of(stem: &str) -> (String, Option<Self>) {
        let without = |suffix: &str| {
            let at = stem.len().checked_sub(suffix.len())?;
            let (name, end) = stem.split_at_checked(at)?;
            (end.eq_ignore_ascii_case(suffix) && !name.trim().is_empty()).then_some(name)
        };
        let (name, part) = if let Some(name) = without("_transcript") {
            (name, Some(Self::Transcript))
        } else if let Some(name) = without("_summary") {
            (name, Some(Self::Summary))
        } else {
            (stem, None)
        };
        let name = if part.is_some() && !name.contains(' ') {
            name.replace('_', " ")
        } else {
            name.to_owned()
        };
        (name.trim().to_owned(), part)
    }
}

/// A name without the id Notion's exports end it with, and the id.
fn notion_name(name: &str) -> (&str, Option<&str>) {
    name.len()
        .checked_sub(32)
        .and_then(|at| name.split_at_checked(at))
        .filter(|(_, id)| {
            id.bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
        .and_then(|(title, id)| Some((title.strip_suffix([' ', '_'])?, Some(id))))
        .unwrap_or((name, None))
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Names a file by what it says, so a copy with another name or date is the
/// same meeting.
pub(crate) fn digest(meeting: &ImportedMeeting) -> String {
    let mut hash = Sha256::new();
    hash.update(meeting.note.as_bytes());
    for turn in &meeting.turns {
        let speaker = turn
            .speaker
            .and_then(|index| meeting.speakers.get(index))
            .map_or("", |speaker| speaker.name.as_str());
        hash.update(format!("\n{}\t{speaker}\t{}", turn.start_ms, turn.text).as_bytes());
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn notions_export_keeps_its_folders_and_names_pages_by_their_id() {
        const PAGE: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
        const CHILD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let archive = |files: &[(String, Vec<u8>)]| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, content) in files {
                zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(content).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        let part = archive(&[
            (
                format!("Export-1/Project plan {PAGE}.md"),
                b"# Project plan\n\nShip it.".to_vec(),
            ),
            (
                format!("Export-1/Project plan {PAGE}/Ideas {CHILD}.html"),
                b"<html><head><title>Ideas</title><style>p{}</style></head><body><h1>Ideas</h1><ul><li>One</li></ul></body></html>".to_vec(),
            ),
            (format!("Export-1/Tasks {CHILD}.csv"), b"Name".to_vec()),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notion.zip");
        std::fs::write(&path, archive(&[("Export-1-Part-1.zip".into(), part)])).unwrap();

        let found = read_files(&[path], &Stop::default(), |_, _| {}).unwrap();
        let seen: Vec<_> = found
            .meetings
            .iter()
            .map(|m| (m.key(), m.title.as_str(), m.folders.join("+")))
            .collect();
        assert_eq!(
            seen,
            [
                (format!("notion:{PAGE}"), "Project plan", String::new()),
                (
                    format!("notion:{CHILD}"),
                    "Ideas",
                    "Project plan".to_owned()
                ),
            ]
        );
        assert!(found.meetings[1].note.contains("One"));

        let loose = dir.path().join("Project plan.md");
        std::fs::write(&loose, "# Project plan\n\nShip it.").unwrap();
        let as_before = read_files(&[loose], &Stop::default(), |_, _| {}).unwrap();
        assert_eq!(
            found.meetings[0].former_key,
            Some(as_before.meetings[0].key())
        );
        assert_eq!((found.skipped, found.failures.len()), (1, 0));
    }

    #[test]
    fn otters_zip_and_a_folder_of_files_become_meetings() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("otter.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        for (name, content) in [
            (
                "Sales/Weekly_sync_transcript.txt",
                "Ana  0:01\nVamos começar a reunião de hoje com os números do trimestre.\n\nBob  0:09\nCerto, eu trouxe a planilha com os resultados.\n\nTranscribed by https://otter.ai",
            ),
            ("Sales/weekly_sync_SUMMARY.txt", "Números do trimestre"),
            ("__MACOSX/x.txt", "x"),
            ("photo.png", "x"),
            ("../../evil.txt", "still only a note"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/b/Plan.md"), "Plan").unwrap();
        std::fs::write(dir.path().join("a/empty.txt"), " ").unwrap();

        let found = read_files(
            &[zip_path, dir.path().join("a")],
            &Stop::default(),
            |_, _| {},
        )
        .unwrap();
        let seen: Vec<_> = found
            .meetings
            .iter()
            .map(|m| (m.source.as_str(), m.title.as_str(), m.folders.join("+")))
            .collect();
        assert_eq!(
            seen,
            [
                ("otter", "Weekly sync", "Sales".to_owned()),
                ("file", "evil", String::new()),
                ("file", "Plan", "b".to_owned()),
            ]
        );
        assert_eq!(found.meetings[0].summary, "Números do trimestre");
        assert_eq!(found.meetings[0].language, "pt");
        assert_eq!(found.meetings[0].turns.len(), 2);
        assert_eq!(found.failures.len(), 1);
        assert_eq!(found.skipped, 1);

        let stop = Stop::default();
        stop.stop();
        assert!(matches!(
            read_files(&[dir.path().join("a")], &stop, |_, _| {}),
            Err(Error::Cancelled)
        ));
    }
}
