use anlg_db_core::Db;

use super::*;

const MEETING: &str = "0b8f7a52-6d1e-4c57-9a53-2f1f7a9d1c11";
const CREATED_MS: i64 = 1_798_192_800_000;

struct Desk {
    db: Db,
    files: FsSyncCore,
    folder: tempfile::TempDir,
}

impl Desk {
    async fn new() -> Self {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO sessions (id, title, owner_user_id) VALUES (?, 'M', 'me')")
            .bind(MEETING)
            .execute(db.pool())
            .await
            .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let files = FsSyncCore::new(folder.path().to_owned());
        Self { db, files, folder }
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn clip(&self) -> Attachable {
        Attachable {
            capture_id: "clip".into(),
            kind: CaptureKind::Video,
            title: "Vídeo".into(),
            main: self.file("Downloads/clip.mp4", "movie"),
            thumbnail: Some(self.file("library/clip/thumbnail.png", "still")),
            video: None,
            frames: Vec::new(),
            prefix: None,
            created_ms: CREATED_MS,
            duration_ms: 4_000,
            width: 640,
            height: 480,
            narration: None,
            summary: None,
        }
    }

    async fn attach(&self, item: &Attachable) -> Result<MeetingCapture, AttachError> {
        attach_capture(self.db.pool(), &self.files, MEETING, item).await
    }

    async fn refresh(&self, item: Attachable) -> usize {
        refresh_captures(self.db.pool(), &self.files, "clip", || async {
            Ok(Some(item))
        })
        .await
        .unwrap()
    }

    async fn load(&self) -> Vec<MeetingCapture> {
        load_captures(self.db.pool(), MEETING).await.unwrap()
    }

    /// The copies on disk, which the database has to list too.
    async fn copies(&self) -> Vec<String> {
        let mut found: Vec<String> = self
            .files
            .attachment_list(MEETING)
            .unwrap()
            .into_iter()
            .map(|file| file.attachment_id)
            .collect();
        found.sort();
        let listed: Vec<String> = sqlx::query_scalar(
            "SELECT filename FROM session_attachments
             WHERE session_id = ? AND deleted_at IS NULL ORDER BY filename",
        )
        .bind(MEETING)
        .fetch_all(self.db.pool())
        .await
        .unwrap();
        assert_eq!(found, listed);
        found
    }

    async fn run(&self, sql: &'static str) {
        sqlx::query(sql).execute(self.db.pool()).await.unwrap();
    }
}

#[tokio::test]
async fn copies_a_recording_and_its_still_into_the_meeting_and_lists_it() {
    let desk = Desk::new().await;
    let attached = desk.attach(&desk.clip()).await.unwrap();
    assert_eq!(desk.copies().await, ["clip-thumbnail.png", "clip.mp4"]);
    assert_eq!(desk.load().await, [attached]);

    let (title, body, hash, metadata, order, author): (
        String,
        String,
        String,
        String,
        i64,
        String,
    ) = sqlx::query_as(
        "SELECT title, body, source_hash, generation_metadata_json, sort_order, created_by
             FROM session_documents WHERE kind = 'meeting_capture' AND body_format = 'json'",
    )
    .fetch_one(desk.db.pool())
    .await
    .unwrap();
    // As the desktop app writes it.
    assert_eq!(
        body,
        format!(r#"{{"id":"{MEETING}:meeting-capture:clip","captureId":"clip","kind":"video","#)
            + r#""attachmentId":"clip.mp4","thumbnailId":"clip-thumbnail.png","#
            + r#""capturedAt":"2026-12-25T10:00:00.000Z","durationMs":4000,"width":640,"#
            + r#""height":480,"narration":null,"summary":null,"videoId":null,"frameIds":[]}"#
    );
    assert_eq!((title.as_str(), hash.as_str()), ("Vídeo", "clip.mp4"));
    assert_eq!(metadata, r#"{"source":"meeting_capture","version":1}"#);
    assert_eq!((order, author.as_str()), (CREATED_MS, "me"));
}

#[tokio::test]
async fn keeps_an_annotations_video_frames_and_words_without_the_paths_retention_removes() {
    let desk = Desk::new().await;
    let id = "2026-12-25-ab";
    let dir = desk.folder.path().join(id).to_string_lossy().into_owned();
    let annotation = AnnotationFiles {
        id: id.into(),
        summary: format!(
            "[Librelog annotation · 9s · {dir}]\nOpen contact-sheet.png first.\n\
             ① 0:01 — this button\n   ⌕ frames/frame-01-detail.png"
        ),
        dir,
        created_ms: CREATED_MS,
        duration_ms: 9_000,
        narration: " this button ".into(),
        contact_sheet: desk.file(&format!("{id}/contact-sheet.png"), "sheet"),
        video: Some(desk.file(&format!("{id}/screen.mp4"), "movie")),
        frames: vec![desk.file(&format!("{id}/frames/frame-01.png"), "frame")],
    };
    desk.attach(&annotation.attachable("Annotation".into()))
        .await
        .unwrap();
    let saved = desk.load().await.remove(0);
    assert_eq!(saved.kind, CaptureKind::Annotation);
    assert_eq!(saved.attachment_id, "2026-12-25-ab-contact-sheet.png");
    assert_eq!(saved.video_id.as_deref(), Some("2026-12-25-ab-screen.mp4"));
    assert_eq!(saved.frame_ids, ["2026-12-25-ab-frame-01.png"]);
    assert_eq!(saved.narration.as_deref(), Some("this button"));
    assert_eq!(
        saved.summary.as_deref(),
        Some("[Librelog annotation · 9s]\n① 0:01 — this button")
    );
    assert_eq!(desk.copies().await.len(), 3);
}

#[tokio::test]
async fn leaves_no_copies_behind_when_one_fails_or_it_cannot_be_listed() {
    let desk = Desk::new().await;
    let mut clip = desk.clip();
    clip.thumbnail = Some(desk.folder.path().join("gone.png"));
    assert!(matches!(
        desk.attach(&clip).await,
        Err(AttachError::Failed(_))
    ));
    assert!(desk.copies().await.is_empty());

    desk.run(
        "CREATE TRIGGER full BEFORE INSERT ON session_documents
         BEGIN SELECT RAISE(ABORT, 'disk full'); END",
    )
    .await;
    let error = desk.attach(&desk.clip()).await.unwrap_err();
    assert!(error.to_string().contains("disk full"));
    assert!(desk.copies().await.is_empty());
    assert!(desk.load().await.is_empty());
    assert!(clip.main.exists());
}

#[tokio::test]
async fn puts_an_edited_capture_in_the_place_of_the_copy_the_meeting_has() {
    let desk = Desk::new().await;
    desk.attach(&desk.clip()).await.unwrap();
    let mut edited = desk.clip();
    edited.main = desk.file("Downloads/edited.mp4", "shorter");
    assert_eq!(desk.refresh(edited).await, 1);
    let saved = desk.load().await;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].attachment_id, "edited.mp4");
    assert_eq!(desk.copies().await, ["edited-thumbnail.png", "edited.mp4"]);

    // A copy the person deleted leaves its name to the new one, which stays.
    desk.files.attachment_remove(MEETING, "edited.mp4").unwrap();
    let mut again = desk.clip();
    again.main = desk.file("Downloads/edited.mp4", "shorter still");
    let again = desk.attach(&again).await.unwrap();
    assert_eq!(again.attachment_id, "edited.mp4");
    assert!(desk.copies().await.contains(&again.attachment_id));
}

#[tokio::test]
async fn copies_nothing_into_a_note_that_was_deleted() {
    let desk = Desk::new().await;
    desk.run("UPDATE sessions SET deleted_at = '2026-12-25T10:00:00.000Z'")
        .await;
    assert_eq!(desk.attach(&desk.clip()).await, Err(AttachError::NoteGone));
    assert!(desk.copies().await.is_empty());
}

#[tokio::test]
async fn does_not_bring_back_a_capture_removed_while_it_was_refreshed() {
    let desk = Desk::new().await;
    let attached = desk.attach(&desk.clip()).await.unwrap();
    let refreshed = refresh_captures(desk.db.pool(), &desk.files, "clip", || async {
        let removed = remove_capture(desk.db.pool(), &desk.files, MEETING, &attached.id).await?;
        assert_eq!(removed.as_ref(), Some(&attached));
        Ok(Some(desk.clip()))
    })
    .await;
    assert_eq!(refreshed, Ok(0));
    assert!(desk.load().await.is_empty());
    assert!(desk.copies().await.is_empty());
    let again = remove_capture(desk.db.pool(), &desk.files, MEETING, &attached.id).await;
    assert_eq!(again, Ok(None));

    // Its card can attach it again.
    desk.attach(&desk.clip()).await.unwrap();
    assert_eq!(desk.load().await.len(), 1);
}

#[tokio::test]
async fn looks_no_capture_up_when_no_meeting_has_it() {
    let desk = Desk::new().await;
    let refreshed = refresh_captures(desk.db.pool(), &desk.files, "clip", || async {
        panic!("looked up")
    })
    .await;
    assert_eq!(refreshed, Ok(0));
}

#[tokio::test]
async fn reads_what_the_desktop_app_wrote_oldest_first_and_skips_what_it_cannot_read() {
    let desk = Desk::new().await;
    desk.attach(&desk.clip()).await.unwrap();
    desk.run(
        r#"INSERT INTO session_documents (id, session_id, kind, body_format, body, sort_order)
           SELECT 'early', id, 'meeting_capture', 'json', '{"id":"x","captureId":"a","kind":"gif","attachmentId":"a.gif","thumbnailId":null,"capturedAt":"2026-12-25T09:00:00.000Z","durationMs":1500.5}', 1 FROM sessions
           UNION ALL SELECT 'broken', id, 'meeting_capture', 'json', '{', 2 FROM sessions
           UNION ALL SELECT 'undated', id, 'meeting_capture', 'json', '{"kind":"gif","attachmentId":"a.gif","capturedAt":"?"}', 3 FROM sessions
           UNION ALL SELECT 'memo', id, 'note', 'json', '{}', 4 FROM sessions"#,
    )
    .await;
    let loaded = desk.load().await;
    assert_eq!(loaded.len(), 2);
    assert_eq!(
        (loaded[0].id.as_str(), loaded[0].duration_ms),
        ("early", 1_500)
    );
    assert_eq!(loaded[1].capture_id, "clip");
}
