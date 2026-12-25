use crate::constants;
use crate::db::{DEFAULT_CATEGORY, DEFAULT_COLOR, DEFAULT_ICON};
use crate::services::web_domain::{is_generic_title_word, loopback_port_key};
use anyhow::Context;
use chrono::TimeZone;
use sqlx::QueryBuilder;
use sqlx::SqlitePool;
use std::collections::HashMap;
use tracing::{info, warn};

pub(crate) const MIGRATION_STEPS: [&str; 21] = [
    "baseline",
    "add_columns",
    "rename_columns",
    "data_fixes",
    "indexes",
    "utc_hourslog",
    "utc_webbrowse",
    "utc_appduration",
    "utc_daily",
    "utc_daily_rebuild",
    "defaults",
    "fix_orphaned_categories",
    "perf_indexes",
    "app_sessions",
    "web_category_url_match",
    "web_localhost_split",
    "macos_icon_paths",
    "web_favicons_dir",
    "plugin_records",
    "app_duration_session_id",
    "web_domain_lower_index",
];

const BASELINE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS CategoryModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    Name TEXT NOT NULL,
    IconFile TEXT,
    Color TEXT,
    IsDirectoryMatch INTEGER NOT NULL DEFAULT 0,
    Directories TEXT,
    IsSystem INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS AppModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    Name TEXT NOT NULL,
    Alias TEXT,
    Description TEXT,
    File TEXT,
    CategoryID INTEGER NOT NULL DEFAULT 0,
    IconFile TEXT,
    TotalTime INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (CategoryID) REFERENCES CategoryModels(ID)
);

CREATE TABLE IF NOT EXISTS DailyLogModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    Date TEXT NOT NULL,
    AppModelID INTEGER NOT NULL,
    Time INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS HoursLogModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    DataTime TEXT NOT NULL,
    AppModelID INTEGER NOT NULL,
    Time INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS WebSiteCategoryModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    Name TEXT NOT NULL,
    IconFile TEXT,
    Color TEXT,
    IsUrlMatch INTEGER NOT NULL DEFAULT 0,
    UrlPatterns TEXT,
    IsSystem INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS WebSiteModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    Title TEXT,
    Domain TEXT NOT NULL,
    Alias TEXT,
    CategoryID INTEGER NOT NULL DEFAULT 0,
    IconFile TEXT,
    Duration INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS WebUrlModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    Title TEXT,
    Url TEXT NOT NULL,
    IconFile TEXT
);

CREATE TABLE IF NOT EXISTS WebBrowseLogModels (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    UrlId INTEGER NOT NULL,
    LogTime TEXT NOT NULL,
    Duration INTEGER NOT NULL DEFAULT 0,
    SiteId INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS AppDurationRequests (
    SessionId TEXT NOT NULL PRIMARY KEY,
    ProcessName TEXT NOT NULL,
    StartDateTime TEXT NOT NULL,
    Duration INTEGER NOT NULL,
    CreatedAt TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS AppSessions (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    AppModelID INTEGER NOT NULL,
    StartTime TEXT NOT NULL,
    EndTime TEXT NOT NULL,
    Duration INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_appsessions_start ON AppSessions(StartTime);
CREATE INDEX IF NOT EXISTS idx_appsessions_app_start ON AppSessions(AppModelID, StartTime);

CREATE INDEX IF NOT EXISTS idx_appmodels_name ON AppModels(Name);
CREATE INDEX IF NOT EXISTS idx_appmodels_categoryid ON AppModels(CategoryID);
CREATE INDEX IF NOT EXISTS idx_websitemodels_domain ON WebSiteModels(Domain);
CREATE INDEX IF NOT EXISTS idx_websitemodels_categoryid ON WebSiteModels(CategoryID);
CREATE INDEX IF NOT EXISTS idx_weburlmodels_url ON WebUrlModels(Url);
"#;

const DATA_FIXES_SQL: &str = r#"
UPDATE AppModels SET CategoryID = COALESCE((SELECT ID FROM CategoryModels WHERE IsSystem = 1 LIMIT 1), 0) WHERE CategoryID = 0;
UPDATE WebSiteModels SET CategoryID = COALESCE((SELECT ID FROM WebSiteCategoryModels WHERE IsSystem = 1 LIMIT 1), 0) WHERE CategoryID = 0;
UPDATE DailyLogModels SET Date = substr(Date, 1, 10) WHERE length(Date) > 10;
UPDATE WebSiteModels SET IconFile = SUBSTR(IconFile, INSTR(IconFile, 'WebFavicons' || char(92))) WHERE IconFile LIKE '%' || char(92) || 'WebFavicons' || char(92) || '%';
UPDATE WebUrlModels SET IconFile = SUBSTR(IconFile, INSTR(IconFile, 'WebFavicons' || char(92))) WHERE IconFile LIKE '%' || char(92) || 'WebFavicons' || char(92) || '%';
UPDATE WebSiteModels SET IconFile = 'WebFavicons' || char(92) || IconFile WHERE IconFile IS NOT NULL AND IconFile != '' AND IconFile NOT LIKE 'WebFavicons%';
UPDATE WebUrlModels SET IconFile = 'WebFavicons' || char(92) || IconFile WHERE IconFile IS NOT NULL AND IconFile != '' AND IconFile NOT LIKE 'WebFavicons%';
UPDATE AppModels SET IconFile = SUBSTR(IconFile, INSTR(IconFile, 'AppIcons' || char(92))) WHERE IconFile LIKE '%' || char(92) || 'AppIcons' || char(92) || '%';
"#;

const PERF_INDEXES_SQL: &str = r#"
CREATE UNIQUE INDEX IF NOT EXISTS idx_dailylog_date_appid ON DailyLogModels(Date, AppModelID);
CREATE UNIQUE INDEX IF NOT EXISTS idx_hourslog_appid_datetime ON HoursLogModels(AppModelID, DataTime);
CREATE UNIQUE INDEX IF NOT EXISTS idx_webbrowselog_logtime_urlid ON WebBrowseLogModels(LogTime, UrlId);
CREATE INDEX IF NOT EXISTS idx_hourslog_datetime ON HoursLogModels(DataTime);
CREATE INDEX IF NOT EXISTS idx_webbrowselog_siteid ON WebBrowseLogModels(SiteId);
CREATE INDEX IF NOT EXISTS idx_webbrowselog_logtime_siteid ON WebBrowseLogModels(LogTime, SiteId);
ANALYZE;
"#;

/// 是否有待执行的迁移步骤（用于决定是否备份旧库）
pub(crate) async fn has_pending_migrations(pool: &SqlitePool) -> anyhow::Result<bool> {
    let table_exists: Option<(i64,)> =
        sqlx::query_as("SELECT 1 FROM sqlite_master WHERE type='table' AND name='_migrations'")
            .fetch_optional(pool)
            .await?;

    if table_exists.is_none() {
        return Ok(true); // 全新数据库，需要执行迁移
    }

    for step in MIGRATION_STEPS {
        let row: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM _migrations WHERE step = ?")
            .bind(step)
            .fetch_optional(pool)
            .await?;
        if row.is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 执行全部迁移步骤（单事务，任一失败整体回滚）
pub(crate) async fn run(pool: &SqlitePool, tz_id: &str) -> anyhow::Result<()> {
    let mut tx = pool.begin().await.context("开启迁移事务失败")?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _migrations (
            step TEXT PRIMARY KEY,
            executed_at TEXT NOT NULL DEFAULT (datetime('now'))
        )"
    )
    .execute(&mut *tx)
    .await?;

    if !is_done(&mut tx, "baseline").await? {
        execute_batch(&mut tx, BASELINE_SQL).await.context("基线表结构")?;
        mark_done(&mut tx, "baseline").await?;
    }

    if !is_done(&mut tx, "add_columns").await? {
        add_column_if_missing(&mut tx, "CategoryModels", "IsSystem", "INTEGER NOT NULL DEFAULT 0").await?;
        add_column_if_missing(&mut tx, "WebSiteCategoryModels", "IsSystem", "INTEGER NOT NULL DEFAULT 0").await?;
        mark_done(&mut tx, "add_columns").await?;
    }

    if !is_done(&mut tx, "rename_columns").await? {
        rename_column_if_exists(&mut tx, "CategoryModels", "IsDirectoryMath", "IsDirectoryMatch").await?;
        mark_done(&mut tx, "rename_columns").await?;
    }

    if !is_done(&mut tx, "data_fixes").await? {
        execute_batch(&mut tx, DATA_FIXES_SQL).await.context("数据修复")?;
        mark_done(&mut tx, "data_fixes").await?;
    }

    if !is_done(&mut tx, "indexes").await? {
        run_indexes_step(&mut tx).await.context("索引重建")?;
        mark_done(&mut tx, "indexes").await?;
    }

    if !is_done(&mut tx, "utc_hourslog").await? {
        execute_logged(&mut tx, "utc_hourslog: 移除旧索引", "DROP INDEX IF EXISTS idx_hourslog_appid_datetime").await?;
        convert_local_to_utc(&mut tx, "HoursLogModels", "DataTime", "ID", tz_id).await?;
        execute_logged(
            &mut tx,
            "utc_hourslog: 重建唯一索引",
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_hourslog_appid_datetime ON HoursLogModels(AppModelID, DataTime)",
        )
        .await?;
        mark_done(&mut tx, "utc_hourslog").await?;
    }

    if !is_done(&mut tx, "utc_webbrowse").await? {
        execute_logged(&mut tx, "utc_webbrowse: 移除旧索引", "DROP INDEX IF EXISTS idx_webbrowselog_logtime_siteid").await?;
        execute_logged(&mut tx, "utc_webbrowse: 移除旧唯一索引", "DROP INDEX IF EXISTS idx_webbrowselog_logtime_urlid").await?;
        convert_local_to_utc(&mut tx, "WebBrowseLogModels", "LogTime", "ID", tz_id).await?;
        execute_logged(
            &mut tx,
            "utc_webbrowse: 重建索引 idx_webbrowselog_logtime_siteid",
            "CREATE INDEX IF NOT EXISTS idx_webbrowselog_logtime_siteid ON WebBrowseLogModels(LogTime, SiteId)",
        )
        .await?;
        execute_logged(
            &mut tx,
            "utc_webbrowse: 重建唯一索引 idx_webbrowselog_logtime_urlid",
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_webbrowselog_logtime_urlid ON WebBrowseLogModels(LogTime, UrlId)",
        )
        .await?;
        mark_done(&mut tx, "utc_webbrowse").await?;
    }

    if !is_done(&mut tx, "utc_appduration").await? {
        convert_local_to_utc(&mut tx, "AppDurationRequests", "StartDateTime", "rowid", tz_id).await?;
        mark_done(&mut tx, "utc_appduration").await?;
    }

    // DailyLogModels.Date 在 C# 时代为本地日期，直接按 00:00 转 UTC 会导致日期错位
    // 此处改为基于 HoursLogModels（已转为 UTC）按 UTC 日期重新聚合重建
    let rebuilt_utc_daily = if !is_done(&mut tx, "utc_daily").await? {
        rebuild_daily_log_from_hours(&mut tx).await?;
        mark_done(&mut tx, "utc_daily").await?;
        true
    } else {
        false
    };

    // 对已经执行过旧版 utc_daily 的数据库进行修复，重新从 HoursLog 重建
    if !is_done(&mut tx, "utc_daily_rebuild").await? {
        if !rebuilt_utc_daily {
            rebuild_daily_log_from_hours(&mut tx).await?;
        }
        mark_done(&mut tx, "utc_daily_rebuild").await?;
    }

    if !is_done(&mut tx, "defaults").await? {
        ensure_default_categories(&mut tx).await?;
        mark_done(&mut tx, "defaults").await?;
    }

    // data_fixes 运行 early 阶段时系统分类尚未创建，需在此处补修孤立记录
    if !is_done(&mut tx, "fix_orphaned_categories").await? {
        sqlx::query(
            "UPDATE AppModels SET CategoryID = (SELECT ID FROM CategoryModels WHERE IsSystem = 1 LIMIT 1) WHERE CategoryID IS NULL OR CategoryID = 0 OR CategoryID NOT IN (SELECT ID FROM CategoryModels)"
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE WebSiteModels SET CategoryID = (SELECT ID FROM WebSiteCategoryModels WHERE IsSystem = 1 LIMIT 1) WHERE CategoryID IS NULL OR CategoryID = 0 OR CategoryID NOT IN (SELECT ID FROM WebSiteCategoryModels)"
        )
        .execute(&mut *tx)
        .await?;

        mark_done(&mut tx, "fix_orphaned_categories").await?;
    }

    if !is_done(&mut tx, "perf_indexes").await? {
        execute_batch(&mut tx, PERF_INDEXES_SQL).await.context("性能优化索引")?;
        mark_done(&mut tx, "perf_indexes").await?;
    }

    if !is_done(&mut tx, "app_sessions").await? {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS AppSessions (
                ID INTEGER PRIMARY KEY AUTOINCREMENT,
                AppModelID INTEGER NOT NULL,
                StartTime TEXT NOT NULL,
                EndTime TEXT NOT NULL,
                Duration INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_appsessions_start ON AppSessions(StartTime);
            CREATE INDEX IF NOT EXISTS idx_appsessions_app_start ON AppSessions(AppModelID, StartTime);
            "#
        )
        .execute(&mut *tx)
        .await
        .context("创建 AppSessions 表")?;
        mark_done(&mut tx, "app_sessions").await?;
    }

    // 网页分类 URL 匹配规则字段
    if !is_done(&mut tx, "web_category_url_match").await? {
        add_column_if_missing(&mut tx, "WebSiteCategoryModels", "IsUrlMatch", "INTEGER NOT NULL DEFAULT 0").await?;
        add_column_if_missing(&mut tx, "WebSiteCategoryModels", "UrlPatterns", "TEXT").await?;
        mark_done(&mut tx, "web_category_url_match").await?;
    }

    // 回环地址（本地开发应用）按端口拆分独立站点
    if !is_done(&mut tx, "web_localhost_split").await? {
        split_localhost_sites(&mut tx).await?;
        mark_done(&mut tx, "web_localhost_split").await?;
    }

    // macOS 图标路径规范化（迁到 Application Support，只执行一次）
    if !is_done(&mut tx, "macos_icon_paths").await? {
        #[cfg(target_os = "macos")]
        migrate_legacy_macos_icon_paths(&mut tx).await?;
        mark_done(&mut tx, "macos_icon_paths").await?;
    }

    if !is_done(&mut tx, "web_favicons_dir").await? {
        #[cfg(target_os = "macos")]
        migrate_legacy_web_favicons_dir().await?;
        mark_done(&mut tx, "web_favicons_dir").await?;
    }

    // 插件记录 KV 表
    if !is_done(&mut tx, "plugin_records").await? {
        execute_batch(
            &mut tx,
            r#"
            CREATE TABLE IF NOT EXISTS PluginRecords (
                PluginID  TEXT NOT NULL,
                RecordKey TEXT NOT NULL,
                Value     TEXT NOT NULL,
                UpdatedAt TEXT NOT NULL,
                PRIMARY KEY (PluginID, RecordKey)
            );
            CREATE INDEX IF NOT EXISTS idx_plugin_records_updated ON PluginRecords(UpdatedAt);
            "#,
        )
        .await
        .context("创建 PluginRecords 表")?;
        mark_done(&mut tx, "plugin_records").await?;
    }

    if !is_done(&mut tx, "app_duration_session_id").await? {
        execute_batch(
            &mut tx,
            r#"
            DROP TABLE IF EXISTS AppDurationRequests;
            CREATE TABLE AppDurationRequests (
                SessionId TEXT NOT NULL PRIMARY KEY,
                ProcessName TEXT NOT NULL,
                StartDateTime TEXT NOT NULL,
                Duration INTEGER NOT NULL,
                CreatedAt TEXT NOT NULL DEFAULT (datetime('now'))
            );
            CREATE INDEX IF NOT EXISTS idx_appduration_start ON AppDurationRequests(StartDateTime);
            CREATE INDEX IF NOT EXISTS idx_appduration_process_start ON AppDurationRequests(ProcessName, StartDateTime);
            "#,
        )
        .await
        .context("重建 AppDurationRequests 会话主键")?;
        mark_done(&mut tx, "app_duration_session_id").await?;
    }

    if !is_done(&mut tx, "web_domain_lower_index").await? {
        execute_logged(
            &mut tx,
            "创建站点域名小写表达式索引",
            "CREATE INDEX IF NOT EXISTS idx_websitemodels_domain_lower ON WebSiteModels(LOWER(Domain))",
        )
        .await?;
        mark_done(&mut tx, "web_domain_lower_index").await?;
    }

    tx.commit().await.context("提交迁移事务失败")?;
    info!("数据库迁移完成");
    Ok(())
}

async fn split_localhost_sites(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> anyhow::Result<()> {
    // 收集所有回环站点
    let loopback_sites: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT ID, Domain, CategoryID FROM WebSiteModels \
         WHERE Domain = 'localhost' OR Domain = '127.0.0.1' OR Domain = '[::1]' \
            OR Domain LIKE 'localhost:%' OR Domain LIKE '127.0.0.1:%' OR Domain LIKE '[::1]:%'"
    )
    .fetch_all(&mut **tx)
    .await?;

    if loopback_sites.is_empty() {
        info!("web_localhost_split: 无回环站点，跳过");
        return Ok(());
    }

    let mut created = 0usize;
    let mut moved_logs = 0u64;

    for (site_id, site_domain, category_id) in loopback_sites {
        // URL 与站点的关联通过 WebBrowseLogModels.SiteId 建立（WebUrlModels 本身无 SiteId 列），
        // 因此取该站点下有浏览日志的 URL，并附带各自的累计浏览时长
        let urls: Vec<(i64, String, String, i64)> = sqlx::query_as(
            r#"
            SELECT wu.ID, wu.Url, wu.Title, COALESCE(SUM(wb.Duration), 0)
            FROM WebUrlModels wu
            JOIN WebBrowseLogModels wb ON wb.UrlId = wu.ID
            WHERE wb.SiteId = ?
            GROUP BY wu.ID, wu.Url, wu.Title
            ORDER BY wu.ID
            "#
        )
        .bind(site_id)
        .fetch_all(&mut **tx)
        .await?;

        // 按 host:port 分组：key -> (url_id, title, duration)
        let mut groups: HashMap<String, Vec<(i64, String, i64)>> = HashMap::new();
        for (url_id, url, title, duration) in urls {
            if let Some(key) = loopback_port_key(&url) {
                if key != site_domain {
                    groups.entry(key).or_default().push((url_id, title, duration));
                }
            }
        }

        for (port_key, url_group) in groups {
            // 已有同域名独立站点的直接复用，否则新建
            let target_id: Option<i64> = sqlx::query_scalar(
                "SELECT ID FROM WebSiteModels WHERE Domain = ? LIMIT 1"
            )
            .bind(&port_key)
            .fetch_optional(&mut **tx)
            .await?;

            let target_id = match target_id {
                Some(id) => id,
                None => {
                    // 标题：取组内浏览时长最长的非占位标题，否则回退为 host:port
                    let title = url_group
                        .iter()
                        .filter(|(_, t, _)| !is_placeholder_title(t))
                        .max_by_key(|(_, _, d)| *d)
                        .map(|(_, t, _)| t.clone())
                        .unwrap_or_else(|| port_key.clone());

                    // 新站点时长：组内 URL 的累计浏览时长之和
                    let duration_sum: i64 = url_group.iter().map(|(_, _, d)| *d).sum();

                    let id = sqlx::query(
                        "INSERT INTO WebSiteModels (Title, Domain, Alias, CategoryID, IconFile, Duration) \
                         VALUES (?, ?, NULL, ?, NULL, ?)"
                    )
                    .bind(&title)
                    .bind(&port_key)
                    .bind(category_id)
                    .bind(duration_sum)
                    .execute(&mut **tx)
                    .await?
                    .last_insert_rowid();

                    created += 1;
                    id
                }
            };

            // 将该组 URL 在此站点下的浏览日志迁移到目标站点
            let mut qb = QueryBuilder::new("UPDATE WebBrowseLogModels SET SiteId = ");
            qb.push_bind(target_id);
            qb.push(" WHERE SiteId = ");
            qb.push_bind(site_id);
            qb.push(" AND UrlId IN (");
            let mut sep = qb.separated(", ");
            for url_id in url_group.iter().map(|(id, _, _)| *id) {
                sep.push_bind(url_id);
            }
            sep.push_unseparated(")");
            let moved = qb.build().execute(&mut **tx).await?.rows_affected();
            moved_logs += moved;

            sqlx::query(
                "UPDATE WebSiteModels SET Duration = COALESCE((SELECT SUM(Duration) FROM WebBrowseLogModels WHERE SiteId = ?), 0) WHERE ID = ?"
            )
            .bind(target_id)
            .bind(target_id)
            .execute(&mut **tx)
            .await?;
        }

        let remaining: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM WebBrowseLogModels WHERE SiteId = ?")
                .bind(site_id)
                .fetch_one(&mut **tx)
                .await?;
        if remaining == 0 {
            sqlx::query("DELETE FROM WebSiteModels WHERE ID = ?")
                .bind(site_id)
                .execute(&mut **tx)
                .await?;
            info!("web_localhost_split: 删除已清空的旧站点 {}", site_domain);
        } else {
            sqlx::query(
                "UPDATE WebSiteModels SET Duration = COALESCE((SELECT SUM(Duration) FROM WebBrowseLogModels WHERE SiteId = WebSiteModels.ID), 0) WHERE ID = ?"
            )
            .bind(site_id)
            .execute(&mut **tx)
            .await?;
        }
    }

    info!(
        "web_localhost_split: 新建 {} 个站点，迁移 {} 条浏览日志",
        created, moved_logs
    );
    Ok(())
}

/// 占位标题（浏览器新标签页等无意义标题）回退为 host:port
fn is_placeholder_title(title: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    t.is_empty() || is_generic_title_word(&t) || t.starts_with("app.")
}

async fn is_done(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, step: &str) -> anyhow::Result<bool> {
    let row: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM _migrations WHERE step = ?")
        .bind(step)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(row.is_some())
}

async fn mark_done(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, step: &str) -> anyhow::Result<()> {
    sqlx::query("INSERT OR IGNORE INTO _migrations (step) VALUES (?)")
        .bind(step)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn execute_batch(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    sql: &str,
) -> anyhow::Result<()> {
    for stmt in sql.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(stmt)
            .execute(&mut **tx)
            .await
            .with_context(|| format!("SQL 执行失败: {}", stmt))?;
    }
    Ok(())
}

async fn execute_logged(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    label: &str,
    sql: &str,
) -> anyhow::Result<u64> {
    let started = std::time::Instant::now();
    let result = sqlx::query(sql)
        .execute(&mut **tx)
        .await
        .with_context(|| format!("SQL 执行失败: {}", sql))?;
    info!(
        "迁移 indexes/索引: {} 完成，影响 {} 行，耗时 {} ms",
        label,
        result.rows_affected(),
        started.elapsed().as_millis()
    );
    Ok(result.rows_affected())
}

async fn run_indexes_step(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> anyhow::Result<()> {
    execute_logged(
        tx,
        "去重 DailyLogModels",
        "DELETE FROM DailyLogModels \
         WHERE Date IS NOT NULL AND AppModelID IS NOT NULL \
         AND ID NOT IN (SELECT MIN(ID) FROM DailyLogModels GROUP BY Date, AppModelID)",
    )
    .await?;
    execute_logged(tx, "删除旧索引 idx_dailylog_date_appid", "DROP INDEX IF EXISTS idx_dailylog_date_appid").await?;
    execute_logged(
        tx,
        "创建唯一索引 idx_dailylog_date_appid",
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_dailylog_date_appid ON DailyLogModels(Date, AppModelID)",
    )
    .await?;

    execute_logged(
        tx,
        "去重 HoursLogModels",
        "DELETE FROM HoursLogModels \
         WHERE AppModelID IS NOT NULL AND DataTime IS NOT NULL \
         AND ID NOT IN (SELECT MIN(ID) FROM HoursLogModels GROUP BY AppModelID, DataTime)",
    )
    .await?;
    execute_logged(tx, "删除旧索引 idx_hourslog_appid_datetime", "DROP INDEX IF EXISTS idx_hourslog_appid_datetime").await?;

    execute_logged(
        tx,
        "去重 WebBrowseLogModels",
        "DELETE FROM WebBrowseLogModels \
         WHERE LogTime IS NOT NULL AND UrlId IS NOT NULL \
         AND ID NOT IN (SELECT MIN(ID) FROM WebBrowseLogModels NOT INDEXED GROUP BY LogTime, UrlId)",
    )
    .await?;

    Ok(())
}

async fn add_column_if_missing(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: &str,
    column: &str,
    definition: &str,
) -> anyhow::Result<()> {
    let exists = sqlx::query(
        "SELECT 1 FROM pragma_table_info(?) WHERE name = ?"
    )
    .bind(table)
    .bind(column)
    .fetch_optional(&mut **tx)
    .await?
    .is_some();

    if !exists {
        let sql = format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, definition);
        sqlx::query(&sql).execute(&mut **tx).await?;
        info!("表 {} 添加列 {}", table, column);
    }
    Ok(())
}

async fn rename_column_if_exists(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: &str,
    old_name: &str,
    new_name: &str,
) -> anyhow::Result<()> {
    let exists = sqlx::query(
        "SELECT 1 FROM pragma_table_info(?) WHERE name = ?"
    )
    .bind(table)
    .bind(old_name)
    .fetch_optional(&mut **tx)
    .await?
    .is_some();

    if exists {
        let sql = format!("ALTER TABLE {} RENAME COLUMN {} TO {}", table, old_name, new_name);
        sqlx::query(&sql).execute(&mut **tx).await?;
        info!("表 {} 列 {} -> {} 重命名完成", table, old_name, new_name);
    }
    Ok(())
}

/// 将本地时间字符串（2025-06-04 21:00:00）转为 UTC RFC 3339（2025-06-04T13:00:00+00:00）
async fn convert_local_to_utc(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: &str,
    column: &str,
    id_column: &str,
    tz_id: &str,
) -> anyhow::Result<()> {
    let tz: chrono_tz::Tz = tz_id.parse()
        .map_err(|_| anyhow::anyhow!("无效时区: {}", tz_id))?;

    let utc_count: i64 = sqlx::query_scalar(
        &format!("SELECT COUNT(*) FROM {} WHERE {} LIKE '%T%'", table, column)
    )
    .fetch_one(&mut **tx)
    .await?;

    if utc_count > 0 {
        info!("表 {} 已包含 {} 条 UTC 格式数据，仅转换剩余旧格式", table, utc_count);
    }

    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {}", table))
        .fetch_one(&mut **tx)
        .await?;

    if total == 0 {
        return Ok(());
    }

    info!("转换表 {}.{}（{} 条记录）...", table, column, total);

    sqlx::query("DROP TABLE IF EXISTS temp._taix_tz_convert").execute(&mut **tx).await?;
    sqlx::query("CREATE TEMP TABLE _taix_tz_convert (id INTEGER PRIMARY KEY, val TEXT NOT NULL)")
        .execute(&mut **tx)
        .await?;

    let batch_size = constants::MIGRATION_BATCH_SIZE as i64;
    let mut converted: i64 = 0;
    let mut last_id = 0i64;
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    let started = std::time::Instant::now();

    loop {
        let rows: Vec<(i64, String)> = sqlx::query_as(&format!(
            "SELECT {}, {} FROM {} WHERE {} > ? AND {} NOT LIKE '%T%' ORDER BY {} LIMIT ?",
            id_column, column, table, id_column, column, id_column
        ))
        .bind(last_id)
        .bind(batch_size)
        .fetch_all(&mut **tx)
        .await?;

        if rows.is_empty() {
            break;
        }

        let batch_count = rows.len() as i64;
        let mut updates: Vec<(i64, String)> = Vec::with_capacity(rows.len());

        for (id, time_str) in rows {
            last_id = id;
            if let Some(cached) = cache.get(&time_str) {
                if let Some(utc_str) = cached {
                    updates.push((id, utc_str.clone()));
                }
                continue;
            }

            let naive = match chrono::NaiveDateTime::parse_from_str(&time_str, "%Y-%m-%d %H:%M:%S")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(&time_str, "%Y-%m-%d %H:%M:%S%.f"))
            {
                Ok(dt) => dt,
                Err(e) => {
                    warn!("表 {} 行 {} 时间 '{}' 解析失败: {}，跳过", table, id, time_str, e);
                    cache.insert(time_str, None);
                    continue;
                }
            };

            let utc_str = match tz.from_local_datetime(&naive) {
                chrono::LocalResult::Single(dt) => {
                    dt.with_timezone(&chrono::Utc)
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
                }
                chrono::LocalResult::Ambiguous(earliest, _) => {
                    earliest
                        .with_timezone(&chrono::Utc)
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
                }
                chrono::LocalResult::None => {
                    warn!(
                        "表 {} 时间 '{}' 在目标时区 {} 不存在（DST 跳变），按 UTC 处理",
                        table, time_str, tz_id
                    );
                    chrono::Utc
                        .from_utc_datetime(&naive)
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
                }
            };

            cache.insert(time_str, Some(utc_str.clone()));
            updates.push((id, utc_str));
        }

        if !updates.is_empty() {
            let placeholders = vec!["(?, ?)"; updates.len()].join(", ");
            let insert_sql = format!(
                "INSERT INTO _taix_tz_convert (id, val) VALUES {placeholders}"
            );
            let mut query = sqlx::query(&insert_sql);
            for (id, utc_str) in &updates {
                query = query.bind(*id).bind(utc_str);
            }
            query
                .execute(&mut **tx)
                .await
                .context("写入时间转换临时表失败")?;
        }

        cache.clear();
        converted += batch_count;
        info!("表 {} 已处理 {} / {} 条", table, converted, total);
    }

    let update_started = std::time::Instant::now();
    let result = sqlx::query(&format!(
        "UPDATE {} SET {} = _taix_tz_convert.val \
         FROM _taix_tz_convert \
         WHERE {}.{} = _taix_tz_convert.id",
        table, column, table, id_column
    ))
    .execute(&mut **tx)
    .await
    .context("批量写入 UTC 时间失败")?;
    let updated = result.rows_affected();
    info!(
        "表 {} 批量更新 {} 行耗时 {} ms",
        table,
        updated,
        update_started.elapsed().as_millis()
    );

    sqlx::query("DROP TABLE IF EXISTS temp._taix_tz_convert").execute(&mut **tx).await?;
    info!(
        "表 {} 转换完成: {} 条，总耗时 {} ms",
        table,
        converted,
        started.elapsed().as_millis()
    );
    Ok(())
}

/// 从 HoursLogModels 按 UTC 日期聚合重建 DailyLogModels
/// 适用于 C# 旧数据迁移：HoursLog 已转为 UTC 后，按 UTC 日期重新生成 DailyLog
/// 该操作是幂等的
async fn rebuild_daily_log_from_hours(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> anyhow::Result<()> {
    let before_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM DailyLogModels")
        .fetch_one(&mut **tx)
        .await?;

    info!("从 HoursLog 重建 DailyLog（当前 {} 条）...", before_count);

    sqlx::query("DELETE FROM DailyLogModels")
        .execute(&mut **tx)
        .await?;

    let inserted = sqlx::query(
        r#"
        INSERT INTO DailyLogModels (Date, AppModelID, Time)
        SELECT substr(DataTime, 1, 10), AppModelID, SUM(Time)
        FROM HoursLogModels
        GROUP BY substr(DataTime, 1, 10), AppModelID
        "#
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();

    info!("DailyLog 重建完成: 清理 {} 条旧记录，插入 {} 条新记录", before_count, inserted);
    Ok(())
}

async fn ensure_default_categories(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO CategoryModels (Name, IconFile, Color, Directories, IsDirectoryMatch, IsSystem) VALUES (?, ?, ?, '[]', 0, 1)"
    )
    .bind(DEFAULT_CATEGORY)
    .bind(DEFAULT_ICON)
    .bind(DEFAULT_COLOR)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT OR IGNORE INTO WebSiteCategoryModels (Name, IconFile, Color, IsSystem) VALUES (?, ?, ?, 1)"
    )
    .bind(DEFAULT_CATEGORY)
    .bind(DEFAULT_ICON)
    .bind(DEFAULT_COLOR)
    .execute(&mut **tx)
    .await?;

    sqlx::query("UPDATE CategoryModels SET IsSystem = 1 WHERE Name = ? AND IsSystem = 0")
        .bind(DEFAULT_CATEGORY)
        .execute(&mut **tx)
        .await?;

    sqlx::query("UPDATE WebSiteCategoryModels SET IsSystem = 1 WHERE Name = ? AND IsSystem = 0")
        .bind(DEFAULT_CATEGORY)
        .execute(&mut **tx)
        .await?;

    Ok(())
}

#[cfg(target_os = "macos")]
async fn migrate_legacy_macos_icon_paths(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> anyhow::Result<()> {
    use sqlx::Row;
    use std::path::Path;

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("/Applications/TaixTools"));

    let icons_dir = crate::constants::default_data_dir().join("AppIcons");
    std::fs::create_dir_all(&icons_dir)
        .with_context(|| format!("create icon dir {}", icons_dir.display()))?;

    let legacy_sources = [
        exe_dir.join("AppIcons"),
        dirs::cache_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
            .join("Taix")
            .join("Icons"),
    ];

    let rows = sqlx::query(
        "SELECT ID, IconFile FROM AppModels \
         WHERE IconFile LIKE 'AppIcons/%' OR IconFile LIKE '%Caches/Taix/Icons/%'",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut normalized = 0usize;
    let mut cleared = 0usize;
    for row in &rows {
        let id: i64 = row.get("ID");
        let icon_file: String = row.get("IconFile");

        let Some(file_name) = Path::new(&icon_file)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| n.ends_with(".png"))
        else {
            continue;
        };

        let target = icons_dir.join(file_name);
        if !target.exists() {
            let mut recovered = false;
            for src in &legacy_sources {
                let candidate = src.join(file_name);
                if candidate.exists() && std::fs::copy(&candidate, &target).is_ok() {
                    recovered = true;
                    break;
                }
            }
            if !recovered {
                sqlx::query("UPDATE AppModels SET IconFile = NULL WHERE ID = ?")
                    .bind(id)
                    .execute(&mut **tx)
                    .await?;
                cleared += 1;
                continue;
            }
        }

        let normalized_path = format!("AppIcons/{file_name}");
        if normalized_path != icon_file {
            sqlx::query("UPDATE AppModels SET IconFile = ? WHERE ID = ?")
                .bind(&normalized_path)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        normalized += 1;
    }

    info!(
        "normalized {} macOS icon paths (cleared {} unrecoverable)",
        normalized, cleared
    );
    Ok(())
}

#[cfg(target_os = "macos")]
async fn migrate_legacy_web_favicons_dir() -> anyhow::Result<()> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("/Applications/TaixTools"));

    let legacy_dir = exe_dir.join("WebFavicons");
    if !legacy_dir.is_dir() {
        return Ok(());
    }

    let target_dir = crate::constants::default_data_dir().join("WebFavicons");
    std::fs::create_dir_all(&target_dir)
        .with_context(|| format!("create favicons dir {}", target_dir.display()))?;

    let mut copied = 0usize;
    for entry in std::fs::read_dir(&legacy_dir)
        .with_context(|| format!("read legacy favicons dir {}", legacy_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let target = target_dir.join(file_name);
        if !target.exists() && std::fs::copy(&path, &target).is_ok() {
            copied += 1;
        }
    }

    info!("migrated {copied} web favicons to Application Support");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migration_steps_match_executed_steps() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        run(&pool, "UTC").await.unwrap();

        let executed: Vec<(String,)> = sqlx::query_as("SELECT step FROM _migrations")
            .fetch_all(&pool)
            .await
            .unwrap();
        let mut executed: Vec<String> = executed.into_iter().map(|(step,)| step).collect();
        executed.sort_unstable();

        let mut expected: Vec<String> =
            MIGRATION_STEPS.iter().map(|step| (*step).to_string()).collect();
        expected.sort_unstable();
        assert_eq!(
            executed, expected,
            "MIGRATION_STEPS 必须与 run() 实际执行并登记的步骤集合完全一致"
        );
        assert!(
            !has_pending_migrations(&pool).await.unwrap(),
            "全部迁移完成后不应再有待执行步骤"
        );
    }
}
