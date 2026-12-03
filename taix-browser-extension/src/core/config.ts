export const CONFIG = {
  WS_URL: 'ws://127.0.0.1:8908/TaiWebSentry',
  // Chrome MV3 SW 空闲 30s 即回收，WebSocket 保活与定期保存需严格 < 30s
  WS_KEEPALIVE_MS: 20_000,
  PERIODIC_SAVE_MS: 20_000,
  HEARTBEAT_INTERVAL_MIN: 0.5,
  SAVE_INTERVAL_MIN: 0.5,
  RENOTIFY_INTERVAL_MIN: 0.5,
  RECONNECT_FAIL_SLEEP: 5,
  URL_CHANGE_DEBOUNCE_MS: 300,
  MAX_FAIL_QUEUE_SIZE: 100,
  // 单次保存时长上限，超过就丢弃，避免休眠/SW 冻结后灌入巨值
  MAX_SAVE_STEP_SECS: 90,
  // chrome.idle 检测阈值，最小 15s
  IDLE_DETECTION_SECS: 60,
};