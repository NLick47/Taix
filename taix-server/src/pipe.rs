use serde::Deserialize;
use sqlx::SqlitePool;
use std::borrow::Cow;
use std::io;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::constants;
use crate::db_writer::WriteHandle;
use crate::models::request::UpdateAppDurationRequest;
use crate::routes::web_sentry::SentryState;

#[derive(Debug, Deserialize)]
struct PipeIncoming<'a> {
    #[serde(borrow)]
    t: Cow<'a, str>,
    #[serde(default, borrow)]
    p: Cow<'a, str>,
    #[serde(default, borrow)]
    i: Option<Cow<'a, str>>,
    #[serde(default)]
    s: i64,
    #[serde(default, borrow)]
    sid: Cow<'a, str>,
    #[serde(default)]
    d: i64,
    #[serde(default)]
    a: i64,
    #[serde(default, borrow)]
    f: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    desc: Option<Cow<'a, str>>,
}

/// TAIX_PIPE_PATH 可覆盖
#[cfg(target_os = "windows")]
fn pipe_name() -> String {
    std::env::var("TAIX_PIPE_PATH").unwrap_or_else(|_| r"\\.\pipe\TaixDaemon".to_string())
}

#[cfg(not(target_os = "windows"))]
fn socket_path() -> std::path::PathBuf {
    std::env::var("TAIX_PIPE_PATH")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("/tmp/taix_daemon.sock"))
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    const PIPE_NAME: &str = r"\\.\pipe\TaixDaemon";

    pub async fn start(state: Arc<SentryState>, pool: SqlitePool, writer: WriteHandle, plugins: std::sync::Arc<crate::plugins::PluginState>) {
        let mut server = match create_server(true) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("[Pipe] Failed to create server: {}", e);
                return;
            }
        };

        loop {
            if let Err(e) = server.connect().await {
                tracing::error!("[Pipe] Connect error: {}", e);
                tokio::time::sleep(tokio::time::Duration::from_secs(
                    constants::PIPE_CONNECT_RETRY_INTERVAL_SECS,
                ))
                .await;
                continue;
            }

            let next = match create_server(false) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("[Pipe] Failed to create next server: {}", e);
                    tokio::time::sleep(tokio::time::Duration::from_secs(
                        constants::PIPE_CONNECT_RETRY_INTERVAL_SECS,
                    ))
                    .await;
                    loop {
                        if let Ok(s) = create_server(false) {
                            break s;
                        }
                        tokio::time::sleep(tokio::time::Duration::from_secs(
                            constants::PIPE_CREATE_RETRY_INTERVAL_SECS,
                        ))
                        .await;
                    }
                }
            };

            let semaphore = state.semaphore.clone();
            let state = state.clone();
            let pool = pool.clone();
            let writer = writer.clone();
            let plugins = plugins.clone();
            tokio::spawn(async move {
                let Ok(_permit) = semaphore.acquire().await else { return };
                if let Err(e) = handle_client(server, state, pool, writer, plugins).await {
                    tracing::warn!("[Pipe] Client handler error: {}", e);
                }
            });

            server = next;
        }
    }

    fn create_server(first: bool) -> io::Result<NamedPipeServer> {
        let mut opts = ServerOptions::new();
        if first {
            opts.first_pipe_instance(true);
        }
        opts.create(pipe_name())
    }
}

#[cfg(target_family = "unix")]
mod imp {
    use super::*;
    use tokio::net::UnixListener;

    pub async fn start(state: Arc<SentryState>, pool: SqlitePool, writer: WriteHandle, plugins: std::sync::Arc<crate::plugins::PluginState>) {
        let path = socket_path();

        if path.exists() {
            if let Err(e) = std::fs::remove_file(&path) {
                tracing::warn!("[Pipe] Failed to remove old socket: {}", e);
            }
        }

        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(e) => {
                tracing::error!("[Pipe] Failed to bind Unix socket: {}", e);
                return;
            }
        };

        tracing::info!("[Pipe] Unix socket listening at {}", path.display());

        loop {
            let (stream, _) = match listener.accept().await {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("[Pipe] Accept error: {}", e);
                    tokio::time::sleep(tokio::time::Duration::from_secs(
                        constants::PIPE_CONNECT_RETRY_INTERVAL_SECS,
                    ))
                    .await;
                    continue;
                }
            };

            let semaphore = state.semaphore.clone();
            let state = state.clone();
            let pool = pool.clone();
            let writer = writer.clone();
            let plugins = plugins.clone();
            tokio::spawn(async move {
                let Ok(_permit) = semaphore.acquire().await else { return };
                if let Err(e) = handle_client(stream, state, pool, writer, plugins).await {
                    tracing::warn!("[Pipe] Client handler error: {}", e);
                }
            });
        }
    }
}

pub use imp::start;

async fn handle_client<T>(
    client: T,
    state: Arc<SentryState>,
    pool: SqlitePool,
    writer: WriteHandle,
    plugins: std::sync::Arc<crate::plugins::PluginState>,
) -> io::Result<()>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(client);
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        tracing::debug!("[Pipe] Received: {}", trimmed);

        match serde_json::from_str::<PipeIncoming<'_>>(trimmed) {
            Ok(msg) => match msg.t.as_ref() {
                "sleep" => {
                    if let Err(e) = state.tx.send("sleep".to_string()) {
                        tracing::debug!("[Pipe] Broadcast sleep failed (no subscribers): {}", e);
                    }
                    crate::plugins::current::set_sleep(&plugins, &pool, true).await;
                    tracing::info!("[Pipe] Broadcast sleep");
                }
                "wake" => {
                    if let Err(e) = state.tx.send("wake".to_string()) {
                        tracing::debug!("[Pipe] Broadcast wake failed (no subscribers): {}", e);
                    }
                    crate::plugins::current::set_sleep(&plugins, &pool, false).await;
                    tracing::info!("[Pipe] Broadcast wake");
                }
                "current" => {
                    if msg.p.is_empty() {
                        crate::plugins::current::clear_current(&plugins, &pool).await;
                    } else {
                        let now_ts = chrono::Utc::now().timestamp();
                        let since_ts = if msg.s >= constants::MIN_VALID_TIMESTAMP
                            && msg.s <= now_ts + constants::TIMESTAMP_FUTURE_TOLERANCE_SECS
                        {
                            msg.s
                        } else {
                            if msg.s != 0 {
                                tracing::warn!(
                                    "[Pipe] Invalid current timestamp {} for {}, using now",
                                    msg.s,
                                    msg.p
                                );
                            }
                            now_ts
                        };
                        let since = chrono::DateTime::from_timestamp(since_ts, 0)
                            .unwrap_or_else(chrono::Utc::now)
                            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                        let session_id = if msg.sid.trim().is_empty() {
                            format!("{}@{}", msg.p, since)
                        } else {
                            msg.sid.into_owned()
                        };
                        let session_id: String = session_id.chars().take(128).collect();
                        let app = crate::plugins::current::CurrentApp {
                            process: msg.p.into_owned(),
                            session_id,
                            icon_path: msg.i.map(Cow::into_owned),
                            since,
                            since_epoch: since_ts,
                        };
                        crate::plugins::current::update_and_broadcast(&plugins, &pool, app).await;
                    }
                }
                "app" => {
                    let now_ts = chrono::Utc::now().timestamp();
                    if msg.a < constants::MIN_VALID_TIMESTAMP
                        || msg.a > now_ts + constants::TIMESTAMP_FUTURE_TOLERANCE_SECS
                    {
                        tracing::warn!(
                            "[Pipe] Invalid timestamp {} for app {}, dropping",
                            msg.a,
                            msg.p
                        );
                        continue;
                    }

                    let date_time = chrono::DateTime::from_timestamp(msg.a, 0)
                        .unwrap_or_else(chrono::Utc::now);
                    let req = UpdateAppDurationRequest {
                        process_name: msg.p.into_owned(),
                        duration: msg.d,
                        start_date_time: date_time,
                        session_id: msg.sid.into_owned(),
                        file: msg.f.map(Cow::into_owned),
                        icon_file: msg.i.map(Cow::into_owned),
                        description: msg.desc.map(Cow::into_owned),
                    };

                    if let Err(e) = writer.update_app_duration(req).await {
                        tracing::warn!("[Pipe] Failed to update app duration: {}", e);
                    } else {
                        tracing::debug!("[Pipe] App duration updated");
                    }
                }
                _ => {
                    tracing::debug!("[Pipe] Unknown msg type: {}", msg.t);
                }
            },
            Err(e) => {
                tracing::debug!("[Pipe] Failed to parse: {}, error: {}", trimmed, e);
            }
        }
    }

    Ok(())
}
