use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::Value;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;

use crate::constants;
use crate::plugins::{manifest, PluginCommand, PluginState};
use crate::response::ApiResponse;
use crate::AppState;

/// sub=webui 只收广播；sub=<id> 另收定向 config 与指令流
/// 先订阅广播再取队列，极端并发可能多投一次，插件侧 seq 窗口兜底
pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/api/events", get(sse_handler))
}

async fn sse_handler(
    State(app): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let state = &app.plugin_state;
    let Some(sub) = params.get("sub").cloned().filter(|s| valid_sub(s)) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiResponse::<Value>::error(
                400,
                "缺少或非法的 sub 参数（插件 id 或 webui）",
            )),
        )
            .into_response();
    };

    if sub != "webui" && state.manifest_or_rescan(&sub).await.is_none() {
        return (
            StatusCode::NOT_FOUND,
            Json(ApiResponse::<Value>::error(
                404,
                format!("plugin '{}' not found", sub),
            )),
        )
            .into_response();
    }
    if sub != "webui" && !crate::plugins::service::is_enabled(state, &sub).await {
        return (
            StatusCode::CONFLICT,
            Json(ApiResponse::<Value>::error(
                409,
                format!("plugin '{}' is disabled", sub),
            )),
        )
            .into_response();
    }
    // 插件可带已处理游标重连；webui 忽略
    let after = params
        .get("after")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);

    let keep_alive =
        KeepAlive::default().interval(Duration::from_secs(constants::PLUGIN_SSE_KEEPALIVE_SECS));

    let rx = state.tx.subscribe();
    state.reset_current_broadcast();
    let broadcast = broadcast_stream(app.plugin_state.clone(), rx, sub.clone());

    if sub == "webui" {
        return Sse::new(broadcast).keep_alive(keep_alive).into_response();
    }

    let full = command_stream(app.plugin_state.clone(), sub, after).merge(broadcast);
    Sse::new(full).keep_alive(keep_alive).into_response()
}

/// 把广播事件泵到 SSE；订阅了 server 关闭信号，退出时主动结束流，避免 graceful shutdown 被长连接挂住
fn broadcast_stream(
    state: Arc<PluginState>,
    mut rx: tokio::sync::broadcast::Receiver<String>,
    sub: String,
) -> impl tokio_stream::Stream<Item = Result<Event, Infallible>> {
    let (tx, rx_out) = tokio::sync::mpsc::channel(constants::PLUGIN_COMMAND_QUEUE_MAX);
    let mut shutdown = state.subscribe_shutdown();
    if *shutdown.borrow() {
        return ReceiverStream::new(rx_out);
    }
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                recv = rx.recv() => {
                    match recv {
                        Ok(text) => {
                            if !event_matches(&text, &sub) { continue; }
                            let event = Ok(Event::default().data(text));
                            tokio::select! {
                                biased;
                                changed = shutdown.changed() => {
                                    if changed.is_err() || *shutdown.borrow() {
                                        break;
                                    }
                                }
                                sent = tx.send(event) => {
                                    if sent.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            tracing::warn!(
                                target: "taix_server::plugins",
                                "sse subscriber '{}' lagged by {}, events dropped",
                                sub,
                                n
                            );
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });
    ReceiverStream::new(rx_out)
}

/// 指令出口：每个订阅者用自己的游标读日志，断线重连按游标补投
fn command_stream(
    state: Arc<PluginState>,
    id: String,
    after: u64,
) -> impl tokio_stream::Stream<Item = Result<Event, Infallible>> {
    let (tx, rx) = tokio::sync::mpsc::channel(constants::PLUGIN_COMMAND_QUEUE_MAX);
    // 单订阅者的缓冲上限；指令日志另有上限，泵阻塞不影响其它订阅者
    tokio::spawn(async move {
        let mut changes = state.command_notifier(&id);
        let mut shutdown = state.subscribe_shutdown();
        if *shutdown.borrow() {
            return;
        }
        // 插件带持久游标重连时只补投之后的指令；0 = 首次连接，补投日志
        let mut cursor = after;
        loop {
            changes.borrow_and_update();
            for command in state.commands_after(&id, cursor) {
                cursor = cursor.max(command.seq);
                let event = Ok(command_event(&id, &command));
                tokio::select! {
                    biased;
                    changed = shutdown.changed() => {
                        if changed.is_err() || *shutdown.borrow() {
                            return;
                        }
                    }
                    sent = tx.send(event) => {
                        if sent.is_err() {
                            return; // 订阅者断开，泵退出；指令仍在日志里，重连后补投
                        }
                    }
                }
            }
            tokio::select! {
                biased;
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        return;
                    }
                }
                changed = changes.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
            }
        }
    });
    ReceiverStream::new(rx)
}

fn command_event(id: &str, command: &PluginCommand) -> Event {
    let data = serde_json::json!({
        "type": "command",
        "id": id,
        "seq": command.seq,
        "cmd": command.cmd,
        "data": command.data,
    });
    Event::default().data(data.to_string())
}

fn valid_sub(sub: &str) -> bool {
    sub == "webui" || manifest::valid_id(sub)
}

fn event_matches(text: &str, sub: &str) -> bool {
    #[derive(Deserialize)]
    struct EventMeta<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        #[serde(default)]
        id: Option<&'a str>,
    }
    let Ok(meta) = serde_json::from_str::<EventMeta<'_>>(text) else {
        return false;
    };
    match meta.kind {
        "current" | "plugin-state" => true,
        "config" => sub != "webui" && meta.id == Some(sub),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_stream::StreamExt;

    #[tokio::test]
    async fn broadcast_stream_ends_on_shutdown() {
        let root = std::env::temp_dir().join(format!(
            "taix-events-shutdown-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let plugins = root.join("plugins");
        let data = root.join("data");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let state = Arc::new(PluginState::init(&plugins, &data).await.unwrap());
        let (tx, rx) = tokio::sync::broadcast::channel(4);
        let mut stream = broadcast_stream(state.clone(), rx, "webui".to_string());

        tx.send(r#"{"type":"current","app":null}"#.to_string())
            .unwrap();
        let item = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .expect("等待事件超时");
        assert!(item.is_some(), "正常广播事件应能读出");

        state.request_shutdown();
        let ended = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .expect("关闭后 SSE 流必须及时结束");
        assert!(ended.is_none(), "关闭信号应结束 SSE 广播流");
        drop(tx);
        let _ = std::fs::remove_dir_all(&root);
    }
}
