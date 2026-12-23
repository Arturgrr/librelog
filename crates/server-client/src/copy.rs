//! Moving an account from one server to another, such as from the Cloud to a
//! server at home: its spaces with their notes, its files and annotations.
//!
//! The old server is only read. Running it again copies what is missing, so
//! an interrupted move can continue. Published links stay on the old server,
//! because their addresses belong to it.

use std::collections::{HashMap, HashSet};

use anlg_e2ee::{RecoveryKey, WorkspaceKey};
use anlg_server_protocol::*;
use anlg_server_sync::OutgoingRow;
use reqwest::Method;
use serde_json::Value;

use crate::{Client, Error, PULL_BATCH, Result};

const PUSH_CHUNK: usize = 200;
const PUSH_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const FILE_PAGE: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyStep {
    Notes,
    Files,
    Annotations,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyProgress {
    pub step: CopyStep,
    /// The space, file or annotation being copied.
    pub name: String,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyReport {
    /// The new server's space for each old one.
    pub spaces: HashMap<String, String>,
    pub records: usize,
    pub files: usize,
    pub annotations: usize,
    /// What could not be copied, in words.
    pub problems: Vec<String>,
}

pub struct CopyTarget<'a> {
    /// Opens the encrypted spaces of the old server; they are left behind
    /// without it. The new server's spaces use the same recovery key.
    pub recovery: Option<&'a RecoveryKey>,
    /// This device's id on the new server.
    pub device_id: &'a str,
}

pub async fn copy_account(
    from: &Client,
    to: &Client,
    target: CopyTarget<'_>,
    progress: impl Fn(CopyProgress),
) -> Result<CopyReport> {
    let mut report = CopyReport::default();
    let owned: Vec<Space> = from
        .spaces()
        .await?
        .into_iter()
        .filter(|space| space.role == SpaceRole::Owner)
        .collect();
    let mut known = to.spaces().await?;
    for (index, space) in owned.iter().enumerate() {
        progress(CopyProgress {
            step: CopyStep::Notes,
            name: space.name.clone(),
            done: index,
            total: owned.len(),
        });
        if space.encrypted && target.recovery.is_none() {
            report.problems.push(format!(
                "{}: its recovery key is not on this computer",
                space.name
            ));
            continue;
        }
        let existing = known.iter().position(|other| {
            other.role == SpaceRole::Owner
                && other.name == space.name
                && other.encrypted == space.encrypted
                && other.team == space.team
        });
        let copy = match existing {
            Some(at) => known.remove(at),
            None => {
                to.create_space(&CreateSpace {
                    name: space.name.clone(),
                    team: space.team,
                    encrypted: Some(space.encrypted),
                    key_id: space.key_id.clone(),
                })
                .await?
            }
        };
        let _: Space = to
            .patch(
                &format!("/v1/spaces/{}", copy.id),
                &UpdateSpace {
                    name: None,
                    processing_allowed: Some(space.processing_allowed),
                    owner_user_id: None,
                    upload_recordings: Some(space.upload_recordings),
                    upload_attachments: Some(space.upload_attachments),
                },
            )
            .await?;
        report.records +=
            copy_records(from, to, space, &copy, &target, &mut report.problems).await?;
        report.spaces.insert(space.id.clone(), copy.id);
    }
    copy_files(from, to, &mut report, &progress).await?;
    copy_annotations(from, to, &mut report, &progress).await?;
    Ok(report)
}

/// The latest version of every record of a space.
async fn latest(client: &Client, space_id: &str) -> Result<HashMap<String, SyncChange>> {
    let mut records = HashMap::new();
    let mut cursor = 0;
    loop {
        let page = client.pull(space_id, cursor, PULL_BATCH).await?;
        let Some(last) = page.changes.last().map(|change| change.seq) else {
            return Ok(records);
        };
        for pulled in page.changes {
            records.insert(pulled.change.record_id.clone(), pulled.change);
        }
        cursor = last;
        if !page.has_more {
            return Ok(records);
        }
    }
}

fn keys(
    recovery: Option<&RecoveryKey>,
    from: &Space,
    to: &Space,
) -> Result<Option<(WorkspaceKey, WorkspaceKey)>> {
    if !from.encrypted {
        return Ok(None);
    }
    let recovery = recovery.ok_or_else(|| Error::Invalid("the recovery key is missing".into()))?;
    let key = |id: &str| {
        recovery
            .workspace_key(id)
            .map_err(|error| Error::Invalid(error.to_string()))
    };
    Ok(Some((key(&from.id)?, key(&to.id)?)))
}

async fn copy_records(
    from: &Client,
    to: &Client,
    space: &Space,
    copy: &Space,
    target: &CopyTarget<'_>,
    problems: &mut Vec<String>,
) -> Result<usize> {
    let keys = keys(target.recovery, space, copy)?;
    let writer = anlg_server_sync::writer_id(target.device_id);
    // What the new server already has is newer than this copy.
    let present: HashSet<String> = latest(to, &copy.id).await?.into_keys().collect();
    let mut unreadable = 0;
    let mut changes = Vec::new();
    for change in latest(from, &space.id).await?.into_values() {
        if change.deleted {
            continue;
        }
        let change = match &keys {
            None => change,
            Some((old, new)) => {
                let Ok(row) = anlg_server_sync::open_change(&change, &space.id, Some(old)) else {
                    unreadable += 1;
                    continue;
                };
                anlg_server_sync::to_sealed_change(
                    new,
                    &copy.id,
                    &writer,
                    1,
                    &OutgoingRow {
                        table: row.table,
                        row_id: row.row_id,
                        generation: 1,
                        row: row.row,
                    },
                    change.edited_at,
                )?
            }
        };
        if !present.contains(&change.record_id) {
            changes.push(change);
        }
    }
    if unreadable > 0 {
        problems.push(format!(
            "{}: {unreadable} items could not be decrypted",
            space.name
        ));
    }
    let total = changes.len();
    let mut batch = Vec::new();
    let mut bytes = 0;
    for change in changes {
        if batch.len() >= PUSH_CHUNK || bytes + change.payload.len() > PUSH_CHUNK_BYTES {
            push(to, &copy.id, std::mem::take(&mut batch)).await?;
            bytes = 0;
        }
        bytes += change.payload.len();
        batch.push(change);
    }
    push(to, &copy.id, batch).await?;
    Ok(total)
}

async fn push(to: &Client, space_id: &str, changes: Vec<SyncChange>) -> Result<()> {
    if !changes.is_empty() {
        to.push(
            space_id,
            &PushChanges {
                base_seq: 0,
                changes,
            },
        )
        .await?;
    }
    Ok(())
}

async fn all_files(client: &Client) -> Result<Vec<FileInfo>> {
    let mut files: Vec<FileInfo> = Vec::new();
    let mut before = i64::MAX;
    loop {
        let page: Vec<FileInfo> = client.get(&format!("/v1/files?before={before}")).await?;
        let full = page.len() >= FILE_PAGE;
        let Some(last) = page.last().map(|file| file.created_at) else {
            return Ok(files);
        };
        files.extend(page);
        // Files made in the same millisecond never straddle a page forever.
        before = last.min(before - 1);
        if !full {
            return Ok(files);
        }
    }
}

fn same_file(file: &FileInfo) -> (String, i64, Option<String>) {
    (file.name.clone(), file.size_bytes, file.parent_id.clone())
}

async fn copy_files(
    from: &Client,
    to: &Client,
    report: &mut CopyReport,
    progress: &impl Fn(CopyProgress),
) -> Result<()> {
    let present: HashSet<_> = all_files(to)
        .await?
        .iter()
        .filter(|file| file.status == FileStatus::Ready)
        .map(same_file)
        .collect();
    let files: Vec<FileInfo> = all_files(from)
        .await?
        .into_iter()
        .filter(|file| {
            file.status == FileStatus::Ready
                && !matches!(file.kind, FileKind::Annotation | FileKind::JobInput)
                && !present.contains(&same_file(file))
        })
        .collect();
    let total = files.len();
    for (done, file) in files.into_iter().enumerate() {
        progress(CopyProgress {
            step: CopyStep::Files,
            name: file.name.clone(),
            done,
            total,
        });
        if file.encrypted {
            report
                .problems
                .push(format!("{}: encrypted files are not copied", file.name));
            continue;
        }
        let space_id = file
            .space_id
            .as_ref()
            .and_then(|id| report.spaces.get(id).cloned());
        match copy_file(from, to, &file, space_id, file.parent_id.clone()).await {
            Ok(()) => report.files += 1,
            Err(error) => report.problems.push(format!("{}: {error}", file.name)),
        }
    }
    Ok(())
}

/// Sends a file on as it arrives, one part in memory at a time.
async fn copy_file(
    from: &Client,
    to: &Client,
    file: &FileInfo,
    space_id: Option<String>,
    parent_id: Option<String>,
) -> Result<()> {
    let mut source = from
        .request(Method::GET, &format!("/v1/files/{}", file.id))
        .timeout(std::time::Duration::from_secs(6 * 60 * 60))
        .send()
        .await?;
    if !source.status().is_success() {
        return Client::read::<Value>(source).await.map(drop);
    }
    let started = to
        .start_upload(&CreateFile {
            space_id,
            kind: file.kind,
            name: file.name.clone(),
            mime: file.mime.clone(),
            size_bytes: file.size_bytes,
            sha256: file.sha256.clone(),
            encrypted: false,
            parent_id,
        })
        .await?;
    let part_size = started.part_size.max(1) as usize;
    let mut buffer: Vec<u8> = Vec::with_capacity(part_size);
    let mut index = 0;
    while let Some(chunk) = source.chunk().await? {
        buffer.extend_from_slice(&chunk);
        while buffer.len() >= part_size {
            let rest = buffer.split_off(part_size);
            to.upload_part(&started.id, index, std::mem::replace(&mut buffer, rest))
                .await?;
            index += 1;
        }
    }
    if !buffer.is_empty() {
        to.upload_part(&started.id, index, buffer).await?;
    }
    to.complete_upload(&started.id).await.map(drop)
}

async fn copy_annotations(
    from: &Client,
    to: &Client,
    report: &mut CopyReport,
    progress: &impl Fn(CopyProgress),
) -> Result<()> {
    let spaces: Vec<(String, String)> = report
        .spaces
        .iter()
        .map(|(old, new)| (old.clone(), new.clone()))
        .collect();
    let mut pairs = Vec::new();
    for (old, new) in spaces {
        let present: HashSet<String> = annotations(to, &new)
            .await?
            .into_iter()
            .map(|annotation| annotation.id)
            .collect();
        pairs.extend(
            annotations(from, &old)
                .await?
                .into_iter()
                .filter(|annotation| !present.contains(&annotation.id))
                .map(|annotation| (annotation, new.clone())),
        );
    }
    let total = pairs.len();
    for (done, (annotation, space_id)) in pairs.into_iter().enumerate() {
        progress(CopyProgress {
            step: CopyStep::Annotations,
            name: annotation.app.clone().unwrap_or_default(),
            done,
            total,
        });
        match copy_annotation(from, to, &annotation, space_id).await {
            Ok(()) => report.annotations += 1,
            Err(error) => report
                .problems
                .push(format!("annotation {}: {error}", annotation.id)),
        }
    }
    Ok(())
}

async fn annotations(client: &Client, space_id: &str) -> Result<Vec<AnnotationInfo>> {
    let mut all: Vec<AnnotationInfo> = Vec::new();
    let mut before = i64::MAX;
    loop {
        let page: Vec<AnnotationInfo> = client
            .get(&format!(
                "/v1/annotations?space_id={space_id}&limit=500&before={before}"
            ))
            .await?;
        let full = page.len() >= 500;
        let Some(last) = page.last().map(|annotation| annotation.created_at) else {
            return Ok(all);
        };
        all.extend(page);
        before = last.min(before - 1);
        if !full {
            return Ok(all);
        }
    }
}

async fn copy_annotation(
    from: &Client,
    to: &Client,
    annotation: &AnnotationInfo,
    space_id: String,
) -> Result<()> {
    let manifest: Value = from
        .get(&format!("/v1/annotations/{}/manifest", annotation.id))
        .await?;
    let created: AnnotationInfo = to
        .post(
            "/v1/annotations",
            &CreateAnnotation {
                space_id: space_id.clone(),
                manifest,
                summary: annotation.summary.clone(),
            },
        )
        .await?;
    let copied = async {
        for file in &annotation.files {
            copy_file(
                from,
                to,
                file,
                Some(space_id.clone()),
                Some(created.id.clone()),
            )
            .await?;
        }
        for reply in &annotation.replies {
            let body = format!("**{}:** {}", reply.author_name, reply.body);
            let _: Value = to
                .post(
                    &format!("/v1/annotations/{}/replies", created.id),
                    &CreateAnnotationReply {
                        body,
                        link: reply.link.clone(),
                    },
                )
                .await?;
        }
        if annotation.status == AnnotationStatus::Resolved {
            let _: Value = to
                .patch(
                    &format!("/v1/annotations/{}", created.id),
                    &UpdateAnnotation {
                        status: Some(AnnotationStatus::Resolved),
                    },
                )
                .await?;
        }
        Ok(())
    }
    .await;
    if copied.is_err() {
        // Half an annotation would be taken for a copied one the next time.
        let _ = to.delete(&format!("/v1/annotations/{}", created.id)).await;
    }
    copied
}

/// Sends an annotation's folder: its manifest and summary, then its files.
/// Sending it again completes what is missing.
pub async fn upload_annotation(
    client: &Client,
    space_id: &str,
    dir: &std::path::Path,
) -> Result<AnnotationInfo> {
    let read = |name: &str| {
        std::fs::read(dir.join(name)).map_err(|error| Error::Invalid(format!("{name}: {error}")))
    };
    let manifest: Value = serde_json::from_slice(&read("annotation.json")?)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    let summary = String::from_utf8_lossy(&read("summary.md")?).into_owned();
    let created: AnnotationInfo = client
        .post(
            "/v1/annotations",
            &CreateAnnotation {
                space_id: space_id.to_string(),
                manifest,
                summary,
            },
        )
        .await?;
    let present: HashSet<(String, i64)> = created
        .files
        .iter()
        .filter(|file| file.status == FileStatus::Ready)
        .map(|file| (file.name.clone(), file.size_bytes))
        .collect();
    for (name, path) in bundle_files(dir)? {
        let mime = match path.extension().and_then(|e| e.to_str()) {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("mp4") => "video/mp4",
            Some("mov") => "video/quicktime",
            Some("webm") => "video/webm",
            Some("wav") => "audio/wav",
            Some("m4a") => "audio/mp4",
            Some("mp3") => "audio/mpeg",
            Some("ogg" | "opus") => "audio/ogg",
            _ => continue,
        };
        let size = std::fs::metadata(&path)
            .map_err(|error| Error::Invalid(error.to_string()))?
            .len() as i64;
        if size == 0 || present.contains(&(name.clone(), size)) {
            continue;
        }
        client
            .upload_path(
                &CreateFile {
                    space_id: Some(space_id.to_string()),
                    kind: FileKind::Annotation,
                    name,
                    mime: mime.into(),
                    size_bytes: size,
                    sha256: None,
                    encrypted: false,
                    parent_id: Some(created.id.clone()),
                },
                &path,
            )
            .await?;
    }
    client.get(&format!("/v1/annotations/{}", created.id)).await
}

/// The bundle's files with their names inside it, one folder deep.
fn bundle_files(dir: &std::path::Path) -> Result<Vec<(String, std::path::PathBuf)>> {
    let failed = |error: std::io::Error| Error::Invalid(error.to_string());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type().map_err(failed)?;
        if kind.is_file() {
            files.push((name, entry.path()));
        } else if kind.is_dir() {
            for inner in std::fs::read_dir(entry.path()).map_err(failed)? {
                let inner = inner.map_err(failed)?;
                if inner.file_type().map_err(failed)?.is_file() {
                    files.push((
                        format!("{name}/{}", inner.file_name().to_string_lossy()),
                        inner.path(),
                    ));
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

impl Client {
    /// Sends a file from disk, one part in memory at a time.
    pub async fn upload_path(
        &self,
        request: &CreateFile,
        path: &std::path::Path,
    ) -> Result<FileInfo> {
        let started = self.start_upload(request).await?;
        self.send_path(&started, path).await?;
        self.complete_upload(&started.id).await
    }

    /// Sends the parts of an upload already started.
    pub async fn send_path(&self, started: &FileInfo, path: &std::path::Path) -> Result<()> {
        use std::io::Read;
        let failed = |error: std::io::Error| Error::Invalid(error.to_string());
        let mut file = std::fs::File::open(path).map_err(failed)?;
        let part_size = started.part_size.max(1) as u64;
        let mut index = 0;
        loop {
            let mut part = Vec::new();
            (&mut file)
                .take(part_size)
                .read_to_end(&mut part)
                .map_err(failed)?;
            if part.is_empty() {
                return Ok(());
            }
            self.upload_part(&started.id, index, part).await?;
            index += 1;
        }
    }
}
