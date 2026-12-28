mod accounts;
mod api;
mod cache;
mod config;
mod core;
mod db;
mod dsp;
mod engine;
mod invite;
mod kook;
mod library;
mod loudness;
mod lyrics;
mod playlist_import;
mod resolver;
mod state;
mod stats;
mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use tower_http::services::{ServeDir, ServeFile};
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
    let snap = db::load_snapshot(&pool).await?;

    let state: AppState = Arc::new(SharedState::new(pool.clone(), cfg.clone()));
    {
        let mut g = state.snap.lock().await;
        *g = snap;
        state.sync_audio_atomics(&g);
    }
    {
        let audio = library::load_audio(&pool).await;
        if let Ok(mut g) = state.audio.write() {
            *g = audio;
        }
    }
    {
        let st = state.clone();
        tokio::spawn(async move {
            stats::cleanup(&st.db).await;
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(6 * 3600));
            tick.tick().await;
            loop {
                tick.tick().await;
                stats::cleanup(&st.db).await;
            }
        });
    }

    // KOOK Gateway 与音频引擎（无 token 时 gateway 自身会跳过）
    kook::spawn_gateway(state.clone());
    engine::spawn_supervisor(state.clone());
    {
        let st = state.clone();
        tokio::spawn(async move { cache::startup_sweep(&st).await });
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
        .route("/v1/stats", get(api::stats))
        .route("/v1/search", get(api::search))
        .route("/v1/url/resolve", post(api::url_resolve))
        .route("/v1/queue", post(api::queue_add).delete(api::queue_clear))
        .route("/v1/queue/reorder", patch(api::queue_reorder))
        .route("/v1/queue/batch", post(api::queue_batch))
        .route("/v1/queue/{id}", patch(api::queue_patch).delete(api::queue_delete))
        .route("/v1/player/play", post(api::player_play))
        .route("/v1/player/pause", post(api::player_pause))
        .route("/v1/player/skip", post(api::player_skip))
        .route("/v1/player/stop", post(api::player_stop))
        .route("/v1/player/leave-voice", post(api::player_leave_voice))
        .route("/v1/player/seek", put(api::player_seek))
        .route("/v1/player/volume", put(api::player_volume))
        .route("/v1/player/mode", put(api::player_mode))
        .route("/v1/player/audio", get(api::audio_get).put(api::audio_put))
        .route("/v1/history", get(api::history).delete(api::history_clear))
        .route("/v1/history/{id}", delete(api::history_delete))
        .route("/v1/favorites", get(api::favorites_list).post(api::favorites_add))
        .route("/v1/favorites/{id}", delete(api::favorites_delete))
        .route("/v1/playlists", get(api::playlists_list).post(api::playlists_create))
        .route("/v1/playlists/import", post(api::playlists_import))
        .route("/v1/playlists/{id}", patch(api::playlists_patch).delete(api::playlists_delete))
        .route("/v1/playlists/{id}/items", get(api::playlist_items_get).post(api::playlist_items_add))
        .route("/v1/playlists/{id}/items/{item_id}", delete(api::playlist_item_delete))
        .route("/v1/playlists/{id}/reorder", patch(api::playlist_reorder))
        .route("/v1/playlists/{id}/enqueue", post(api::playlist_enqueue))
        .route("/v1/lyrics", get(api::lyrics))
        .route("/v1/stats/plays", get(api::plays_stats))
        .route("/v1/invite", post(api::invite_create))
        .route("/v1/invite/redeem", post(api::invite_redeem))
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
        .with_state(state.clone())
        .layer(middleware::from_fn(cache_headers))
        .layer(middleware::from_fn_with_state(state, access_guard))
}

/// 缓存策略：hash 静态资源强缓存（重复访问 0 服务器流量），其余（HTML/API/WS）no-cache。
async fn cache_headers(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let cc = if path.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else if path.starts_with("/api/") {
        "no-store"
    } else {
        "no-cache, must-revalidate"
    };
    let mut resp = next.run(req).await;
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(cc));
    resp
}

/// 可选访问口令：配置 KOOK_MUSIC_ACCESS_TOKEN 后，除 /api/v1/health 外的 API 与 /ws 需要口令。
/// 口令可放在 X-Access-Token 请求头、?token= 查询参数（WS 用）或 Cookie km_access。
async fn access_guard(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let Some(expected) = st.cfg.access_token.as_deref() else {
        return next.run(req).await;
    };
    let path = req.uri().path().to_string();
    let protected = (path.starts_with("/api/")
        && path != "/api/v1/health"
        && path != "/api/v1/invite/redeem")
        || path == "/ws";
    if protected {
        let from_header = req
            .headers()
            .get("x-access-token")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let from_query = req
            .uri()
            .query()
            .and_then(|q| {
                q.split('&')
                    .filter_map(|kv| kv.split_once('='))
                    .find(|(k, _)| *k == "token")
                    .map(|(_, v)| v.to_string())
            });
        let from_cookie = req
            .headers()
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|c| {
                c.split(';')
                    .filter_map(|kv| kv.trim().split_once('='))
                    .find(|(k, _)| *k == "km_access")
                    .map(|(_, v)| v.to_string())
            });
        let ok = [from_header, from_query, from_cookie]
            .into_iter()
            .flatten()
            .any(|t| t == expected);
        if !ok {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "需要访问口令" })),
            )
                .into_response();
        }
    }
    next.run(req).await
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
