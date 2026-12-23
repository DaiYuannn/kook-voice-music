//! 响度归一化：首次播放时后台用 ffmpeg loudnorm 分析一次 LUFS/TruePeak 并缓存，
//! 播放时仅按增益乘样本（无额外运行时 DSP）。分析并发限制为 1。

use std::collections::HashSet;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;
use sqlx::{Row, SqlitePool};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::state::Track;

static ANALYZE_SEM: Semaphore = Semaphore::const_new(1);

fn inflight() -> &'static Mutex<HashSet<String>> {
    static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn cache_key(track: &Track, input: &str) -> String {
    match track.source_id.as_deref().filter(|s| !s.is_empty()) {
        Some(id) => format!("{}:{}", track.source, id),
        None => format!("local:{}", input),
    }
}

pub fn compute_gain(lufs: f32, true_peak: f32, target_lufs: f32) -> f32 {
    if !lufs.is_finite() || !true_peak.is_finite() {
        return 0.0;
    }
    let mut g = (target_lufs - lufs).clamp(-12.0, 12.0);
    if true_peak + g > -1.0 {
        g = (-1.0 - true_peak).min(g);
    }
    (g * 100.0).round() / 100.0
}

/// 查询已缓存的响度增益；没有则启动后台分析（返回 None，当前按 0dB 播放）。
pub async fn ensure_gain(
    db: &SqlitePool,
    track: &Track,
    input: &str,
    target_lufs: f32,
    ffmpeg_bin: &str,
) -> Option<f32> {
    let key = cache_key(track, input);
    let row = sqlx::query("SELECT lufs, true_peak FROM media_loudness WHERE cache_key = ?")
        .bind(&key)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    if let Some(r) = row {
        let lufs: f64 = r.try_get("lufs").unwrap_or(0.0);
        let tp: f64 = r.try_get("true_peak").unwrap_or(0.0);
        return Some(compute_gain(lufs as f32, tp as f32, target_lufs));
    }
    // 只分析本地文件/缓存文件；网络直播流跳过
    if !input.starts_with("http://") && !input.starts_with("https://") {
        spawn_analysis(db.clone(), key, input.to_string(), ffmpeg_bin.to_string());
    }
    None
}

pub fn spawn_analysis(db: SqlitePool, key: String, path: String, ffmpeg_bin: String) {
    {
        let mut g = match inflight().lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if !g.insert(key.clone()) {
            return;
        }
    }
    tokio::spawn(async move {
        let _permit = ANALYZE_SEM.acquire().await;
        let res = analyze(&ffmpeg_bin, &path).await;
        if let Ok((lufs, tp)) = res {
            let _ = sqlx::query(
                "INSERT INTO media_loudness (cache_key, lufs, true_peak, analyzed_at)
                 VALUES (?, ?, ?, ?)
                 ON CONFLICT(cache_key) DO UPDATE SET lufs=excluded.lufs, true_peak=excluded.true_peak, analyzed_at=excluded.analyzed_at",
            )
            .bind(&key)
            .bind(lufs as f64)
            .bind(tp as f64)
            .bind(crate::state::now_ms())
            .execute(&db)
            .await;
            tracing::info!(key = %key, lufs, true_peak = tp, "loudness analyzed");
        } else if let Err(e) = res {
            tracing::warn!(key = %key, error = %e, "loudness analyze failed");
        }
        if let Ok(mut g) = inflight().lock() {
            g.remove(&key);
        }
    });
}

async fn analyze(ffmpeg_bin: &str, path: &str) -> Result<(f32, f32), String> {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.arg("-hide_banner")
        .arg("-nostats")
        .arg("-nostdin")
        .arg("-threads")
        .arg("1")
        .arg("-i")
        .arg(path)
        .arg("-af")
        .arg("loudnorm=print_format=json")
        .arg("-f")
        .arg("null")
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let mut buf = Vec::new();
    let fut = async {
        let mut chunk = [0u8; 4096];
        loop {
            match stderr.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > 256 * 1024 {
                        break;
                    }
                }
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(90), fut).await;
    let _ = child.kill().await;
    let text = String::from_utf8_lossy(&buf);
    let (start, end) = match (text.rfind('{'), text.rfind('}')) {
        (Some(a), Some(b)) if b > a => (a, b),
        _ => return Err("no loudnorm json".into()),
    };
    let v: Value = serde_json::from_str(&text[start..=end]).map_err(|e| e.to_string())?;
    let lufs: f32 = v
        .get("input_i")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok())
        .ok_or("missing input_i")?;
    let tp: f32 = v
        .get("input_tp")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(-1.0);
    if !lufs.is_finite() || lufs <= -70.0 {
        return Err(format!("invalid lufs {lufs}"));
    }
    Ok((lufs, tp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_clamped_and_peak_safe() {
        assert_eq!(compute_gain(-22.0, -9.0, -16.0), 6.0);
        // 峰值保护：目标 +6dB 会让峰值超过 -1dBTP，只能 +2dB
        assert_eq!(compute_gain(-22.0, -3.0, -16.0), 2.0);
        assert_eq!(compute_gain(-6.0, -1.0, -16.0), -10.0);
        let g = compute_gain(-24.0, -0.5, -16.0);
        assert!(g <= -0.5 + 0.001);
    }

    #[tokio::test]
    async fn analyze_tone_file() {
        let ffmpeg = std::env::var("KOOK_MUSIC_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_string());
        let path = std::env::temp_dir().join(format!("km_tone_{}.wav", std::process::id()));
        let ok = Command::new(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
            .args(["-ar", "48000", "-ac", "2", "-y"])
            .arg(&path)
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            eprintln!("ffmpeg not available; skip analyze_tone_file");
            return;
        }
        let r = analyze(&ffmpeg, path.to_str().unwrap()).await;
        let _ = std::fs::remove_file(&path);
        let (lufs, tp) = r.expect("analyze tone");
        assert!(lufs < -10.0 && lufs > -40.0, "lufs={lufs}");
        assert!(tp.is_finite());
    }
}
