//! Bilibili 解析：走公开 Web API（view + playurl）+ 动态指纹(buvid3/buvid4)，
//! 不抓 HTML 页面（机房 IP 抓页面会被 412 风控，而 API + 指纹实测可用）。
//! 只处理公开可访问的视频；付费/会员/DRM 内容不绕过。

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rand::distributions::Alphanumeric;
use rand::Rng;
use serde::Serialize;
use serde_json::{json, Value};

use crate::config::Config;
use crate::state::{now_ms, ResolvedMedia};

pub const NETEAST_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const NETEAST_REFERER: &str = "https://music.163.com/";
pub const QQ_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const QQ_REFERER: &str = "https://y.qq.com/";

pub const BILI_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const BILI_REFERER: &str = "https://www.bilibili.com/";

pub fn random_token(len: usize) -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(len)
        .map(char::from)
        .collect()
}

fn http_client(redirect: bool) -> &'static reqwest::Client {
    static NO_REDIR: OnceLock<reqwest::Client> = OnceLock::new();
    static WITH_REDIR: OnceLock<reqwest::Client> = OnceLock::new();
    if redirect {
        WITH_REDIR.get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::limited(4))
                .build()
                .expect("http client")
        })
    } else {
        NO_REDIR.get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .build()
                .expect("http client")
        })
    }
}

// ---------------------------------------------------------------- fingerprint

static FINGERPRINT: OnceLock<Mutex<Option<(String, String)>>> = OnceLock::new();

fn fp_cell() -> &'static Mutex<Option<(String, String)>> {
    FINGERPRINT.get_or_init(|| Mutex::new(None))
}

async fn fingerprint() -> Result<(String, String), String> {
    if let Some(v) = fp_cell().lock().unwrap().clone() {
        return Ok(v);
    }
    let resp = http_client(false)
        .get("https://api.bilibili.com/x/frontend/finger/spi")
        .header(reqwest::header::USER_AGENT, BILI_UA)
        .header(reqwest::header::REFERER, BILI_REFERER)
        .send()
        .await
        .map_err(|e| format!("获取 B站指纹失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("B站指纹响应异常: {e}"))?;
    let b3 = v.pointer("/data/b_3").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let b4 = v.pointer("/data/b_4").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if b3.is_empty() {
        return Err(format!("B站指纹接口返回异常: {}", v));
    }
    let pair = (b3, b4);
    *fp_cell().lock().unwrap() = Some(pair.clone());
    Ok(pair)
}

async fn bili_get_json(url: &str) -> Result<Value, String> {
    let (b3, b4) = fingerprint().await?;
    let cookie = format!("buvid3={b3}; buvid4={b4}");
    let resp = http_client(false)
        .get(url)
        .header(reqwest::header::USER_AGENT, BILI_UA)
        .header(reqwest::header::REFERER, BILI_REFERER)
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .map_err(|e| format!("B站接口请求失败: {e}"))?;
    let status = resp.status();
    let v: Value = resp
        .json()
        .await
        .map_err(|e| format!("B站接口响应非 JSON (HTTP {status}): {e}"))?;
    Ok(v)
}

// ---------------------------------------------------------------- url / bvid

pub fn classify(url: &str) -> Option<&'static str> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("bilibili.com") || lower.contains("b23.tv") || lower.contains("bilibili.tv") {
        return Some("bilibili");
    }
    None
}

/// 从文本/链接里找 BV 号（BV + 10 位字母数字）
pub fn extract_bvid(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut i = 0;
    while i + 12 <= bytes.len() {
        if &bytes[i..i + 2] == b"BV" {
            let rest = &input[i + 2..];
            let ok_len = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .count()
                .min(10);
            if ok_len == 10 {
                let candidate = &input[i..i + 12];
                return Some(candidate.to_string());
            }
        }
        i += 1;
    }
    None
}

/// b23.tv 短链跟随重定向取最终地址
async fn expand_url(input: &str) -> String {
    if input.contains("b23.tv") {
        let resp = http_client(true)
            .get(input)
            .header(reqwest::header::USER_AGENT, BILI_UA)
            .send()
            .await;
        if let Ok(r) = resp {
            return r.url().to_string();
        }
    }
    input.to_string()
}

// ---------------------------------------------------------------- resolve

#[derive(Clone, Debug)]
pub struct VideoInfo {
    pub bvid: String,
    pub aid: i64,
    pub cid: i64,
    pub title: String,
    pub owner: Option<String>,
    pub cover: Option<String>,
    pub duration_ms: Option<i64>,
}

async fn video_info(bvid: &str) -> Result<VideoInfo, String> {
    let v = bili_get_json(&format!(
        "https://api.bilibili.com/x/web-interface/view?bvid={bvid}"
    ))
    .await?;
    let code = v.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
        return Err(format!("B站返回 code={code}: {msg}（视频不存在/已下架/需要登录）"));
    }
    let d = v.get("data").ok_or_else(|| "B站响应缺少 data".to_string())?;
    Ok(VideoInfo {
        bvid: d.get("bvid").and_then(|x| x.as_str()).unwrap_or(bvid).to_string(),
        aid: d.get("aid").and_then(|x| x.as_i64()).unwrap_or(0),
        cid: d.get("cid").and_then(|x| x.as_i64()).unwrap_or(0),
        title: d.get("title").and_then(|x| x.as_str()).unwrap_or("（未知标题）").to_string(),
        owner: d.pointer("/owner/name").and_then(|x| x.as_str()).map(|s| s.to_string()),
        cover: d.get("pic").and_then(|x| x.as_str()).map(|s| s.replace("http://", "https://")),
        duration_ms: d.get("duration").and_then(|x| x.as_i64()).map(|s| s * 1000),
    })
}

/// 解析用户粘贴的 B站 链接/BV号 → 元数据（用于前端卡片与队列）。
pub async fn resolve(_cfg: &Config, input: &str) -> Result<ResolvedMedia, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("链接无效".to_string());
    }
    let expanded = expand_url(trimmed).await;
    if classify(&expanded).is_none() && !trimmed.to_ascii_uppercase().starts_with("BV") {
        return Err("暂不支持该网站（目前仅支持 B站 视频链接 / BV 号）".to_string());
    }
    let bvid = extract_bvid(&expanded)
        .or_else(|| extract_bvid(trimmed))
        .ok_or_else(|| "没有在链接里找到 BV 号（需要形如 https://www.bilibili.com/video/BV1xx… 或直接发 BV 号）".to_string())?;
    let info = video_info(&bvid).await?;
    Ok(ResolvedMedia {
        token: random_token(24),
        source: "bilibili".into(),
        source_id: Some(info.bvid.clone()),
        title: info.title.clone(),
        artist: info.owner.clone(),
        duration_ms: info.duration_ms,
        cover_url: info.cover.clone(),
        webpage_url: format!("https://www.bilibili.com/video/{}", info.bvid),
        broadcast_allowed: true,
        note: None,
        created_at: now_ms(),
    })
}

/// 播放时实时取最高码率音频流（m4s/DASH AAC），返回 (url, referer)。
pub async fn bilibili_stream(bvid: &str) -> Result<(String, String), String> {
    let info = video_info(bvid).await?;
    let v = bili_get_json(&format!(
        "https://api.bilibili.com/x/player/playurl?bvid={}&cid={}&fnval=16&fourk=1",
        info.bvid, info.cid
    ))
    .await?;
    let code = v.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
        return Err(format!("B站 playurl code={code}: {msg}"));
    }
    let audios = v
        .pointer("/data/dash/audio")
        .and_then(|a| a.as_array())
        .ok_or_else(|| "没有可用音频流（可能需要登录/大会员/版权限制）".to_string())?;
    let best = audios
        .iter()
        .max_by_key(|a| a.get("bandwidth").and_then(|x| x.as_i64()).unwrap_or(0))
        .ok_or_else(|| "音频流列表为空".to_string())?;
    let url = best
        .get("baseUrl")
        .or_else(|| best.get("base_url"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| "音频流缺少地址".to_string())?;
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("音频流地址异常".to_string());
    }
    // URL 来自 B站 playurl API 响应（非用户输入）；仅做本地/内网地址的兜底拒绝，
    // B站的 PCDN 边缘域名（如 *.edge.*.cn）是随机域名，不能按固定后缀白名单限制。
    let host = url
        .split("://")
        .nth(1)
        .and_then(|s| s.split('/').next())
        .and_then(|s| s.split(':').next())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bad = host.is_empty()
        || host == "localhost"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host.starts_with("172.16.")
        || !(host.contains('.'));
    if bad {
        return Err(format!("音频流地址异常: {host}"));
    }
    Ok((url.to_string(), BILI_REFERER.to_string()))
}

// ---------------------------------------------------------------- 网易云 / QQ 音乐（免登录）

#[derive(Clone, Debug, Serialize)]
pub struct SearchItem {
    pub source: String,
    pub source_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub cover_url: Option<String>,
    /// 网易云 fee=1/4（会员/付费专辑）→ 免登录不可播
    pub vip: bool,
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn join_names(v: Option<&Value>) -> Option<String> {
    let arr = v?.as_array()?;
    let names: Vec<String> = arr
        .iter()
        .filter_map(|a| a.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
        .collect();
    if names.is_empty() {
        None
    } else {
        Some(names.join(" / "))
    }
}

fn https_cover(u: &str) -> String {
    if let Some(rest) = u.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        u.to_string()
    }
}

pub async fn netease_search(cfg: &Config, q: &str, limit: usize, offset: usize) -> Result<Vec<SearchItem>, String> {
    let logged_in = crate::accounts::cookie_header(cfg, "netease").is_some();
    // cloudsearch/pc 返回专辑封面 al.picUrl（旧 /search/get 只有 picId 无封面 URL）
    let url = format!(
        "https://music.163.com/api/cloudsearch/pc?s={}&type=1&limit={}&offset={}",
        urlencode(q),
        limit.clamp(1, 40),
        offset
    );
    let resp = http_client(false)
        .get(&url)
        .header(reqwest::header::USER_AGENT, NETEAST_UA)
        .header(reqwest::header::REFERER, NETEAST_REFERER)
        .send()
        .await
        .map_err(|e| format!("网易云搜索失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("网易云搜索响应异常: {e}"))?;
    if let Some(code) = v.get("code").and_then(|c| c.as_i64()) {
        if code != 200 && code != 0 {
            return Err(format!("网易云搜索 code={code}"));
        }
    }
    let songs = v
        .pointer("/result/songs")
        .and_then(|s| s.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(songs
        .iter()
        .filter_map(|s| {
            let id = s.get("id").and_then(|x| x.as_i64())?.to_string();
            let cover = s
                .pointer("/al/picUrl")
                .or_else(|| s.pointer("/album/picUrl"))
                .and_then(|x| x.as_str())
                .filter(|u| !u.is_empty())
                .map(https_cover);
            Some(SearchItem {
                source: "netease".into(),
                source_id: id,
                title: s.get("name").and_then(|x| x.as_str()).unwrap_or("（未知）").to_string(),
                artist: join_names(s.get("ar").or_else(|| s.get("artists"))),
                album: s.pointer("/al/name").or_else(|| s.pointer("/album/name")).and_then(|x| x.as_str()).map(|x| x.to_string()),
                duration_ms: s.get("dt").or_else(|| s.get("duration")).and_then(|x| x.as_i64()),
                cover_url: cover,
                vip: !logged_in && matches!(s.get("fee").and_then(|x| x.as_i64()), Some(1) | Some(4)),
            })
        })
        .collect())
}

pub async fn netease_stream(cfg: &Config, id: &str) -> Result<(String, String), String> {
    let cookie = crate::accounts::cookie_header(cfg, "netease");
    let br: u32 = if cookie.is_some() { 320000 } else { 128000 };
    let url = format!(
        "https://music.163.com/api/song/enhance/player/url?ids=%5B{}%5D&br={}",
        id, br
    );
    let mut req = http_client(false)
        .get(&url)
        .header(reqwest::header::USER_AGENT, NETEAST_UA)
        .header(reqwest::header::REFERER, NETEAST_REFERER);
    if let Some(c) = &cookie {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("网易云取流失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("网易云取流响应异常: {e}"))?;
    let item = v.pointer("/data/0").cloned().ok_or_else(|| "网易云返回缺少 data".to_string())?;
    let u = item.get("url").and_then(|x| x.as_str()).unwrap_or("");
    if u.is_empty() {
        let code = item.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
        return Err(format!("网易云该歌曲无版权/需会员（code={code}），换一首试试"));
    }
    if !u.starts_with("http") {
        return Err("网易云返回地址异常".to_string());
    }
    Ok((u.to_string(), NETEAST_REFERER.to_string()))
}

async fn qq_search_musicu(cfg: &Config, q: &str, limit: usize, page: usize) -> Result<Vec<SearchItem>, String> {
    let cookie = crate::accounts::cookie_header(cfg, "qq");
    let uin: i64 = crate::accounts::uin(cfg, "qq").and_then(|u| u.parse().ok()).unwrap_or(0);
    let body = json!({
        "comm": { "ct": "19", "cv": "1859", "uin": if uin > 0 { uin.to_string() } else { "0".to_string() } },
        "req": {
            "method": "DoSearchForQQMusicDesktop",
            "module": "music.search.SearchCgiService",
            "param": { "num_per_page": limit.clamp(1, 40), "page_num": page.max(1), "query": q, "search_type": 0 }
        }
    });
    let mut req = http_client(false)
        .post("https://u.y.qq.com/cgi-bin/musicu.fcg")
        .header(reqwest::header::USER_AGENT, QQ_UA)
        .header(reqwest::header::REFERER, QQ_REFERER);
    if let Some(c) = &cookie {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("QQ音乐搜索失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("QQ音乐搜索响应异常: {e}"))?;
    let list = v
        .pointer("/req/data/body/song/list")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(list
        .iter()
        .filter_map(|s| {
            let mid = s.get("mid").and_then(|x| x.as_str())?.to_string();
            let album_mid = s.pointer("/album/mid").and_then(|x| x.as_str());
            Some(SearchItem {
                source: "qq_music".into(),
                source_id: mid,
                title: s.get("name").and_then(|x| x.as_str()).unwrap_or("（未知）").to_string(),
                artist: join_names(s.get("singer")),
                album: s.pointer("/album/name").and_then(|x| x.as_str()).map(|x| x.to_string()),
                duration_ms: s.get("interval").and_then(|x| x.as_i64()).map(|sec| sec * 1000),
                cover_url: album_mid.map(|m| format!("https://y.qq.com/music/photo_new/T002R300x300M000{m}.jpg")),
                vip: false,
            })
        })
        .collect())
}

/// 备用：smartbox 联想接口（musicu 被风控/限流时仍可用；无时长/专辑/封面）
async fn qq_search_smartbox(q: &str) -> Result<Vec<SearchItem>, String> {
    let url = format!(
        "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg?format=json&key={}&g_tk=5381&uin=0&inCharset=utf8&outCharset=utf-8&notice=0&platform=yqq.json&needNewCode=0",
        urlencode(q)
    );
    let resp = http_client(false)
        .get(&url)
        .header(reqwest::header::USER_AGENT, QQ_UA)
        .header(reqwest::header::REFERER, QQ_REFERER)
        .send()
        .await
        .map_err(|e| format!("QQ音乐联想搜索失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("QQ音乐联想搜索响应异常: {e}"))?;
    let list = v
        .pointer("/data/song/itemlist")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(list
        .iter()
        .filter_map(|s| {
            let mid = s.get("mid").and_then(|x| x.as_str())?.to_string();
            Some(SearchItem {
                source: "qq_music".into(),
                source_id: mid,
                title: s.get("name").and_then(|x| x.as_str()).unwrap_or("（未知）").to_string(),
                artist: s.get("singer").and_then(|x| x.as_str()).map(|x| x.to_string()),
                album: None,
                duration_ms: None,
                cover_url: None,
                vip: false,
            })
        })
        .collect())
}

pub async fn qq_search(cfg: &Config, q: &str, limit: usize, page: usize) -> Result<Vec<SearchItem>, String> {
    let first = qq_search_musicu(cfg, q, limit, page).await;
    if let Ok(v) = &first {
        if !v.is_empty() || page > 1 {
            return first;
        }
    }
    // musicu 返回空/被限流（常表现为 req.code=2001）→ 回退 smartbox（仅首页）
    if page > 1 {
        return first;
    }
    let fb = qq_search_smartbox(q).await;
    match fb {
        Ok(v) if !v.is_empty() => Ok(v),
        _ => first.or(fb),
    }
}

pub async fn qq_stream(cfg: &Config, mid: &str) -> Result<(String, String), String> {
    let cookie = crate::accounts::cookie_header(cfg, "qq");
    let uin: i64 = crate::accounts::uin(cfg, "qq").and_then(|u| u.parse().ok()).unwrap_or(0);
    let body = json!({
        "req_0": {
            "module": "vkey.GetVkeyServer",
            "method": "CgiGetVkey",
            "param": { "guid": "10000", "songmid": [mid], "songtype": [0], "uin": if uin > 0 { uin.to_string() } else { "0".to_string() }, "loginflag": 1, "platform": "20" }
        },
        "comm": { "uin": uin, "format": "json", "ct": 24, "cv": 0 }
    });
    let mut req = http_client(false)
        .post("https://u.y.qq.com/cgi-bin/musicu.fcg")
        .header(reqwest::header::USER_AGENT, QQ_UA)
        .header(reqwest::header::REFERER, QQ_REFERER);
    if let Some(c) = &cookie {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("QQ音乐取流失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("QQ音乐取流响应异常: {e}"))?;
    let data = v.pointer("/req_0/data").ok_or_else(|| "QQ音乐 vkey 响应异常".to_string())?;
    let sip = data
        .get("sip")
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let mi = data
        .get("midurlinfo")
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .cloned()
        .unwrap_or(Value::Null);
    let purl = mi.get("purl").and_then(|x| x.as_str()).unwrap_or("");
    if purl.is_empty() {
        let tip = mi.get("result").and_then(|x| x.as_i64()).unwrap_or(-1);
        return Err(format!("QQ音乐该歌曲需会员/无版权（tip={tip}），换一首试试"));
    }
    let url = format!("{sip}{purl}");
    if !url.starts_with("http") {
        return Err("QQ音乐返回地址异常".to_string());
    }
    Ok((url, QQ_REFERER.to_string()))
}

/// 聚合搜索（网易云 + QQ音乐，均免登录），支持分页：page 从 1 开始，每源每页 limit 条。
pub async fn search_all_page(cfg: &Config, q: &str, source: &str, limit: usize, page: usize) -> (Vec<SearchItem>, Vec<String>, bool) {
    let lim = limit.clamp(1, 30);
    let page = page.max(1);
    let offset = (page - 1) * lim;
    let src = source.trim().to_ascii_lowercase();
    let want_ne = src.is_empty() || src == "all" || src == "netease";
    let want_qq = src.is_empty() || src == "all" || src == "qq_music" || src == "qq";
    // 每源多取 1 条，用于准确判断「下一页是否还有」；尾部再截回 lim
    let probe = lim + 1;
    let (ne_res, qq_res) = tokio::join!(
        async {
            if want_ne {
                Some(netease_search(cfg, q, probe, offset).await)
            } else {
                None
            }
        },
        async {
            if want_qq {
                Some(qq_search(cfg, q, probe, page).await)
            } else {
                None
            }
        }
    );
    let mut ne: Vec<SearchItem> = Vec::new();
    let mut qq: Vec<SearchItem> = Vec::new();
    let mut errs = Vec::new();
    let mut has_more = false;
    if let Some(r) = ne_res {
        match r {
            Ok(mut v) => {
                has_more |= v.len() > lim;
                v.truncate(lim);
                ne = v;
            }
            Err(e) => errs.push(e),
        }
    }
    if let Some(r) = qq_res {
        match r {
            Ok(mut v) => {
                has_more |= v.len() > lim;
                v.truncate(lim);
                qq = v;
            }
            Err(e) => errs.push(e),
        }
    }
    let mut items = Vec::new();
    let mut i = 0usize;
    let mut j = 0usize;
    while (i < ne.len() || j < qq.len()) && items.len() < lim * 2 {
        if i < ne.len() {
            items.push(ne[i].clone());
            i += 1;
        }
        if j < qq.len() && items.len() < lim * 2 {
            items.push(qq[j].clone());
            j += 1;
        }
    }
    (items, errs, has_more)
}

fn match_norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 华为音乐等只有元数据的曲目：按「歌名 + 歌手」在网易云/QQ音乐中匹配最接近的可播放音源。
pub async fn match_song(cfg: &Config, title: &str, artist: Option<&str>) -> Option<SearchItem> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let mut q = title.to_string();
    if let Some(a) = artist.map(str::trim).filter(|a| !a.is_empty()) {
        if !q.contains(a) {
            q = format!("{q} {a}");
        }
    }
    let (ne, qq) = tokio::join!(
        netease_search(cfg, &q, 5, 0),
        qq_search(cfg, &q, 5, 1)
    );
    let mut cands: Vec<SearchItem> = Vec::new();
    if let Ok(v) = ne { cands.extend(v); }
    if let Ok(v) = qq { cands.extend(v); }
    if cands.is_empty() {
        return None;
    }
    let nt = match_norm(title);
    let na = artist.map(match_norm).unwrap_or_default();
    let mut best: Option<(i32, SearchItem)> = None;
    for it in cands {
        let mut score = 0i32;
        let tt = match_norm(&it.title);
        if tt == nt {
            score += 6;
        } else if !tt.is_empty() && (tt.contains(&nt) || nt.contains(&tt)) {
            score += 2;
        }
        if !na.is_empty() {
            let aa = it.artist.as_deref().map(match_norm).unwrap_or_default();
            if aa == na {
                score += 4;
            } else if !aa.is_empty() && (aa.contains(&na) || na.contains(&aa)) {
                score += 2;
            }
        }
        if !it.vip {
            score += 1;
        }
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, it));
        }
    }
    best.map(|(_, it)| it)
}

/// 兼容旧调用（KOOK 指令/点歌选版本）：默认第一页
pub async fn search_all(cfg: &Config, q: &str, source: &str, limit: usize) -> (Vec<SearchItem>, Vec<String>) {
    let (items, errs, _) = search_all_page(cfg, q, source, limit, 1).await;
    (items, errs)
}


#[cfg(test)]
mod match_tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn match_huawei_online() {
        let cfg = Config::from_env();
        let it = match_song(&cfg, "免我蹉跎苦", Some("黄龄")).await;
        println!("matched: {:?}", it.as_ref().map(|x| (&x.source, &x.source_id, &x.title, &x.artist)));
        assert!(it.is_some());
    }
}
