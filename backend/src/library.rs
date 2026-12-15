use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::{Row, SqlitePool};

const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac"];

#[derive(Clone, Debug, Serialize)]
pub struct LocalTrack {
    pub id: String,
    pub path: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub ext: String,
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn local_id_for(path: &str) -> String {
    format!("local-{:016x}", fnv1a(path))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if AUDIO_EXTS.contains(&ext.as_str()) {
                out.push(p);
            }
        }
    }
}

fn parse_name(stem: &str) -> (String, Option<String>) {
    // 常见命名："歌手 - 歌名" / "01. 歌名"
    if let Some((a, b)) = stem.split_once(" - ") {
        let artist = a.trim().trim_start_matches(|c: char| c.is_ascii_digit()).trim_matches(['.', ' ', '-']).trim();
        let title = b.trim();
        if !artist.is_empty() && !title.is_empty() {
            return (title.to_string(), Some(artist.to_string()));
        }
    }
    let mut t = stem.trim().to_string();
    if let Some((num, rest)) = t.split_once(". ") {
        if num.chars().all(|c| c.is_ascii_digit()) && !rest.trim().is_empty() {
            t = rest.trim().to_string();
        }
    }
    (t, None)
}

/// 全量扫描本地音乐目录，upsert local_files，删除已消失的文件。返回曲目数。
pub async fn scan(pool: SqlitePool, dir: PathBuf) -> anyhow::Result<usize> {
    let files = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        walk(&dir, &mut out);
        out
    })
    .await?;

    let mut keep_ids = Vec::with_capacity(files.len());
    for p in files {
        let path_s = p.to_string_lossy().to_string();
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown");
        let (title, artist) = parse_name(stem);
        let id = local_id_for(&path_s);
        let meta = std::fs::metadata(&p).ok();
        let size = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        sqlx::query(
            "INSERT INTO local_files (id, path, title, artist, album, duration_ms, size, mtime, ext)
             VALUES (?, ?, ?, ?, NULL, NULL, ?, ?, ?)
             ON CONFLICT(path) DO UPDATE SET title=excluded.title, artist=excluded.artist, size=excluded.size, mtime=excluded.mtime, ext=excluded.ext",
        )
        .bind(&id)
        .bind(&path_s)
        .bind(&title)
        .bind(&artist)
        .bind(size)
        .bind(mtime)
        .bind(&ext)
        .execute(&pool)
        .await?;
        keep_ids.push(path_s);
    }

    // 清理不存在的
    let existing = sqlx::query("SELECT path FROM local_files").fetch_all(&pool).await?;
    for row in existing {
        let p: String = row.get("path");
        if !keep_ids.contains(&p) {
            sqlx::query("DELETE FROM local_files WHERE path = ?")
                .bind(&p)
                .execute(&pool)
                .await?;
        }
    }
    Ok(keep_ids.len())
}

pub async fn search(pool: &SqlitePool, q: &str, limit: i64) -> anyhow::Result<Vec<LocalTrack>> {
    let like = format!("%{}%", q.trim());
    let rows = sqlx::query(
        "SELECT id, path, title, artist, album, duration_ms, ext FROM local_files
         WHERE title LIKE ?1 OR IFNULL(artist,'') LIKE ?1 OR path LIKE ?1
         ORDER BY title COLLATE NOCASE LIMIT ?2",
    )
    .bind(&like)
    .bind(limit.clamp(1, 100))
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| LocalTrack {
            id: r.get("id"),
            path: r.get("path"),
            title: r.get("title"),
            artist: r.get("artist"),
            album: r.get("album"),
            duration_ms: r.get("duration_ms"),
            ext: r.try_get::<String, _>("ext").unwrap_or_default(),
        })
        .collect())
}

pub async fn get(pool: &SqlitePool, id: &str) -> anyhow::Result<Option<LocalTrack>> {
    let row = sqlx::query(
        "SELECT id, path, title, artist, album, duration_ms, ext FROM local_files WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| LocalTrack {
        id: r.get("id"),
        path: r.get("path"),
        title: r.get("title"),
        artist: r.get("artist"),
        album: r.get("album"),
        duration_ms: r.get("duration_ms"),
        ext: r.try_get::<String, _>("ext").unwrap_or_default(),
    }))
}
