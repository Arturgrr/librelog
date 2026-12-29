use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use anlg_db_core::Db;

use super::*;
use crate::store;

struct Desk {
    folder: tempfile::TempDir,
    db: Arc<Db>,
    index: SemanticIndex,
}

impl Desk {
    async fn open(address: &str, sha256: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let db = Db::connect_local_plain(folder.path().join("app.db"))
            .await
            .unwrap();
        let db = Arc::new(db);
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let index = testing::engine(address, sha256).index(db.clone(), folder.path());
        Self { folder, db, index }
    }

    async fn note(&self, title: &str, sensitive: bool) -> String {
        let note = store::create_note(&self.db, "").await.unwrap();
        store::rename_note(&self.db, &note, title).await.unwrap();
        let body = anlg_tiptap::md_to_tiptap_json("Something").unwrap();
        sqlx::query("UPDATE session_documents SET body = ? WHERE session_id = ?")
            .bind(body.to_string())
            .bind(&note)
            .execute(self.db.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE sessions SET sensitive = ? WHERE id = ?")
            .bind(sensitive)
            .bind(&note)
            .execute(self.db.pool())
            .await
            .unwrap();
        note
    }

    async fn find(&self, query: &str) -> Vec<String> {
        let input = SemanticSearchInput {
            query: query.into(),
            limit: Some(1),
            ..SemanticSearchInput::default()
        };
        let page = self.index.search(input).await.unwrap();
        page.meetings.into_iter().map(|it| it.meeting.id).collect()
    }

    async fn until(&self, what: &str, check: impl Fn(&Status) -> bool) {
        let start = Instant::now();
        while !check(&self.index.status().await.unwrap()) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {what}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_comes_indexes_what_is_not_sensitive_and_goes() {
    let ready = Arc::new(AtomicBool::new(true));
    let (address, sha256) = crate::models::testing::serve_files(testing::file(), ready).unwrap();
    let desk = Desk::open(&address, &sha256).await;
    let budget = desk.note("Orçamento do trimestre", false).await;
    desk.note("Reforma da cozinha", false).await;
    desk.note("Dinheiro que falta", true).await;
    store::set_setting(&desk.db, SETTING, true.into())
        .await
        .unwrap();
    let index = desk.index.clone();
    let runs = tokio::spawn(async move { index.run().await });
    assert!(!desk.index.status().await.unwrap().downloaded);

    desk.index.download().await.unwrap();
    desk.until("the index", |it| it.index.indexed_meetings == 2)
        .await;
    assert_eq!(desk.index.status().await.unwrap().index.total_meetings, 2);
    // The note doesn't have this word.
    assert_eq!(desk.find("money").await, [budget]);

    desk.index.delete().await.unwrap();
    let status = desk.index.status().await.unwrap();
    assert!(!status.downloaded && status.index.indexed_meetings == 0);
    assert!(
        !desk
            .folder
            .path()
            .join("models/made-up/model.onnx")
            .exists()
    );
    runs.abort();
}
