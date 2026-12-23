//! LRC 歌词：按需抓取网易云 / QQ 音乐歌词，解析并缓存到 SQLite（7 天 TTL），失败静默降级。

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use sqlx::Row;

use crate::state::{now_ms, AppState};

#[derive(Clone, Debug, Serialize)]
pub struct LyricLine {
    pub t: i64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tr: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LyricsPayload {
    pub supported: bool,
    pub source: String,
    pub source_id: String,
    pub plain: bool,
    pub lines: Vec<LyricLine>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn client() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
            .expect("lyrics client")
    })
}

fn decode_entities(s: &str) -> String {
    s.replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&#58;", ":")
        .replace("&#45;", "-")
        .replace("&#46;", ".")
        .replace("&#40;", "(")
        .replace("&#41;", ")")
        .replace("&#32;", " ")
}

fn parse_lrc(raw: &str) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for line in raw.lines() {
        let mut rest = line.trim_start();
        let mut times: Vec<i64> = Vec::new();
        loop {
            if !rest.starts_with('[') {
                break;
            }
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some((mm, ss)) = tag.split_once(':') {
                let mmv: Option<i64> = mm.trim().parse().ok();
                let ss_clean = ss.trim();
                let (sec, frac) = match ss_clean.split_once('.') {
                    Some((a, b)) => (a.parse::<i64>().ok(), Some(b)),
                    None => (ss_clean.parse::<i64>().ok(), None),
                };
                if let (Some(mm), Some(sec)) = (mmv, sec) {
                    let ms = match frac {
                        Some(f) => {
                            let digits: String = f.chars().filter(|c| c.is_ascii_digit()).collect();
                            let mut v: i64 = digits.parse().unwrap_or(0);
                            for _ in digits.len()..3 {
                                v *= 10;
                            }
                            if digits.len() > 3 {
                                v /= 10i64.pow((digits.len() - 3) as u32);
                            }
                            v
                        }
                        None => 0,
                    };
                    times.push(mm * 60_000 + sec * 1000 + ms);
                }
            }
            rest = &rest[end + 1..];
        }
        if times.is_empty() {
            continue;
        }
        let text = rest.trim().to_string();
        for t in times {
            out.push((t, text.clone()));
        }
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

pub fn build_lines(lrc: &str, trans: &str) -> (Vec<LyricLine>, bool, String) {
    let main = parse_lrc(lrc);
    if main.is_empty() {
        // 没有时间戳：按纯文本返回
        let text: String = lrc
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("[ti:") && !l.starts_with("[ar:"))
            .collect::<Vec<_>>()
            .join("\n");
        return (Vec::new(), true, text);
    }
    let trs = parse_lrc(trans);
    let mut map = BTreeMap::<i64, String>::new();
    for (t, text) in main {
        if text.is_empty() {
            continue;
        }
        map.entry(t).and_modify(|s| {
            if !s.is_empty() && !text.is_empty() {
                s.push('\n');
                s.push_str(&text);
            }
        }).or_insert(text);
    }
    let lines = map
        .into_iter()
        .map(|(t, text)| {
            let tr = trs
                .iter()
                .filter(|(tt, s)| (*tt - t).abs() <= 30 && !s.is_empty())
                .map(|(_, s)| s.clone())
                .next();
            LyricLine { t, text, tr }
        })
        .collect();
    (lines, false, String::new())
}

async fn fetch_remote(source: &str, source_id: &str) -> Result<(String, String), String> {
    match source {
        "netease" => {
            let url = format!(
                "https://music.163.com/api/song/lyric?id={}&lv=1&tv=1",
                urlencoding(source_id)
            );
            let v: Value = client()
                .get(url)
                .header(reqwest::header::USER_AGENT, crate::resolver::NETEAST_UA)
                .header(reqwest::header::REFERER, crate::resolver::NETEAST_REFERER)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let lrc = v.pointer("/lrc/lyric").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let tr = v.pointer("/tlyric/lyric").and_then(|x| x.as_str()).unwrap_or("").to_string();
            Ok((lrc, tr))
        }
        "qq_music" => {
            let url = format!(
                "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={}&format=json&nobase64=1",
                urlencoding(source_id)
            );
            let resp = client()
                .get(url)
                .header(reqwest::header::USER_AGENT, crate::resolver::QQ_UA)
                .header(reqwest::header::REFERER, crate::resolver::QQ_REFERER)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let text = resp.text().await.map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&text).map_err(|_| "QQ歌词非JSON".to_string())?;
            let lrc = decode_entities(v.get("lyric").and_then(|x| x.as_str()).unwrap_or(""));
            let tr = decode_entities(v.get("trans").and_then(|x| x.as_str()).unwrap_or(""));
            Ok((lrc, tr))
        }
        _ => Err("该来源暂不支持歌词".into()),
    }
}

fn urlencoding(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
                c.to_string()
            } else {
                c.to_string()
                    .as_bytes()
                    .iter()
                    .map(|b| format!("%{:02X}", b))
                    .collect()
            }
        })
        .collect()
}

pub async fn get(st: &AppState, source: &str, source_id: &str) -> LyricsPayload {
    let base = LyricsPayload {
        supported: matches!(source, "netease" | "qq_music"),
        source: source.to_string(),
        source_id: source_id.to_string(),
        plain: false,
        lines: Vec::new(),
        text: String::new(),
        message: None,
    };
    if !base.supported || source_id.trim().is_empty() {
        return LyricsPayload {
            message: Some("该来源暂不支持歌词".into()),
            ..base
        };
    }
    let source_id = source_id.trim();
    let ttl = 7 * 24 * 3600 * 1000i64;
    let cached = sqlx::query("SELECT raw, translation, fetched_at FROM lyrics WHERE source = ? AND source_id = ?")
        .bind(source)
        .bind(source_id)
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten();
    let mut raw: Option<String> = None;
    let mut tr: Option<String> = None;
    if let Some(r) = &cached {
        let fetched: i64 = r.try_get("fetched_at").unwrap_or(0);
        if now_ms() - fetched <= ttl {
            raw = r.try_get::<Option<String>, _>("raw").unwrap_or(None);
            tr = r.try_get::<Option<String>, _>("translation").unwrap_or(None);
        }
    }
    if raw.is_none() {
        match fetch_remote(source, source_id).await {
            Ok((r, t)) => {
                raw = Some(r.clone());
                tr = Some(t.clone());
                let _ = sqlx::query(
                    "INSERT INTO lyrics (source, source_id, raw, translation, fetched_at) VALUES (?, ?, ?, ?, ?)
                     ON CONFLICT(source, source_id) DO UPDATE SET raw=excluded.raw, translation=excluded.translation, fetched_at=excluded.fetched_at",
                )
                .bind(source)
                .bind(source_id)
                .bind(&r)
                .bind(&t)
                .bind(now_ms())
                .execute(&st.db)
                .await;
            }
            Err(e) => {
                if let Some(r) = &cached {
                    // 远程失败时退回旧缓存
                    raw = r.try_get::<Option<String>, _>("raw").unwrap_or(None);
                    tr = r.try_get::<Option<String>, _>("translation").unwrap_or(None);
                    if raw.is_none() {
                        return LyricsPayload { message: Some(e), ..base };
                    }
                } else {
                    return LyricsPayload { message: Some(e), ..base };
                }
            }
        }
    }
    let raw_s = raw.unwrap_or_default();
    let tr_s = tr.unwrap_or_default();
    let (lines, plain, text) = build_lines(&raw_s, &tr_s);
    let message = if lines.is_empty() && text.is_empty() {
        Some("暂无歌词".to_string())
    } else {
        None
    };
    LyricsPayload { lines, plain, text, message, ..base }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_multi_timestamp_and_translation() {
        let lrc = "[ti:x]\n[00:01.00][00:05.50]Hello\n[00:03.20]World\n";
        let tr = "[00:01.00]你好\n[00:03.20]世界\n";
        let (lines, plain, text) = build_lines(lrc, tr);
        assert!(!plain && text.is_empty());
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].t, 1000);
        assert_eq!(lines[0].text, "Hello");
        assert_eq!(lines[0].tr.as_deref(), Some("你好"));
        assert_eq!(lines[2].t, 5500);
        let (lines2, plain2, text2) = build_lines("just plain\nlyric", "");
        assert!(lines2.is_empty() && plain2);
        assert_eq!(text2, "just plain\nlyric");
    }
}
