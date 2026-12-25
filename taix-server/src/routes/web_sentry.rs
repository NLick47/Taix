use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::State,
    response::IntoResponse,
    routing::get,
    Router,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, watch, Semaphore};

use crate::db_writer::WriteHandle;
use crate::models::request::AddUrlBrowseTimeRequest;
use crate::plugins::PluginState;

pub struct SentryState {
    pub writer: WriteHandle,
    pub tx: broadcast::Sender<String>,
    pub web_favicons_dir: PathBuf,
    pub semaphore: Arc<Semaphore>,
    pub plugin_state: Arc<PluginState>,
}

#[derive(Debug, Deserialize)]
struct WebBrowseData {
    #[serde(rename = "Url")]
    url: String,
    #[serde(rename = "Title")]
    title: Option<String>,
    #[serde(rename = "Icon")]
    icon: Option<String>,
    #[serde(rename = "Duration")]
    duration: i64,
    #[serde(rename = "ActiveTime")]
    active_time: i64,
}

#[derive(Clone)]
struct WsState {
    sentry: Arc<SentryState>,
    shutdown: watch::Receiver<bool>,
}

pub fn router(state: Arc<SentryState>, shutdown: watch::Receiver<bool>) -> Router {
    Router::new()
        .route("/TaiWebSentry", get(ws_handler))
        .with_state(WsState {
            sentry: state,
            shutdown,
        })
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(ctx): State<WsState>,
) -> impl IntoResponse {
    let WsState { sentry, shutdown } = ctx;
    ws.on_upgrade(move |socket| handle_socket(socket, sentry, shutdown))
}

async fn handle_socket(
    mut socket: WebSocket,
    state: Arc<SentryState>,
    mut shutdown: watch::Receiver<bool>,
) {
    if *shutdown.borrow() {
        return;
    }
    let mut rx = state.tx.subscribe();

    let sleeping = state
        .plugin_state
        .sleep_flag
        .load(std::sync::atomic::Ordering::Relaxed);
    let initial = if sleeping { "sleep" } else { "wake" };
    if socket.send(Message::Text(initial.to_string())).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if shutdown.has_changed().is_err() || *shutdown.borrow() {
                    break;
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if text == "ping" {
                            if socket.send(Message::Text("pong".to_string())).await.is_err() {
                                break;
                            }
                            continue;
                        }
                        if text == "pong" {
                            continue;
                        }

                        if text == "sleep" {
                            let _ = state.tx.send("sleep".to_string());
                            continue;
                        }

                        if text == "wake" {
                            let _ = state.tx.send("wake".to_string());
                            continue;
                        }

                        match serde_json::from_str::<WebBrowseData>(&text) {
                            Ok(data) => {
                                handle_browse_data(state.clone(), data).await;
                            }
                            Err(e) => {
                                tracing::debug!("Failed to parse browse data: {}", e);
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            Ok(msg) = rx.recv() => {
                if socket.send(Message::Text(msg)).await.is_err() {
                    break;
                }
            }
        }
    }
}

async fn handle_browse_data(state: Arc<SentryState>, data: WebBrowseData) {
    let date_time = chrono::DateTime::from_timestamp(data.active_time, 0);
    let req = AddUrlBrowseTimeRequest {
        url: data.url,
        title: data.title,
        duration: data.duration,
        date_time,
        icon_url: data.icon,
    };

    if let Err(e) = state
        .writer
        .add_url_browse_time(req, Some(state.web_favicons_dir.clone()))
        .await
    {
        tracing::warn!("[WebSentry] Failed to save browse data: {}", e);
    }
}
