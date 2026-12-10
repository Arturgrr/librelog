use anlg_db_core::Db;
use anlg_db_execute::{DbExecutor, ProxyQueryMethod, ProxyQueryResult};
use anlg_db_reactive::{LiveQueryRuntime, QueryEventSink, SubscriptionRegistration};
use tauri::ipc::Channel;

use crate::{QueryEvent, Result, TransactionStatement};

mod open;
mod renderer;

pub use open::{open_app_db, open_app_db_unmigrated};

#[derive(Clone)]
pub struct QueryEventChannel {
    channel: Channel<QueryEvent>,
    session: std::sync::Arc<renderer::RendererSession>,
}

impl QueryEventChannel {
    #[cfg(test)]
    pub fn new(channel: Channel<QueryEvent>) -> Self {
        Self {
            channel,
            session: Default::default(),
        }
    }
}

impl QueryEventSink for QueryEventChannel {
    fn send_result(&self, rows: Vec<serde_json::Value>) -> std::result::Result<(), String> {
        self.session.send(&self.channel, QueryEvent::Result(rows))
    }

    fn send_error(&self, error: String) -> std::result::Result<(), String> {
        self.session.send(&self.channel, QueryEvent::Error(error))
    }
}

struct ExplicitRollbackTransaction {
    transaction: Option<sqlx::Transaction<'static, sqlx::Sqlite>>,
}

impl ExplicitRollbackTransaction {
    fn new(transaction: sqlx::Transaction<'static, sqlx::Sqlite>) -> Self {
        Self {
            transaction: Some(transaction),
        }
    }

    fn connection(&mut self) -> &mut sqlx::SqliteConnection {
        &mut *self
            .transaction
            .as_mut()
            .expect("transaction should be present")
    }

    async fn commit(mut self) -> std::result::Result<(), sqlx::Error> {
        self.transaction
            .take()
            .expect("transaction should be present")
            .commit()
            .await
    }

    async fn rollback(mut self) -> std::result::Result<(), sqlx::Error> {
        self.transaction
            .take()
            .expect("transaction should be present")
            .rollback()
            .await
    }
}

impl Drop for ExplicitRollbackTransaction {
    fn drop(&mut self) {
        let Some(transaction) = self.transaction.take() else {
            return;
        };

        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            tracing::error!("sqlite_transaction_cancelled_without_async_runtime");
            drop(transaction);
            return;
        };

        runtime.spawn(async move {
            if let Err(error) = transaction.rollback().await {
                tracing::error!(%error, "sqlite_cancelled_transaction_rollback_failed");
            }
        });
    }
}

pub struct PluginDbRuntime {
    db: std::sync::Arc<Db>,
    schema_ready: tokio::sync::OnceCell<()>,
    startup_tx: tokio::sync::watch::Sender<Option<std::result::Result<(), String>>>,
    startup_status: std::sync::RwLock<crate::StartupStatus>,
    executor: DbExecutor,
    live_query_runtime: LiveQueryRuntime<QueryEventChannel>,
    renderer_subscriptions: renderer::RendererSubscriptions,
    #[cfg(test)]
    pause_transaction_after_begin: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    transaction_started: tokio::sync::Notify,
}

impl PluginDbRuntime {
    pub fn new(db: std::sync::Arc<Db>) -> Self {
        // Plugin setup runs on the main thread, outside any Tokio runtime, and the
        // live query runtime spawns its dispatcher on construction.
        let handle = tokio::runtime::Handle::try_current()
            .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone());
        let _guard = handle.enter();
        let (startup_tx, _) = tokio::sync::watch::channel(None);
        Self {
            db: std::sync::Arc::clone(&db),
            schema_ready: tokio::sync::OnceCell::new(),
            startup_tx,
            startup_status: std::sync::RwLock::new(crate::StartupStatus::for_phase(
                crate::StartupPhase::PreparingDatabase,
            )),
            executor: DbExecutor::new(std::sync::Arc::clone(&db)),
            live_query_runtime: LiveQueryRuntime::new(db),
            renderer_subscriptions: Default::default(),
            #[cfg(test)]
            pause_transaction_after_begin: Default::default(),
            #[cfg(test)]
            transaction_started: Default::default(),
        }
    }

    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.db.pool()
    }

    /// Refreshes live queries over tables the CLI or another process wrote.
    pub fn notify_external_change(&self, tables: &[String]) {
        self.db.change_notifier().notify_external_change(tables);
    }

    /// Every table write, for native work that follows the data.
    pub fn subscribe_changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<anlg_db_change::TableChange> {
        self.db.change_notifier().subscribe()
    }

    #[cfg(test)]
    pub(crate) fn pause_next_transaction_after_begin(&self) {
        self.pause_transaction_after_begin
            .store(true, std::sync::atomic::Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) async fn wait_for_transaction_after_begin(&self) {
        self.transaction_started.notified().await;
    }

    pub(crate) async fn ensure_app_schema(&self) -> Result<()> {
        self.schema_ready
            .get_or_try_init(|| async {
                anlg_db_app::prepare_schema_with_progress(self.db.as_ref(), |progress| {
                    if progress.completed < progress.total {
                        self.set_startup_status_if_running(crate::StartupStatus {
                            phase: crate::StartupPhase::MigratingDatabase,
                            migration_current: Some(
                                u32::try_from(progress.completed + 1).unwrap_or(u32::MAX),
                            ),
                            migration_total: Some(
                                u32::try_from(progress.total).unwrap_or(u32::MAX),
                            ),
                        });
                    } else {
                        self.set_startup_status_if_running(crate::StartupStatus::for_phase(
                            crate::StartupPhase::PreparingDatabase,
                        ));
                    }
                })
                .await
            })
            .await?;
        Ok(())
    }

    pub(crate) fn set_startup_status_if_running(&self, status: crate::StartupStatus) {
        let mut current = self.startup_status.write().unwrap();
        if matches!(
            current.phase,
            crate::StartupPhase::Ready | crate::StartupPhase::Failed
        ) {
            return;
        }
        *current = status;
    }

    fn set_startup_status(&self, status: crate::StartupStatus) {
        *self.startup_status.write().unwrap() = status;
    }

    pub fn startup_status(&self) -> crate::StartupStatus {
        self.startup_status.read().unwrap().clone()
    }

    pub(crate) fn finish_startup(&self, result: std::result::Result<(), String>) {
        let phase = if result.is_ok() {
            crate::StartupPhase::Ready
        } else {
            crate::StartupPhase::Failed
        };
        self.set_startup_status(crate::StartupStatus::for_phase(phase));
        self.startup_tx.send_replace(Some(result));
    }

    pub async fn wait_until_ready(&self) -> Result<()> {
        let mut rx = self.startup_tx.subscribe();
        let outcome = rx
            .wait_for(|value| value.is_some())
            .await
            .map_err(|_| std::io::Error::other("database startup was interrupted"))?
            .clone();
        match outcome {
            Some(Ok(())) => Ok(()),
            Some(Err(message)) => Err(std::io::Error::other(message).into()),
            None => unreachable!("waited until startup reported a result"),
        }
    }

    pub async fn execute(
        &self,
        sql: String,
        params: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>> {
        self.ensure_app_schema().await?;
        Ok(self.executor.execute(sql, params).await?)
    }

    pub async fn execute_transaction(
        &self,
        statements: Vec<TransactionStatement>,
    ) -> Result<Vec<u64>> {
        self.ensure_app_schema().await?;
        let mut transaction =
            ExplicitRollbackTransaction::new(self.db.pool().begin_with("BEGIN IMMEDIATE").await?);
        #[cfg(test)]
        if self
            .pause_transaction_after_begin
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            self.transaction_started.notify_one();
            std::future::pending::<()>().await;
        }
        let mut rows_affected = Vec::with_capacity(statements.len());

        for (statement_index, statement) in statements.into_iter().enumerate() {
            let result = match bind_params(
                sqlx::query(sqlx::AssertSqlSafe(statement.sql.as_str())),
                &statement.params,
            )
            .execute(transaction.connection())
            .await
            {
                Ok(result) => result,
                Err(error) => {
                    if let Err(rollback_error) = transaction.rollback().await {
                        tracing::error!(
                            %rollback_error,
                            "sqlite_failed_transaction_rollback_failed"
                        );
                    }
                    return Err(error.into());
                }
            };
            let actual = result.rows_affected();
            if let Some(expected) = statement.expected_rows_affected
                && actual != expected
            {
                let error = crate::Error::UnexpectedRowsAffected {
                    statement_index,
                    expected,
                    actual,
                };
                if let Err(rollback_error) = transaction.rollback().await {
                    tracing::error!(
                        %rollback_error,
                        "sqlite_mismatched_transaction_rollback_failed"
                    );
                }
                return Err(error);
            }
            rows_affected.push(actual);
        }

        transaction.commit().await?;
        Ok(rows_affected)
    }

    pub async fn execute_proxy(
        &self,
        sql: String,
        params: Vec<serde_json::Value>,
        method: ProxyQueryMethod,
    ) -> Result<ProxyQueryResult> {
        self.ensure_app_schema().await?;
        Ok(self.executor.execute_proxy(sql, params, method).await?)
    }

    pub async fn cleanup_legacy_files(&self) -> Result<crate::LegacyCleanupResult> {
        crate::import::cleanup_legacy_files(self.db.pool()).await
    }

    pub async fn rerun_legacy_import(&self, dry_run: bool) -> Result<String> {
        crate::import::rerun_legacy_import(self.db.pool(), dry_run).await
    }

    pub async fn subscribe(
        &self,
        sql: String,
        params: Vec<serde_json::Value>,
        sink: QueryEventChannel,
    ) -> Result<SubscriptionRegistration> {
        self.ensure_app_schema().await?;
        let session = sink.session.clone();
        let registration = self.live_query_runtime.subscribe(sql, params, sink).await?;
        if !session.register(&registration.id) {
            let _ = self.live_query_runtime.unsubscribe(&registration.id).await;
            return Err(std::io::Error::other("live query renderer has closed").into());
        }
        Ok(registration)
    }

    pub async fn unsubscribe(&self, subscription_id: &str) -> anlg_db_reactive::Result<()> {
        let result = self.live_query_runtime.unsubscribe(subscription_id).await;
        self.renderer_subscriptions.remove(subscription_id);
        result
    }

    pub(crate) fn query_channel(
        &self,
        label: &str,
        channel: Channel<QueryEvent>,
    ) -> QueryEventChannel {
        QueryEventChannel {
            channel,
            session: self.renderer_subscriptions.session(label),
        }
    }

    pub(crate) fn close_webview_subscriptions(&self, label: &str) -> Vec<String> {
        self.renderer_subscriptions.close(label)
    }
}

fn bind_params<'q>(
    mut query: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    params: &[serde_json::Value],
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    for param in params {
        query = match param {
            serde_json::Value::Null => query.bind(None::<String>),
            serde_json::Value::Bool(value) => query.bind(*value),
            serde_json::Value::Number(value) => {
                if let Some(integer) = value.as_i64() {
                    query.bind(integer)
                } else {
                    query.bind(value.as_f64().unwrap_or_default())
                }
            }
            serde_json::Value::String(value) => query.bind(value.clone()),
            other => query.bind(other.to_string()),
        };
    }

    query
}

#[cfg(test)]
mod tests;
