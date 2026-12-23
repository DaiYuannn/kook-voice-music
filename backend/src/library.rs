//! 收藏夹 / 自建歌单 / 音频设置的 SQLite 存取。

use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use crate::state::{now_ms, AudioSettings, TrackRef};

fn row_item(r: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": r.try_get::<i64, _>("id").unwrap_or(0),
        "source": r.try_get::<String, _>("source").unwrap_or_default(),
        "source_id": r.try_get::<Option<String>, _>("source_id").unwrap_or(None),
        "title": r.try_get::<String, _>("title").unwrap_or_default(),
        "artist": r.try_get::<Option<String>, _>("artist").unwrap_or(None),
        "album": r.try_get::<Option<String>, _>("album").unwrap_or(None),
        "cover_url": r.try_get::<Option<String>, _>("cover_url").unwrap_or(None),
        "duration_ms": r.try_get::<Option<i64>, _>("duration_ms").unwrap_or(None),
        "created_at": r.try_get::<Option<i64>, _>("created_at").unwrap_or(None),
    })
}

fn valid_ref(t: &TrackRef) -> Result<(), String> {
    if t.source.trim().is_empty() || t.title.trim().is_empty() {
        return Err("曲目信息不完整".into());
    }
    if t.source_id.as_deref().unwrap_or("").trim().is_empty() {
        return Err("该曲目缺少来源 id，无法收藏/加入歌单".into());
    }
    if t.title.chars().count() > 300 {
        return Err("标题过长".into());
    }
    Ok(())
}

pub async fn list_favorites(db: &SqlitePool) -> Result<Value, String> {
    let rows = sqlx::query(
        "SELECT id, source, source_id, title, artist, album, cover_url, duration_ms, created_at
         FROM favorites ORDER BY created_at DESC LIMIT 500",
    )
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(json!({ "items": rows.iter().map(row_item).collect::<Vec<_>>() }))
}

pub async fn add_favorite(db: &SqlitePool, t: &TrackRef, by: &str) -> Result<Value, String> {
    valid_ref(t)?;
    let sid = t.source_id.clone().unwrap_or_default();
    sqlx::query(
        "INSERT INTO favorites (source, source_id, title, artist, album, cover_url, duration_ms, created_by, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(source, source_id) DO UPDATE SET
           title=excluded.title, artist=excluded.artist, album=excluded.album,
           cover_url=excluded.cover_url, duration_ms=excluded.duration_ms, created_at=excluded.created_at",
    )
    .bind(&t.source)
    .bind(&sid)
    .bind(&t.title)
    .bind(&t.artist)
    .bind(&t.album)
    .bind(&t.cover_url)
    .bind(t.duration_ms)
    .bind(by)
    .bind(now_ms())
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    let row = sqlx::query(
        "SELECT id, source, source_id, title, artist, album, cover_url, duration_ms, created_at
         FROM favorites WHERE source = ? AND source_id = ?",
    )
    .bind(&t.source)
    .bind(&sid)
    .fetch_one(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row_item(&row))
}

pub async fn delete_favorite(db: &SqlitePool, id: i64) -> Result<bool, String> {
    let r = sqlx::query("DELETE FROM favorites WHERE id = ?")
        .bind(id)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(r.rows_affected() > 0)
}

pub async fn list_playlists(db: &SqlitePool) -> Result<Value, String> {
    let rows = sqlx::query(
        "SELECT p.id, p.name, p.created_by, p.created_at, p.updated_at,
                (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id = p.id) AS item_count
         FROM playlists p ORDER BY p.updated_at DESC",
    )
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.try_get::<String, _>("id").unwrap_or_default(),
                "name": r.try_get::<String, _>("name").unwrap_or_default(),
                "created_by": r.try_get::<Option<String>, _>("created_by").unwrap_or(None),
                "created_at": r.try_get::<i64, _>("created_at").unwrap_or(0),
                "updated_at": r.try_get::<i64, _>("updated_at").unwrap_or(0),
                "item_count": r.try_get::<i64, _>("item_count").unwrap_or(0),
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

pub async fn create_playlist(db: &SqlitePool, name: &str, by: &str) -> Result<Value, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err("歌单名称需为 1-60 个字符".into());
    }
    let id = format!("pl-{}", crate::resolver::random_token(10));
    let now = now_ms();
    sqlx::query("INSERT INTO playlists (id, name, created_by, created_at, updated_at) VALUES (?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(name)
        .bind(by)
        .bind(now)
        .bind(now)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "id": id, "name": name, "created_by": by, "created_at": now, "updated_at": now, "item_count": 0 }))
}

pub async fn rename_playlist(db: &SqlitePool, id: &str, name: &str) -> Result<bool, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err("歌单名称需为 1-60 个字符".into());
    }
    let r = sqlx::query("UPDATE playlists SET name = ?, updated_at = ? WHERE id = ?")
        .bind(name)
        .bind(now_ms())
        .bind(id)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(r.rows_affected() > 0)
}

pub async fn delete_playlist(db: &SqlitePool, id: &str) -> Result<bool, String> {
    let _ = sqlx::query("DELETE FROM playlist_items WHERE playlist_id = ?")
        .bind(id)
        .execute(db)
        .await;
    let r = sqlx::query("DELETE FROM playlists WHERE id = ?")
        .bind(id)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(r.rows_affected() > 0)
}

pub async fn playlist_items(db: &SqlitePool, playlist_id: &str) -> Result<Value, String> {
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM playlists WHERE id = ?")
        .bind(playlist_id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    let Some(name) = name else {
        return Err("歌单不存在".into());
    };
    let rows = sqlx::query(
        "SELECT id, source, source_id, title, artist, album, cover_url, duration_ms, created_at
         FROM playlist_items WHERE playlist_id = ? ORDER BY position ASC, id ASC",
    )
    .bind(playlist_id)
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(json!({
        "id": playlist_id,
        "name": name,
        "items": rows.iter().map(row_item).collect::<Vec<_>>(),
    }))
}

pub async fn add_playlist_items(
    db: &SqlitePool,
    playlist_id: &str,
    items: &[TrackRef],
) -> Result<usize, String> {
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM playlists WHERE id = ?")
        .bind(playlist_id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err("歌单不存在".into());
    }
    let mut added = 0usize;
    let mut pos: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items WHERE playlist_id = ?",
    )
    .bind(playlist_id)
    .fetch_one(db)
    .await
    .unwrap_or(0);
    for t in items {
        if valid_ref(t).is_err() {
            continue;
        }
        let sid = t.source_id.clone().unwrap_or_default();
        let dup: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM playlist_items WHERE playlist_id = ? AND source = ? AND source_id = ?",
        )
        .bind(playlist_id)
        .bind(&t.source)
        .bind(&sid)
        .fetch_optional(db)
        .await
        .unwrap_or(None);
        if dup.is_some() {
            continue;
        }
        let r = sqlx::query(
            "INSERT INTO playlist_items (playlist_id, position, source, source_id, title, artist, album, cover_url, duration_ms, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(playlist_id)
        .bind(pos)
        .bind(&t.source)
        .bind(&sid)
        .bind(&t.title)
        .bind(&t.artist)
        .bind(&t.album)
        .bind(&t.cover_url)
        .bind(t.duration_ms)
        .bind(now_ms())
        .execute(db)
        .await;
        if r.is_ok() {
            added += 1;
            pos += 1;
        }
    }
    let _ = sqlx::query("UPDATE playlists SET updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(playlist_id)
        .execute(db)
        .await;
    Ok(added)
}

pub async fn remove_playlist_item(db: &SqlitePool, playlist_id: &str, item_id: i64) -> Result<bool, String> {
    let r = sqlx::query("DELETE FROM playlist_items WHERE playlist_id = ? AND id = ?")
        .bind(playlist_id)
        .bind(item_id)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(r.rows_affected() > 0)
}

pub async fn reorder_playlist(db: &SqlitePool, playlist_id: &str, ids: &[i64]) -> Result<(), String> {
    let mut tx = db.begin().await.map_err(|e| e.to_string())?;
    for (i, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE playlist_items SET position = ? WHERE playlist_id = ? AND id = ?")
            .bind(i as i64)
            .bind(playlist_id)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    sqlx::query("UPDATE playlists SET updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(playlist_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn playlist_tracks(db: &SqlitePool, playlist_id: &str) -> Result<Vec<TrackRef>, String> {
    let rows = sqlx::query(
        "SELECT source, source_id, title, artist, album, cover_url, duration_ms
         FROM playlist_items WHERE playlist_id = ? ORDER BY position ASC, id ASC",
    )
    .bind(playlist_id)
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .map(|r| TrackRef {
            source: r.try_get::<String, _>("source").unwrap_or_default(),
            source_id: r.try_get::<Option<String>, _>("source_id").unwrap_or(None),
            title: r.try_get::<String, _>("title").unwrap_or_default(),
            artist: r.try_get::<Option<String>, _>("artist").unwrap_or(None),
            album: r.try_get::<Option<String>, _>("album").unwrap_or(None),
            cover_url: r.try_get::<Option<String>, _>("cover_url").unwrap_or(None),
            duration_ms: r.try_get::<Option<i64>, _>("duration_ms").unwrap_or(None),
            count: 1,
        })
        .collect())
}

pub async fn load_audio(db: &SqlitePool) -> AudioSettings {
    let raw: Option<String> = sqlx::query_scalar("SELECT json FROM player_audio WHERE id = 1")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<AudioSettings>(&s).ok())
        .map(normalize_audio)
        .unwrap_or_default()
}

pub async fn save_audio(db: &SqlitePool, s: &AudioSettings) -> Result<(), String> {
    let raw = serde_json::to_string(s).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO player_audio (id, json) VALUES (1, ?)
         ON CONFLICT(id) DO UPDATE SET json = excluded.json",
    )
    .bind(raw)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn normalize_audio(mut s: AudioSettings) -> AudioSettings {
    s.target_lufs = s.target_lufs.clamp(-24.0, -8.0);
    s.bass_boost = s.bass_boost.clamp(0.0, 12.0);
    for g in s.eq_gains.iter_mut() {
        *g = (g.clamp(-12.0, 12.0) * 10.0).round() / 10.0;
    }
    if s.eq_preset != "custom" && !s.eq_preset.is_empty() {
        s.eq_gains = crate::dsp::preset_gains(&s.eq_preset);
    }
    s
}
