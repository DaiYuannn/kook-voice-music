use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow, SqliteSynchronous};
use sqlx::{Row, SqlitePool};

use crate::config::Config;
use crate::state::{CurrentTrack, RepeatMode, Snapshot, Track};

pub async fn init(cfg: &Config) -> anyhow::Result<SqlitePool> {
    if let Some(parent) = cfg.db_path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let opts = SqliteConnectOptions::new()
        .filename(&cfg.db_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await?;
    sqlx::raw_sql(include_str!("../migrations/0001_init.sql"))
        .execute(&pool)
        .await?;
    sqlx::raw_sql(include_str!("../migrations/0002_plus.sql"))
        .execute(&pool)
        .await?;
    ensure_history_columns(&pool).await?;
    ensure_queue_columns(&pool).await?;
    dedupe_history(&pool).await;
    Ok(pool)
}

/// 启动时清理历史里的重复曲目：同一首歌（source+source_id，或旧记录的 source+title+artist）只保留最新一条
async fn dedupe_history(pool: &SqlitePool) {
    let r = sqlx::query(
        "DELETE FROM play_history WHERE id NOT IN (
            SELECT MAX(id) FROM play_history GROUP BY
              CASE WHEN source_id IS NOT NULL AND source_id <> ''
                   THEN IFNULL(source,'') || ':' || source_id
                   ELSE IFNULL(source,'') || ':t:' || title || ':' || IFNULL(artist,'')
              END
         )",
    )
    .execute(pool)
    .await;
    match r {
        Ok(res) if res.rows_affected() > 0 => {
            tracing::info!(removed = res.rows_affected(), "deduped play_history");
        }
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "dedupe play_history failed"),
    }
}

/// 旧库升级：给 play_history 补上重播所需列（SQLite 没有 ADD COLUMN IF NOT EXISTS）
async fn ensure_history_columns(pool: &SqlitePool) -> anyhow::Result<()> {
    let rows = sqlx::query("SELECT name FROM pragma_table_info('play_history')")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let existing: Vec<String> = rows.iter().map(|r| r.get::<String, _>("name")).collect();
    for (col, ty) in [
        ("source_id", "TEXT"),
        ("album", "TEXT"),
        ("cover_url", "TEXT"),
        ("duration_ms", "INTEGER"),
    ] {
        if !existing.iter().any(|n| n == col) {
            sqlx::query(&format!("ALTER TABLE play_history ADD COLUMN {col} {ty}"))
                .execute(pool)
                .await?;
        }
    }
    Ok(())
}

/// 旧库升级：queue_items.count
async fn ensure_queue_columns(pool: &SqlitePool) -> anyhow::Result<()> {
    let rows = sqlx::query("SELECT name FROM pragma_table_info('queue_items')")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let has = rows.iter().any(|r| r.get::<String, _>("name") == "count");
    if !has {
        sqlx::query("ALTER TABLE queue_items ADD COLUMN count INTEGER NOT NULL DEFAULT 1")
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn load_snapshot(pool: &SqlitePool) -> anyhow::Result<Snapshot> {
    let mut snap = Snapshot::default();
    if let Ok(row) = sqlx::query(
        "SELECT revision, current_json, position_ms, paused, volume, repeat_mode, shuffle FROM playback_state WHERE id=1",
    )
    .fetch_one(pool)
    .await
    {
        snap.revision = row.try_get::<i64, _>("revision").unwrap_or(0).max(0) as u64;
        let cur: Option<String> = row.try_get("current_json").unwrap_or(None);
        snap.current = cur.and_then(|s| serde_json::from_str::<CurrentTrack>(&s).ok());
        snap.position_ms = row.try_get::<i64, _>("position_ms").unwrap_or(0);
        snap.paused = row.try_get::<i64, _>("paused").unwrap_or(1) != 0;
        snap.volume = row.try_get::<i64, _>("volume").unwrap_or(80).clamp(0, 100) as u8;
        snap.repeat_mode = RepeatMode::parse(
            &row.try_get::<String, _>("repeat_mode").unwrap_or_else(|_| "off".into()),
        );
        snap.shuffle = row.try_get::<i64, _>("shuffle").unwrap_or(0) != 0;
    }

    let rows = sqlx::query(
        "SELECT id, source, source_id, title, artist, album, cover_url, duration_ms, local_path, stream_url, requested_by, broadcast_allowed, created_at, count FROM queue_items ORDER BY position ASC",
    )
    .fetch_all(pool)
    .await?;
    snap.queue = rows.iter().map(row_to_track).collect();
    snap.started_at_ms = None;
    if snap.current.is_none() {
        snap.paused = true;
    } else if !snap.paused {
        // 重启前处于播放中：从保存的 position_ms 续播，重新对齐墙钟起点
        snap.started_at_ms = Some(crate::state::now_ms());
    }
    Ok(snap)
}

pub fn row_to_track(row: &SqliteRow) -> Track {
    Track {
        id: row.get("id"),
        source: row.get("source"),
        source_id: row.get("source_id"),
        title: row.get("title"),
        artist: row.get("artist"),
        album: row.get("album"),
        cover_url: row.get("cover_url"),
        duration_ms: row.get("duration_ms"),
        local_path: row.get("local_path"),
        stream_url: row.get("stream_url"),
        requested_by: row.get("requested_by"),
        broadcast_allowed: row.try_get::<i64, _>("broadcast_allowed").unwrap_or(1) != 0,
        created_at: row.try_get("created_at").unwrap_or(0),
        count: row.try_get::<i64, _>("count").unwrap_or(1).max(1) as u32,
    }
}
