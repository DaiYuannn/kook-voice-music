//! 播放统计：记录每次开始播放的事件，提供热门榜 / 个人排行查询。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use crate::state::{now_ms, Track};

pub async fn record_start(db: &SqlitePool, t: &Track) {
    let r = sqlx::query(
        "INSERT INTO play_events (track_id, source, source_id, title, artist, requested_by, started_at, completed)
         VALUES (?, ?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(&t.id)
    .bind(&t.source)
    .bind(t.source_id.clone().unwrap_or_default())
    .bind(&t.title)
    .bind(t.artist.clone())
    .bind(&t.requested_by)
    .bind(now_ms())
    .execute(db)
    .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, "insert play_event failed");
    }
}

/// 自然播完（FFmpeg EOF）时标记完成；被切歌/中止的事件保持 completed=0。
pub async fn mark_completed(db: &SqlitePool, t: &Track) {
    let dur = t.duration_ms.unwrap_or(0);
    let r = sqlx::query(
        "UPDATE play_events SET completed = 1, ended_at = ?, played_ms = ?
         WHERE id = (
             SELECT id FROM play_events
             WHERE source = ? AND IFNULL(source_id,'') = ? AND title = ?
             ORDER BY id DESC LIMIT 1
         )",
    )
    .bind(now_ms())
    .bind(dur)
    .bind(&t.source)
    .bind(t.source_id.clone().unwrap_or_default())
    .bind(&t.title)
    .execute(db)
    .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, "mark play_event completed failed");
    }
}

fn cache() -> &'static Mutex<HashMap<String, (Instant, Value)>> {
    static C: OnceLock<Mutex<HashMap<String, (Instant, Value)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn range_since(range: &str) -> i64 {
    let now = now_ms();
    match range {
        "today" => {
            let day = 24 * 3600 * 1000i64;
            now - (now % day)
        }
        "7d" => now - 7 * 24 * 3600 * 1000,
        "30d" => now - 30 * 24 * 3600 * 1000,
        "90d" => now - 90 * 24 * 3600 * 1000,
        _ => 0,
    }
}

pub async fn plays_report(
    db: &SqlitePool,
    range: &str,
    limit: i64,
    user: Option<&str>,
) -> Result<Value, String> {
    let key = format!("{}:{}:{}", range, limit, user.unwrap_or(""));
    if let Ok(g) = cache().lock() {
        if let Some((t, v)) = g.get(&key) {
            if t.elapsed() < Duration::from_secs(30) {
                return Ok(v.clone());
            }
        }
    }
    let since = range_since(range);
    let limit = limit.clamp(1, 100);

    let rows = sqlx::query(
        "SELECT CASE WHEN COUNT(DISTINCT source) > 1 THEN 'multi' ELSE MAX(source) END AS source,
                MAX(source_id) AS sid, MAX(title) AS title, MAX(artist) AS artist,
                COUNT(*) AS plays, SUM(CASE WHEN completed = 1 THEN 1 ELSE 0 END) AS completed,
                MAX(started_at) AS last_played
         FROM play_events
         WHERE started_at >= ?
         GROUP BY LOWER(TRIM(title)), LOWER(TRIM(IFNULL(artist,'')))
         ORDER BY plays DESC, last_played DESC
         LIMIT ?",
    )
    .bind(since)
    .bind(limit)
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    let top_tracks: Vec<Value> = rows
        .iter()
        .map(|r| {
            let sid: String = r.try_get("sid").unwrap_or_default();
            json!({
                "source": r.try_get::<String, _>("source").unwrap_or_default(),
                "source_id": if sid.is_empty() { Value::Null } else { Value::String(sid.clone()) },
                "title": r.try_get::<String, _>("title").unwrap_or_default(),
                "artist": r.try_get::<Option<String>, _>("artist").unwrap_or(None),
                "plays": r.try_get::<i64, _>("plays").unwrap_or(0),
                "completed": r.try_get::<i64, _>("completed").unwrap_or(0),
                "last_played": r.try_get::<Option<i64>, _>("last_played").unwrap_or(None),
            })
        })
        .collect();

    let rows2 = sqlx::query(
        "SELECT COALESCE(NULLIF(requested_by,''), '未知') AS requester,
                COUNT(*) AS plays,
                COUNT(DISTINCT LOWER(TRIM(title)) || '|' || LOWER(TRIM(IFNULL(artist,'')))) AS tracks
         FROM play_events
         WHERE started_at >= ?
         GROUP BY COALESCE(NULLIF(requested_by,''), '未知')
         ORDER BY plays DESC, tracks DESC
         LIMIT ?",
    )
    .bind(since)
    .bind(limit)
    .fetch_all(db)
    .await
    .map_err(|e| e.to_string())?;
    let top_requesters: Vec<Value> = rows2
        .iter()
        .map(|r| {
            json!({
                "requester": r.try_get::<String, _>("requester").unwrap_or_default(),
                "plays": r.try_get::<i64, _>("plays").unwrap_or(0),
                "tracks": r.try_get::<i64, _>("tracks").unwrap_or(0),
            })
        })
        .collect();

    let sum = sqlx::query(
        "SELECT COUNT(*) AS total, COALESCE(SUM(completed),0) AS completed,
                COUNT(DISTINCT LOWER(TRIM(title)) || '|' || LOWER(TRIM(IFNULL(artist,'')))) AS tracks
         FROM play_events WHERE started_at >= ?",
    )
    .bind(since)
    .fetch_one(db)
    .await
    .map_err(|e| e.to_string())?;
    let total: i64 = sum.try_get("total").unwrap_or(0);
    let completed: i64 = sum.try_get("completed").unwrap_or(0);
    let mut out = json!({
        "range": range,
        "total_plays": total,
        "completed_plays": completed,
        "unique_tracks": sum.try_get::<i64, _>("tracks").unwrap_or(0),
        "completion_rate": if total > 0 { (completed as f64 / total as f64 * 1000.0).round() / 10.0 } else { 0.0 },
        "top_tracks": top_tracks,
        "top_requesters": top_requesters,
    });

    if let Some(u) = user.filter(|u| !u.trim().is_empty()) {
        let r = sqlx::query(
            "SELECT COUNT(*) AS plays, COALESCE(SUM(completed),0) AS completed
             FROM play_events WHERE started_at >= ? AND requested_by = ?",
        )
        .bind(since)
        .bind(u)
        .fetch_one(db)
        .await
        .map_err(|e| e.to_string())?;
        let rows3 = sqlx::query(
            "SELECT CASE WHEN COUNT(DISTINCT source) > 1 THEN 'multi' ELSE MAX(source) END AS source,
                    MAX(source_id) AS sid, MAX(title) AS title, MAX(artist) AS artist, COUNT(*) AS plays
             FROM play_events
             WHERE started_at >= ? AND requested_by = ?
             GROUP BY LOWER(TRIM(title)), LOWER(TRIM(IFNULL(artist,'')))
             ORDER BY plays DESC LIMIT 10",
        )
        .bind(since)
        .bind(u)
        .fetch_all(db)
        .await
        .map_err(|e| e.to_string())?;
        let mine: Vec<Value> = rows3
            .iter()
            .map(|row| {
                let sid: String = row.try_get("sid").unwrap_or_default();
                json!({
                    "source": row.try_get::<String, _>("source").unwrap_or_default(),
                    "source_id": if sid.is_empty() { Value::Null } else { Value::String(sid) },
                    "title": row.try_get::<String, _>("title").unwrap_or_default(),
                    "artist": row.try_get::<Option<String>, _>("artist").unwrap_or(None),
                    "plays": row.try_get::<i64, _>("plays").unwrap_or(0),
                })
            })
            .collect();
        out["me"] = json!({
            "requester": u,
            "plays": r.try_get::<i64, _>("plays").unwrap_or(0),
            "completed": r.try_get::<i64, _>("completed").unwrap_or(0),
            "top_tracks": mine,
        });
    }

    if let Ok(mut g) = cache().lock() {
        if g.len() > 128 {
            g.clear();
        }
        g.insert(key, (Instant::now(), out.clone()));
    }
    Ok(out)
}

/// 清理过旧的统计事件（保留一年）。
pub async fn cleanup(db: &SqlitePool) {
    let cutoff = now_ms() - 365 * 24 * 3600 * 1000;
    let _ = sqlx::query("DELETE FROM play_events WHERE started_at < ?")
        .bind(cutoff)
        .execute(db)
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Track;

    #[tokio::test]
    async fn record_and_report() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../migrations/0002_plus.sql"))
            .execute(&pool)
            .await
            .unwrap();
        let t = Track {
            id: "q-1".into(),
            source: "netease".into(),
            source_id: Some("1".into()),
            title: "A".into(),
            artist: Some("B".into()),
            album: None,
            cover_url: None,
            duration_ms: Some(1000),
            local_path: None,
            stream_url: None,
            requested_by: "u1".into(),
            broadcast_allowed: true,
            created_at: 0,
            count: 1,
        };
        record_start(&pool, &t).await;
        record_start(&pool, &t).await;
        mark_completed(&pool, &t).await;
        let v = plays_report(&pool, "7d", 10, Some("u1")).await.unwrap();
        assert_eq!(v["total_plays"], 2);
        assert_eq!(v["completed_plays"], 1);
        assert_eq!(v["top_tracks"][0]["plays"], 2);
        assert_eq!(v["me"]["plays"], 2);
    }
}
