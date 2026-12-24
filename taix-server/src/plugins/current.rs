use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::constants;
use crate::plugins::PluginState;
use crate::utils::host_timezone;

/// monitor 5s 一拍；静默超过这个时长视为空闲/睡眠（看门狗与读路径共用）
pub const HEARTBEAT_STALE_SECS: i64 = 90;

/// 连续段落盘文件，放在 data_dir 下
pub const CONTINUOUS_STATE_FILE: &str = "continuous.json";

/// 落盘刷新间隔；值不变就不写，空闲时零写入
const PERSIST_INTERVAL_SECS: i64 = 60;

const WATCHDOG_FALLBACK_SECS: u64 = 5;

/// 时钟回拨 / 超前的容忍量
const CLOCK_SKEW_SECS: i64 = 60;

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentApp {
    pub process: String,
    pub session_id: String,
    pub icon_path: Option<String>,
    pub since: String,
    pub since_epoch: i64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ContinuousState {
    since: i64,
    #[serde(rename = "lastSeen")]
    last_seen: i64,
}

pub async fn load_continuous(path: &Path) -> Option<(i64, i64)> {
    let text = tokio::fs::read_to_string(path).await.ok()?;
    let st: ContinuousState = serde_json::from_str(&text).ok()?;
    let now = now_epoch();
    if st.since < 0
        || st.last_seen <= 0
        || st.last_seen > now + CLOCK_SKEW_SECS
        || st.since > st.last_seen + 2
    {
        return None;
    }
    Some((st.since, st.last_seen))
}

/// 先写临时文件再 rename，崩溃时不会留下半截 JSON
async fn save_continuous(path: &Path, since: i64, last_seen: i64) -> std::io::Result<()> {
    let body = serde_json::to_vec(&ContinuousState { since, last_seen })
        .map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    tokio::fs::write(&tmp, body).await?;
    tokio::fs::rename(&tmp, path).await
}

pub async fn persist(state: &PluginState) {
    // 先拿到写锁再采样，避免并发 persist 时旧快照后写覆盖新快照
    let mut saved = state.continuous_saved.lock().await;
    let since = state.continuous_since.load(Ordering::Relaxed);
    let last_seen = state.last_current_at.load(Ordering::Relaxed);
    if *saved == Some((since, last_seen)) {
        return;
    }
    match save_continuous(&state.continuous_path, since, last_seen).await {
        Ok(()) => *saved = Some((since, last_seen)),
        Err(e) => tracing::warn!(
            target: "taix_server::plugins",
            "continuous state write failed: {}",
            e
        ),
    }
}

/// last = 0（还没收到过心跳，如 server 刚启动）不算过期
fn heartbeat_stale(last: i64, now: i64, stale_secs: i64) -> bool {
    last > 0 && now - last > stale_secs
}

/// 空闲/睡眠：显式睡眠标记，或心跳静默超过阈值（事件丢失 / monitor 崩溃的兜底）
fn is_idle(state: &PluginState, now: i64) -> bool {
    state.sleep_flag.load(Ordering::Relaxed)
        || heartbeat_stale(
            state.last_current_at.load(Ordering::Relaxed),
            now,
            state.current_stale_secs,
        )
}

struct TodayInfo {
    date: String,
    day_start: i64,
    valid_until: i64,
}

static TODAY_INFO: OnceLock<RwLock<Option<TodayInfo>>> = OnceLock::new();

fn today_info() -> (String, i64) {
    let now = chrono::Utc::now();
    let timestamp = now.timestamp();
    let cache = TODAY_INFO.get_or_init(|| RwLock::new(None));
    if let Ok(guard) = cache.read() {
        if let Some(info) = guard.as_ref() {
            if timestamp >= info.day_start && timestamp < info.valid_until {
                return (info.date.clone(), info.day_start);
            }
        }
    }

    let tz = host_timezone();
    let today = now.with_timezone(&tz).date_naive();
    let (start, end) = crate::utils::tz_date_to_utc_range(today, &tz);
    let info = TodayInfo {
        date: today.format("%Y-%m-%d").to_string(),
        day_start: start.timestamp(),
        valid_until: end.timestamp(),
    };
    let result = (info.date.clone(), info.day_start);
    if let Ok(mut guard) = cache.write() {
        *guard = Some(info);
    }
    result
}

static TODAY_SECONDS_CACHE: OnceLock<Mutex<HashMap<String, (i64, i64)>>> = OnceLock::new();

fn today_seconds_cache() -> &'static Mutex<HashMap<String, (i64, i64)>> {
    TODAY_SECONDS_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn invalidate_today_seconds_cache() {
    if let Some(cache) = TODAY_SECONDS_CACHE.get() {
        if let Ok(mut cache) = cache.lock() {
            cache.clear();
        }
    }
}

/// 该进程今日的**已结算**时长；跨 0 点的会话只计与今天的重叠部分
pub async fn today_seconds(pool: &SqlitePool, process: &str, day_start_epoch: i64) -> i64 {
    if let Ok(cache) = today_seconds_cache().lock() {
        if let Some(&(cached_day, seconds)) = cache.get(process) {
            if cached_day == day_start_epoch {
                return seconds;
            }
        }
    }

    let floor = chrono::DateTime::from_timestamp(day_start_epoch - constants::SECS_PER_DAY, 0)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default();
    let result = sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(SUM(MAX(0, (CAST(strftime('%s', StartDateTime) AS INTEGER) + Duration) \
         - MAX(CAST(strftime('%s', StartDateTime) AS INTEGER), ?2))), 0) \
         FROM AppDurationRequests \
         WHERE ProcessName = ?1 AND StartDateTime >= ?3 \
         AND CAST(strftime('%s', StartDateTime) AS INTEGER) + Duration > ?2",
    )
    .bind(process)
    .bind(day_start_epoch)
    .bind(&floor)
    .fetch_one(pool)
    .await;

    match result {
        Ok(seconds) => {
            if let Ok(mut cache) = today_seconds_cache().lock() {
                if cache.len() >= 1024 {
                    cache.clear();
                }
                cache.insert(process.to_string(), (day_start_epoch, seconds));
            }
            seconds
        }
        Err(error) => {
            tracing::warn!(
                target: "taix_server::plugins",
                "today_seconds query failed for '{}': {}",
                process,
                error
            );
            0
        }
    }
}

#[derive(Serialize)]
struct CurrentAppPayload<'a> {
    process: &'a str,
    #[serde(rename = "sessionId")]
    session_id: &'a str,
    title: Option<&'a str>,
    #[serde(rename = "iconPath")]
    icon_path: Option<&'a str>,
    since: &'a str,
    today: &'a str,
    #[serde(rename = "todaySeconds")]
    today_seconds: i64,
}

struct AppSnapshot {
    app: Arc<CurrentApp>,
    today: String,
    today_seconds: i64,
}

struct SnapshotData {
    app: Option<AppSnapshot>,
    sleep: bool,
    continuous_since: Option<String>,
}

impl SnapshotData {
    fn app_payload(&self) -> Option<CurrentAppPayload<'_>> {
        self.app.as_ref().map(|snapshot| CurrentAppPayload {
            process: &snapshot.app.process,
            session_id: &snapshot.app.session_id,
            title: None,
            icon_path: snapshot.app.icon_path.as_deref(),
            since: &snapshot.app.since,
            today: &snapshot.today,
            today_seconds: snapshot.today_seconds,
        })
    }

    fn to_snapshot_value(&self) -> Value {
        #[derive(Serialize)]
        struct Payload<'a> {
            app: Option<CurrentAppPayload<'a>>,
            sleep: bool,
            #[serde(rename = "continuousSince")]
            continuous_since: Option<&'a str>,
        }
        serde_json::to_value(Payload {
            app: self.app_payload(),
            sleep: self.sleep,
            continuous_since: self.continuous_since.as_deref(),
        })
        .unwrap_or(Value::Null)
    }

    fn to_envelope_string(&self) -> serde_json::Result<String> {
        #[derive(Serialize)]
        struct Envelope<'a> {
            #[serde(rename = "type")]
            kind: &'static str,
            app: Option<CurrentAppPayload<'a>>,
            sleep: bool,
            #[serde(rename = "continuousSince")]
            continuous_since: Option<&'a str>,
        }
        serde_json::to_string(&Envelope {
            kind: "current",
            app: self.app_payload(),
            sleep: self.sleep,
            continuous_since: self.continuous_since.as_deref(),
        })
    }
}

async fn collect_snapshot(state: &PluginState, pool: &SqlitePool) -> SnapshotData {
    let idle = is_idle(state, now_epoch());
    let continuous_since = state.continuous_since.load(Ordering::Relaxed);
    let continuous_since = if !idle && continuous_since > 0 {
        chrono::DateTime::from_timestamp(continuous_since, 0)
            .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    } else {
        None
    };

    let app = state.current_app.read().await.clone();
    let app = match app {
        Some(app) => {
            let (today, day_start) = today_info();
            let seconds = today_seconds(pool, &app.process, day_start).await;
            Some(AppSnapshot {
                app,
                today,
                today_seconds: seconds,
            })
        }
        None => None,
    };

    SnapshotData {
        app,
        sleep: idle,
        continuous_since,
    }
}

pub async fn snapshot(state: &PluginState, pool: &SqlitePool) -> Value {
    collect_snapshot(state, pool).await.to_snapshot_value()
}

async fn broadcast_current(state: &PluginState, pool: &SqlitePool) {
    if state.tx.receiver_count() == 0 {
        state.reset_current_broadcast();
        return;
    }
    let snapshot = collect_snapshot(state, pool).await;
    let payload = match snapshot.to_envelope_string() {
        Ok(payload) => payload,
        Err(error) => {
            tracing::warn!(
                target: "taix_server::plugins",
                "current envelope serialize failed: {}",
                error
            );
            return;
        }
    };
    {
        let mut last = state
            .last_current_broadcast
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if last.as_deref() == Some(payload.as_str()) {
            return;
        }
        *last = Some(payload.clone());
    }
    if state.tx.send(payload).is_err() {
        state.reset_current_broadcast();
    }
}

pub async fn update_and_broadcast(state: &PluginState, pool: &SqlitePool, app: CurrentApp) {
    let now = now_epoch();
    // 静默期后的首拍 = 用户回来了：退出空闲并重开连续段；
    // 常规节拍（5s 一拍）与应用切换都不动连续段
    let restarted = is_idle(state, now) || state.continuous_since.load(Ordering::Relaxed) == 0;
    if restarted {
        state.sleep_flag.store(false, Ordering::Relaxed);
        state.continuous_since.store(now, Ordering::Relaxed);
    }
    state.last_current_at.store(now, Ordering::Relaxed);
    state.notify_activity();
    if restarted {
        persist(state).await;
    }
    *state.current_app.write().await = Some(Arc::new(app));
    broadcast_current(state, pool).await;
}

pub async fn set_sleep(state: &PluginState, pool: &SqlitePool, sleeping: bool) {
    state.sleep_flag.store(sleeping, Ordering::Relaxed);
    // 唤醒即开新段
    let now = now_epoch();
    state
        .continuous_since
        .store(if sleeping { 0 } else { now }, Ordering::Relaxed);
    if !sleeping {
        // 显式唤醒也算一次「平台活着」的信号，避免读路径立刻又按静默判空闲
        state.last_current_at.store(now, Ordering::Relaxed);
        // 睡前快照已经结算，清掉，等下一拍 current 再填
        *state.current_app.write().await = None;
    }
    state.notify_activity();
    persist(state).await;
    broadcast_current(state, pool).await;
}

/// monitor 明确表示「当前没有可统计的前台应用」时清理快照，
/// 但仍算平台活着（刷新心跳时间，避免看门狗把连续段冻结）
pub async fn clear_current(state: &PluginState, pool: &SqlitePool) {
    state.last_current_at.store(now_epoch(), Ordering::Relaxed);
    state.sleep_flag.store(false, Ordering::Relaxed);
    state.notify_activity();
    *state.current_app.write().await = None;
    broadcast_current(state, pool).await;
}

/// 未结算的进行中会话只有这里能给出；空闲/睡眠期间没有进行中会话
/// current 快照可能还停在刚结算的会话上，按 sessionId 精确剔除
pub async fn ongoing_session(state: &PluginState, pool: &SqlitePool) -> Option<(String, i64)> {
    if is_idle(state, now_epoch()) {
        return None;
    }
    let app = state.current_app.read().await.clone()?;
    let process = app.process.clone();
    let since = app.since_epoch;
    let session_id = app.session_id.as_str();

    let mut settled = sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM AppDurationRequests WHERE SessionId = ?1 LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map(|row| row.is_some())
    .unwrap_or(false);

    // 兼容旧版 monitor：兜底 key 是 process@since，不含时长。
    // 新会话 id 不含 @，不会走到这里
    if !settled && session_id.contains('@') {
        let since_key = chrono::DateTime::from_timestamp(since, 0)
            .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        if let Some(since_key) = since_key {
            settled = sqlx::query_scalar::<_, i64>(
                "SELECT 1 FROM AppDurationRequests \
                 WHERE ProcessName = ?1 AND StartDateTime = ?2 LIMIT 1",
            )
            .bind(&process)
            .bind(since_key)
            .fetch_optional(pool)
            .await
            .map(|row| row.is_some())
            .unwrap_or(false);
        }
    }

    if settled {
        return None;
    }
    Some((process, since))
}

/// 心跳看门狗：monitor 静默（崩溃 / 事件丢失 / 平台没上报空闲）超过阈值时，
/// 按「空闲」广播一次 current 信封，让插件冻结；之后首个心跳自动重开连续段
pub async fn run_idle_watchdog(state: Arc<PluginState>, pool: SqlitePool) {
    let persist_interval =
        std::time::Duration::from_secs(PERSIST_INTERVAL_SECS.max(1) as u64);
    let mut next_persist = tokio::time::Instant::now() + persist_interval;
    loop {
        let now = now_epoch();
        let sleeping = state.sleep_flag.load(Ordering::Relaxed);
        let last = state.last_current_at.load(Ordering::Relaxed);

        if !sleeping && heartbeat_stale(last, now, state.current_stale_secs) {
            tracing::info!(
                target: "taix_server::plugins",
                "current 心跳静默 {}s，按空闲处理",
                now - last
            );
            set_sleep(&state, &pool, true).await;
            continue;
        }

        if !sleeping && tokio::time::Instant::now() >= next_persist {
            persist(&state).await;
            next_persist = tokio::time::Instant::now() + persist_interval;
        }

        if sleeping {
            state.idle_notify.notified().await;
            continue;
        }

        let stale_wait = if last > 0 {
            let wait_secs = (last + state.current_stale_secs + 1 - now).max(0) as u64;
            Some(std::time::Duration::from_secs(wait_secs))
        } else {
            None
        };
        let persist_wait = next_persist.saturating_duration_since(tokio::time::Instant::now());
        let fallback_wait = std::time::Duration::from_secs(WATCHDOG_FALLBACK_SECS);
        let wait = stale_wait
            .map_or(persist_wait, |stale| stale.min(persist_wait))
            .min(fallback_wait);

        tokio::select! {
            _ = state.idle_notify.notified() => {}
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeat_staleness_boundaries() {
        assert!(!heartbeat_stale(0, 10_000, 90), "从未收到心跳不算过期");
        assert!(!heartbeat_stale(1_000, 1_090, 90), "恰好等于阈值不算过期");
        assert!(heartbeat_stale(1_000, 1_091, 90));
    }
}
