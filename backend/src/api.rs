use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::core;
use crate::resolver;
use crate::state::{now_ms, AppState, RepeatMode, Session};

// ---------------------------------------------------------------- errors

pub struct ApiError {
    pub status: StatusCode,
    pub msg: String,
}
impl ApiError {
    fn new(status: StatusCode, msg: impl Into<String>) -> Self {
        Self { status, msg: msg.into() }
    }
    fn bad(m: impl Into<String>) -> Self { Self::new(StatusCode::BAD_REQUEST, m) }
    fn unauthorized() -> Self { Self::new(StatusCode::UNAUTHORIZED, "未登录或会话已过期") }
    fn forbidden(m: impl Into<String>) -> Self { Self::new(StatusCode::FORBIDDEN, m) }
    fn not_found(m: impl Into<String>) -> Self { Self::new(StatusCode::NOT_FOUND, m) }
    fn internal(m: impl Into<String>) -> Self { Self::new(StatusCode::INTERNAL_SERVER_ERROR, m) }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.msg }))).into_response()
    }
}

fn require_admin(_st: &AppState, _headers: &HeaderMap) -> Result<Session, ApiError> {
    // 朋友共享模式：不再要求登录，写操作直接放行（原 cookie 会话校验保留在下方函数里，需要时恢复）。
    Ok(Session { username: "friend".into(), role: "open".into(), created_at: now_ms() })
}

// ---------------------------------------------------------------- health / state

/// 探活：纯内存读取（不做任何 DB / 磁盘 IO），供反代/监控高频调用。
pub async fn health(State(st): State<AppState>) -> Json<Value> {
    let (queue_len, has_current, paused, revision) = {
        let g = st.snap.lock().await;
        (g.queue.len(), g.current.is_some(), g.paused, g.revision)
    };
    let bot = crate::kook::status_snapshot().await;
    let eng = crate::engine::status_snapshot().await;
    Json(json!({
        "status": "ok",
        "service": "kook-music",
        "version": env!("CARGO_PKG_VERSION"),
        "queue_len": queue_len,
        "has_current": has_current,
        "paused": paused,
        "revision": revision,
        "kook_bot": {
            "connected": bot.get("connected").and_then(|v| v.as_bool()).unwrap_or(false),
        },
        "engine": {
            "streaming": eng.get("streaming").and_then(|v| v.as_bool()).unwrap_or(false),
        },
        "server_time_ms": now_ms(),
    }))
}

/// 诊断/运维：缓存与引擎细节（低频调用；不做周期轮询）。
pub async fn stats(State(st): State<AppState>) -> Json<Value> {
    let (queue_len, has_current, revision) = {
        let g = st.snap.lock().await;
        (g.queue.len(), g.current.is_some(), g.revision)
    };
    Json(json!({
        "service": "kook-music",
        "version": env!("CARGO_PKG_VERSION"),
        "queue_len": queue_len,
        "has_current": has_current,
        "revision": revision,
        "cache": crate::cache::stats(&st).await,
        "cache_max_bytes": st.cfg.cache_max_bytes,
        "voice_idle_leave_secs": st.cfg.voice_idle_leave_secs,
        "access_token_enabled": st.cfg.access_token.is_some(),
        "opus_complexity": st.cfg.opus_complexity,
        "kook_bot": crate::kook::status_snapshot().await,
        "engine": crate::engine::status_snapshot().await,
        "server_time_ms": now_ms(),
    }))
}

pub async fn get_state(State(st): State<AppState>) -> Json<Value> {
    let g = st.snap.lock().await;
    Json(serde_json::to_value(st.snapshot_of(&g)).unwrap_or_else(|_| json!({})))
}

// ---------------------------------------------------------------- search / resolve

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub limit: Option<i64>,
    pub source: Option<String>,
}

/// 统一搜索：聚合 网易云 + QQ音乐（免登录接口）。source = all|netease|qq_music
pub async fn search(State(st): State<AppState>, Query(q): Query<SearchQuery>) -> Result<Json<Value>, ApiError> {
    let query = q.q.trim().to_string();
    if query.is_empty() {
        return Ok(Json(json!({ "query": query, "items": [] })));
    }
    let limit = q.limit.unwrap_or(15).clamp(1, 30) as usize;
    let (items, warnings) =
        resolver::search_all(&st.cfg, &query, q.source.as_deref().unwrap_or("all"), limit).await;
    Ok(Json(json!({ "query": query, "items": items, "warnings": warnings })))
}

#[derive(Deserialize)]
pub struct UrlBody { pub url: String }

pub async fn url_resolve(State(st): State<AppState>, Json(body): Json<UrlBody>) -> Result<Json<Value>, ApiError> {
    let url = body.url.trim();
    if url.is_empty() || url.len() > 2048 {
        return Err(ApiError::bad("URL 无效"));
    }
    let media = resolver::resolve(&st.cfg, url).await.map_err(ApiError::bad)?;
    st.resolved.write().unwrap().insert(media.token.clone(), media.clone());
    Ok(Json(serde_json::to_value(media).map_err(|e| ApiError::internal(e.to_string()))?))
}

// ---------------------------------------------------------------- queue

#[derive(Deserialize)]
pub struct QueueAddBody {
    #[serde(default)]
    pub autoplay: bool,
    pub token: Option<String>,
    pub requested_by: Option<String>,
    // 在线搜索结果直接点歌（netease / qq_music / bilibili）
    pub source: Option<String>,
    pub source_id: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub duration_ms: Option<i64>,
}

pub async fn queue_add(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<QueueAddBody>,
) -> Result<Json<Value>, ApiError> {
    let sess = require_admin(&st, &headers)?;
    let by = body.requested_by.unwrap_or_else(|| format!("web:{}", sess.username));
    let track = if let Some(tok) = body.token {
        let media = st
            .resolved
            .read()
            .unwrap()
            .get(&tok)
            .cloned()
            .ok_or_else(|| ApiError::bad("解析结果已过期，请重新粘贴网址解析"))?;
        if !media.broadcast_allowed {
            return Err(ApiError::forbidden("该来源无转播许可，不能加入队列"));
        }
        core::track_from_resolved(&media, &by)
    } else if let (Some(source), Some(source_id), Some(title)) = (body.source, body.source_id, body.title) {
        if !matches!(source.as_str(), "netease" | "qq_music" | "bilibili") {
            return Err(ApiError::bad("不支持的在线音源"));
        }
        if source_id.is_empty() || source_id.len() > 64 || title.is_empty() || title.len() > 300 {
            return Err(ApiError::bad("曲目信息非法"));
        }
        let item = resolver::SearchItem {
            source,
            source_id,
            title,
            artist: body.artist,
            album: body.album,
            duration_ms: body.duration_ms,
            cover_url: body.cover_url,
            vip: false,
        };
        core::track_from_search(&item, &by)
    } else {
        return Err(ApiError::bad("需要 token 或 在线曲目信息"));
    };
    let snap = if body.autoplay {core::enqueue(&st,track).await} else {core::add_track(&st,track).await};
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct ReorderBody {
    pub ids: Vec<String>,
    pub revision: Option<u64>,
}

pub async fn queue_reorder(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ReorderBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let snap = core::reorder_at(&st, &body.ids,body.revision).await.ok_or_else(conflict)?;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

pub async fn queue_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let snap = core::delete_item(&st, &id).await;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

pub async fn queue_clear(
    State(st): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let snap = core::clear_queue(&st).await;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

// ---------------------------------------------------------------- player

fn expected(h: &HeaderMap) -> Result<Option<u64>,ApiError> {
    h.get("x-player-revision").map(|v|v.to_str().ok().and_then(|v|v.parse().ok())
        .ok_or_else(||ApiError::bad("无效的播放版本"))).transpose()
}
fn conflict() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "其他人已更新播放状态，请确认后再操作")
}

pub async fn player_play(State(st): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::to_value(core::play_at(&st, expected(&headers)?).await.ok_or_else(conflict)?).unwrap_or_default()))
}

pub async fn player_pause(State(st): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::to_value(core::pause_at(&st, expected(&headers)?).await.ok_or_else(conflict)?).unwrap_or_default()))
}

pub async fn player_skip(State(st): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let rev=expected(&headers)?;
    let s=core::skip_when(&st,|s|rev.is_none_or(|r|s.revision==r)).await.ok_or_else(conflict)?;
    Ok(Json(serde_json::to_value(s).unwrap_or_default()))
}

pub async fn player_stop(State(st): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::to_value(core::stop_at(&st, expected(&headers)?).await.ok_or_else(conflict)?).unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct SeekBody { pub position_ms: i64 }

pub async fn player_seek(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SeekBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let snap = core::seek_at(&st, body.position_ms, expected(&headers)?).await.ok_or_else(conflict)?;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct VolumeBody { pub value: i64 }

pub async fn player_leave_voice(State(st): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    crate::engine::force_leave(&st).await.map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn player_volume(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<VolumeBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::to_value(core::set_volume_at(&st, body.value, expected(&headers)?).await.ok_or_else(conflict)?).unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct ModeBody {
    pub repeat: Option<String>,
    pub shuffle: Option<bool>,
}

pub async fn player_mode(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ModeBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let repeat = body.repeat.as_deref().map(RepeatMode::parse);
    Ok(Json(serde_json::to_value(core::set_mode(&st, repeat, body.shuffle).await).unwrap_or_default()))
}

// ---------------------------------------------------------------- history / cache

#[derive(Deserialize)]
pub struct HistoryQuery { pub limit: Option<i64> }

pub async fn history(State(st): State<AppState>, Query(q): Query<HistoryQuery>) -> Result<Json<Value>, ApiError> {
    let rows = sqlx::query(
        "SELECT track_id, title, artist, source, source_id, album, cover_url, duration_ms, by, played_at FROM play_history ORDER BY played_at DESC LIMIT ?",
    )
    .bind(q.limit.unwrap_or(30).clamp(1, 200))
    .fetch_all(&st.db)
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "track_id": r.try_get::<Option<String>, _>("track_id").unwrap_or(None),
                "title": r.try_get::<String, _>("title").unwrap_or_default(),
                "artist": r.try_get::<Option<String>, _>("artist").unwrap_or(None),
                "source": r.try_get::<Option<String>, _>("source").unwrap_or(None),
                "source_id": r.try_get::<Option<String>, _>("source_id").unwrap_or(None),
                "album": r.try_get::<Option<String>, _>("album").unwrap_or(None),
                "cover_url": r.try_get::<Option<String>, _>("cover_url").unwrap_or(None),
                "duration_ms": r.try_get::<Option<i64>, _>("duration_ms").unwrap_or(None),
                "by": r.try_get::<Option<String>, _>("by").unwrap_or(None),
                "played_at": r.try_get::<i64, _>("played_at").unwrap_or(0),
            })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct CacheEvictBody {
    /// 不传=按配置上限（默认 5GiB）；传了=按指定字节上限淘汰（测试/运维用）
    pub max_bytes: Option<i64>,
}

pub async fn cache_evict(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CacheEvictBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let removed = match body.max_bytes {
        Some(m) => crate::cache::enforce_limit_to(&st, m).await,
        None => crate::cache::enforce_limit(&st).await,
    };
    Ok(Json(json!({ "removed": removed, "stats": crate::cache::stats(&st).await })))
}
