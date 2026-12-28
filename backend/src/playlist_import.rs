//! 外部歌单导入：网易云音乐 / QQ音乐 / 华为音乐（公开分享链接或歌单 ID）。
//! 只抓取歌单元数据（标题/歌手/专辑/封面/时长），不下载音频；华为音乐曲目在播放时按歌名+歌手匹配网易云/QQ音源。

use std::time::Duration;

use serde_json::{json, Value};

use crate::config::Config;
use crate::state::{now_ms, TrackRef};

const MAX_IMPORT: usize = 300;

#[derive(Debug)]
pub struct ImportedPlaylist {
    pub platform: String,
    pub name: String,
    pub items: Vec<TrackRef>,
    pub total: usize,
    pub skipped: usize,
    pub truncated: bool,
}

fn client() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::limited(6))
            .build()
            .expect("playlist import client")
    })
}

fn extract_url(input: &str) -> Option<String> {
    let lower = input.to_ascii_lowercase();
    let idx = lower.find("http://").or_else(|| lower.find("https://"))?;
    let rest = &input[idx..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '，' | '。'))
        .unwrap_or(rest.len());
    let u = rest[..end].trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ')' | ']'));
    if u.is_empty() { None } else { Some(u.to_string()) }
}

fn find_param(url: &str, keys: &[&str]) -> Option<String> {
    for key in keys {
        let pat = format!("{}=", key);
        let mut from = 0usize;
        while let Some(rel) = url[from..].find(&pat) {
            let pos = from + rel;
            // 前面必须是 ? & # 或 / 以免匹配到 xxid=
            if pos > 0 {
                let prev = url[..pos].chars().last().unwrap_or(' ');
                if !matches!(prev, '?' | '&' | '#' | '/') {
                    from = pos + pat.len();
                    continue;
                }
            }
            let rest = &url[pos + pat.len()..];
            let end = rest
                .find(|c: char| matches!(c, '&' | '#' | '?' | '/' | ' ' | '"' | '\''))
                .unwrap_or(rest.len());
            let v = rest[..end].trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
            from = pos + pat.len();
        }
    }
    None
}

fn find_after(url: &str, marker: &str) -> Option<String> {
    let pos = url.find(marker)?;
    let rest = &url[pos + marker.len()..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(rest.len());
    if end == 0 {
        None
    } else {
        Some(rest[..end].to_string())
    }
}

fn looks_like_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn clean_input(raw: &str) -> String {
    let t = raw.trim();
    extract_url(t).unwrap_or_else(|| t.to_string())
}

fn decode_html(s: &str) -> String {
    // 处理常见命名实体与数字实体（QQ 歌单名/歌名里常见 &#128141;）
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let mut buf = String::new();
        let mut closed = false;
        while let Some(&n) = chars.peek() {
            chars.next();
            if n == ';' {
                closed = true;
                break;
            }
            if buf.len() > 12 || n == '&' {
                break;
            }
            buf.push(n);
        }
        if !closed {
            out.push('&');
            out.push_str(&buf);
            continue;
        }
        let decoded = if let Some(hex) = buf.strip_prefix("#x").or_else(|| buf.strip_prefix("#X")) {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else if let Some(dec) = buf.strip_prefix('#') {
            dec.parse::<u32>().ok().and_then(char::from_u32)
        } else {
            match buf.as_str() {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some(' '),
                _ => None,
            }
        };
        if let Some(ch) = decoded {
            out.push(ch);
        } else {
            out.push('&');
            out.push_str(&buf);
            out.push(';');
        }
    }
    out
}

fn as_i64(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn https_cover(u: &str) -> String {
    if let Some(rest) = u.strip_prefix("http://") {
        format!("https://{rest}")
    } else if u.starts_with("//") {
        format!("https:{}", u)
    } else {
        u.to_string()
    }
}

fn join_names(v: Option<&Value>) -> Option<String> {
    let arr = v?.as_array()?;
    let names: Vec<String> = arr
        .iter()
        .filter_map(|x| x.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .filter(|s| !s.is_empty())
        .collect();
    if names.is_empty() { None } else { Some(names.join(" / ")) }
}

fn mk_ref(source: &str, source_id: &str, title: &str, artist: Option<String>, album: Option<String>, cover: Option<String>, duration_ms: Option<i64>) -> TrackRef {
    TrackRef {
        source: source.to_string(),
        source_id: Some(source_id.to_string()),
        title: title.trim().to_string(),
        artist,
        album,
        cover_url: cover,
        duration_ms,
        count: 1,
    }
}

// ---------------------------------------------------------------- 网易云

fn netease_id(input: &str) -> Result<String, String> {
    let s = clean_input(input);
    if s.starts_with("http") {
        if let Some(id) = find_param(&s, &["id"]) {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return Ok(id);
            }
        }
        if let Some(id) = find_after(&s, "/playlist/") {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return Ok(id);
            }
        }
        return Err("无法从网易云链接识别歌单 id（示例：https://music.163.com/playlist?id=3778678）".into());
    }
    if looks_like_id(&s) && s.chars().all(|c| c.is_ascii_digit()) {
        Ok(s)
    } else {
        Err("请输入网易云歌单分享链接或纯数字歌单 ID".into())
    }
}

async fn import_netease(cfg: &Config, input: &str) -> Result<ImportedPlaylist, String> {
    let id = netease_id(input)?;
    let url = format!(
        "https://music.163.com/api/v6/playlist/detail?id={}&n=1000&s=8",
        id
    );
    let mut req = client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, crate::resolver::NETEAST_UA)
        .header(reqwest::header::REFERER, crate::resolver::NETEAST_REFERER);
    let logged_in = crate::accounts::cookie_header(cfg, "netease").is_some();
    if let Some(cookie) = crate::accounts::cookie_header(cfg, "netease") {
        req = req.header(reqwest::header::COOKIE, cookie);
    }
    let v: Value = req
        .send()
        .await
        .map_err(|e| format!("网易云歌单请求失败: {e}"))?
        .json()
        .await
        .map_err(|e| format!("网易云歌单响应异常: {e}"))?;
    if v.get("code").and_then(|x| x.as_i64()).unwrap_or(200) != 200 {
        return Err(format!("网易云歌单接口返回 code={}", v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1)));
    }
    let pl = v.get("playlist").ok_or_else(|| "网易云歌单不存在或不可访问".to_string())?;
    let name = pl.get("name").and_then(|x| x.as_str()).unwrap_or("网易云歌单").to_string();
    let total = as_i64(pl.get("trackCount")).unwrap_or(0).max(0) as usize;
    let tracks = pl.get("tracks").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let mut items = Vec::new();
    let mut skipped = 0usize;
    for s in tracks.iter() {
        if items.len() >= MAX_IMPORT {
            break;
        }
        let Some(sid) = s.get("id").and_then(|x| x.as_i64()).map(|x| x.to_string()) else { continue };
        let title = s.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let fee = as_i64(s.get("fee")).unwrap_or(0);
        if !logged_in && matches!(fee, 1 | 4) {
            skipped += 1;
            continue;
        }
        let artist = join_names(s.get("ar").or_else(|| s.get("artists")));
        let album = s.pointer("/al/name").or_else(|| s.pointer("/album/name")).and_then(|x| x.as_str()).map(|x| x.to_string());
        let cover = s
            .pointer("/al/picUrl")
            .or_else(|| s.pointer("/album/picUrl"))
            .and_then(|x| x.as_str())
            .filter(|u| !u.is_empty())
            .map(https_cover);
        let duration = as_i64(s.get("dt")).or_else(|| as_i64(s.get("duration")));
        items.push(mk_ref("netease", &sid, &title, artist, album, cover, duration));
    }
    let truncated = items.len() >= MAX_IMPORT && total > MAX_IMPORT;
    Ok(ImportedPlaylist {
        platform: "netease".into(),
        name,
        total,
        skipped,
        truncated,
        items,
    })
}

// ---------------------------------------------------------------- QQ音乐

fn qq_id(input: &str) -> Result<String, String> {
    let s = clean_input(input);
    if s.starts_with("http") {
        if let Some(id) = find_param(&s, &["disstid", "id", "dissid"]) {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return Ok(id);
            }
        }
        if let Some(id) = find_after(&s, "/playlist/") {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return Ok(id);
            }
        }
        if let Some(id) = find_after(&s, "/taoge/") {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return Ok(id);
            }
        }
        return Err("无法从 QQ 音乐链接识别歌单 id（示例：https://y.qq.com/n/ryqq/playlist/7001048679）".into());
    }
    if looks_like_id(&s) && s.chars().all(|c| c.is_ascii_digit()) {
        Ok(s)
    } else {
        Err("请输入 QQ 音乐歌单分享链接或纯数字歌单 ID".into())
    }
}

async fn import_qq(cfg: &Config, input: &str) -> Result<ImportedPlaylist, String> {
    let id = qq_id(input)?;
    let url = format!(
        "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?type=1&json=1&utf8=1&onlysong=0&disstid={}&format=json&inCharset=utf8&outCharset=utf-8",
        id
    );
    let logged_in = crate::accounts::cookie_header(cfg, "qq").is_some();
    let mut req = client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, crate::resolver::QQ_UA)
        .header(reqwest::header::REFERER, crate::resolver::QQ_REFERER);
    if let Some(cookie) = crate::accounts::cookie_header(cfg, "qq") {
        req = req.header(reqwest::header::COOKIE, cookie);
    }
    let txt = req
        .send()
        .await
        .map_err(|e| format!("QQ音乐歌单请求失败: {e}"))?
        .text()
        .await
        .map_err(|e| format!("QQ音乐歌单响应异常: {e}"))?;
    let v: Value = serde_json::from_str(txt.trim()).map_err(|e| format!("QQ音乐歌单返回非 JSON: {e}"))?;
    let cd = v
        .pointer("/cdlist/0")
        .ok_or_else(|| "QQ音乐歌单不存在、已删除或未公开".to_string())?;
    let name = decode_html(cd.get("dissname").and_then(|x| x.as_str()).unwrap_or("QQ音乐歌单"));
    let total = as_i64(cd.get("songnum")).unwrap_or(0).max(0) as usize;
    let list = cd.get("songlist").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let mut items = Vec::new();
    let mut skipped = 0usize;
    for s in list.iter() {
        if items.len() >= MAX_IMPORT {
            break;
        }
        let Some(mid) = s.get("songmid").and_then(|x| x.as_str()).filter(|x| !x.is_empty()) else { continue };
        let title = decode_html(s.get("songname").and_then(|x| x.as_str()).unwrap_or("").trim());
        if title.is_empty() {
            continue;
        }
        let pay = as_i64(s.get("pay")).unwrap_or(0);
        if !logged_in && pay == 1 {
            skipped += 1;
            continue;
        }
        let artist = join_names(s.get("singer"));
        let album = s.get("albumname").and_then(|x| x.as_str()).map(|x| decode_html(x)).filter(|x| !x.is_empty());
        let cover = s
            .get("albummid")
            .and_then(|x| x.as_str())
            .filter(|m| !m.is_empty())
            .map(|m| format!("https://y.qq.com/music/photo_new/T002R300x300M000{m}.jpg"));
        let duration = as_i64(s.get("interval")).map(|sec| sec.saturating_mul(1000));
        items.push(mk_ref("qq_music", mid, &title, artist, album, cover, duration));
    }
    let truncated = items.len() >= MAX_IMPORT && total > MAX_IMPORT;
    Ok(ImportedPlaylist {
        platform: "qq_music".into(),
        name,
        total,
        skipped,
        truncated,
        items,
    })
}

// ---------------------------------------------------------------- 华为音乐

async fn huawei_id(cfg: &Config, input: &str) -> Result<String, String> {
    let _ = cfg;
    let raw = clean_input(input);
    if !raw.starts_with("http") {
        if looks_like_id(&raw) {
            return Ok(raw);
        }
        return Err("请输入华为音乐歌单分享链接或歌单 ID".into());
    }
    let mut url = raw.clone();
    let mut html = String::new();
    // 短链（url.cloud.huawei.com）跟随后取最终地址；普通分享页也读一次 HTML 兜底提取
    let needs_fetch = url.contains("url.cloud.huawei.com") || !url.contains("musicshare") && !url.contains("portal-");
    if needs_fetch || find_param(&url, &["id", "listid"]).is_none() {
        if let Ok(resp) = client().get(&url).header(reqwest::header::USER_AGENT, "Mozilla/5.0 (Linux; Android 13)").send().await {
            url = resp.url().to_string();
            if let Ok(t) = resp.text().await {
                html = t;
            }
        }
    }
    for candidate in [&url, &html] {
        if let Some(id) = find_param(candidate, &["id", "listid"]) {
            if id.len() >= 4 {
                return Ok(id);
            }
        }
    }
    if let Some(id) = find_after(&url, "/playlist/") {
        return Ok(id);
    }
    Err("无法从华为音乐链接识别歌单 id；请确认是公开歌单分享链接（#/musicshare/4?id=... 或短链）".into())
}

fn huawei_duration(info: &Value) -> Option<i64> {
    let ex = info
        .get("contentExInfo")
        .and_then(|x| x.as_str())
        .and_then(|s| serde_json::from_str::<Value>(s).ok())?;
    if let Some(files) = ex.get("completeFileInfos").and_then(|x| x.as_object()) {
        for f in files.values() {
            if let Some(d) = as_i64(f.get("duration")) {
                if d > 0 {
                    return Some(d * 1000);
                }
            }
        }
    }
    None
}

async fn import_huawei(cfg: &Config, input: &str) -> Result<ImportedPlaylist, String> {
    let id = huawei_id(cfg, input).await?;
    let api = "https://portal-drcn.music.dbankcloud.cn/music-operation-service/v2/service/musiclist/detail/bymusiclistid";
    let mut items: Vec<TrackRef> = Vec::new();
    let mut name = String::new();
    let mut total = 0usize;
    let mut start = 0usize;
    for page in 0..30 {
        let body = json!({ "musicListID": id, "start": start, "limit": 20 });
        let v: Value = client()
            .post(api)
            .header(reqwest::header::USER_AGENT, "Mozilla/5.0 (Linux; Android 13)")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("华为音乐歌单请求失败: {e}"))?
            .json()
            .await
            .map_err(|e| format!("华为音乐歌单响应异常: {e}"))?;
        let code = v.pointer("/result/resultCode").and_then(|x| x.as_str()).unwrap_or("");
        if code != "000000" {
            if page == 0 {
                return Err(format!("华为音乐歌单不存在或未公开（{}）", v.pointer("/result/resultMessage").and_then(|x| x.as_str()).unwrap_or(code)));
            }
            break;
        }
        let Some(ex) = v.get("musicListInfoEx") else { break };
        if page == 0 {
            if let Some(md) = ex.get("musicListDetail") {
                name = md.get("contentName").and_then(|x| x.as_str()).unwrap_or("").to_string();
                total = as_i64(md.get("totalCount")).unwrap_or(0).max(0) as usize;
            }
            if name.is_empty() {
                name = "华为音乐歌单".into();
            }
        }
        let songs = ex.get("songSimpleInfos").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        if songs.is_empty() {
            break;
        }
        let got = songs.len();
        for s in songs.iter() {
            if items.len() >= MAX_IMPORT {
                break;
            }
            let Some(cid) = s.get("contentID").and_then(|x| x.as_str()).map(str::to_string) else { continue };
            let title = s.get("contentName").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if cid.is_empty() || title.is_empty() || s.get("contentType").and_then(|x| x.as_str()) == Some("0") {
                continue;
            }
            let artist = s.get("artistName").and_then(|x| x.as_str()).map(|x| x.to_string()).filter(|x| !x.trim().is_empty());
            let album = s.get("albumName").and_then(|x| x.as_str()).map(|x| x.to_string()).filter(|x| !x.trim().is_empty());
            let cover = s
                .pointer("/picture/smallImgURL")
                .or_else(|| s.pointer("/picture/middleImgURL"))
                .or_else(|| s.pointer("/picture/bigImgURL"))
                .and_then(|x| x.as_str())
                .filter(|u| !u.is_empty())
                .map(https_cover);
            let duration = huawei_duration(s);
            items.push(mk_ref("huawei", &cid, &title, artist, album, cover, duration));
        }
        start += got;
        if items.len() >= MAX_IMPORT || (total > 0 && start >= total) || got == 0 {
            break;
        }
        if got < 20 && total == 0 {
            break;
        }
    }
    if items.is_empty() {
        return Err("华为音乐歌单为空或未获取到歌曲".into());
    }
    let truncated = items.len() >= MAX_IMPORT && total > MAX_IMPORT;
    Ok(ImportedPlaylist {
        platform: "huawei".into(),
        name,
        total,
        skipped: 0,
        truncated,
        items,
    })
}

// ---------------------------------------------------------------- 入口

pub async fn import_playlist(cfg: &Config, platform: &str, input: &str) -> Result<ImportedPlaylist, String> {
    let p = platform.trim().to_ascii_lowercase();
    let res = match p.as_str() {
        "netease" | "wy" | "163" | "网易云" => import_netease(cfg, input).await,
        "qq" | "qq_music" | "qqmusic" | "qq音乐" => import_qq(cfg, input).await,
        "huawei" | "huawei_music" | "hw" | "华为" | "华为音乐" => import_huawei(cfg, input).await,
        _ => Err("不支持的导入平台（可选：netease / qq_music / huawei）".into()),
    }?;
    if res.items.is_empty() {
        return Err("歌单为空或没有可导入的歌曲".into());
    }
    Ok(res)
}

pub fn default_import_name(platform: &str) -> &'static str {
    match platform {
        "netease" => "网易云歌单",
        "qq_music" | "qq" => "QQ音乐歌单",
        "huawei" => "华为音乐歌单",
        _ => "导入歌单",
    }
}

/// 让编译器/调用方方便地拿到导入时间戳（测试/日志用）
pub fn import_ts() -> i64 { now_ms() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_links_and_html() {
        assert_eq!(netease_id("分享歌单 https://music.163.com/playlist?id=3778678&userid=1 来自网易云").unwrap(), "3778678");
        assert_eq!(netease_id("https://music.163.com/#/playlist?id=123456").unwrap(), "123456");
        assert_eq!(qq_id("https://y.qq.com/n/ryqq/playlist/7001048679").unwrap(), "7001048679");
        assert_eq!(qq_id("https://i.y.qq.com/n2/m/share/details/taoge.html?id=7382626305").unwrap(), "7382626305");
        assert_eq!(decode_html("浅&#128141; 蓝 &amp; test"), "浅💍 蓝 & test");
        assert!(!looks_like_id(""));
        assert_eq!(find_after("https://x/playlist/abc123?x=1", "/playlist/").unwrap(), "abc123");
    }

    #[test]
    fn huawei_url_id() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cfg = Config::from_env();
        rt.block_on(async {
            let id = huawei_id(&cfg, "https://portal-drcn.music.dbankcloud.cn/music-apph5-service/h5/index.html#/musicshare/4?id=OqsyPlZ9qWO0pHDHE").await.unwrap();
            assert_eq!(id, "OqsyPlZ9qWO0pHDHE");
        });
    }
}
