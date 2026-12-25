use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;
use tracing::{debug, info};

use crate::error::AppError;
use crate::models::app::{AppJoinCols, AppModel, APP_JOIN_COLS_SQL};
use crate::models::log::{
    AppSessionModel, ColumnDataModel, DailyLogModel, ExportDataResult, HoursLogModel, SummaryRow,
    TodaySummary,
};
use crate::services::config::ConfigService;
use crate::utils::{
    excluded_clause, last_day_of_month, parse_timezone, tz_date_to_utc_range,
    tz_naive_to_utc, validate_date, validate_date_order, validate_date_range,
    validate_datetime_range, validate_month, validate_year,
};
use crate::bind_excluded;

async fn load_total_time_rows(
    pool: &SqlitePool,
    utc_start: DateTime<Utc>,
    utc_end: DateTime<Utc>,
    excluded_vec: &[i64],
) -> Result<Vec<(DateTime<Utc>, i64)>, AppError> {
    let sql = format!(
        "SELECT DataTime, SUM(Time) as total FROM HoursLogModels WHERE DataTime >= ? AND DataTime < ?{} GROUP BY DataTime",
        excluded_clause("AppModelID", excluded_vec)
    );
    let rows = bind_excluded!(
        sqlx::query_as::<_, (DateTime<Utc>, i64)>(&sql)
            .bind(utc_start)
            .bind(utc_end),
        excluded_vec
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

async fn load_category_time_rows(
    pool: &SqlitePool,
    utc_start: DateTime<Utc>,
    utc_end: DateTime<Utc>,
    excluded_vec: &[i64],
) -> Result<Vec<(i64, DateTime<Utc>, i64)>, AppError> {
    let sql = format!(
        r#"
        SELECT a.CategoryID, h.DataTime, SUM(h.Time) as total
        FROM HoursLogModels h
        JOIN AppModels a ON h.AppModelID = a.ID
        WHERE h.DataTime >= ? AND h.DataTime < ?{}
        GROUP BY a.CategoryID, h.DataTime
        "#,
        excluded_clause("h.AppModelID", excluded_vec)
    );
    let rows = bind_excluded!(
        sqlx::query_as::<_, (i64, DateTime<Utc>, i64)>(&sql)
            .bind(utc_start)
            .bind(utc_end),
        excluded_vec
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

fn columns_from_map(map: HashMap<i64, Vec<f64>>) -> Vec<ColumnDataModel> {
    map.into_iter()
        .map(|(cat_id, values)| ColumnDataModel {
            app_id: None,
            category_id: Some(cat_id),
            values,
        })
        .collect()
}

pub struct DataService;

/// 进行中会话：进程与开始时间（epoch 秒）
pub struct OngoingSession {
    pub process: String,
    pub since_epoch: i64,
}

const HOURS_LOG_RANGE_HALF_OPEN_SQL: &str = r#"
SELECT h.ID, h.DataTime, h.AppModelID, h.Time, {cols}
FROM HoursLogModels h
LEFT JOIN AppModels a ON h.AppModelID = a.ID
LEFT JOIN CategoryModels c ON a.CategoryID = c.ID
WHERE h.DataTime >= ? AND h.DataTime < ?
"#;

const HOURS_LOG_RANGE_SQL: &str = r#"
SELECT h.ID, h.DataTime, h.AppModelID, h.Time, {cols}
FROM HoursLogModels h
LEFT JOIN AppModels a ON h.AppModelID = a.ID
LEFT JOIN CategoryModels c ON a.CategoryID = c.ID
WHERE h.DataTime >= ? AND h.DataTime <= ?
"#;

const HOURS_LOG_RANGE_NZ_SQL: &str = r#"
SELECT h.ID, h.DataTime, h.AppModelID, h.Time, {cols}
FROM HoursLogModels h
LEFT JOIN AppModels a ON h.AppModelID = a.ID
LEFT JOIN CategoryModels c ON a.CategoryID = c.ID
WHERE h.DataTime >= ? AND h.DataTime <= ? AND h.AppModelID != 0
"#;

#[derive(Debug, Clone, sqlx::FromRow)]
struct AggJoinRow {
    #[sqlx(rename = "AppModelID")]
    app_model_id: i64,
    #[sqlx(rename = "total")]
    total: i64,
    #[sqlx(flatten)]
    app: AppJoinCols,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct HoursLogJoinRow {
    #[sqlx(rename = "ID")]
    id: i64,
    #[sqlx(rename = "DataTime")]
    data_time: DateTime<Utc>,
    #[sqlx(rename = "AppModelID")]
    app_model_id: i64,
    #[sqlx(rename = "Time")]
    time: i64,
    #[sqlx(flatten)]
    app: AppJoinCols,
}

impl HoursLogJoinRow {
    fn into_hours_log_model(self) -> HoursLogModel {
        HoursLogModel {
            id: self.id,
            data_time: self.data_time,
            app_model_id: self.app_model_id,
            time: self.time,
            app_model: self.app.to_app_model(),
        }
    }
}

const SESSION_RANGE_SQL: &str = r#"
SELECT s.ID, s.AppModelID, s.StartTime, s.EndTime, s.Duration, {cols}
FROM AppSessions s
LEFT JOIN AppModels a ON s.AppModelID = a.ID
LEFT JOIN CategoryModels c ON a.CategoryID = c.ID
WHERE s.StartTime >= ? AND s.StartTime < ? AND s.EndTime > ?
ORDER BY s.StartTime ASC
"#;

#[derive(Debug, Clone, sqlx::FromRow)]
struct SessionJoinRow {
    #[sqlx(rename = "ID")]
    id: i64,
    #[sqlx(rename = "AppModelID")]
    app_model_id: i64,
    #[sqlx(rename = "StartTime")]
    start_time: DateTime<Utc>,
    #[sqlx(rename = "EndTime")]
    end_time: DateTime<Utc>,
    #[sqlx(rename = "Duration")]
    duration: i64,
    #[sqlx(flatten)]
    app: AppJoinCols,
}

impl SessionJoinRow {
    fn into_session_model(self) -> AppSessionModel {
        AppSessionModel {
            id: self.id,
            app_model_id: self.app_model_id,
            start_time: self.start_time,
            end_time: self.end_time,
            duration: self.duration,
            app_model: self.app.to_app_model(),
        }
    }
}

async fn clear_app_time_range(
    conn: &mut SqliteConnection,
    app_id: Option<i64>,
    start: NaiveDate,
    end: NaiveDate,
    tz: &chrono_tz::Tz,
) -> Result<(), AppError> {
    validate_date_order(start, end)?;
    let utc_start = tz_date_to_utc_range(start, tz).0;
    let utc_end = tz_date_to_utc_range(end, tz).1;
    let first_utc = utc_start.date_naive();
    let last_utc = (utc_end - Duration::seconds(1)).date_naive();

    let deleted: Vec<(String, i64, i64)> = if let Some(app_id) = app_id {
        sqlx::query_as(
            "SELECT substr(DataTime, 1, 10), AppModelID, SUM(Time) FROM HoursLogModels \
             WHERE DataTime >= ? AND DataTime < ? AND AppModelID = ? \
             GROUP BY substr(DataTime, 1, 10), AppModelID",
        )
        .bind(utc_start)
        .bind(utc_end)
        .bind(app_id)
        .fetch_all(&mut *conn)
        .await?
    } else {
        sqlx::query_as(
            "SELECT substr(DataTime, 1, 10), AppModelID, SUM(Time) FROM HoursLogModels \
             WHERE DataTime >= ? AND DataTime < ? \
             GROUP BY substr(DataTime, 1, 10), AppModelID",
        )
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(&mut *conn)
        .await?
    };

    if let Some(app_id) = app_id {
        sqlx::query(
            "DELETE FROM HoursLogModels WHERE AppModelID = ? AND DataTime >= ? AND DataTime < ?",
        )
        .bind(app_id)
        .bind(utc_start)
        .bind(utc_end)
        .execute(&mut *conn)
        .await?;
    } else {
        sqlx::query("DELETE FROM HoursLogModels WHERE DataTime >= ? AND DataTime < ?")
            .bind(utc_start)
            .bind(utc_end)
            .execute(&mut *conn)
            .await?;
    }

    for (date_str, aid, secs) in deleted {
        sqlx::query(
            "UPDATE DailyLogModels SET Time = MAX(Time - ?, 0) \
             WHERE Date = ? AND AppModelID = ?",
        )
        .bind(secs)
        .bind(&date_str)
        .bind(aid)
        .execute(&mut *conn)
        .await?;
    }

    if let Some(app_id) = app_id {
        sqlx::query(
            "DELETE FROM DailyLogModels WHERE Date >= ? AND Date <= ? AND AppModelID = ? AND Time <= 0",
        )
        .bind(first_utc)
        .bind(last_utc)
        .bind(app_id)
        .execute(&mut *conn)
        .await?;
    } else {
        sqlx::query(
            "DELETE FROM DailyLogModels WHERE Date >= ? AND Date <= ? AND Time <= 0",
        )
        .bind(first_utc)
        .bind(last_utc)
        .execute(&mut *conn)
        .await?;
    }

    let mut utc_date = first_utc;
    loop {
        let day_start = DateTime::<Utc>::from_naive_utc_and_offset(
            utc_date.and_hms_opt(0, 0, 0).unwrap(),
            Utc,
        );
        let day_end = day_start + Duration::days(1);
        if day_start >= utc_start && day_end <= utc_end {
            if let Some(app_id) = app_id {
                sqlx::query("DELETE FROM DailyLogModels WHERE Date = ? AND AppModelID = ?")
                    .bind(utc_date)
                    .bind(app_id)
                    .execute(&mut *conn)
                    .await?;
            } else {
                sqlx::query("DELETE FROM DailyLogModels WHERE Date = ?")
                    .bind(utc_date)
                    .execute(&mut *conn)
                    .await?;
            }
        }
        if utc_date == last_utc {
            break;
        }
        utc_date = utc_date
            .succ_opt()
            .ok_or_else(|| AppError::Business("日期范围溢出".to_string()))?;
    }

    if let Some(app_id) = app_id {
        sqlx::query("DELETE FROM AppSessions WHERE AppModelID = ? AND EndTime > ? AND StartTime < ?")
            .bind(app_id)
            .bind(utc_start)
            .bind(utc_end)
            .execute(&mut *conn)
            .await?;
    } else {
        sqlx::query("DELETE FROM AppSessions WHERE EndTime > ? AND StartTime < ?")
            .bind(utc_start)
            .bind(utc_end)
            .execute(&mut *conn)
            .await?;
    }

    let start_ts = utc_start.timestamp();
    let end_ts = utc_end.timestamp();
    if let Some(app_id) = app_id {
        let process_name: Option<String> =
            sqlx::query_scalar("SELECT Name FROM AppModels WHERE ID = ?")
                .bind(app_id)
                .fetch_optional(&mut *conn)
                .await?;
        if let Some(process_name) = process_name {
            sqlx::query(
                "DELETE FROM AppDurationRequests WHERE ProcessName = ? \
                 AND CAST(strftime('%s', StartDateTime) AS INTEGER) + Duration > ? \
                 AND CAST(strftime('%s', StartDateTime) AS INTEGER) < ?",
            )
            .bind(&process_name)
            .bind(start_ts)
            .bind(end_ts)
            .execute(&mut *conn)
            .await?;
        }
    } else {
        sqlx::query(
            "DELETE FROM AppDurationRequests \
             WHERE CAST(strftime('%s', StartDateTime) AS INTEGER) + Duration > ? \
             AND CAST(strftime('%s', StartDateTime) AS INTEGER) < ?",
        )
        .bind(start_ts)
        .bind(end_ts)
        .execute(&mut *conn)
        .await?;
    }

    Ok(())
}

impl DataService {
    /// 今日总时长 + 按进程 + 按分类；插件与界面共用，口径只在这里实现。
    /// 已结算会话按「与今日的重叠部分」计入（跨 0 点自动拆分）；
    /// `ongoing` 为 `Some` 时并入进行中会话（同样钳制到当日 0 点）。
    pub async fn today_summary(
        pool: &SqlitePool,
        tz_id: &str,
        ongoing: Option<&OngoingSession>,
    ) -> Result<TodaySummary, AppError> {
        let tz = parse_timezone(tz_id);
        let today = Utc::now().with_timezone(&tz).date_naive();
        let (day_start_utc, _) = tz_date_to_utc_range(today, &tz);
        let day_start = day_start_utc.timestamp();
        let floor = chrono::DateTime::from_timestamp(
            day_start - crate::constants::SECS_PER_DAY,
            0,
        )
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default();

        // 与今日的重叠时长：overlap = max(0, start + Duration - max(start, 今日 0 点))
        const CLIP: &str = "MAX(0, (CAST(strftime('%s', adr.StartDateTime) AS INTEGER) + adr.Duration) \
             - MAX(CAST(strftime('%s', adr.StartDateTime) AS INTEGER), ?1))";
        // 只扫「结束时间在今天之后」的行；表按天清理，全表扫可接受
        const ONSET: &str = "CAST(strftime('%s', adr.StartDateTime) AS INTEGER) + adr.Duration > ?1 \
             AND adr.StartDateTime >= ?2";

        let mut per_process: Vec<(String, i64)> = sqlx::query_as(&format!(
            "SELECT adr.ProcessName, SUM({CLIP}) FROM AppDurationRequests adr \
             INDEXED BY idx_appduration_start \
             WHERE {ONSET} GROUP BY adr.ProcessName",
        ))
        .bind(day_start)
        .bind(&floor)
        .fetch_all(pool)
        .await?;

        let mut total_seconds: i64 = per_process.iter().map(|(_, secs)| *secs).sum();

        per_process.sort_by(|a, b| b.1.cmp(&a.1));
        per_process.truncate(200);
        let mut apps = per_process;

        // 分类按进程名联 AppModels 近似归属
        let mut categories: Vec<(String, i64)> = sqlx::query_as(&format!(
            "SELECT COALESCE(c.Name, '未分类') AS CName, SUM({CLIP}) \
             FROM AppDurationRequests adr INDEXED BY idx_appduration_start \
             JOIN AppModels a ON a.Name = adr.ProcessName \
             JOIN CategoryModels c ON c.ID = a.CategoryID \
             WHERE {ONSET} \
             GROUP BY CName ORDER BY 2 DESC",
        ))
        .bind(day_start)
        .bind(&floor)
        .fetch_all(pool)
        .await?;

        if let Some(ongoing) = ongoing {
            let now = Utc::now().timestamp();
            let seconds = (now - ongoing.since_epoch.max(day_start_utc.timestamp())).max(0);
            if seconds > 0 {
                total_seconds += seconds;
                match apps.iter_mut().find(|(name, _)| name == &ongoing.process) {
                    Some(entry) => entry.1 += seconds,
                    None => apps.push((ongoing.process.clone(), seconds)),
                }
                apps.sort_by(|a, b| b.1.cmp(&a.1));
                apps.truncate(200);

                let category = sqlx::query_scalar::<_, String>(
                    "SELECT COALESCE(c.Name, '未分类') FROM AppModels a \
                     JOIN CategoryModels c ON c.ID = a.CategoryID WHERE a.Name = ?1 LIMIT 1",
                )
                .bind(&ongoing.process)
                .fetch_optional(pool)
                .await?;
                if let Some(category) = category {
                    match categories.iter_mut().find(|(name, _)| name == &category) {
                        Some(entry) => entry.1 += seconds,
                        None => categories.push((category, seconds)),
                    }
                    categories.sort_by(|a, b| b.1.cmp(&a.1));
                }
            }
        }

        Ok(TodaySummary {
            date: today.format("%Y-%m-%d").to_string(),
            total_seconds,
            apps: apps
                .into_iter()
                .map(|(name, seconds)| SummaryRow { name, seconds })
                .collect(),
            categories: categories
                .into_iter()
                .map(|(name, seconds)| SummaryRow { name, seconds })
                .collect(),
        })
    }
    pub async fn get_date_range_log_list(
        pool: &SqlitePool,
        start: NaiveDate,
        end: NaiveDate,
        take: i64,
        skip: i64,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<DailyLogModel>, AppError> {
        debug!(
            "get_date_range_log_list: start={} end={} take={} skip={}",
            start, end, take, skip
        );
        let limit = if take > 0 { take } else { -1 };
        let offset = if skip > 0 { skip } else { 0 };

        let tz = parse_timezone(tz_id);
        let days = validate_date_range(start, end)?;

        // 小范围（≤31天）：从 HoursLogModels 精确查询，SQL 层过滤排除应用
        // 大范围（>31天）：从 DailyLogModels 查询，SQL 层过滤排除应用
        let excluded_vec = config_service.excluded_app_ids(pool).await?;

        let agg_rows: Vec<AggJoinRow> = if days <= 31 {
            let utc_start = tz_date_to_utc_range(start, &tz).0;
            let utc_end = tz_date_to_utc_range(end, &tz).1;

            let sql = format!(
                "SELECT h.AppModelID, SUM(h.Time) AS total, {cols} \
                 FROM HoursLogModels h \
                 LEFT JOIN AppModels a ON h.AppModelID = a.ID \
                 LEFT JOIN CategoryModels c ON a.CategoryID = c.ID \
                 WHERE h.DataTime >= ? AND h.DataTime < ? AND h.AppModelID != 0{excl} \
                 GROUP BY h.AppModelID",
                cols = APP_JOIN_COLS_SQL,
                excl = excluded_clause("h.AppModelID", &excluded_vec),
            );
            bind_excluded!(
                sqlx::query_as::<_, AggJoinRow>(&sql)
                    .bind(utc_start)
                    .bind(utc_end),
                &excluded_vec
            )
            .fetch_all(pool)
            .await?
        } else {
            let (utc_start_dt, utc_end_exclusive) = (
                tz_date_to_utc_range(start, &tz).0,
                tz_date_to_utc_range(end, &tz).1,
            );
            let utc_start = utc_start_dt.date_naive();
            let utc_end = (utc_end_exclusive - Duration::seconds(1)).date_naive();

            let sql = format!(
                "SELECT d.AppModelID, SUM(d.Time) AS total, {cols} \
                 FROM DailyLogModels d \
                 LEFT JOIN AppModels a ON d.AppModelID = a.ID \
                 LEFT JOIN CategoryModels c ON a.CategoryID = c.ID \
                 WHERE d.Date >= ? AND d.Date <= ? AND d.AppModelID != 0{excl} \
                 GROUP BY d.AppModelID",
                cols = APP_JOIN_COLS_SQL,
                excl = excluded_clause("d.AppModelID", &excluded_vec),
            );
            bind_excluded!(
                sqlx::query_as::<_, AggJoinRow>(&sql)
                    .bind(utc_start)
                    .bind(utc_end),
                &excluded_vec
            )
            .fetch_all(pool)
            .await?
        };

        // 已在 SQL 层聚合并过滤排除应用，直接排序分页
        let mut sorted_groups: Vec<AggJoinRow> = agg_rows;
        sorted_groups.sort_by(|a, b| b.total.cmp(&a.total));
        let offset_usize = offset as usize;
        let limit_usize = if limit > 0 {
            limit as usize
        } else {
            usize::MAX
        };
        let sorted_groups: Vec<_> = sorted_groups
            .into_iter()
            .skip(offset_usize)
            .take(limit_usize)
            .collect();

        let mut result = Vec::new();
        for row in sorted_groups {
            result.push(DailyLogModel {
                id: 0,
                date: start,
                app_model_id: row.app_model_id,
                time: row.total,
                app_model: row.app.to_app_model(),
            });
        }

        Ok(result)
    }

    pub async fn get_process_month_log_list(
        pool: &SqlitePool,
        app_id: i64,
        month: NaiveDate,
        tz_id: &str,
    ) -> Result<Vec<DailyLogModel>, AppError> {
        debug!(
            "get_process_month_log_list: app_id={} month={}",
            app_id, month
        );
        let tz = parse_timezone(tz_id);
        let month_start = validate_month(month)?;
        validate_year(month_start.year())?;
        let month_end_day = last_day_of_month(month_start.year(), month_start.month());
        let month_end = NaiveDate::from_ymd_opt(month_start.year(), month_start.month(), month_end_day)
            .ok_or_else(|| AppError::Business(format!("无效月份: {}", month)))?;
        let utc_start = tz_date_to_utc_range(month_start, &tz).0;
        let utc_end = tz_date_to_utc_range(month_end, &tz).1;

        // 从 HoursLogModels 查询并按本地日期精确聚合，避免 UTC 日期边界问题
        let rows: Vec<(DateTime<Utc>, i64)> = sqlx::query_as(
            r#"
            SELECT DataTime, SUM(Time) as total
            FROM HoursLogModels
            WHERE AppModelID = ? AND DataTime >= ? AND DataTime < ?
            GROUP BY DataTime
            "#,
        )
        .bind(app_id)
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

        let mut groups: HashMap<NaiveDate, i64> = HashMap::new();
        for (utc_dt, time) in rows {
            let local_date = utc_dt.with_timezone(&tz).date_naive();
            if local_date >= month_start && local_date <= month_end {
                *groups.entry(local_date).or_insert(0) += time;
            }
        }

        let mut result: Vec<DailyLogModel> = groups
            .into_iter()
            .map(|(date, time)| DailyLogModel {
                id: 0,
                date,
                app_model_id: app_id,
                time,
                app_model: None,
            })
            .collect();
        result.sort_by(|a, b| a.date.cmp(&b.date));
        Ok(result)
    }

    pub async fn clear_app_data(
        conn: &mut SqliteConnection,
        app_id: i64,
        month: Option<NaiveDate>,
        tz_id: &str,
    ) -> Result<(), AppError> {
        info!("clear_app_data: app_id={} month={:?}", app_id, month);
        let tz = parse_timezone(tz_id);
        if let Some(month) = month {
            let month_start = validate_month(month)?;
            validate_year(month_start.year())?;
            let month_end_day = last_day_of_month(month_start.year(), month_start.month());
            let month_end =
                NaiveDate::from_ymd_opt(month_start.year(), month_start.month(), month_end_day)
                    .ok_or_else(|| AppError::Business(format!("无效月份: {}", month)))?;
            clear_app_time_range(conn, Some(app_id), month_start, month_end, &tz).await?;
        } else {
            sqlx::query("DELETE FROM AppSessions WHERE AppModelID = ?")
                .bind(app_id)
                .execute(&mut *conn)
                .await?;

            let process_name: Option<String> =
                sqlx::query_scalar("SELECT Name FROM AppModels WHERE ID = ?")
                    .bind(app_id)
                    .fetch_optional(&mut *conn)
                    .await?;
            if let Some(process_name) = process_name {
                sqlx::query("DELETE FROM AppDurationRequests WHERE ProcessName = ?")
                    .bind(&process_name)
                    .execute(&mut *conn)
                    .await?;
            }

            sqlx::query("DELETE FROM DailyLogModels WHERE AppModelID = ?")
                .bind(app_id)
                .execute(&mut *conn)
                .await?;

            sqlx::query("DELETE FROM HoursLogModels WHERE AppModelID = ?")
                .bind(app_id)
                .execute(&mut *conn)
                .await?;
        }

        // 统一重算 TotalTime，避免按月清除后 TotalTime 与日志表不一致
        sqlx::query(
            "UPDATE AppModels SET TotalTime = (SELECT COALESCE(SUM(Time), 0) FROM DailyLogModels WHERE AppModelID = ?) WHERE ID = ?",
        )
        .bind(app_id)
        .bind(app_id)
        .execute(&mut *conn)
        .await?;

        Ok(())
    }

    pub async fn clear_range(
        conn: &mut SqliteConnection,
        start: NaiveDate,
        end: NaiveDate,
        tz_id: &str,
    ) -> Result<(), AppError> {
        info!("clear_range: start={} end={}", start, end);
        let tz = parse_timezone(tz_id);
        clear_app_time_range(conn, None, start, end, &tz).await?;

        // 重算所有 App 的 TotalTime，避免按日期范围清除后总计虚高
        // 使用 JOIN + GROUP BY 替代 correlated subquery，提升大范围清除性能
        let totals: Vec<(i64, i64)> = sqlx::query_as(
            r#"
            SELECT a.ID, COALESCE(SUM(d.Time), 0)
            FROM AppModels a
            LEFT JOIN DailyLogModels d ON a.ID = d.AppModelID
            GROUP BY a.ID
            "#,
        )
        .fetch_all(&mut *conn)
        .await?;

        for (app_id, new_total) in totals {
            sqlx::query("UPDATE AppModels SET TotalTime = ? WHERE ID = ?")
                .bind(new_total)
                .bind(app_id)
                .execute(&mut *conn)
                .await?;
        }

        Ok(())
    }

    pub async fn get_time_range_log_list(
        pool: &SqlitePool,
        time: NaiveDateTime,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<HoursLogModel>, AppError> {
        debug!("get_time_range_log_list: time={}", time);
        validate_date(time.date())?;
        let tz = parse_timezone(tz_id);
        // 按本地小时区间取整点 UTC 桶 半小时时区和 DST 回拨不漏
        let local_hour_start = NaiveDateTime::new(
            time.date(),
            chrono::NaiveTime::from_hms_opt(time.hour(), 0, 0).unwrap(),
        );
        let utc_start = tz_naive_to_utc(local_hour_start, &tz);
        let utc_end = tz_naive_to_utc(local_hour_start + chrono::Duration::hours(1), &tz);

        let logs: Vec<HoursLogJoinRow> = sqlx::query_as::<_, HoursLogJoinRow>(
            &HOURS_LOG_RANGE_HALF_OPEN_SQL.replace("{cols}", APP_JOIN_COLS_SQL),
        )
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

        let excluded = config_service.get_excluded_app_id_set(pool).await?;

        let target_date = time.date();
        let target_hour = time.hour();
        let result: Vec<HoursLogModel> = logs
            .into_iter()
            .filter(|row| {
                let local = row.data_time.with_timezone(&tz);
                local.date_naive() == target_date && local.hour() == target_hour
            })
            .filter(|row| !excluded.contains(&row.app_model_id))
            .map(HoursLogJoinRow::into_hours_log_model)
            .collect();

        Ok(result)
    }

    pub async fn get_hours_range_log_list(
        pool: &SqlitePool,
        start: NaiveDateTime,
        end: NaiveDateTime,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<HoursLogModel>, AppError> {
        debug!("get_hours_range_log_list: start={} end={}", start, end);
        validate_datetime_range(start, end)?;
        let tz = parse_timezone(tz_id);
        let utc_start = tz_naive_to_utc(start, &tz);
        let utc_end = tz_naive_to_utc(end, &tz);

        let logs: Vec<HoursLogJoinRow> = sqlx::query_as::<_, HoursLogJoinRow>(
            &HOURS_LOG_RANGE_SQL.replace("{cols}", APP_JOIN_COLS_SQL),
        )
            .bind(utc_start)
            .bind(utc_end)
            .fetch_all(pool)
            .await?;

        let excluded = config_service.get_excluded_app_id_set(pool).await?;

        let result: Vec<HoursLogModel> = logs
            .into_iter()
            .filter(|row| !excluded.contains(&row.app_model_id))
            .map(HoursLogJoinRow::into_hours_log_model)
            .collect();

        Ok(result)
    }

    pub async fn get_range_total_data(
        pool: &SqlitePool,
        start: NaiveDate,
        end: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<f64>, AppError> {
        debug!("get_range_total_data: start={} end={}", start, end);
        let days = validate_date_range(start, end)?;
        let excluded_vec = config_service.excluded_app_ids(pool).await?;
        let tz = parse_timezone(tz_id);
        let (utc_start, utc_end) = (
            tz_date_to_utc_range(start, &tz).0,
            tz_date_to_utc_range(end, &tz).1,
        );
        let rows = load_total_time_rows(pool, utc_start, utc_end, &excluded_vec).await?;

        if start == end {
            // 按桶记录的时间归到本地小时 半小时时区和 DST 回拨都能对上
            let mut result = vec![0.0; 24];
            for (utc_dt, total) in rows {
                let local = utc_dt.with_timezone(&tz);
                if local.date_naive() == start {
                    result[local.hour() as usize] += total as f64;
                }
            }
            Ok(result)
        } else {
            let mut result = vec![0.0; days as usize];
            for (utc_dt, total) in rows {
                let local_date = utc_dt.with_timezone(&tz).date_naive();
                if local_date >= start && local_date <= end {
                    let index = (local_date - start).num_days() as usize;
                    result[index] += total as f64;
                }
            }
            Ok(result)
        }
    }

    pub async fn get_month_total_data(
        pool: &SqlitePool,
        year: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<f64>, AppError> {
        debug!("get_month_total_data: year={}", year);
        validate_year(year.year())?;
        let excluded_vec = config_service.excluded_app_ids(pool).await?;
        let tz = parse_timezone(tz_id);
        let year_start = NaiveDate::from_ymd_opt(year.year(), 1, 1).unwrap();
        let year_end = NaiveDate::from_ymd_opt(year.year(), 12, 31).unwrap();
        let utc_start = tz_date_to_utc_range(year_start, &tz).0;
        let utc_end = tz_date_to_utc_range(year_end, &tz).1;
        let rows = load_total_time_rows(pool, utc_start, utc_end, &excluded_vec).await?;

        let mut result = vec![0.0; 12];
        for (utc_dt, total) in rows {
            let local_date = utc_dt.with_timezone(&tz).date_naive();
            if local_date.year() == year.year() {
                let month = local_date.month() as usize;
                result[month - 1] += total as f64;
            }
        }
        Ok(result)
    }

    pub async fn get_date_range_app_count(
        pool: &SqlitePool,
        start: NaiveDate,
        end: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<i64, AppError> {
        debug!(
            "get_date_range_app_count: start={} end={} tz={}",
            start, end, tz_id
        );
        validate_date_range(start, end)?;
        let excluded_vec = config_service.excluded_app_ids(pool).await?;
        let tz = parse_timezone(tz_id);
        let utc_start = tz_date_to_utc_range(start, &tz).0;
        let utc_end = tz_date_to_utc_range(end, &tz).1;
        let sql = format!(
            "SELECT COUNT(DISTINCT AppModelID) FROM HoursLogModels WHERE DataTime >= ? AND DataTime < ? AND AppModelID != 0{}",
            excluded_clause("AppModelID", &excluded_vec)
        );
        let count: i64 = bind_excluded!(
            sqlx::query_scalar::<_, i64>(&sql)
                .bind(utc_start)
                .bind(utc_end),
            &excluded_vec
        )
        .fetch_one(pool)
        .await?;
        Ok(count)
    }

    pub async fn get_category_hours_data(
        pool: &SqlitePool,
        date: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<ColumnDataModel>, AppError> {
        debug!("get_category_hours_data: date={}", date);
        validate_date(date)?;
        let excluded_vec = config_service.excluded_app_ids(pool).await?;
        let tz = parse_timezone(tz_id);
        let (utc_start, utc_end) = tz_date_to_utc_range(date, &tz);
        let rows = load_category_time_rows(pool, utc_start, utc_end, &excluded_vec).await?;

        let mut map: HashMap<i64, Vec<f64>> = HashMap::new();
        for (cat_id, utc_dt, total) in rows {
            let local_hour = utc_dt.with_timezone(&tz).hour() as usize;
            if local_hour < 24 {
                let entry = map.entry(cat_id).or_insert_with(|| vec![0.0; 24]);
                entry[local_hour] += total as f64;
            }
        }
        Ok(columns_from_map(map))
    }

    pub async fn get_category_range_data(
        pool: &SqlitePool,
        start: NaiveDate,
        end: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<ColumnDataModel>, AppError> {
        debug!("get_category_range_data: start={} end={}", start, end);
        let days = validate_date_range(start, end)?;
        let excluded_vec = config_service.excluded_app_ids(pool).await?;
        let tz = parse_timezone(tz_id);
        let utc_start = tz_date_to_utc_range(start, &tz).0;
        let utc_end = tz_date_to_utc_range(end, &tz).1;
        let rows = load_category_time_rows(pool, utc_start, utc_end, &excluded_vec).await?;

        let mut map: HashMap<i64, Vec<f64>> = HashMap::new();
        for (cat_id, utc_dt, total) in rows {
            let local_date = utc_dt.with_timezone(&tz).date_naive();
            if local_date >= start && local_date <= end {
                let entry = map
                    .entry(cat_id)
                    .or_insert_with(|| vec![0.0; days as usize]);
                let index = (local_date - start).num_days() as usize;
                entry[index] += total as f64;
            }
        }
        Ok(columns_from_map(map))
    }

    pub async fn get_category_year_data(
        pool: &SqlitePool,
        date: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<ColumnDataModel>, AppError> {
        debug!("get_category_year_data: date={}", date);
        validate_year(date.year())?;
        let excluded_vec = config_service.excluded_app_ids(pool).await?;
        let tz = parse_timezone(tz_id);
        let year_start = NaiveDate::from_ymd_opt(date.year(), 1, 1).unwrap();
        let year_end = NaiveDate::from_ymd_opt(date.year(), 12, 31).unwrap();
        let utc_start = tz_date_to_utc_range(year_start, &tz).0;
        let utc_end = tz_date_to_utc_range(year_end, &tz).1;
        let rows = load_category_time_rows(pool, utc_start, utc_end, &excluded_vec).await?;

        let mut map: HashMap<i64, Vec<f64>> = HashMap::new();
        for (cat_id, utc_dt, total) in rows {
            let local_date = utc_dt.with_timezone(&tz).date_naive();
            if local_date.year() == date.year() {
                let month = local_date.month() as usize;
                let entry = map.entry(cat_id).or_insert_with(|| vec![0.0; 12]);
                entry[month - 1] += total as f64;
            }
        }
        Ok(columns_from_map(map))
    }

    pub async fn get_app_day_data(
        pool: &SqlitePool,
        app_id: i64,
        date: NaiveDate,
        tz_id: &str,
    ) -> Result<Vec<ColumnDataModel>, AppError> {
        debug!("get_app_day_data: app_id={} date={}", app_id, date);
        validate_date(date)?;
        let tz = parse_timezone(tz_id);
        let (utc_start, utc_end) = tz_date_to_utc_range(date, &tz);

        let data: Vec<(DateTime<Utc>, i64)> = sqlx::query_as(
            r#"
            SELECT DataTime as data_time, SUM(Time) as total
            FROM HoursLogModels
            WHERE AppModelID = ? AND DataTime >= ? AND DataTime < ?
            GROUP BY DataTime
            "#,
        )
        .bind(app_id)
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

        // 与 get_range_total_data 同口径 按桶记录的时间归到本地小时
        let mut values = vec![0.0; 24];
        for (utc_dt, total) in data {
            let local = utc_dt.with_timezone(&tz);
            if local.date_naive() == date {
                values[local.hour() as usize] += total as f64;
            }
        }

        Ok(vec![ColumnDataModel {
            app_id: Some(app_id),
            category_id: None,
            values,
        }])
    }

    pub async fn get_app_range_data(
        pool: &SqlitePool,
        app_id: i64,
        start: NaiveDate,
        end: NaiveDate,
        tz_id: &str,
    ) -> Result<Vec<ColumnDataModel>, AppError> {
        debug!(
            "get_app_range_data: app_id={} start={} end={}",
            app_id, start, end
        );
        let days = validate_date_range(start, end)?;
        let tz = parse_timezone(tz_id);
        let utc_start = tz_date_to_utc_range(start, &tz).0;
        let utc_end = tz_date_to_utc_range(end, &tz).1;

        let rows: Vec<(DateTime<Utc>, i64)> = sqlx::query_as(
            r#"
            SELECT DataTime, Time
            FROM HoursLogModels
            WHERE AppModelID = ? AND DataTime >= ? AND DataTime < ?
            "#,
        )
        .bind(app_id)
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

        let mut values = vec![0.0; days as usize];

        for (utc_dt, time) in rows {
            let local_date = utc_dt.with_timezone(&tz).date_naive();
            if local_date >= start && local_date <= end {
                let index = (local_date - start).num_days() as usize;
                values[index] += time as f64;
            }
        }

        Ok(vec![ColumnDataModel {
            app_id: Some(app_id),
            category_id: None,
            values,
        }])
    }

    pub async fn get_app_year_data(
        pool: &SqlitePool,
        app_id: i64,
        date: NaiveDate,
        tz_id: &str,
    ) -> Result<Vec<ColumnDataModel>, AppError> {
        debug!("get_app_year_data: app_id={} date={}", app_id, date);
        validate_year(date.year())?;
        let tz = parse_timezone(tz_id);
        let year_start = NaiveDate::from_ymd_opt(date.year(), 1, 1).unwrap();
        let year_end = NaiveDate::from_ymd_opt(date.year(), 12, 31).unwrap();
        let utc_start = tz_date_to_utc_range(year_start, &tz).0;
        let utc_end = tz_date_to_utc_range(year_end, &tz).1;

        let rows: Vec<(DateTime<Utc>, i64)> = sqlx::query_as(
            r#"
            SELECT DataTime, SUM(Time) as total
            FROM HoursLogModels
            WHERE AppModelID = ? AND DataTime >= ? AND DataTime < ?
            GROUP BY DataTime
            "#,
        )
        .bind(app_id)
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

        let mut values = vec![0.0; 12];
        for (utc_dt, total) in rows {
            let local_date = utc_dt.with_timezone(&tz).date_naive();
            if local_date.year() == date.year() {
                let month = local_date.month() as usize;
                values[month - 1] += total as f64;
            }
        }

        Ok(vec![ColumnDataModel {
            app_id: Some(app_id),
            category_id: None,
            values,
        }])
    }

    pub async fn get_export_data(
        pool: &SqlitePool,
        start: NaiveDate,
        end: NaiveDate,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<ExportDataResult, AppError> {
        info!("get_export_data: start={} end={}", start, end);
        const MAX_EXPORT_DAYS: i64 = 366;
        validate_date_order(start, end)?;
        let days = (end - start).num_days() + 1;
        if days > MAX_EXPORT_DAYS {
            return Err(AppError::Business(format!(
                "导出范围不能超过 {} 天",
                MAX_EXPORT_DAYS
            )));
        }
        let tz = parse_timezone(tz_id);
        let (utc_start, utc_end) = (
            tz_date_to_utc_range(start, &tz).0,
            tz_date_to_utc_range(end, &tz).1,
        );

        let hours_logs: Vec<HoursLogJoinRow> = sqlx::query_as::<_, HoursLogJoinRow>(
            &HOURS_LOG_RANGE_NZ_SQL.replace("{cols}", APP_JOIN_COLS_SQL),
        )
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

        let excluded = config_service.get_excluded_app_id_set(pool).await?;

        // 内存聚合 daily_groups，保留 JOIN 到的应用信息
        let mut daily_groups: HashMap<(NaiveDate, i64), (i64, Option<AppModel>)> = HashMap::new();
        for log in &hours_logs {
            if excluded.contains(&log.app_model_id) {
                continue;
            }
            let local_date = log.data_time.with_timezone(&tz).date_naive();
            if local_date >= start && local_date <= end {
                let entry = daily_groups
                    .entry((local_date, log.app_model_id))
                    .or_insert_with(|| (0, None));
                entry.0 += log.time;
                entry.1 = entry.1.take().or_else(|| log.app.to_app_model());
            }
        }

        let mut daily_logs: Vec<DailyLogModel> = daily_groups
            .into_iter()
            .map(|((date, app_id), (time, app_model))| DailyLogModel {
                id: 0,
                date,
                app_model_id: app_id,
                time,
                app_model,
            })
            .collect();

        daily_logs.sort_by(|a, b| {
            a.date.cmp(&b.date).then_with(|| {
                let a_name = a
                    .app_model
                    .as_ref()
                    .and_then(|m| m.alias.as_deref().or(m.name.as_deref()))
                    .unwrap_or("");
                let b_name = b
                    .app_model
                    .as_ref()
                    .and_then(|m| m.alias.as_deref().or(m.name.as_deref()))
                    .unwrap_or("");
                a_name.cmp(b_name)
            })
        });

        // Filter hours_logs by local date and fill app/category
        let mut hours_logs: Vec<HoursLogModel> = hours_logs
            .into_iter()
            .filter(|log| !excluded.contains(&log.app_model_id))
            .filter(|log| {
                let local_date = log.data_time.with_timezone(&tz).date_naive();
                local_date >= start && local_date <= end
            })
            .map(HoursLogJoinRow::into_hours_log_model)
            .collect();

        hours_logs.sort_by(|a, b| {
            a.data_time.cmp(&b.data_time).then_with(|| {
                let a_name = a
                    .app_model
                    .as_ref()
                    .and_then(|m| m.alias.as_deref().or(m.name.as_deref()))
                    .unwrap_or("");
                let b_name = b
                    .app_model
                    .as_ref()
                    .and_then(|m| m.alias.as_deref().or(m.name.as_deref()))
                    .unwrap_or("");
                a_name.cmp(b_name)
            })
        });

        Ok(ExportDataResult {
            daily_logs,
            hours_logs,
        })
    }

    pub async fn get_app_sessions(
        pool: &SqlitePool,
        start: NaiveDateTime,
        end: NaiveDateTime,
        tz_id: &str,
        config_service: &ConfigService,
    ) -> Result<Vec<AppSessionModel>, AppError> {
        debug!("get_app_sessions: start={} end={}", start, end);
        validate_datetime_range(start, end)?;
        let tz = parse_timezone(tz_id);
        let utc_start = tz_naive_to_utc(start, &tz);
        let utc_end = tz_naive_to_utc(end, &tz);

        let sessions: Vec<SessionJoinRow> = sqlx::query_as::<_, SessionJoinRow>(
            &SESSION_RANGE_SQL.replace("{cols}", APP_JOIN_COLS_SQL),
        )
        .bind(utc_start - chrono::Duration::days(1))
        .bind(utc_end)
        .bind(utc_start)
        .fetch_all(pool)
        .await?;

        let excluded = config_service.get_excluded_app_id_set(pool).await?;

        let mut result: Vec<AppSessionModel> = sessions
            .into_iter()
            .filter(|row| !excluded.contains(&row.app_model_id))
            .map(|mut row| {
                if row.start_time < utc_start {
                    row.start_time = utc_start;
                }
                if row.end_time > utc_end {
                    row.end_time = utc_end;
                }
                row.duration = row.end_time.signed_duration_since(row.start_time).num_seconds();
                row.into_session_model()
            })
            .collect();

        // 合并相邻 session（间隔 <=30s），过滤 <3s
        result = merge_and_filter_sessions(result);

        Ok(result)
    }
}

fn merge_and_filter_sessions(sessions: Vec<AppSessionModel>) -> Vec<AppSessionModel> {
    const OVERLAP_TRIM_SECS: i64 = 2;
    const SAME_APP_MERGE_GAP_SECS: i64 = 60;
    const MIN_DURATION_SECS: i64 = 3;

    let sessions: Vec<_> = sessions
        .into_iter()
        .filter(|s| s.duration >= MIN_DURATION_SECS)
        .collect();

    if sessions.is_empty() {
        return sessions;
    }

    let mut linear = Vec::with_capacity(sessions.len());
    let mut iter = sessions.into_iter();
    let mut current = iter.next().unwrap();

    for mut next in iter {
        let overlap = (current.end_time - next.start_time).num_seconds();
        if overlap > 0 {
            if overlap <= OVERLAP_TRIM_SECS {
                // Small overlap — sampling noise, just push next.start forward
                next.start_time = current.end_time;
                let new_dur = (next.end_time - next.start_time).num_seconds();
                if new_dur <= 0 {
                    // next fully consumed, skip it
                    continue;
                }
                next.duration = new_dur;
            } else {
                // Significant overlap — current didn't run that long, trim it
                current.end_time = next.start_time;
                current.duration = (current.end_time - current.start_time).num_seconds();
                if current.duration <= 0 {
                    // current collapsed, next becomes the new current
                    current = next;
                    continue;
                }
            }
        }
        linear.push(current);
        current = next;
    }
    linear.push(current);

    if linear.len() <= 1 {
        return linear;
    }

    let mut merged = Vec::with_capacity(linear.len());
    let mut iter = linear.into_iter();
    let mut current = iter.next().unwrap();
    for next in iter {
        if current.app_model_id == next.app_model_id {
            let gap = (next.start_time - current.end_time).num_seconds();
            if gap <= SAME_APP_MERGE_GAP_SECS {
                if next.end_time > current.end_time {
                    current.end_time = next.end_time;
                }
                current.duration = (current.end_time - current.start_time).num_seconds();
                continue;
            }
        }
        merged.push(current);
        current = next;
    }
    merged.push(current);

    let mut result = Vec::with_capacity(merged.len());
    let mut iter = merged.into_iter();
    let mut current = iter.next().unwrap();
    for next in iter {
        let overlap = (current.end_time - next.start_time).num_seconds();
        if overlap > 0 {
            current.end_time = next.start_time;
            current.duration = (current.end_time - current.start_time).num_seconds();
            if current.duration > 0 {
                result.push(current);
            }
            current = next;
        } else {
            result.push(current);
            current = next;
        }
    }
    result.push(current);

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn inverted_range_is_rejected() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::migrations::run(&pool, "UTC").await.unwrap();
        let config = ConfigService::new(&std::env::temp_dir());
        let start = NaiveDate::from_ymd_opt(2026, 1, 3).unwrap();
        let end = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let err = DataService::get_range_total_data(&pool, start, end, "UTC", &config)
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Business(_)));
        let err = DataService::get_app_range_data(&pool, 1, start, end, "UTC")
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Business(_)));
    }

    #[tokio::test]
    async fn clear_range_keeps_adjacent_day_and_clears_sessions() {
        use sqlx::sqlite::SqlitePoolOptions;
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::migrations::run(&pool, "UTC").await.unwrap();
        sqlx::query("INSERT INTO AppModels (Name, CategoryID, TotalTime) VALUES ('TestApp', 1, 300)")
            .execute(&pool)
            .await
            .unwrap();
        let app_id: i64 = sqlx::query_scalar("SELECT ID FROM AppModels WHERE Name = 'TestApp'")
            .fetch_one(&pool)
            .await
            .unwrap();
        let day1 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let day2 = NaiveDate::from_ymd_opt(2026, 6, 2).unwrap();
        let h1 = day1.and_hms_opt(10, 0, 0).unwrap().and_utc();
        let h2 = day2.and_hms_opt(10, 0, 0).unwrap().and_utc();
        for (date, h, time) in [(day1, h1, 100_i64), (day2, h2, 200_i64)] {
            sqlx::query("INSERT INTO DailyLogModels (Date, AppModelID, Time) VALUES (?, ?, ?)")
                .bind(date)
                .bind(app_id)
                .bind(time)
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO HoursLogModels (DataTime, AppModelID, Time) VALUES (?, ?, ?)")
                .bind(h)
                .bind(app_id)
                .bind(time)
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO AppSessions (AppModelID, StartTime, EndTime, Duration) VALUES (?, ?, ?, ?)")
                .bind(app_id)
                .bind(h)
                .bind(h + Duration::seconds(time))
                .bind(time)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO AppDurationRequests (SessionId, ProcessName, StartDateTime, Duration) VALUES ('d1', 'TestApp', ?, 100), ('d2', 'TestApp', ?, 200)")
            .bind(h1.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            .bind(h2.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            .execute(&pool)
            .await
            .unwrap();

        {
            let mut conn = pool.acquire().await.unwrap();
            DataService::clear_range(&mut conn, day1, day1, "UTC")
                .await
                .unwrap();
        }

        let daily2: i64 = sqlx::query_scalar(
            "SELECT Time FROM DailyLogModels WHERE AppModelID = ? AND Date = ?",
        )
        .bind(app_id)
        .bind(day2)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(daily2, 200);
        let daily1: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM DailyLogModels WHERE AppModelID = ? AND Date = ?",
        )
        .bind(app_id)
        .bind(day1)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(daily1, 0);
        let hours2: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM HoursLogModels WHERE AppModelID = ? AND DataTime >= ?",
        )
        .bind(app_id)
        .bind(h2)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(hours2, 1);
        let total: i64 = sqlx::query_scalar("SELECT TotalTime FROM AppModels WHERE ID = ?")
            .bind(app_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(total, 200);
        let sessions: Vec<(String,)> = sqlx::query_as("SELECT StartTime FROM AppSessions ORDER BY StartTime")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(sessions.len(), 1);
        let requests: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM AppDurationRequests")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(requests, 1);
    }

    #[tokio::test]
    async fn today_summary_clips_sessions_crossing_midnight() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::migrations::run(&pool, "Asia/Shanghai").await.unwrap();

        let tz = parse_timezone("Asia/Shanghai");
        let today = Utc::now().with_timezone(&tz).date_naive();
        let (day_start, _) = tz_date_to_utc_range(today, &tz);

        // 昨天 23:40 开始、2400s：与今天的重叠 = 1200s，昨天占 1200s
        let crossing = (day_start - chrono::Duration::seconds(1200))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        // 完全属于昨天的会话：不应出现在今日
        let yesterday = (day_start - chrono::Duration::seconds(7200))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

        for (process, start, duration) in [
            ("CrossingApp", crossing.as_str(), 2400i64),
            ("YesterdayApp", yesterday.as_str(), 600i64),
        ] {
            sqlx::query(
                "INSERT INTO AppDurationRequests (SessionId, ProcessName, StartDateTime, Duration) \
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(format!("test-{process}"))
            .bind(process)
            .bind(start)
            .bind(duration)
            .execute(&pool)
            .await
            .unwrap();
        }

        let summary = DataService::today_summary(&pool, "Asia/Shanghai", None)
            .await
            .unwrap();
        assert_eq!(summary.total_seconds, 1200, "跨零点会话只计今天部分: {summary:?}");
        let crossing_row = summary
            .apps
            .iter()
            .find(|r| r.name == "CrossingApp")
            .expect("跨零点会话应出现在今日");
        assert_eq!(crossing_row.seconds, 1200);
        assert!(
            summary.apps.iter().all(|r| r.name != "YesterdayApp"),
            "纯昨天的会话不得出现: {summary:?}"
        );
    }
}
