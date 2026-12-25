use std::path::PathBuf;

use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use tokio::sync::{mpsc, oneshot};

use crate::constants;
use crate::error::AppError;
use crate::models::app::AppModel;
use crate::models::bundle::BatchCategoryRequest;
use crate::models::category::CategoryModel;
use crate::models::request::{
    AddUrlBrowseTimeRequest, CreateAppRequest, CreateCategoryRequest, UpdateAppDurationRequest,
    UpdateAppRequest, UpdateCategoryRequest, UpdateSitesCategoryRequest,
};
use crate::models::web::{WebSiteCategoryModel, WebSiteModel};
use crate::plugins::service as plugin_service;
use crate::services::app_data::AppDataService;
use crate::services::app_timer::AppTimerService;
use crate::services::category::CategoryService;
use crate::services::data::DataService;
use crate::services::web_data::{self, WebDataService};
use crate::services::web_domain::extract_domain_scheme;

enum WriteCmd {
    Browse {
        req: AddUrlBrowseTimeRequest,
        favicons_dir: Option<PathBuf>,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    AppDuration {
        req: UpdateAppDurationRequest,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    UpdateIcon {
        site_id: i64,
        url_id: i64,
        relative_path: String,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    CreateApp {
        req: CreateAppRequest,
        reply: oneshot::Sender<Result<AppModel, AppError>>,
    },
    UpdateApp {
        id: i64,
        req: UpdateAppRequest,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    BatchUpdateCategory {
        req: BatchCategoryRequest,
        reply: oneshot::Sender<Result<Vec<AppModel>, AppError>>,
    },
    CreateCategory {
        req: CreateCategoryRequest,
        reply: oneshot::Sender<Result<CategoryModel, AppError>>,
    },
    UpdateCategory {
        id: i64,
        req: UpdateCategoryRequest,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    RestoreSystemCategory {
        id: i64,
        reply: oneshot::Sender<Result<CategoryModel, AppError>>,
    },
    DeleteCategory {
        id: i64,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    ApplyDirectoryMatch {
        patterns: Option<Vec<String>>,
        reply: oneshot::Sender<Result<usize, AppError>>,
    },
    ClearAppData {
        app_id: i64,
        month: Option<chrono::NaiveDate>,
        tz_id: String,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    ClearRange {
        start: chrono::NaiveDate,
        end: chrono::NaiveDate,
        tz_id: String,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    CreateWebSiteCategory {
        data: WebSiteCategoryModel,
        reply: oneshot::Sender<Result<WebSiteCategoryModel, AppError>>,
    },
    UpdateWebSiteCategory {
        id: i64,
        data: WebSiteCategoryModel,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    DeleteWebSiteCategory {
        id: i64,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    UpdateWebSite {
        id: i64,
        website: WebSiteModel,
        reply: oneshot::Sender<Result<Option<WebSiteModel>, AppError>>,
    },
    UpdateWebSitesCategory {
        req: UpdateSitesCategoryRequest,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    ClearWebData {
        start: Option<chrono::NaiveDate>,
        end: Option<chrono::NaiveDate>,
        site_id: Option<i64>,
        tz_id: String,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    ApplyUrlMatch {
        patterns: Option<Vec<String>>,
        reply: oneshot::Sender<Result<usize, AppError>>,
    },
    UpsertPluginRecord {
        plugin_id: String,
        key: String,
        value: Value,
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    CleanupDedup {
        reply: oneshot::Sender<Result<u64, AppError>>,
    },
    CleanupSessions {
        days: i64,
        reply: oneshot::Sender<Result<u64, AppError>>,
    },
    TrimPluginRecords {
        reply: oneshot::Sender<Result<u64, AppError>>,
    },
    Optimize {
        reply: oneshot::Sender<Result<(), AppError>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

#[derive(Clone)]
pub struct WriteHandle {
    tx: mpsc::Sender<WriteCmd>,
}

pub struct DbWriter;

impl DbWriter {
    pub async fn start(pool: SqlitePool) -> Result<WriteHandle, AppError> {
        let conn = pool.acquire().await?;
        let (tx, mut rx) = mpsc::channel(constants::WRITE_QUEUE_CAPACITY);
        let handle = WriteHandle { tx: tx.clone() };
        let icon_handle = WriteHandle { tx };
        let reconnect_pool = pool.clone();
        let read_pool = pool.clone();
        tokio::spawn(async move {
            const RETRY_MIN: std::time::Duration = std::time::Duration::from_millis(250);
            const RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(2);
            let mut conn = Some(conn);
            let mut backoff = RETRY_MIN;
            while let Some(cmd) = rx.recv().await {
                let cmd = match cmd {
                    WriteCmd::Shutdown { reply } => {
                        let _ = reply.send(());
                        break;
                    }
                    other => other,
                };
                if conn.is_none() {
                    match reconnect_pool.acquire().await {
                        Ok(new_conn) => {
                            conn = Some(new_conn);
                            backoff = RETRY_MIN;
                        }
                        Err(error) => {
                            tracing::error!(
                                target: "taix_server::writer",
                                "failed to reacquire database writer connection, will retry: {}",
                                error
                            );
                            // 丢弃当前命令的 reply sender，让调用方立即得到错误；writer 继续存活
                            drop(cmd);
                            tokio::time::sleep(backoff).await;
                            backoff = (backoff * 2).min(RETRY_MAX);
                            continue;
                        }
                    }
                }
                let healthy = match conn.as_mut() {
                    Some(open) => process(cmd, &mut **open, &icon_handle, &read_pool).await,
                    None => false,
                };
                if healthy {
                    continue;
                }
                tracing::warn!(
                    target: "taix_server::writer",
                    "database connection unhealthy; closing and reacquiring on next write"
                );
                if let Some(old) = conn.take() {
                    let _ = old.close().await;
                }
            }
        });
        Ok(handle)
    }
}

impl WriteHandle {
    async fn call<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<T, AppError>>) -> WriteCmd,
    ) -> Result<T, AppError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(make(reply))
            .await
            .map_err(|_| AppError::Internal("database writer unavailable".to_string()))?;
        rx.await
            .map_err(|_| AppError::Internal("database write failed: writer busy or unavailable".to_string()))?
    }

    pub async fn add_url_browse_time(
        &self,
        req: AddUrlBrowseTimeRequest,
        favicons_dir: Option<PathBuf>,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::Browse {
            req,
            favicons_dir,
            reply,
        })
        .await
    }

    pub async fn update_app_duration(&self, req: UpdateAppDurationRequest) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::AppDuration { req, reply })
            .await
    }

    pub async fn update_icon(
        &self,
        site_id: i64,
        url_id: i64,
        relative_path: String,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::UpdateIcon {
            site_id,
            url_id,
            relative_path,
            reply,
        })
        .await
    }

    pub async fn create_app(&self, req: CreateAppRequest) -> Result<AppModel, AppError> {
        self.call(|reply| WriteCmd::CreateApp { req, reply }).await
    }

    pub async fn update_app(&self, id: i64, req: UpdateAppRequest) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::UpdateApp { id, req, reply })
            .await
    }

    pub async fn batch_update_category(
        &self,
        req: BatchCategoryRequest,
    ) -> Result<Vec<AppModel>, AppError> {
        self.call(|reply| WriteCmd::BatchUpdateCategory { req, reply })
            .await
    }

    pub async fn create_category(
        &self,
        req: CreateCategoryRequest,
    ) -> Result<CategoryModel, AppError> {
        self.call(|reply| WriteCmd::CreateCategory { req, reply })
            .await
    }

    pub async fn update_category(
        &self,
        id: i64,
        req: UpdateCategoryRequest,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::UpdateCategory { id, req, reply })
            .await
    }

    pub async fn restore_system_category(&self, id: i64) -> Result<CategoryModel, AppError> {
        self.call(|reply| WriteCmd::RestoreSystemCategory { id, reply })
            .await
    }

    pub async fn delete_category(&self, id: i64) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::DeleteCategory { id, reply })
            .await
    }

    pub async fn apply_directory_match(
        &self,
        patterns: Option<Vec<String>>,
    ) -> Result<usize, AppError> {
        self.call(|reply| WriteCmd::ApplyDirectoryMatch { patterns, reply })
            .await
    }

    pub async fn clear_app_data(
        &self,
        app_id: i64,
        month: Option<chrono::NaiveDate>,
        tz_id: String,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::ClearAppData {
            app_id,
            month,
            tz_id,
            reply,
        })
        .await
    }

    pub async fn clear_range(
        &self,
        start: chrono::NaiveDate,
        end: chrono::NaiveDate,
        tz_id: String,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::ClearRange {
            start,
            end,
            tz_id,
            reply,
        })
        .await
    }

    pub async fn create_web_site_category(
        &self,
        data: WebSiteCategoryModel,
    ) -> Result<WebSiteCategoryModel, AppError> {
        self.call(|reply| WriteCmd::CreateWebSiteCategory { data, reply })
            .await
    }

    pub async fn update_web_site_category(
        &self,
        id: i64,
        data: WebSiteCategoryModel,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::UpdateWebSiteCategory { id, data, reply })
            .await
    }

    pub async fn delete_web_site_category(&self, id: i64) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::DeleteWebSiteCategory { id, reply })
            .await
    }

    pub async fn update_web_site(
        &self,
        id: i64,
        website: WebSiteModel,
    ) -> Result<Option<WebSiteModel>, AppError> {
        self.call(|reply| WriteCmd::UpdateWebSite {
            id,
            website,
            reply,
        })
        .await
    }

    pub async fn update_web_sites_category(
        &self,
        req: UpdateSitesCategoryRequest,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::UpdateWebSitesCategory { req, reply })
            .await
    }

    pub async fn clear_web_data(
        &self,
        start: Option<chrono::NaiveDate>,
        end: Option<chrono::NaiveDate>,
        site_id: Option<i64>,
        tz_id: String,
    ) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::ClearWebData {
            start,
            end,
            site_id,
            tz_id,
            reply,
        })
        .await
    }

    pub async fn apply_url_match(&self, patterns: Option<Vec<String>>) -> Result<usize, AppError> {
        self.call(|reply| WriteCmd::ApplyUrlMatch { patterns, reply })
            .await
    }

    pub async fn upsert_plugin_record(
        &self,
        plugin_id: &str,
        key: &str,
        value: &Value,
    ) -> Result<(), AppError> {
        let plugin_id = plugin_id.to_string();
        let key = key.to_string();
        let value = value.clone();
        self.call(|reply| WriteCmd::UpsertPluginRecord {
            plugin_id,
            key,
            value,
            reply,
        })
        .await
    }

    pub async fn cleanup_expired_dedup_records(&self) -> Result<u64, AppError> {
        self.call(|reply| WriteCmd::CleanupDedup { reply }).await
    }

    pub async fn cleanup_expired_sessions(&self, days: i64) -> Result<u64, AppError> {
        self.call(|reply| WriteCmd::CleanupSessions { days, reply })
            .await
    }

    pub async fn trim_plugin_records(&self) -> Result<u64, AppError> {
        self.call(|reply| WriteCmd::TrimPluginRecords { reply })
            .await
    }

    pub async fn optimize(&self) -> Result<(), AppError> {
        self.call(|reply| WriteCmd::Optimize { reply }).await
    }

    /// 停止 writer 任务并释放其独占连接；之后的写入会返回不可用错误。
    pub async fn shutdown(&self) -> Result<(), AppError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(WriteCmd::Shutdown { reply })
            .await
            .map_err(|_| AppError::Internal("database writer unavailable".to_string()))?;
        rx.await
            .map_err(|_| AppError::Internal("database writer stopped".to_string()))
    }
}

fn spawn_icon_download(
    handle: WriteHandle,
    read_pool: SqlitePool,
    icon_url: Option<String>,
    url: String,
    dir: PathBuf,
    site_id: i64,
    url_id: i64,
) {
    tokio::spawn(async move {
        if let Some(icon_url) = icon_url {
            if !icon_url.is_empty()
                && (icon_url.starts_with("http://") || icon_url.starts_with("https://"))
            {
                let _ = web_data::save_icon(&icon_url, &dir, site_id, url_id, &handle, &read_pool)
                    .await;
                return;
            }
        }
        if let Some((scheme, domain)) = extract_domain_scheme(&url) {
            let icon_url = format!("{}://{}/favicon.ico", scheme, domain);
            let _ = web_data::save_icon(&icon_url, &dir, site_id, url_id, &handle, &read_pool)
                .await;
        }
    });
}

async fn process(
    cmd: WriteCmd,
    conn: &mut SqliteConnection,
    handle: &WriteHandle,
    read_pool: &SqlitePool,
) -> bool {
    let mut healthy = true;

    if let WriteCmd::Optimize { reply } = cmd {
        let result = sqlx::query("PRAGMA optimize")
            .execute(&mut *conn)
            .await
            .map(|_| ())
            .map_err(AppError::from);
        if let Err(error) = &result {
            tracing::error!(target: "taix_server::writer", "optimize failed: {}", error);
            healthy = false;
        }
        let _ = reply.send(result);
        return healthy;
    }

    if let Err(error) = sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await {
        tracing::error!(target: "taix_server::writer", "begin failed: {}", error);
        // BEGIN 可能因残留事务或连接已损坏而失败；先尝试清理事务，再探测连接是否还能用。
        let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
        let probe = sqlx::query_scalar::<_, i64>("SELECT 1")
            .fetch_one(&mut *conn)
            .await
            .is_ok();
        return probe;
    }

    macro_rules! finish {
        ($result:expr, $reply:expr) => {{
            let result = $result;
            let result = match result {
                Ok(value) => match sqlx::query("COMMIT").execute(&mut *conn).await {
                    Ok(_) => Ok(value),
                    Err(error) => {
                        if sqlx::query("ROLLBACK").execute(&mut *conn).await.is_err() {
                            healthy = false;
                        }
                        Err(AppError::from(error))
                    }
                },
                Err(error) => {
                    if sqlx::query("ROLLBACK").execute(&mut *conn).await.is_err() {
                        healthy = false;
                    }
                    Err(error)
                }
            };
            if let Err(error) = &result {
                tracing::error!(target: "taix_server::writer", "write failed: {}", error);
            }
            let _ = $reply.send(result);
        }};
    }

    macro_rules! finish_after {
        ($result:expr, $reply:expr, $after:expr) => {{
            let result = $result;
            let result = match result {
                Ok(value) => match sqlx::query("COMMIT").execute(&mut *conn).await {
                    Ok(_) => {
                        $after.await;
                        Ok(value)
                    }
                    Err(error) => {
                        if sqlx::query("ROLLBACK").execute(&mut *conn).await.is_err() {
                            healthy = false;
                        }
                        Err(AppError::from(error))
                    }
                },
                Err(error) => {
                    if sqlx::query("ROLLBACK").execute(&mut *conn).await.is_err() {
                        healthy = false;
                    }
                    Err(error)
                }
            };
            if let Err(error) = &result {
                tracing::error!(target: "taix_server::writer", "write failed: {}", error);
            }
            let _ = $reply.send(result);
        }};
    }

    match cmd {
        WriteCmd::Optimize { .. } | WriteCmd::Shutdown { .. } => {}
        WriteCmd::Browse {
            req,
            favicons_dir,
            reply,
        } => {
            let url = req.url.clone();
            let icon_url = req.icon_url.clone();
            let result = match WebDataService::add_url_browse_time(&mut *conn, req).await {
                Ok((site_id, url_id, created_site)) => match sqlx::query("COMMIT").execute(&mut *conn).await {
                    Ok(_) => {
                        if created_site {
                            web_data::invalidate_excluded_site_cache().await;
                        }
                        if site_id != 0 && url_id != 0 {
                            if let Some(dir) = favicons_dir {
                                spawn_icon_download(
                                    handle.clone(),
                                    read_pool.clone(),
                                    icon_url,
                                    url,
                                    dir,
                                    site_id,
                                    url_id,
                                );
                            }
                        }
                        Ok(())
                    }
                    Err(error) => {
                        if sqlx::query("ROLLBACK").execute(&mut *conn).await.is_err() {
                            healthy = false;
                        }
                        Err(AppError::from(error))
                    }
                },
                Err(error) => {
                    if sqlx::query("ROLLBACK").execute(&mut *conn).await.is_err() {
                        healthy = false;
                    }
                    Err(error)
                }
            };
            if let Err(error) = &result {
                tracing::error!(target: "taix_server::writer", "browse write failed: {}", error);
            }
            let _ = reply.send(result);
        }
        WriteCmd::AppDuration { req, reply } => {
            finish_after!(
                AppTimerService::update_app_duration(&mut *conn, req).await,
                reply,
                async {
                    crate::plugins::current::invalidate_today_seconds_cache();
                }
            );
        }
        WriteCmd::UpdateIcon {
            site_id,
            url_id,
            relative_path,
            reply,
        } => {
            let result = async {
                sqlx::query("UPDATE WebSiteModels SET IconFile = ? WHERE ID = ?")
                    .bind(&relative_path)
                    .bind(site_id)
                    .execute(&mut *conn)
                    .await?;
                sqlx::query("UPDATE WebUrlModels SET IconFile = ? WHERE ID = ?")
                    .bind(&relative_path)
                    .bind(url_id)
                    .execute(&mut *conn)
                    .await?;
                Ok::<(), AppError>(())
            }
            .await;
            finish!(result, reply);
        }
        WriteCmd::CreateApp { req, reply } => {
            finish!(AppDataService::create_app(&mut *conn, req).await, reply);
        }
        WriteCmd::UpdateApp { id, req, reply } => {
            finish!(AppDataService::update_app(&mut *conn, id, req).await, reply);
        }
        WriteCmd::BatchUpdateCategory { req, reply } => {
            finish!(AppDataService::batch_update_category(&mut *conn, req).await, reply);
        }
        WriteCmd::CreateCategory { req, reply } => {
            finish_after!(
                CategoryService::create_category(&mut *conn, req).await,
                reply,
                crate::services::category::invalidate_category_cache()
            );
        }
        WriteCmd::UpdateCategory { id, req, reply } => {
            finish_after!(
                CategoryService::update_category(&mut *conn, id, req).await,
                reply,
                crate::services::category::invalidate_category_cache()
            );
        }
        WriteCmd::RestoreSystemCategory { id, reply } => {
            finish_after!(
                CategoryService::restore_system_category(&mut *conn, id).await,
                reply,
                crate::services::category::invalidate_category_cache()
            );
        }
        WriteCmd::DeleteCategory { id, reply } => {
            finish_after!(
                CategoryService::delete_category(&mut *conn, id).await,
                reply,
                crate::services::category::invalidate_category_cache()
            );
        }
        WriteCmd::ApplyDirectoryMatch { patterns, reply } => {
            finish!(CategoryService::apply_directory_match(&mut *conn, patterns).await, reply);
        }
        WriteCmd::ClearAppData {
            app_id,
            month,
            tz_id,
            reply,
        } => {
            finish_after!(
                DataService::clear_app_data(&mut *conn, app_id, month, &tz_id).await,
                reply,
                async {
                    crate::plugins::current::invalidate_today_seconds_cache();
                }
            );
        }
        WriteCmd::ClearRange {
            start,
            end,
            tz_id,
            reply,
        } => {
            finish_after!(
                DataService::clear_range(&mut *conn, start, end, &tz_id).await,
                reply,
                async {
                    crate::plugins::current::invalidate_today_seconds_cache();
                }
            );
        }
        WriteCmd::CreateWebSiteCategory { data, reply } => {
            finish_after!(
                WebDataService::create_web_site_category(&mut *conn, data).await,
                reply,
                web_data::invalidate_web_caches()
            );
        }
        WriteCmd::UpdateWebSiteCategory { id, data, reply } => {
            finish_after!(
                WebDataService::update_web_site_category(&mut *conn, id, data).await,
                reply,
                web_data::invalidate_web_caches()
            );
        }
        WriteCmd::DeleteWebSiteCategory { id, reply } => {
            finish_after!(
                WebDataService::delete_web_site_category(&mut *conn, id).await,
                reply,
                web_data::invalidate_web_caches()
            );
        }
        WriteCmd::UpdateWebSite { id, website, reply } => {
            finish_after!(
                WebDataService::update_web_site(&mut *conn, id, website).await,
                reply,
                web_data::invalidate_excluded_site_cache()
            );
        }
        WriteCmd::UpdateWebSitesCategory { req, reply } => {
            finish!(WebDataService::update_web_sites_category(&mut *conn, req).await, reply);
        }
        WriteCmd::ClearWebData {
            start,
            end,
            site_id,
            tz_id,
            reply,
        } => {
            finish!(
                WebDataService::clear_web_data(&mut *conn, start, end, site_id, &tz_id).await,
                reply
            );
        }
        WriteCmd::ApplyUrlMatch { patterns, reply } => {
            finish!(WebDataService::apply_url_match(&mut *conn, patterns).await, reply);
        }
        WriteCmd::UpsertPluginRecord {
            plugin_id,
            key,
            value,
            reply,
        } => {
            finish!(
                plugin_service::upsert_record(&mut *conn, &plugin_id, &key, &value).await,
                reply
            );
        }
        WriteCmd::CleanupDedup { reply } => {
            finish_after!(
                AppTimerService::cleanup_expired_dedup_records(&mut *conn).await,
                reply,
                async {
                    crate::plugins::current::invalidate_today_seconds_cache();
                }
            );
        }
        WriteCmd::CleanupSessions { days, reply } => {
            finish!(AppTimerService::cleanup_expired_sessions(&mut *conn, days).await, reply);
        }
        WriteCmd::TrimPluginRecords { reply } => {
            finish!(plugin_service::trim_records(&mut *conn).await, reply);
        }
    }
    healthy
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use sqlx::SqlitePool;
    use std::str::FromStr;

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::migrations::run(&pool, "UTC").await.unwrap();
        pool
    }

    #[tokio::test]
    async fn serializes_concurrent_browse_writes() {
        let pool = test_pool().await;
        sqlx::query(
            "INSERT INTO WebSiteModels (Title, Domain, CategoryID) VALUES ('Example', 'example.com', (SELECT ID FROM WebSiteCategoryModels WHERE IsSystem = 1 LIMIT 1))",
        )
        .execute(&pool)
        .await
        .unwrap();
        let writer = DbWriter::start(pool.clone()).await.unwrap();
        let now = Utc::now();

        let mut tasks = Vec::new();
        for _ in 0..16 {
            let writer = writer.clone();
            tasks.push(tokio::spawn(async move {
                for _ in 0..20 {
                    let req = AddUrlBrowseTimeRequest {
                        url: "https://example.com/page".to_string(),
                        title: Some("Example".to_string()),
                        duration: 10,
                        date_time: Some(now),
                        icon_url: None,
                    };
                    writer.add_url_browse_time(req, None).await.unwrap();
                }
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }

        let total: i64 =
            sqlx::query_scalar("SELECT COALESCE(SUM(Duration), 0) FROM WebBrowseLogModels")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(total, 16 * 20 * 10);
        let site_total: i64 =
            sqlx::query_scalar("SELECT Duration FROM WebSiteModels WHERE Domain = 'example.com'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(site_total, 16 * 20 * 10);
    }

    #[tokio::test]
    async fn failed_write_keeps_writer_alive() {
        let pool = test_pool().await;
        let writer = DbWriter::start(pool.clone()).await.unwrap();

        let error = writer.delete_category(999_999).await.unwrap_err();
        assert!(matches!(error, AppError::Business(_)));

        let created = writer
            .create_category(crate::models::request::CreateCategoryRequest {
                name: "测试分类".to_string(),
                icon_file: None,
                color: None,
                is_directory_match: false,
                directories: Some("[]".to_string()),
            })
            .await
            .unwrap();
        assert!(created.id > 0);
        let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM CategoryModels WHERE ID = ?")
            .bind(created.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, 1);
    }

    #[tokio::test]
    async fn begin_failure_returns_error_and_writer_recovers() {
        let path = std::env::temp_dir().join(format!(
            "taix-writer-busy-{}-{}.db",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let _ = std::fs::remove_file(&path);
        let opts = sqlx::sqlite::SqliteConnectOptions::from_str(&format!(
            "sqlite:{}",
            path.display()
        ))
        .unwrap()
        .create_if_missing(true)
        .busy_timeout(std::time::Duration::from_millis(80));
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(3)
            .connect_with(opts)
            .await
            .unwrap();
        crate::migrations::run(&pool, "UTC").await.unwrap();
        let writer = DbWriter::start(pool.clone()).await.unwrap();

        let mut blocker = pool.acquire().await.unwrap();
        sqlx::query("BEGIN EXCLUSIVE")
            .execute(&mut *blocker)
            .await
            .unwrap();

        let error = writer
            .create_category(crate::models::request::CreateCategoryRequest {
                name: "busy".to_string(),
                icon_file: None,
                color: None,
                is_directory_match: false,
                directories: Some("[]".to_string()),
            })
            .await
            .unwrap_err();
        assert!(matches!(error, AppError::Internal(_)));

        let _ = sqlx::query("ROLLBACK").execute(&mut *blocker).await;
        drop(blocker);

        let created = writer
            .create_category(crate::models::request::CreateCategoryRequest {
                name: "恢复后".to_string(),
                icon_file: None,
                color: None,
                is_directory_match: false,
                directories: Some("[]".to_string()),
            })
            .await
            .unwrap();
        assert!(created.id > 0);
        let _ = std::fs::remove_file(&path);
    }
}
