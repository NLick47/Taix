use crate::migrations;
use anyhow::bail;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;
use std::path::Path;
use std::str::FromStr;
use tracing::info;

pub(crate) const DEFAULT_CATEGORY: &str = "未分类";
pub(crate) const DEFAULT_ICON: &str = "avares://Taix/Resources/Icons/tai.ico";
pub(crate) const DEFAULT_COLOR: &str = "#e4e3df";

/// 初始化数据库连接并执行迁移
/// tz_id: 旧版本地数据所在时区 通常传宿主机时区
pub async fn init_db(db_path: &str, tz_id: &str) -> anyhow::Result<SqlitePool> {
    let path = Path::new(db_path);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let opts =
        SqliteConnectOptions::from_str(&format!("sqlite:{}", db_path))?.create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to open database {}: {}", db_path, e))?;

    let file_ready = path.exists() && tokio::fs::metadata(path).await?.len() > 0;
    if file_ready {
        check_integrity(&pool, db_path).await?;
    }

    let needs_backup = migrations::has_pending_migrations(&pool)
        .await
        .map_err(|e| {
            anyhow::anyhow!(
                "Failed to inspect migrations for database {}: {}",
                db_path,
                e
            )
        })?;

    if needs_backup && file_ready {
        checkpoint_wal(&pool, db_path).await?;
        ensure_writable(&pool, db_path).await?;

        let backup = format!(
            "{}.backup.{}",
            db_path,
            chrono::Utc::now().format("%Y%m%d_%H%M%S")
        );
        tokio::fs::copy(db_path, &backup)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to back up database {}: {}", db_path, e))?;
        info!("旧数据库已备份至: {}", backup);
    }

    migrations::run(&pool, tz_id)
        .await
        .map_err(|e| anyhow::anyhow!("Database migration failed for {}: {:#}", db_path, e))?;
    pool.close().await;

    // WAL + NORMAL 在断电时会回滚最近已提交事务；统计库优先保证不丢数据。
    let opts = SqliteConnectOptions::from_str(&format!("sqlite:{}", db_path))?
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await?;

    Ok(pool)
}

async fn check_integrity(pool: &SqlitePool, db_path: &str) -> anyhow::Result<()> {
    let result: Result<Vec<(String,)>, _> =
        sqlx::query_as("PRAGMA quick_check").fetch_all(pool).await;
    match result {
        Ok(rows) => {
            let mut details: Vec<String> = rows
                .into_iter()
                .flat_map(|(detail,)| detail.lines().map(str::to_string).collect::<Vec<_>>())
                .filter(|detail| detail != "ok")
                .collect();
            let truncated = details.len() > 5;
            details.truncate(5);
            let mut detail = details.join("; ");
            if detail.chars().count() > 500 {
                detail = detail.chars().take(500).collect::<String>();
                detail.push_str(" ...");
            } else if truncated {
                detail.push_str(" ...");
            }
            if !detail.is_empty() {
                bail!(
                    "Database integrity check failed for {}: {}",
                    db_path,
                    detail
                );
            }
            Ok(())
        }
        Err(e) => bail!("Failed to read database {}: {}", db_path, e),
    }
}

async fn checkpoint_wal(pool: &SqlitePool, db_path: &str) -> anyhow::Result<()> {
    let result: Result<(i64, i64, i64), _> = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)")
        .fetch_one(pool)
        .await;
    match result {
        Ok((_, log, checkpointed)) if log >= 0 && checkpointed < log => bail!(
            "WAL checkpoint incomplete for database {}: {}/{} frames",
            db_path,
            checkpointed,
            log
        ),
        Ok(_) => Ok(()),
        Err(e) => bail!("Failed to checkpoint WAL for database {}: {}", db_path, e),
    }
}

async fn ensure_writable(pool: &SqlitePool, db_path: &str) -> anyhow::Result<()> {
    let mut conn = pool.acquire().await?;
    if let Err(e) = sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await {
        bail!(
            "Failed to acquire write lock on database {}: {}",
            db_path,
            e
        );
    }

    let probe = format!("__taix_write_probe_{}", std::process::id());
    let create = format!("CREATE TABLE {} (id INTEGER)", probe);
    let drop = format!("DROP TABLE {}", probe);
    let result = async {
        sqlx::query(&create).execute(&mut *conn).await?;
        sqlx::query(&drop).execute(&mut *conn).await?;
        Ok::<(), sqlx::Error>(())
    }
    .await;
    let rollback = sqlx::query("ROLLBACK").execute(&mut *conn).await;

    match (result, rollback) {
        (Ok(()), Ok(_)) => Ok(()),
        (Err(e), _) => bail!("Failed to write database {}: {}", db_path, e),
        (Ok(()), Err(e)) => bail!(
            "Failed to roll back write probe on database {}: {}",
            db_path,
            e
        ),
    }
}
