//! 在线音源缓存（B站 / 网易云 / QQ音乐）：音频下载到本地，默认上限 5GiB，
//! 超出按「最久未播（last_played_at 最旧）」淘汰；播放时优先命中缓存文件。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use sqlx::Row;
use tokio::io::AsyncWriteExt;

use crate::state::{now_ms, AppState};

const MAX_FILE_BYTES: u64 = 500 * 1024 * 1024;

/// 全进程共享一个下载用 HTTP Client（避免每次下载都新建连接池/加载证书）。
fn download_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .expect("cache http client")
    })
}

/// 单键下载锁：同一 source:id 并发 ensure_media 时只让一个去下载，其余等它完成再命中缓存。
async fn key_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap();
    if g.len() > 256 {
        g.retain(|_, v| Arc::strong_count(v) > 1);
    }
    g.entry(key.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

pub fn media_dir(st: &AppState) -> PathBuf {
    st.cfg.cache_dir.join("media")
}

fn sanitize(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn ext_for(kind: &str) -> &'static str {
    match kind {
        "netease" => "mp3",
        "qq_music" | "bilibili" => "m4a",
        _ => "bin",
    }
}

fn dir_usage(dir: &Path) -> (u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                files += 1;
                if let Ok(md) = e.metadata() {
                    bytes += md.len();
                }
            }
        }
    }
    (files, bytes)
}

pub async fn stats(st: &AppState) -> Value {
    let (files, bytes) = dir_usage(&media_dir(st));
    let db_bytes: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size),0) FROM media_cache")
        .fetch_one(&st.db)
        .await
        .unwrap_or(0);
    let (db_rows, oldest) = match sqlx::query(
        "SELECT COUNT(*) AS c, MIN(last_played_at) AS t FROM media_cache",
    )
    .fetch_one(&st.db)
    .await
    {
        Ok(r) => (
            r.try_get::<i64, _>("c").unwrap_or(0),
            r.try_get::<Option<i64>, _>("t").unwrap_or(None),
        ),
        Err(_) => (0, None),
    };
    json!({
        "dir": media_dir(st).to_string_lossy(),
        "files_on_disk": files,
        "disk_bytes": bytes,
        "entries": db_rows,
        "db_bytes": db_bytes,
        "max_bytes": st.cfg.cache_max_bytes,
        "oldest_last_played_at": oldest,
    })
}

/// 启动清理：删残留 .part / 隐藏临时文件；删除表里没有记录的无主文件；补跑一次限额淘汰。
pub async fn startup_sweep(st: &AppState) {
    let dir = media_dir(st);
    std::fs::create_dir_all(&dir).ok();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".part") || name.starts_with('.') {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    if let Ok(rows) = sqlx::query("SELECT path FROM media_cache").fetch_all(&st.db).await {
        let known: Vec<String> = rows.iter().map(|r| r.get::<String, _>("path")).collect();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path().to_string_lossy().to_string();
                if e.path().is_file() && !known.contains(&p) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    let n = enforce_limit(st).await;
    tracing::info!(evicted = n, "media cache startup sweep done");
}

pub async fn ensure_bilibili(st: &AppState, bvid: &str) -> Result<String, String> {
    ensure_media(st, "bilibili", bvid).await
}

/// 确保 kind/id 对应音源已缓存在本地，返回本地文件路径。命中则刷新 last_played_at。
pub async fn ensure_media(st: &AppState, kind: &str, id: &str) -> Result<String, String> {
    let dir = media_dir(st);
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建缓存目录失败: {e}"))?;
    let sid = sanitize(id);
    if sid.is_empty() {
        return Err("音源 id 非法".to_string());
    }
    let key = format!("{kind}:{id}");
    let path = dir.join(format!("{kind}-{sid}.{}", ext_for(kind)));
    let path_s = path.to_string_lossy().to_string();

    // 同一首歌并发请求时串行化（等前一个下载完直接命中缓存，避免重复下载）
    let gate = key_lock(&key).await;
    let _held = gate.lock().await;

    // 1) 命中缓存
    let exists_in_db = sqlx::query("SELECT 1 FROM media_cache WHERE id = ?")
        .bind(&key)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| format!("查询缓存失败: {e}"))?
        .is_some();
    if exists_in_db {
        if let Ok(md) = std::fs::metadata(&path) {
            if md.len() > 0 {
                let _ = sqlx::query("UPDATE media_cache SET last_played_at = ?, size = ? WHERE id = ?")
                    .bind(now_ms())
                    .bind(md.len() as i64)
                    .bind(&key)
                    .execute(&st.db)
                    .await;
                tracing::info!(key = %key, bytes = md.len(), "cache hit");
                return Ok(path_s);
            }
        }
        let _ = sqlx::query("DELETE FROM media_cache WHERE id = ?").bind(&key).execute(&st.db).await;
    }

    // 2) 未命中：实时取流 → 下载 → 原子落盘
    let (url, referer) = match kind {
        "bilibili" => crate::resolver::bilibili_stream(id).await?,
        "netease" => crate::resolver::netease_stream(&st.cfg, id).await?,
        "qq_music" => crate::resolver::qq_stream(&st.cfg, id).await?,
        _ => return Err(format!("不支持的音源类型: {kind}")),
    };
    let tmp = dir.join(format!(".{kind}-{sid}.part"));
    let size = match download(&url, &referer, &tmp).await {
        Ok(n) => n,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
    };
    std::fs::rename(&tmp, &path).map_err(|e| format!("落盘缓存失败: {e}"))?;
    if size == 0 {
        let _ = std::fs::remove_file(&path);
        return Err("下载到的音频为空".to_string());
    }
    let now = now_ms();
    sqlx::query(
        "INSERT INTO media_cache (id, path, size, cached_at, last_played_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET path=excluded.path, size=excluded.size, cached_at=excluded.cached_at, last_played_at=excluded.last_played_at",
    )
    .bind(&key)
    .bind(&path_s)
    .bind(size as i64)
    .bind(now)
    .bind(now)
    .execute(&st.db)
    .await
    .map_err(|e| format!("写缓存记录失败: {e}"))?;
    tracing::info!(key = %key, bytes = size, path = %path_s, "cached (download)");

    let evicted = enforce_limit(st).await;
    if evicted > 0 {
        tracing::info!(evicted, "cache limit enforced after download");
    }
    Ok(path_s)
}

async fn download(url: &str, referer: &str, dest: &Path) -> Result<u64, String> {
    let mut resp = download_client()
        .get(url)
        .header(reqwest::header::USER_AGENT, crate::resolver::BILI_UA)
        .header(reqwest::header::REFERER, referer)
        .send()
        .await
        .map_err(|e| format!("下载音频失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载音频失败 HTTP {}", resp.status()));
    }
    let mut f = tokio::fs::File::create(dest)
        .await
        .map_err(|e| format!("创建缓存文件失败: {e}"))?;
    let mut total: u64 = 0;
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("读取音频流失败: {e}"))? {
        total += chunk.len() as u64;
        if total > MAX_FILE_BYTES {
            return Err("音频文件超过 500MB 上限".to_string());
        }
        f.write_all(&chunk)
            .await
            .map_err(|e| format!("写入缓存文件失败: {e}"))?;
    }
    f.flush().await.ok();
    Ok(total)
}

/// 缓存总量超出上限时，按 last_played_at 从最久未播的开始删，直到 ≤ 上限。
pub async fn enforce_limit(st: &AppState) -> usize {
    let max = st.cfg.cache_max_bytes as i64;
    if max <= 0 {
        return 0;
    }
    enforce_limit_to(st, max).await
}

/// 按指定字节上限做 LRU 淘汰（也用于测试/运维接口）。
pub async fn enforce_limit_to(st: &AppState, max_bytes: i64) -> usize {
    let mut removed = 0usize;
    loop {
        let total: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size),0) FROM media_cache")
            .fetch_one(&st.db)
            .await
            .unwrap_or(0);
        if total <= max_bytes {
            break;
        }
        let row = sqlx::query(
            "SELECT id, path, size FROM media_cache ORDER BY last_played_at ASC, cached_at ASC LIMIT 1",
        )
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten();
        let Some(r) = row else { break };
        let id: String = r.get("id");
        let path: String = r.get("path");
        let size: i64 = r.get("size");
        let _ = tokio::fs::remove_file(&path).await;
        let _ = sqlx::query("DELETE FROM media_cache WHERE id = ?").bind(&id).execute(&st.db).await;
        tracing::info!(key = %id, size, "媒体缓存淘汰（最久未播）");
        removed += 1;
        if removed > 100_000 {
            break;
        }
    }
    removed
}


/// 清空全部媒体缓存（文件 + 记录）。空闲自动离开语音时调用：只保留歌曲元数据，下次播放重新拉取。
pub async fn purge_all(st: &AppState) -> (usize, u64) {
    let dir = media_dir(st);
    let (files, bytes) = dir_usage(&dir);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let _ = sqlx::query("DELETE FROM media_cache").execute(&st.db).await;
    if files > 0 {
        tracing::info!(files, bytes, "media cache purged (idle end)");
    }
    (files as usize, bytes)
}
