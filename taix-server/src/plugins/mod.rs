pub mod current;
pub mod manifest;
pub mod registry;
pub mod service;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, RwLock};

use crate::constants;
use crate::error::AppError;
use registry::PluginRegistry;

/// 有界指令日志 + poll 降级游标；投递是「每个订阅者各读一份」，不再取走即丢
#[derive(Default)]
pub struct PluginQueue {
    log: VecDeque<PluginCommand>,
    /// /poll 无状态，降级通道的游标存这里；SSE 泵的游标在泵自己手里
    poll_cursor: u64,
}

pub struct PluginState {
    manifests: tokio::sync::RwLock<Vec<manifest::Installed>>,
    last_scan_ms: AtomicU64,
    last_scan: std::sync::Mutex<Option<Arc<manifest::ScanFingerprint>>>,
    rescan_lock: tokio::sync::Mutex<()>,
    pub registry: RwLock<PluginRegistry>,
    /// 写盘串行化，避免交错 rename
    pub registry_write: tokio::sync::Mutex<()>,
    queues: Mutex<HashMap<String, PluginQueue>>,
    notify: Mutex<HashMap<String, tokio::sync::watch::Sender<u64>>>,
    /// 用启动毫秒做种子；从 1 起数会与插件端残留 seq 撞车被去重
    pub seq: AtomicU64,
    pub states: RwLock<HashMap<String, PluginStatus>>,
    pub tx: broadcast::Sender<String>,
    /// monitor 心跳写入
    pub current_app: RwLock<Option<Arc<current::CurrentApp>>>,
    pub(crate) last_current_broadcast: Mutex<Option<String>>,
    pub sleep_flag: std::sync::atomic::AtomicBool,
    /// 平台级数据：连续使用段起点；0 = 无段
    pub continuous_since: std::sync::atomic::AtomicI64,
    /// 最近一次 current 心跳的 epoch 秒；0 = 本进程还没收到过
    pub last_current_at: std::sync::atomic::AtomicI64,
    pub(crate) idle_notify: tokio::sync::Notify,
    /// 心跳静默超过该秒数按空闲/睡眠处理；TAIX_CURRENT_STALE_SECS 可覆盖（测试用）
    pub current_stale_secs: i64,
    pub data_dir: PathBuf,
    /// 插件 UI 资源按 <plugins_dir>/<id>/ui/ 解析
    pub plugins_dir: PathBuf,
    pub continuous_path: PathBuf,
    pub continuous_saved: tokio::sync::Mutex<Option<(i64, i64)>>,
    /// SSE 长连接在 server 退出时据此结束，避免 graceful shutdown 被无限流挂住
    shutdown_tx: tokio::sync::watch::Sender<bool>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommand {
    pub seq: u64,
    pub cmd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStatus {
    pub state: String,
    pub data: Option<serde_json::Value>,
    pub ts: String,
}

impl PluginState {
    pub async fn init(plugins_dir: &Path, data_dir: &Path) -> Result<Self, AppError> {
        // mtime 先于扫描读取：两者之间落进来的安装会留下更新的 mtime，下一拍兜住
        let (last_scan, manifests) = manifest::scan_with_fingerprint(plugins_dir);
        let (tx, _) = broadcast::channel(constants::PLUGIN_EVENT_CHANNEL_CAPACITY);
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);

        // 心跳基准取启动时刻：monitor 从未上报（未安装 / 被杀且不再拉起）时，
        // 静默超过阈值同样进入空闲，而不是永远当作在用
        let start_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let stale_secs = std::env::var("TAIX_CURRENT_STALE_SECS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(current::HEARTBEAT_STALE_SECS);

        // 重启前最后活动仍在阈值内才接续连续段；隔太久说明人已经离开，重开一段
        let continuous_path = data_dir.join(current::CONTINUOUS_STATE_FILE);
        let restored = current::load_continuous(&continuous_path)
            .await
            .filter(|(_, last)| start_secs - *last <= stale_secs);
        if let Some((since, last)) = restored {
            tracing::info!(
                target: "taix_server::plugins",
                "restored continuous segment since={} lastSeen={}",
                since,
                last
            );
        }
        let (continuous_since, last_current_at) = restored.unwrap_or((start_secs, start_secs));

        tracing::info!(
            target: "taix_server::plugins",
            "scanned {} plugin manifest(s) from {}",
            manifests.len(),
            plugins_dir.display()
        );

        let state = Self {
            manifests: tokio::sync::RwLock::new(manifests),
            last_scan_ms: AtomicU64::new(0),
            last_scan: std::sync::Mutex::new(Some(Arc::new(last_scan))),
            rescan_lock: tokio::sync::Mutex::new(()),
            registry: RwLock::new(registry::load_or_default(data_dir).await?),
            registry_write: tokio::sync::Mutex::new(()),
            queues: Mutex::new(HashMap::new()),
            notify: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(1),
            ),
            states: RwLock::new(HashMap::new()),
            tx,
            current_app: RwLock::new(None),
            last_current_broadcast: Mutex::new(None),
            sleep_flag: std::sync::atomic::AtomicBool::new(false),
            continuous_since: std::sync::atomic::AtomicI64::new(continuous_since),
            last_current_at: std::sync::atomic::AtomicI64::new(last_current_at),
            idle_notify: tokio::sync::Notify::new(),
            current_stale_secs: stale_secs,
            data_dir: data_dir.to_path_buf(),
            plugins_dir: plugins_dir.to_path_buf(),
            continuous_path,
            continuous_saved: tokio::sync::Mutex::new(restored),
            shutdown_tx,
        };
        current::persist(&state).await;
        Ok(state)
    }

    /// 清单快照（clone，清单条目很小）
    pub async fn manifest(&self, id: &str) -> Option<manifest::PluginManifest> {
        self.manifests
            .read()
            .await
            .iter()
            .find(|m| m.manifest.id == id)
            .map(|m| m.manifest.clone())
    }

    /// 指纹门控 + 限量重扫：文件系统检查放到阻塞线程，避免拖慢 Tokio worker；
    /// 有变化时 1s 窗口内只放行一次。列表与未命中路径共用，谁先到谁触发
    pub async fn rescan_throttled(&self) {
        let last = self
            .last_scan
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let unchanged = match last {
            Some(last) => {
                let plugins_dir = self.plugins_dir.clone();
                match tokio::task::spawn_blocking(move || {
                    manifest::fingerprint_unchanged(&plugins_dir, &last)
                })
                .await
                {
                    Ok(unchanged) => unchanged,
                    Err(error) => {
                        tracing::warn!(target: "taix_server::plugins", "plugin fingerprint task failed: {}", error);
                        return;
                    }
                }
            }
            None => false,
        };
        if unchanged {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let last = self.last_scan_ms.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 1000 {
            return;
        }
        if self
            .last_scan_ms
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        self.rescan().await;
    }

    /// 404 路径用；未命中限量重扫，支持热安装
    pub async fn manifest_or_rescan(&self, id: &str) -> Option<manifest::PluginManifest> {
        if let Some(m) = self.manifest(id).await {
            return Some(m);
        }
        self.rescan_throttled().await;
        self.manifest(id).await
    }

    /// 插件安装目录；与 shell 拉起进程用的是同一份路径
    pub async fn plugin_dir_or_rescan(&self, id: &str) -> Option<PathBuf> {
        let dir_of = |manifests: &Vec<manifest::Installed>| {
            manifests
                .iter()
                .find(|m| m.manifest.id == id)
                .map(|m| m.dir())
        };
        if let Some(dir) = dir_of(&*self.manifests.read().await) {
            return Some(dir);
        }
        self.rescan_throttled().await;
        dir_of(&*self.manifests.read().await)
    }

    pub async fn list_manifests(&self) -> Vec<manifest::PluginManifest> {
        self.manifests
            .read()
            .await
            .iter()
            .map(|m| m.manifest.clone())
            .collect()
    }

    pub async fn rescan(&self) {
        let _guard = self.rescan_lock.lock().await;
        // mtime 先于扫描读取：扫描期间发生的安装会留下更新的 mtime，由下一拍兜住，不丢更新
        let plugins_dir = self.plugins_dir.clone();
        let (fingerprint, scanned) = match tokio::task::spawn_blocking(move || {
            manifest::scan_with_fingerprint(&plugins_dir)
        })
        .await
        {
            Ok(result) => result,
            Err(error) => {
                tracing::warn!(target: "taix_server::plugins", "plugin rescan task failed: {}", error);
                return;
            }
        };
        let n = scanned.len();
        *self.manifests.write().await = scanned;
        *self.last_scan.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(fingerprint));
        tracing::debug!(target: "taix_server::plugins", "rescanned {} manifest(s)", n);
    }

    /// 退出时通知 SSE 长连接结束；无订阅者时也必须保存 true，供关闭期间新建的订阅读到
    pub fn request_shutdown(&self) {
        self.shutdown_tx.send_replace(true);
    }

    pub fn subscribe_shutdown(&self) -> tokio::sync::watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    pub(crate) fn notify_activity(&self) {
        self.idle_notify.notify_one();
    }

    pub(crate) fn reset_current_broadcast(&self) {
        *self
            .last_current_broadcast
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(crate) fn lock_queues(&self) -> std::sync::MutexGuard<'_, HashMap<String, PluginQueue>> {
        self.queues.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn lock_notifiers(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, tokio::sync::watch::Sender<u64>>> {
        self.notify.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn remove_runtime_state(&self, id: &str) {
        self.lock_queues().remove(id);
        self.lock_notifiers().remove(id);
    }

    /// seq 大于 after 的指令；多个订阅者用各自游标读同一份日志，互不偷抢
    pub fn commands_after(&self, id: &str, after: u64) -> Vec<PluginCommand> {
        self.lock_queues()
            .get(id)
            .map(|q| q.log.iter().filter(|c| c.seq > after).cloned().collect())
            .unwrap_or_default()
    }

    /// poll 降级通道：取游标之后的指令并推进自己的游标；不影响 SSE 泵
    pub fn take_poll_commands(&self, id: &str) -> Vec<PluginCommand> {
        let mut queues = self.lock_queues();
        let queue = queues.entry(id.to_string()).or_default();
        let taken: Vec<PluginCommand> = queue
            .log
            .iter()
            .filter(|c| c.seq > queue.poll_cursor)
            .cloned()
            .collect();
        if let Some(last) = taken.last() {
            queue.poll_cursor = queue.poll_cursor.max(last.seq);
        }
        taken
    }

    pub fn log_len(&self, id: &str) -> usize {
        self.lock_queues()
            .get(id)
            .map(|q| q.log.len())
            .unwrap_or(0)
    }

    pub fn latest_seq(&self, id: &str) -> u64 {
        self.lock_queues()
            .get(id)
            .and_then(|q| q.log.back().map(|c| c.seq))
            .unwrap_or(0)
    }

    pub fn notify_commands(&self, id: &str) {
        let mut notifiers = self.lock_notifiers();
        let sender = notifiers
            .entry(id.to_string())
            .or_insert_with(|| tokio::sync::watch::channel(0u64).0);
        sender.send_modify(|seq| *seq = seq.wrapping_add(1));
    }

    pub fn command_notifier(&self, id: &str) -> tokio::sync::watch::Receiver<u64> {
        let mut notifiers = self.lock_notifiers();
        notifiers
            .entry(id.to_string())
            .or_insert_with(|| tokio::sync::watch::channel(0u64).0)
            .subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_state(tag: &str) -> Arc<PluginState> {
        let root = std::env::temp_dir().join(format!("taix-cmdlog-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("plugins")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        Arc::new(
            PluginState::init(&root.join("plugins"), &root.join("data"))
                .await
                .unwrap(),
        )
    }

    /// 多个消费端各读一份日志，不再互相偷抢
    #[tokio::test]
    async fn command_log_serves_every_consumer() {
        let state = test_state("multi").await;
        service::push_command(&state, "reminder", "dry-run".to_string(), None);

        assert_eq!(state.commands_after("reminder", 0).len(), 1);
        assert_eq!(
            state.commands_after("reminder", 0).len(),
            1,
            "第二个订阅者用同样游标也应取到"
        );

        // poll 降级通道推进自己的游标，不影响 SSE 泵
        assert_eq!(state.take_poll_commands("reminder").len(), 1);
        assert!(state.take_poll_commands("reminder").is_empty());
        assert_eq!(state.commands_after("reminder", 0).len(), 1);
    }

    /// 游标按 seq 前进后不重复投递；日志有界，超出丢最旧
    #[tokio::test]
    async fn command_log_cursor_and_capacity() {
        let state = test_state("cursor").await;
        for i in 0..3 {
            service::push_command(&state, "reminder", format!("c{i}"), None);
        }
        let all = state.commands_after("reminder", 0);
        assert_eq!(all.len(), 3);
        assert!(all.windows(2).all(|w| w[0].seq < w[1].seq), "seq 必须递增");
        let last = all.last().unwrap().seq;
        assert_eq!(state.latest_seq("reminder"), last);

        for _ in 0..constants::PLUGIN_COMMAND_QUEUE_MAX + 5 {
            service::push_command(&state, "reminder", "x".to_string(), None);
        }
        assert_eq!(state.log_len("reminder"), constants::PLUGIN_COMMAND_QUEUE_MAX);
        assert!(
            state.commands_after("reminder", last).len()
                <= constants::PLUGIN_COMMAND_QUEUE_MAX,
            "有界日志不得无限增长"
        );
    }

    /// mtime 门控：目录未变时零盘读不重扫；变化时才重扫并受 1s 窗口限量
    #[tokio::test]
    async fn rescan_only_when_plugins_dir_changes() {
        let state = test_state("rescan-gate").await;

        // init 已扫过同一目录且未变化：重复调用全部命中门控，不重扫
        for _ in 0..3 {
            state.rescan_throttled().await;
        }
        assert_eq!(
            state.last_scan_ms.load(Ordering::Relaxed),
            0,
            "未变化的目录应被 mtime 门控挡下"
        );

        // 目录级变化（新增插件）→ 真正重扫并推进时间戳
        let dir = state.plugins_dir.join("late");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("plugin.json"),
            r#"{"id":"late","name":"Late","version":"1.0.0","entry":"taix-plugin-late"}"#,
        )
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        state.rescan_throttled().await;
        let after_first = state.last_scan_ms.load(Ordering::Relaxed);
        assert!(after_first > 0, "目录变化应真正重扫并推进时间戳");
        assert!(state.manifest("late").await.is_some());

        // 窗口内再次变化：1s 节流挡下，时间戳不推进
        let dir2 = state.plugins_dir.join("late2");
        std::fs::create_dir_all(&dir2).unwrap();
        std::fs::write(
            dir2.join("plugin.json"),
            r#"{"id":"late2","name":"Late2","version":"1.0.0","entry":"taix-plugin-late2"}"#,
        )
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        state.rescan_throttled().await;
        assert_eq!(
            state.last_scan_ms.load(Ordering::Relaxed),
            after_first,
            "节流窗口内的调用不得推进时间戳"
        );

        // 窗口过期后：窗口内的变化必须可见
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        state.rescan_throttled().await;
        assert!(
            state.manifest("late2").await.is_some(),
            "窗口内的变化过期后必须可见"
        );

        // 就地修改 plugin.json（不改变父目录 mtime）也必须触发重扫
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        std::fs::write(
            dir.join("plugin.json"),
            r#"{"id":"late","name":"LateEdited","version":"1.1.0","entry":"taix-plugin-late"}"#,
        )
        .unwrap();
        state.rescan_throttled().await;
        let edited = state.manifest("late").await.expect("late 应仍存在");
        assert_eq!(edited.name, "LateEdited", "就地修改清单应生效");
        assert_eq!(edited.version, "1.1.0");
    }

    #[tokio::test]
    async fn rescan_detects_manifest_added_to_existing_empty_dir() {
        let root = std::env::temp_dir().join(format!(
            "taix-plugin-late-manifest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let plugins = root.join("plugins");
        let data = root.join("data");
        let late = plugins.join("late");
        std::fs::create_dir_all(&late).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let state = Arc::new(PluginState::init(&plugins, &data).await.unwrap());

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            late.join("plugin.json"),
            r#"{"id":"late","name":"Late","version":"1.0.0","entry":"taix-plugin-late"}"#,
        )
        .unwrap();
        state.rescan_throttled().await;
        assert!(
            state.manifest("late").await.is_some(),
            "已有空目录补写 plugin.json 必须被重扫发现"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn throttled_rescan_survives_high_frequency_polling() {
        let state = test_state("throttle-starve").await;

        for _ in 0..4 {
            state.rescan_throttled().await;
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        }

        let dir = state.plugins_dir.join("late");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("plugin.json"),
            r#"{"id":"late","name":"Late","version":"1.0.0","entry":"taix-plugin-late"}"#,
        )
        .unwrap();

        let mut found = false;
        for _ in 0..8 {
            state.rescan_throttled().await;
            if state.manifest("late").await.is_some() {
                found = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        }
        assert!(found, "高频轮询下新装插件必须能被扫到（重扫不得被饿死）");
    }

    /// 陈旧状态按「未上报」返回，避免进程已死界面还显示运行中
    #[tokio::test]
    async fn stale_status_is_reported_as_none() {
        let state = test_state("stale").await;
        // 禁用插件不再返回状态；这个用例验证的是陈旧判定，先启用
        state
            .registry
            .write()
            .await
            .enabled
            .insert("reminder".to_string(), true);
        let status = |ts: chrono::DateTime<chrono::Utc>| PluginStatus {
            state: "running".to_string(),
            data: None,
            ts: ts.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        };

        state.states.write().await.insert(
            "reminder".to_string(),
            status(chrono::Utc::now() - chrono::Duration::seconds(300)),
        );
        assert!(
            service::get_status(&state, "reminder").await.is_none(),
            "300s 前的状态应视为陈旧"
        );

        state
            .states
            .write()
            .await
            .insert("reminder".to_string(), status(chrono::Utc::now()));
        assert!(service::get_status(&state, "reminder").await.is_some());
    }

    /// records 写入即裁：超过上限时按 UpdatedAt/写入顺序淘汰最旧
    #[tokio::test]
    async fn records_are_trimmed_on_write() {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::migrations::run(&pool, "Asia/Shanghai").await.unwrap();

        let writer = crate::db_writer::DbWriter::start(pool.clone()).await.unwrap();
        let cap = constants::PLUGIN_RECORDS_MAX_PER_PLUGIN as usize;
        for i in 0..cap + 8 {
            writer
                .upsert_plugin_record("reminder", &format!("k{i}"), &serde_json::json!(i))
                .await
                .unwrap();
        }

        let rows = service::get_records(&pool, "reminder", None).await.unwrap();
        assert_eq!(rows.len(), cap, "写入路径必须即时裁剪到上限");
        let keys: Vec<String> = rows.iter().map(|r| r.key.clone()).collect();
        assert!(keys.contains(&format!("k{}", cap + 7)), "最新 key 必须保留");
        assert!(!keys.contains(&"k0".to_string()), "最旧 key 应被淘汰");
    }
}
