use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};
use sqlx::SqliteConnection;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration as StdDuration;
use tracing::{debug, info};

use crate::constants;
use crate::error::AppError;
use crate::models::request::UpdateAppDurationRequest;
use crate::services::category::CategoryService;
use crate::services::config::ConfigService;

const DEDUP_RETENTION_DAYS: i64 = 7;
const DEFAULT_SESSION_RETENTION_DAYS: i64 = 31;

const CLEANUP_INTERVAL: StdDuration = StdDuration::from_secs(constants::SECS_PER_DAY as u64);
const CLEANUP_STARTUP_DELAY: StdDuration = StdDuration::from_secs(5 * 60);

pub struct AppTimerService;

impl AppTimerService {
    pub async fn update_app_duration(
        conn: &mut SqliteConnection,
        req: UpdateAppDurationRequest,
    ) -> Result<(), AppError> {
        let process = req.process_name;
        let start_time = req.start_date_time;

        if process.is_empty() || req.duration <= 0 {
            debug!("update_app_duration: skip empty process or zero duration");
            return Ok(());
        }

        // 过滤掉明显无效的时间
        if start_time.year() < constants::MIN_VALID_YEAR {
            debug!("update_app_duration: skip invalid timestamp");
            return Ok(());
        }
        let now_ts = Utc::now().timestamp();
        if start_time.timestamp() > now_ts + constants::TIMESTAMP_FUTURE_TOLERANCE_SECS {
            debug!(
                "update_app_duration: skip future timestamp {} for {}",
                start_time, process
            );
            return Ok(());
        }

        // 单次上报时长不超过 24 小时，防止异常膨胀数据库
        const MAX_DURATION_SECS: i64 = constants::SECS_PER_DAY;
        let duration = req.duration.min(MAX_DURATION_SECS);
        if duration < req.duration {
            tracing::warn!(
                "update_app_duration: duration {}s exceeds max {}s for {}, truncating",
                req.duration, MAX_DURATION_SECS, process
            );
        }

        let start_time_key = start_time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

        // 旧客户端没有 sessionId：用进程+开始时间+时长兜底。
        // 时长参与 key，避免同进程同一秒的两段不同会话被合并（旧行为）。
        let session_id = if req.session_id.trim().is_empty() {
            let base = format!("{}@{}", process, start_time_key);
            let base: String = base.chars().take(120).collect();
            format!("{}#{}", base, duration)
        } else {
            req.session_id
        };
        let session_id: String = session_id.chars().take(128).collect();

        let dedup_result = sqlx::query(
            r#"
            INSERT INTO AppDurationRequests (SessionId, ProcessName, StartDateTime, Duration)
            VALUES (?, ?, ?, ?)
            ON CONFLICT(SessionId) DO NOTHING
            "#,
        )
        .bind(&session_id)
        .bind(&process)
        .bind(&start_time_key)
        .bind(duration)
        .execute(&mut *conn)
        .await?;

        if dedup_result.rows_affected() == 0 {
            debug!(
                "update_app_duration: duplicate session skipped for {}@{}",
                process, session_id
            );
            return Ok(());
        }

        debug!(
            "update_app_duration: process={}, duration={}, start={}",
            process, duration, start_time
        );

        let start_time_minute = start_time.minute() as i64;
        let start_time_second = start_time.second() as i64;
        let start_time_max_hours_duration = if start_time_minute == 0 && start_time_second == 0 {
            // 整点开始，第一个小时可以完整使用
            3600
        } else {
            // 非整点，计算到下一个整点的秒数
            (60 - start_time_minute) * 60 - start_time_second
        };

        // 第一个小时的 duration，不超过到下一个整点的剩余秒数
        let start_time_hours_duration = duration.min(start_time_max_hours_duration);
        let out_hours_duration = duration - start_time_hours_duration;

        // UTC 小时整点，直接存入数据库
        let utc_hour_start = start_time
            .with_minute(0)
            .unwrap()
            .with_second(0)
            .unwrap()
            .with_nanosecond(0)
            .unwrap();
        let mut duration_hours_data: HashMap<DateTime<Utc>, i64> = HashMap::new();
        duration_hours_data.insert(utc_hour_start, start_time_hours_duration);

        if out_hours_duration > 0 {
            let out_hours = out_hours_duration / 3600;
            for i in 1..=out_hours {
                let next_utc = utc_hour_start + Duration::hours(i);
                duration_hours_data.insert(next_utc, 3600);
            }
            if out_hours_duration % 3600 > 0 {
                let next_utc = utc_hour_start + Duration::hours(out_hours + 1);
                let remaining = out_hours_duration - out_hours * 3600;
                duration_hours_data.insert(next_utc, remaining);
            }
        }

        // DailyLog 按 UTC 日期汇总
        let utc_date = start_time.date_naive();
        let utc_next_day_start = utc_date
            .succ_opt()
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let start_time_max_day_duration = Utc.from_utc_datetime(&utc_next_day_start)
            .signed_duration_since(start_time)
            .num_seconds();
        let start_time_day_duration = duration.min(start_time_max_day_duration);
        let out_day_duration = duration - start_time_day_duration;
        let mut duration_day_data = HashMap::new();
        duration_day_data.insert(utc_date, start_time_day_duration);

        if out_day_duration > 0 {
            let out_days = out_day_duration / 86400;
            let mut out_utc_date = utc_date;
            for _ in 0..out_days {
                out_utc_date = out_utc_date.succ_opt().unwrap();
                duration_day_data.insert(out_utc_date, 86400);
            }
            if out_day_duration % 86400 > 0 {
                out_utc_date = out_utc_date.succ_opt().unwrap();
                let remaining = out_day_duration - out_days * 86400;
                duration_day_data.insert(out_utc_date, remaining);
            }
        }

        let app_id = match sqlx::query_as::<_, (i64,)>("SELECT ID FROM AppModels WHERE Name = ?")
            .bind(&process)
            .fetch_optional(&mut *conn)
            .await?
        {
            Some((id,)) => {
                // 如果 File、IconFile 或 Description 为空，则用新上报的值填充
                if req.file.is_some() || req.icon_file.is_some() || req.description.is_some() {
                    sqlx::query(
                        "UPDATE AppModels SET File = COALESCE(File, ?), IconFile = COALESCE(IconFile, ?), Description = COALESCE(Description, ?) WHERE ID = ? AND (File IS NULL OR IconFile IS NULL OR Description IS NULL)",
                    )
                    .bind(&req.file)
                    .bind(&req.icon_file)
                    .bind(&req.description)
                    .bind(id)
                    .execute(&mut *conn)
                    .await?;
                }
                id
            }
            None => {
                info!("update_app_duration: auto-creating AppModel for '{}'", process);
                let category_id = match CategoryService::match_category_by_path(&mut *conn, req.file.as_deref()).await {
                    Some(id) => id,
                    None => CategoryService::get_system_category_id(&mut *conn).await?,
                };
                let result = sqlx::query(
                    "INSERT INTO AppModels (Name, Alias, CategoryID, TotalTime, File, IconFile, Description) VALUES (?, ?, ?, 0, ?, ?, ?)",
                )
                .bind(&process)
                .bind(None::<&str>)
                .bind(category_id)
                .bind(&req.file)
                .bind(&req.icon_file)
                .bind(&req.description)
                .execute(&mut *conn)
                .await?;
                result.last_insert_rowid()
            }
        };

        sqlx::query("UPDATE AppModels SET TotalTime = TotalTime + ? WHERE ID = ?")
            .bind(duration)
            .bind(app_id)
            .execute(&mut *conn)
            .await?;

        // 保存时间轴
        let end_time = start_time + chrono::Duration::seconds(duration);
        sqlx::query(
            r#"
            INSERT INTO AppSessions (AppModelID, StartTime, EndTime, Duration)
            VALUES (?, ?, ?, ?)
            "#,
        )
        .bind(app_id)
        .bind(start_time)
        .bind(end_time)
        .bind(duration)
        .execute(&mut *conn)
        .await?;

        // DailyLog 使用 UPSERT，利用唯一索引 (Date, AppModelID) 保证并发安全
        // 单日上限为 24小时，防止异常数据膨胀
        for (date_key, duration_val) in &duration_day_data {
            let date_str = date_key.to_string();
            sqlx::query(
                r#"
                INSERT INTO DailyLogModels (Date, AppModelID, Time)
                VALUES (?, ?, ?)
                ON CONFLICT(Date, AppModelID)
                DO UPDATE SET Time = min(Time + excluded.Time, 86400)
                "#,
            )
            .bind(&date_str)
            .bind(app_id)
            .bind(*duration_val)
            .execute(&mut *conn)
            .await?;
        }

        // HoursLog 使用 UPSERT，利用唯一索引 (AppModelID, DataTime) 保证并发安全
        // 同时封顶单小时 3600 秒，防止异常数据膨胀
        for (dt_key, duration_val) in &duration_hours_data {
            sqlx::query(
                r#"
                INSERT INTO HoursLogModels (DataTime, AppModelID, Time)
                VALUES (?, ?, ?)
                ON CONFLICT(AppModelID, DataTime)
                DO UPDATE SET Time = min(Time + excluded.Time, 3600)
                "#,
            )
            .bind(*dt_key)
            .bind(app_id)
            .bind(*duration_val)
            .execute(&mut *conn)
            .await?;
        }

        Ok(())
    }


    pub async fn cleanup_expired_dedup_records(conn: &mut SqliteConnection) -> Result<u64, AppError> {
        let result = sqlx::query(
            r#"
            DELETE FROM AppDurationRequests
            WHERE CreatedAt < datetime('now', '-' || ? || ' days')
            "#,
        )
        .bind(DEDUP_RETENTION_DAYS)
        .execute(&mut *conn)
        .await?;

        Ok(result.rows_affected())
    }

    pub async fn cleanup_expired_sessions(conn: &mut SqliteConnection, days: i64) -> Result<u64, AppError> {
        let result = sqlx::query(
            r#"
            DELETE FROM AppSessions
            WHERE StartTime < datetime('now', '-' || ? || ' days')
            "#,
        )
        .bind(days)
        .execute(&mut *conn)
        .await?;

        Ok(result.rows_affected())
    }

    pub async fn run_cleanup_task(writer: crate::db_writer::WriteHandle, config_service: Arc<ConfigService>) {
        let first_tick = tokio::time::Instant::now() + CLEANUP_STARTUP_DELAY;
        let mut interval = tokio::time::interval_at(first_tick, CLEANUP_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        info!(
            delay_secs = CLEANUP_STARTUP_DELAY.as_secs(),
            interval_secs = CLEANUP_INTERVAL.as_secs(),
            "cleanup task scheduled"
        );

        loop {
            interval.tick().await;
            run_cleanup_once(&writer, &config_service).await;
        }
    }
}

async fn run_cleanup_once(writer: &crate::db_writer::WriteHandle, config_service: &ConfigService) {
    match writer.cleanup_expired_dedup_records().await {
        Ok(0) => {
            tracing::debug!("no expired AppDurationRequests records to clean up");
        }
        Ok(rows) => {
            tracing::info!(deleted_rows = rows, "cleaned up expired AppDurationRequests");
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to clean up expired AppDurationRequests");
        }
    }

    let days = match config_service.get_or_load().await {
        Ok(config) => config.general.data_retention_days.max(1) as i64,
        Err(_) => DEFAULT_SESSION_RETENTION_DAYS,
    };

    match writer.cleanup_expired_sessions(days).await {
        Ok(0) => {
            tracing::debug!("no expired AppSessions records to clean up");
        }
        Ok(rows) => {
            tracing::info!(deleted_rows = rows, "cleaned up expired AppSessions");
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to clean up expired AppSessions");
        }
    }

    match writer.trim_plugin_records().await {
        Ok(0) => {
            tracing::debug!("no PluginRecords beyond the per-plugin cap");
        }
        Ok(rows) => {
            tracing::info!(deleted_rows = rows, "trimmed PluginRecords beyond the per-plugin cap");
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to trim PluginRecords");
        }
    }

    if let Err(e) = writer.optimize().await {
        tracing::error!(error = %e, "failed to run PRAGMA optimize");
    }
}
