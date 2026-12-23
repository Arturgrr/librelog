use sqlx::SqlitePool;

/// Every column that holds the full path of a file, by itself or inside JSON. Notes and their
/// attachments keep relative ones.
const PATH_COLUMNS: &[(&str, &str)] = &[
    ("app_settings", "value_json"),
    ("dictation_history", "audio_path"),
    ("local_recording_import_jobs", "file_path"),
    ("local_recording_import_worker", "vault_path"),
];

/// Replaces the start of the paths saved in the database, for a portable copy whose drive has
/// another letter now. All or nothing.
pub async fn replace_saved_path_prefixes(
    pool: &SqlitePool,
    replacements: &[(String, String)],
) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    for (table, column) in PATH_COLUMNS {
        // A database last opened by an older version may not have every table yet.
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pragma_table_info(?) WHERE name = ?)")
                .bind(table)
                .bind(column)
                .fetch_one(&mut *transaction)
                .await?;
        if !exists {
            continue;
        }
        let update = format!(
            "UPDATE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1) > 0"
        );
        for (from, to) in replacements {
            sqlx::query(sqlx::AssertSqlSafe(update.clone()))
                .bind(from)
                .bind(to)
                .execute(&mut *transaction)
                .await?;
        }
    }
    transaction.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn saved_paths_get_the_new_drive_letter() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        let replacements = [(r"E:\\App\\".to_string(), r"F:\\App\\".to_string())];
        // Before the first migration there is nothing to change.
        replace_saved_path_prefixes(db.pool(), &replacements)
            .await
            .unwrap();

        crate::prepare_schema(&db).await.unwrap();
        for (table, column) in PATH_COLUMNS {
            let found: i64 =
                sqlx::query_scalar("SELECT count(*) FROM pragma_table_info(?) WHERE name = ?")
                    .bind(table)
                    .bind(column)
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            assert_eq!(found, 1, "{table}.{column}");
        }
        let folder = serde_json::json!(r"E:\App\data\captures").to_string();
        sqlx::query(
            "INSERT INTO app_settings (id, value_json) VALUES ('capture_folder', ?), ('theme', '\"dark\"')",
        )
        .bind(&folder)
        .execute(db.pool())
        .await
        .unwrap();
        replace_saved_path_prefixes(db.pool(), &replacements)
            .await
            .unwrap();
        let saved: Vec<String> =
            sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id IN ('capture_folder', 'theme') ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(
            saved,
            [
                serde_json::json!(r"F:\App\data\captures").to_string(),
                r#""dark""#.to_string()
            ]
        );
    }
}
