mod accounts;
mod api;
mod cache;
mod config;
mod core;
mod db;
mod engine;
mod kook;
mod library;
mod resolver;
mod state;
mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::http::{header, HeaderValue};
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tracing::info;

use crate::config::Config;
use crate::state::{AppState, SharedState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "kook_music=info,tower_http=warn".into()),
        )
        .init();

    let cfg = Config::from_env();
    let pool = db::init(&cfg).await?;
    db::ensure_admin(&pool, cfg.admin_password.as_deref()).await?;
    let snap = db::load_snapshot(&pool).await?;

    let state: AppState = Arc::new(SharedState::new(pool.clone(), cfg.clone()));
    {
        let mut g = state.snap.lock().await;
        *g = snap;
        state.sync_audio_atomics(&g);
    }

    // KOOK Gateway 与音频引擎（无 token 时 gateway 自身会跳过）
    kook::spawn_gateway(state.clone());
    engine::spawn_supervisor(state.clone());
    {
        let st = state.clone();
        tokio::spawn(async move { cache::startup_sweep(&st).await });
    }

    // 启动后台扫描本地音乐库（不阻塞监听）
    {
        let st = state.clone();
        tokio::spawn(async move {
            match library::scan(st.db.clone(), st.cfg.library_dir.clone()).await {
                Ok(n) => info!(count = n, dir = %st.cfg.library_dir.display(), "library scan done"),
                Err(e) => tracing::warn!(error = %e, "library scan failed"),
            }
        });
    }

    let port = cfg.port;
    let mut addrs: Vec<SocketAddr> = vec![SocketAddr::from(([127, 0, 0, 1], port))];
    for extra in ["172.20.0.1", "172.19.0.1"] {
        if let Ok(ip) = extra.parse() {
            addrs.push(SocketAddr::new(ip, port));
        }
    }

    // 每个 listener 一个 router（Router 是 Clone 的）
    let mut listeners: Vec<(SocketAddr, tokio::net::TcpListener)> = Vec::new();
    for addr in addrs {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => {
                info!(%addr, "listening");
                listeners.push((addr, l));
            }
            Err(e) => tracing::warn!(%addr, error = %e, "bind skipped (address not on this host)"),
        }
    }

    let mut set = tokio::task::JoinSet::new();
    for (addr, listener) in listeners {
        let app = build_router(state.clone());
        set.spawn(async move {
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown_signal())
                .await
            {
                tracing::error!(%addr, error = %e, "server error");
            }
        });
    }

    tokio::select! {
        _ = shutdown_signal() => {}
        _ = async { while set.join_next().await.is_some() {} } => {}
    }
    info!("bye");
    Ok(())
}

fn build_router(state: AppState) -> Router {
    let web_root: PathBuf = state.cfg.web_root.clone();
    let index = web_root.join("index.html");
    if !index.exists() {
        tracing::warn!(path = %index.display(), "index.html missing under web root");
    }
    let static_service = ServeDir::new(&web_root).fallback(ServeFile::new(index));

    let api_routes = Router::new()
        .route("/v1/state", get(api::get_state))
        .route("/v1/auth/login", post(api::login))
        .route("/v1/auth/logout", post(api::logout))
        .route("/v1/auth/me", get(api::me))
        .route("/v1/search", get(api::search))
        .route("/v1/url/resolve", post(api::url_resolve))
        .route("/v1/queue", post(api::queue_add).delete(api::queue_clear))
        .route("/v1/queue/reorder", patch(api::queue_reorder))
        .route("/v1/queue/{id}", delete(api::queue_delete))
        .route("/v1/player/play", post(api::player_play))
        .route("/v1/player/pause", post(api::player_pause))
        .route("/v1/player/skip", post(api::player_skip))
        .route("/v1/player/stop", post(api::player_stop))
        .route("/v1/player/leave-voice", post(api::player_leave_voice))
        .route("/v1/player/seek", put(api::player_seek))
        .route("/v1/player/volume", put(api::player_volume))
        .route("/v1/player/mode", put(api::player_mode))
        .route("/v1/history", get(api::history))
        .route("/v1/library/rescan", post(api::library_rescan))
        .route("/v1/cache/evict", post(api::cache_evict))
        .route("/v1/accounts", get(accounts::status))
        .route("/v1/accounts/{provider}/qr", post(accounts::start_qr))
        .route("/v1/accounts/{provider}/qr/poll", post(accounts::poll_qr))
        .route("/v1/accounts/{provider}/logout", post(accounts::logout))
        .route("/v1/accounts/{provider}/cookie", post(accounts::import_cookie))
        .fallback(api_not_found);

    Router::new()
        .route("/api/v1/health", get(api::health))
        .nest("/api", api_routes)
        .route("/ws", get(ws::ws_handler))
        .fallback_service(static_service)
        .with_state(state)
        // 静态 index.html 与所有响应禁用缓存强校验，避免前端发版后浏览器加载旧 JS
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, must-revalidate"),
        ))
}

async fn api_not_found() -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (
        axum::http::StatusCode::NOT_FOUND,
        axum::Json(serde_json::json!({ "error": "not_found" })),
    )
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
