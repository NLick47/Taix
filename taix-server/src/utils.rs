use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use std::sync::{OnceLock, RwLock};

use crate::error::AppError;

const MIN_QUERY_YEAR: i32 = 1900;
const MAX_QUERY_YEAR: i32 = 2100;
pub const MAX_QUERY_RANGE_DAYS: i64 = 3660;

fn validate_date_bounds(date: NaiveDate) -> Result<(), AppError> {
    let year = date.year();
    if !(MIN_QUERY_YEAR..=MAX_QUERY_YEAR).contains(&year) {
        return Err(AppError::Business(format!(
            "日期超出支持范围（{}..={}）: {}",
            MIN_QUERY_YEAR, MAX_QUERY_YEAR, date
        )));
    }
    Ok(())
}

pub fn validate_date(date: NaiveDate) -> Result<(), AppError> {
    validate_date_bounds(date)
}

pub fn validate_date_order(start: NaiveDate, end: NaiveDate) -> Result<(), AppError> {
    validate_date_bounds(start)?;
    validate_date_bounds(end)?;
    if start > end {
        return Err(AppError::Business("开始日期不能晚于结束日期".to_string()));
    }
    Ok(())
}

pub fn validate_date_range(start: NaiveDate, end: NaiveDate) -> Result<i64, AppError> {
    validate_date_order(start, end)?;
    let days = (end - start)
        .num_days()
        .checked_add(1)
        .ok_or_else(|| AppError::Business("日期范围溢出".to_string()))?;
    if days > MAX_QUERY_RANGE_DAYS {
        return Err(AppError::Business(format!(
            "日期范围不能超过 {} 天",
            MAX_QUERY_RANGE_DAYS
        )));
    }
    Ok(days)
}

pub fn validate_datetime_range(
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> Result<(), AppError> {
    validate_date_bounds(start.date())?;
    validate_date_bounds(end.date())?;
    if start > end {
        return Err(AppError::Business("开始时间不能晚于结束时间".to_string()));
    }
    Ok(())
}

pub fn validate_month(month: NaiveDate) -> Result<NaiveDate, AppError> {
    validate_date_bounds(month)?;
    NaiveDate::from_ymd_opt(month.year(), month.month(), 1)
        .ok_or_else(|| AppError::Business(format!("无效月份: {}", month)))
}

pub fn validate_year(year: i32) -> Result<(), AppError> {
    if !(MIN_QUERY_YEAR..=MAX_QUERY_YEAR).contains(&year) {
        return Err(AppError::Business(format!(
            "年份超出支持范围（{}..={}）: {}",
            MIN_QUERY_YEAR, MAX_QUERY_YEAR, year
        )));
    }
    Ok(())
}

/// 解析 IANA 时区 ID。解析失败时回退到 UTC。
pub fn parse_timezone(tz_id: &str) -> Tz {
    static LAST: RwLock<Option<(String, Tz)>> = RwLock::new(None);

    if let Ok(last) = LAST.read() {
        if let Some((id, tz)) = last.as_ref() {
            if id == tz_id {
                return *tz;
            }
        }
    }

    let tz = match tz_id.parse::<Tz>() {
        Ok(tz) => tz,
        Err(_) => {
            tracing::warn!("未知时区 ID: {}，回退到 UTC", tz_id);
            chrono_tz::UTC
        }
    };

    if let Ok(mut last) = LAST.write() {
        *last = Some((tz_id.to_string(), tz));
    }
    tz
}


pub fn host_timezone() -> Tz {
    if let Ok(id) = std::env::var("TAIX_TZ") {
        match id.trim().parse::<Tz>() {
            Ok(tz) => return tz,
            Err(_) => tracing::warn!("TAIX_TZ 无效: {}，改用系统时区", id),
        }
    }
    static SYSTEM: OnceLock<Tz> = OnceLock::new();
    *SYSTEM.get_or_init(|| {
        iana_time_zone::get_timezone()
            .ok()
            .and_then(|id| id.parse::<Tz>().ok())
            .unwrap_or_else(|| {
                tracing::warn!("无法解析宿主机时区，回退 Asia/Shanghai");
                chrono_tz::Asia::Shanghai
            })
    })
}

fn resolve_local(tz: &Tz, naive: NaiveDateTime) -> chrono::DateTime<Tz> {
    match tz.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => dt,
        chrono::LocalResult::Ambiguous(earliest, _) => earliest,
        chrono::LocalResult::None => {
            let mut probe = naive;
            for _ in 0..(4 * 60) {
                probe += chrono::Duration::minutes(1);
                match tz.from_local_datetime(&probe) {
                    chrono::LocalResult::Single(dt) => return dt,
                    chrono::LocalResult::Ambiguous(earliest, _) => return earliest,
                    chrono::LocalResult::None => {}
                }
            }
            tz.from_utc_datetime(&naive)
        }
    }
}

/// 将指定时区的本地日期转换为 UTC 的 [00:00, 次日 00:00) 范围
pub fn tz_date_to_utc_range(date: NaiveDate, tz: &Tz) -> (DateTime<Utc>, DateTime<Utc>) {
    let naive_start = date.and_hms_opt(0, 0, 0).unwrap();
    let next = date.succ_opt().unwrap_or(date);
    let naive_end = next.and_hms_opt(0, 0, 0).unwrap();
    (
        resolve_local(tz, naive_start).with_timezone(&Utc),
        resolve_local(tz, naive_end).with_timezone(&Utc),
    )
}

/// 构造「排除 ID 集合」的 SQL 片段：空集合返回空串，否则 ` AND <col> NOT IN (?,?,...)`。
/// 与 `bind_excluded!` 配对使用，消除逐处手写的占位符拼接与绑定循环。
pub fn excluded_clause(column: &str, ids: &[i64]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    format!(" AND {column} NOT IN ({placeholders})")
}

/// 构造 `?,?,...` 占位符串，供 `IN (...)` 查询拼接
pub fn in_clause(ids: &[i64]) -> String {
    ids.iter().map(|_| "?").collect::<Vec<_>>().join(",")
}

/// 逐个追加排除 ID 绑定：`let q = bind_excluded!(sqlx::query_as(...).bind(a), &ids);`
#[macro_export]
macro_rules! bind_excluded {
    ($query:expr, $ids:expr) => {{
        let mut q = $query;
        for id in $ids {
            q = q.bind(*id);
        }
        q
    }};
}

/// 将指定时区的本地 NaiveDateTime 转换为 UTC
pub fn tz_naive_to_utc(naive: NaiveDateTime, tz: &Tz) -> DateTime<Utc> {
    match tz.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => dt.with_timezone(&Utc),
        chrono::LocalResult::Ambiguous(earliest, _) => earliest.with_timezone(&Utc),
        chrono::LocalResult::None => {
            // DST gap: 本地时间不存在，将 naive 当作 UTC 直接转换（近似处理）
            tz.from_utc_datetime(&naive).with_timezone(&Utc)
        }
    }
}

/// 将本地日期范围转换为 DailyLog 查询所需的 UTC 日期范围 [utc_start, utc_end)。
/// 由于一个本地日期可能跨越两个 UTC 日期，为了查询不遗漏，
/// utc_start 取本地 start 00:00 对应的 UTC 日期，
/// utc_end 取本地 end+1 00:00 对应的 UTC 日期（半开区间）。
pub fn tz_date_range_to_utc_date_range(
    start: NaiveDate,
    end: NaiveDate,
    tz: &Tz,
) -> (NaiveDate, NaiveDate) {
    let utc_start = tz_date_to_utc_range(start, tz).0.date_naive();
    let utc_end = tz_date_to_utc_range(end, tz).1.date_naive();
    (utc_start, utc_end)
}

pub fn last_day_of_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::SecondsFormat;

    #[test]
    fn host_timezone_honors_override() {
        // 覆盖值每次调用生效（脚本/多实例依赖此语义）
        std::env::set_var("TAIX_TZ", "Pacific/Kiritimati");
        assert_eq!(host_timezone().name(), "Pacific/Kiritimati");
        std::env::remove_var("TAIX_TZ");
        // 回退到系统时区（解析失败时也会回退 Asia/Shanghai，必定可用）
        assert!(!host_timezone().name().is_empty());
    }

    #[test]
    fn dst_gap_day_starts_at_first_valid_local_time() {
        // 智利 2026-09-06：本地 00:00 不存在（直接跳到 01:00），当日应从 01:00(-03) 开始。
        // 修复前 None 分支按 UTC 解释 00:00，日界整整早 4 小时（把前一天算进今天）
        let tz: Tz = "America/Santiago".parse().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();
        let (start, end) = tz_date_to_utc_range(day, &tz);
        assert_eq!(
            start.to_rfc3339_opts(SecondsFormat::Secs, true),
            "2026-09-06T04:00:00Z",
            "智利 DST 空洞日应从第一个存在的本地时刻 01:00 开始"
        );
        assert_eq!(
            end.to_rfc3339_opts(SecondsFormat::Secs, true),
            "2026-09-07T03:00:00Z"
        );
        assert!(start < end);

        // 古巴 2026-03-08：同样 00:00 → 01:00(-04)
        let tz: Tz = "America/Havana".parse().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        let (start, end) = tz_date_to_utc_range(day, &tz);
        assert_eq!(
            start.to_rfc3339_opts(SecondsFormat::Secs, true),
            "2026-03-08T05:00:00Z"
        );
        assert_eq!(
            end.to_rfc3339_opts(SecondsFormat::Secs, true),
            "2026-03-09T04:00:00Z"
        );
    }

    #[test]
    fn normal_day_boundaries_keep_utc_offset() {
        let tz: Tz = "Asia/Shanghai".parse().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 10, 17).unwrap();
        let (start, end) = tz_date_to_utc_range(day, &tz);
        assert_eq!(
            start.to_rfc3339_opts(SecondsFormat::Secs, true),
            "2026-10-16T16:00:00Z"
        );
        assert_eq!(
            end.to_rfc3339_opts(SecondsFormat::Secs, true),
            "2026-10-17T16:00:00Z"
        );
        assert_eq!((end - start).num_hours(), 24, "无 DST 的普通日应是 24 小时");
    }
}
