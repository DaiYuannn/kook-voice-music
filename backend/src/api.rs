use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::core;
use crate::resolver;
use crate::state::{now_ms, AppState, AudioSettings, RepeatMode, Session, TrackRef};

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
    /// 页码，从 1 开始（配合前端「下一页」）
    pub page: Option<i64>,
}

/// 统一搜索：聚合 网易云 + QQ音乐（免登录接口）。source = all|netease|qq_music
pub async fn search(State(st): State<AppState>, Query(q): Query<SearchQuery>) -> Result<Json<Value>, ApiError> {
    let query = q.q.trim().to_string();
    if query.is_empty() {
        return Ok(Json(json!({ "query": query, "items": [] })));
    }
    let limit = q.limit.unwrap_or(15).clamp(1, 30) as usize;
    let page = q.page.unwrap_or(1).clamp(1, 100) as usize;
    let (items, warnings, has_more) =
        resolver::search_all_page(&st.cfg, &query, q.source.as_deref().unwrap_or("all"), limit, page).await;
    Ok(Json(json!({ "query": query, "items": items, "warnings": warnings, "page": page, "has_more": has_more })))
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
    /// append（默认）| next（下一首）| now（立即播放）
    pub mode: Option<String>,
    /// 在线搜索结果直接点歌（netease / qq_music / bilibili）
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
    let track = if let Some(tok) = body.token.clone() {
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
    } else if let (Some(source), Some(source_id), Some(title)) = (body.source.clone(), body.source_id.clone(), body.title.clone()) {
        validate_track_fields(&source, &source_id, &title)?;
        let item = resolver::SearchItem {
            source,
            source_id,
            title,
            artist: body.artist.clone(),
            album: body.album.clone(),
            duration_ms: body.duration_ms,
            cover_url: body.cover_url.clone(),
            vip: false,
        };
        core::track_from_search(&item, &by)
    } else {
        return Err(ApiError::bad("需要 token 或 在线曲目信息"));
    };
    let mode = core::QueueMode::parse(body.mode.as_deref());
    let snap = core::enqueue_mode(&st, track, mode, body.autoplay).await;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

fn validate_track_fields(source: &str, source_id: &str, title: &str) -> Result<(), ApiError> {
    if !matches!(source, "netease" | "qq_music" | "bilibili" | "huawei") {
        return Err(ApiError::bad("不支持的在线音源"));
    }
    if source_id.is_empty() || source_id.len() > 64 || title.is_empty() || title.chars().count() > 300 {
        return Err(ApiError::bad("曲目信息非法"));
    }
    Ok(())
}

fn validate_track_ref(t: &TrackRef) -> Result<(), ApiError> {
    validate_track_fields(&t.source, t.source_id.as_deref().unwrap_or(""), &t.title)
}

#[derive(Deserialize)]
pub struct QueuePatchBody {
    pub action: String,
    pub revision: Option<u64>,
}

pub async fn queue_patch(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<QueuePatchBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let rev = expected(&headers)?.or(body.revision);
    let snap = match body.action.as_str() {
        "top" => core::queue_top_at(&st, &id, rev).await,
        "up" => core::queue_move_at(&st, &id, -1, rev).await,
        "down" => core::queue_move_at(&st, &id, 1, rev).await,
        _ => return Err(ApiError::bad("未知队列操作")),
    }
    .ok_or_else(conflict)?;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct BatchBody {
    pub items: Vec<TrackRef>,
    pub mode: Option<String>,
    pub requested_by: Option<String>,
    #[serde(default = "default_true")]
    pub autoplay: bool,
}
fn default_true() -> bool { true }

pub async fn queue_batch(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BatchBody>,
) -> Result<Json<Value>, ApiError> {
    let sess = require_admin(&st, &headers)?;
    let by = body.requested_by.unwrap_or_else(|| format!("web:{}", sess.username));
    let mut tracks = Vec::new();
    for it in &body.items {
        if validate_track_ref(it).is_err() {
            continue;
        }
        tracks.push(it.to_track(&by));
        if tracks.len() >= core::MAX_QUEUE_LEN {
            break;
        }
    }
    if tracks.is_empty() {
        return Err(ApiError::bad("没有可加入的有效曲目"));
    }
    let mode = core::QueueMode::parse(body.mode.as_deref());
    let snap = core::enqueue_many(&st, tracks, mode, body.autoplay).await;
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
        "SELECT id, track_id, title, artist, source, source_id, album, cover_url, duration_ms, by, played_at FROM play_history ORDER BY played_at DESC LIMIT ?",
    )
    .bind(q.limit.unwrap_or(30).clamp(1, 200))
    .fetch_all(&st.db)
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.try_get::<i64, _>("id").unwrap_or(0),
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


pub async fn history_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    sqlx::query("DELETE FROM play_history WHERE id = ?")
        .bind(id)
        .execute(&st.db)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn history_clear(State(st): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    sqlx::query("DELETE FROM play_history")
        .execute(&st.db)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------- favorites / playlists

pub async fn favorites_list(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let v = crate::library::list_favorites(&st.db).await.map_err(ApiError::internal)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct FavoriteBody {
    #[serde(flatten)]
    pub item: TrackRef,
    pub requested_by: Option<String>,
}

pub async fn favorites_add(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FavoriteBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let by = body.requested_by.unwrap_or_else(|| "web:friend".into());
    let v = crate::library::add_favorite(&st.db, &body.item, &by)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(v))
}

pub async fn favorites_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let ok = crate::library::delete_favorite(&st.db, id).await.map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": ok })))
}

#[derive(Deserialize)]
pub struct ImportPlaylistBody {
    pub platform: String,
    #[serde(alias = "url_or_id", alias = "input", alias = "link")]
    pub url: Option<String>,
    pub name: Option<String>,
    pub requested_by: Option<String>,
}

pub async fn playlists_import(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ImportPlaylistBody>,
) -> Result<Json<Value>, ApiError> {
    let sess = require_admin(&st, &headers)?;
    let input = body
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad("请粘贴歌单分享链接或歌单 ID"))?;
    if input.chars().count() > 2048 {
        return Err(ApiError::bad("链接过长"));
    }
    let by = body.requested_by.unwrap_or_else(|| format!("web:{}", sess.username));
    let imported = crate::playlist_import::import_playlist(&st.cfg, &body.platform, input)
        .await
        .map_err(ApiError::bad)?;
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| imported.name.clone());
    let name: String = name.chars().take(60).collect();
    let pl = crate::library::create_playlist(&st.db, &name, &by)
        .await
        .map_err(ApiError::bad)?;
    let id = pl.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let added = crate::library::add_playlist_items(&st.db, &id, &imported.items)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "id": id,
        "name": name,
        "platform": imported.platform,
        "total": imported.total,
        "fetched": imported.items.len(),
        "added": added,
        "skipped": imported.skipped,
        "truncated": imported.truncated,
    })))
}

pub async fn playlists_list(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let v = crate::library::list_playlists(&st.db).await.map_err(ApiError::internal)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct PlaylistCreateBody {
    pub name: String,
    pub requested_by: Option<String>,
}

pub async fn playlists_create(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PlaylistCreateBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let by = body.requested_by.unwrap_or_else(|| "web:friend".into());
    let v = crate::library::create_playlist(&st.db, &body.name, &by)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct PlaylistRenameBody { pub name: String }

pub async fn playlists_patch(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlaylistRenameBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let ok = crate::library::rename_playlist(&st.db, &id, &body.name)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": ok })))
}

pub async fn playlists_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let ok = crate::library::delete_playlist(&st.db, &id).await.map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": ok })))
}

pub async fn playlist_items_get(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let v = crate::library::playlist_items(&st.db, &id).await.map_err(ApiError::not_found)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct PlaylistAddBody { pub items: Vec<TrackRef> }

pub async fn playlist_items_add(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlaylistAddBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let added = crate::library::add_playlist_items(&st.db, &id, &body.items)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "added": added })))
}

pub async fn playlist_item_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((id, item_id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let ok = crate::library::remove_playlist_item(&st.db, &id, item_id)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": ok })))
}

#[derive(Deserialize)]
pub struct PlaylistReorderBody { pub ids: Vec<i64> }

pub async fn playlist_reorder(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlaylistReorderBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    crate::library::reorder_playlist(&st.db, &id, &body.ids)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PlaylistEnqueueBody {
    pub mode: Option<String>,
    pub requested_by: Option<String>,
}

pub async fn playlist_enqueue(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlaylistEnqueueBody>,
) -> Result<Json<Value>, ApiError> {
    let sess = require_admin(&st, &headers)?;
    let by = body.requested_by.unwrap_or_else(|| format!("web:{}", sess.username));
    let refs = crate::library::playlist_tracks(&st.db, &id).await.map_err(ApiError::not_found)?;
    if refs.is_empty() {
        return Err(ApiError::bad("歌单是空的"));
    }
    let tracks: Vec<_> = refs.iter().map(|t| t.to_track(&by)).collect();
    let snap = core::enqueue_many(&st, tracks, core::QueueMode::parse(body.mode.as_deref()), true).await;
    Ok(Json(serde_json::to_value(snap).unwrap_or_default()))
}

// ---------------------------------------------------------------- lyrics / audio / stats / invite

#[derive(Deserialize)]
pub struct LyricsQuery {
    pub source: String,
    pub source_id: String,
}

pub async fn lyrics(State(st): State<AppState>, Query(q): Query<LyricsQuery>) -> Json<Value> {
    let p = crate::lyrics::get(&st, &q.source, &q.source_id).await;
    Json(serde_json::to_value(p).unwrap_or_else(|_| json!({"supported":false,"lines":[]})))
}

fn audio_meta() -> Value {
    let presets: Vec<Value> = crate::dsp::PRESETS
        .iter()
        .map(|(id, name)| json!({"id": id, "name": name, "gains": crate::dsp::preset_gains(id)}))
        .collect();
    json!({
        "presets": presets,
        "bands": crate::dsp::BAND_FREQS,
    })
}

pub async fn audio_get(State(st): State<AppState>) -> Json<Value> {
    let cur = st.audio.read().map(|g| g.clone()).unwrap_or_default();
    let mut v = audio_meta();
    v["settings"] = serde_json::to_value(cur).unwrap_or_default();
    Json(v)
}

#[derive(Deserialize)]
pub struct AudioBody {
    pub normalize: Option<bool>,
    pub target_lufs: Option<f32>,
    pub eq_preset: Option<String>,
    pub eq_gains: Option<Vec<f32>>,
    pub bass_boost: Option<f32>,
}

pub async fn audio_put(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AudioBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let mut cur: AudioSettings = st.audio.read().map(|g| g.clone()).unwrap_or_default();
    if let Some(v) = body.normalize {
        cur.normalize = v;
    }
    if let Some(v) = body.target_lufs {
        cur.target_lufs = v;
    }
    if let Some(v) = body.bass_boost {
        cur.bass_boost = v;
    }
    if let Some(p) = body.eq_preset.clone() {
        if p == "custom" {
            cur.eq_preset = p;
        } else {
            cur.eq_preset = p;
            cur.eq_gains = crate::dsp::preset_gains(&cur.eq_preset);
        }
    }
    if let Some(g) = body.eq_gains.clone() {
        if g.len() != 10 {
            return Err(ApiError::bad("均衡器需要 10 段增益"));
        }
        for (i, v) in g.iter().enumerate() {
            cur.eq_gains[i] = *v;
        }
        if body.eq_preset.is_none() {
            cur.eq_preset = "custom".into();
        }
    }
    let cur = crate::library::normalize_audio(cur);
    crate::library::save_audio(&st.db, &cur).await.map_err(ApiError::internal)?;
    if let Ok(mut g) = st.audio.write() {
        *g = cur.clone();
    }
    let mut v = audio_meta();
    v["settings"] = serde_json::to_value(cur).unwrap_or_default();
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct PlaysQuery {
    pub range: Option<String>,
    pub limit: Option<i64>,
    pub user: Option<String>,
}

pub async fn plays_stats(State(st): State<AppState>, Query(q): Query<PlaysQuery>) -> Result<Json<Value>, ApiError> {
    let range = q.range.unwrap_or_else(|| "7d".into());
    let v = crate::stats::plays_report(&st.db, &range, q.limit.unwrap_or(20), q.user.as_deref())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(v))
}

#[derive(Deserialize, Default)]
pub struct InviteBody {
    pub ttl_hours: Option<i64>,
    pub max_uses: Option<i64>,
}

pub async fn invite_create(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InviteBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&st, &headers)?;
    let mut base = st.cfg.public_url.clone().unwrap_or_default();
    if base.is_empty() {
        if let Some(origin) = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok()) {
            base = origin.trim_end_matches('/').to_string();
        }
    }
    if base.is_empty() {
        let proto = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("http");
        let host = headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("127.0.0.1:8787");
        base = format!("{}://{}", proto, host);
    }
    let v = crate::invite::create_invite(&st, &base, body.ttl_hours.unwrap_or(24), body.max_uses.unwrap_or(0))
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct RedeemBody { pub token: String }

pub async fn invite_redeem(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RedeemBody>,
) -> Result<Response, ApiError> {
    let token = crate::invite::redeem_invite(&st, &body.token)
        .await
        .map_err(ApiError::bad)?;
    let mut resp = Json(json!({
        "ok": true,
        "auth_required": st.cfg.access_token.is_some(),
    }))
    .into_response();
    if let Some(access) = token {
        let https = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|p| p.eq_ignore_ascii_case("https"))
            .unwrap_or(false)
            || st.cfg.public_url.as_deref().is_some_and(|u| u.starts_with("https://"));
        let cookie = format!(
            "km_access={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
            access,
            30 * 24 * 3600,
            if https { "; Secure" } else { "" }
        );
        if let Ok(hv) = HeaderValue::from_str(&cookie) {
            resp.headers_mut().insert(header::SET_COOKIE, hv);
        }
    }
    Ok(resp)
}
