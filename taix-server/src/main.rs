#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::future::IntoFuture;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::broadcast;

use routes::web_sentry::SentryState;
use services::config::ConfigService;
use services::web_data::WebDataService;
use taix_server::{
    constants, create_app, db, db_writer, parse_data_dir, parse_server_addr, pipe, plugins,
    routes, services, single_instance, utils, websocket_manager,
};

fn main() {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Failed to build Tokio runtime: {}", error);
            return;
        }
    };

    runtime.block_on(server_main());
}

async fn server_main() {
    let _single_instance = match single_instance::try_acquire("Global\\TaixServerSingleInstance") {
        Some(guard) => guard,
        None => {
            eprintln!("Another instance of taix-server is already running");
            return;
        }
    };

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let log_filter = if cfg!(debug_assertions) {
        "taix_server=debug,tower_http=debug,taix_plugin_manifest=info"
    } else {
        "taix_server=info,tower_http=warn,taix_plugin_manifest=info"
    };

    let _logging_guard = taix_logging::init(
        "taix-server",
        log_filter,
        taix_logging::PanicMode::SyncFile,
        5 * 1024 * 1024,
    );

    if let Err(e) = run(&exe_dir).await {
        tracing::error!("FATAL: {}", e);
        eprintln!("FATAL: {}", e);
    }
}

async fn run(exe_dir: &Path) -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    let data_dir = parse_data_dir(&args);

    let web_favicons_dir = if cfg!(target_os = "macos") {
        constants::default_data_dir().join("WebFavicons")
    } else {
        exe_dir.join("WebFavicons")
    };

    let db_path = std::env::var("TAIX_DB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| data_dir.join("data.db"));

    tracing::info!("Using database: {}", db_path.display());
    tracing::info!("Using data dir: {}", data_dir.display());
    tracing::info!("Using web favicons dir: {}", web_favicons_dir.display());

    // 旧版本地时间按宿主机时区迁移 TAIX_TZ 可覆盖
    let pool = db::init_db(
        db_path.to_str().ok_or_else(|| anyhow::anyhow!("Database path contains invalid UTF-8"))?,
        utils::host_timezone().name(),
    ).await?;

    let writer = db_writer::DbWriter::start(pool.clone()).await?;

    let config_service = Arc::new(ConfigService::new(&data_dir));

    // 读取初始配置，决定 WebSocket 是否启动
    let initial_web_enabled = match config_service.load().await {
        Ok(config) => config.general.is_web_enabled,
        Err(e) => {
            tracing::warn!("Failed to load initial config, defaulting web_enabled to false: {}", e);
            false
        }
    };

    let (web_enabled_tx, web_enabled_rx) = tokio::sync::watch::channel(initial_web_enabled);

    let plugins_dir = exe_dir.join(constants::PLUGINS_DIR_NAME);
    let plugin_state =
        Arc::new(plugins::PluginState::init(&plugins_dir, &data_dir).await?);

    let (tx, _rx) = broadcast::channel(constants::BROADCAST_CHANNEL_CAPACITY);
    let sentry_state = Arc::new(SentryState {
        writer: writer.clone(),
        tx,
        web_favicons_dir,
        semaphore: Arc::new(tokio::sync::Semaphore::new(constants::MAX_CONCURRENT_PIPE_CLIENTS)),
        plugin_state: plugin_state.clone(),
    });

    let app = create_app(
        pool.clone(),
        writer.clone(),
        config_service.clone(),
        web_enabled_tx.clone(),
        plugin_state.clone(),
        &exe_dir,
    );

    let addr: SocketAddr = parse_server_addr()?;

    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Server listening on http://{}", addr);
    let http_server = axum::serve(listener, app);

    let warmup_pool = pool.clone();
    tokio::spawn(async move {
        match WebDataService::warmup_url_match_cache(&warmup_pool).await {
            Ok(count) => tracing::info!("URL match cache warmed up: {} rule(s)", count),
            Err(e) => tracing::warn!("Failed to warmup URL match cache: {}", e),
        }
    });

    tokio::spawn(websocket_manager::run(web_enabled_rx, sentry_state.clone()));

    tokio::spawn(pipe::start(
        sentry_state,
        pool.clone(),
        writer.clone(),
        plugin_state.clone(),
    ));

    tokio::spawn(plugins::current::run_idle_watchdog(
        plugin_state.clone(),
        pool.clone(),
    ));

    tokio::spawn(services::app_timer::AppTimerService::run_cleanup_task(
        writer.clone(),
        config_service.clone(),
    ));

    let startup_writer = writer.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;

        match startup_writer.apply_directory_match(None).await {
            Ok(count) => {
                if count > 0 {
                    tracing::info!("Startup directory match: {} apps re-categorized", count);
                }
            }
            Err(e) => {
                tracing::warn!("Startup directory match skipped: {}", e);
            }
        }
    });

    let shutdown_plugins = plugin_state.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let graceful = http_server
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
            shutdown_plugins.request_shutdown();
        })
        .into_future();
    tokio::pin!(graceful);

    tokio::select! {
        result = &mut graceful => {
            result?;
        }
        _ = shutdown_signal() => {
            let _ = shutdown_tx.send(());
            match tokio::time::timeout(std::time::Duration::from_secs(5), &mut graceful).await {
                Ok(result) => result?,
                Err(_) => tracing::warn!("HTTP graceful shutdown timed out; forcing stop"),
            }
        }
    }

    tracing::info!("HTTP server stopped; shutting down database writer");
    match tokio::time::timeout(std::time::Duration::from_secs(5), writer.shutdown()).await {
        Ok(result) => {
            if let Err(error) = result {
                tracing::warn!("database writer shutdown failed: {}", error);
            }
        }
        Err(_) => tracing::warn!("database writer shutdown timed out"),
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), pool.close()).await;
    tracing::info!("taix-server stopped");
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!("failed to install SIGTERM handler: {}", error);
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    tracing::info!("shutdown signal received");
}
