//! 音乐账号扫码登录（网易云 / QQ音乐）：二维码生成、轮询、Cookie 持久化。
//! Cookie 存于 /var/lib/kook-music/cookies/{netease,qq}.json（0600，kookmusic 用户）。
//! 登录后 resolver 请求会带上 Cookie，从而可播放会员歌曲。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::Json;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::Config;
use crate::state::{now_ms, AppState};

const NETEAST_UA: &str = crate::resolver::NETEAST_UA;
const NETEAST_REFERER: &str = crate::resolver::NETEAST_REFERER;
const QQ_UA: &str = crate::resolver::QQ_UA;
const QQ_REFERER: &str = crate::resolver::QQ_REFERER;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct StoredAccount {
    #[serde(default)]
    pub cookies: HashMap<String, String>,
    #[serde(default)]
    pub uin: Option<String>,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

fn cookie_dir(cfg: &Config) -> PathBuf {
    cfg.db_path
        .parent()
        .map(|p| p.join("cookies"))
        .unwrap_or_else(|| PathBuf::from("/var/lib/kook-music/cookies"))
}

fn cookie_file(cfg: &Config, provider: &str) -> PathBuf {
    cookie_dir(cfg).join(format!("{provider}.json"))
}

pub fn load(cfg: &Config, provider: &str) -> Option<StoredAccount> {
    let text = std::fs::read_to_string(cookie_file(cfg, provider)).ok()?;
    serde_json::from_str::<StoredAccount>(&text).ok()
}

fn save(cfg: &Config, provider: &str, acct: &StoredAccount) -> Result<(), String> {
    let dir = cookie_dir(cfg);
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建 cookies 目录失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = cookie_file(cfg, provider);
    let text = serde_json::to_string_pretty(acct).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("写入 cookie 失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn cookie_header(cfg: &Config, provider: &str) -> Option<String> {
    let a = load(cfg, provider)?;
    if a.cookies.is_empty() {
        return None;
    }
    Some(
        a.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

pub fn uin(cfg: &Config, provider: &str) -> Option<String> {
    let a = load(cfg, provider)?;
    if let Some(u) = a.uin {
        if !u.is_empty() {
            return Some(u);
        }
    }
    let raw = a.cookies.get("uin").or_else(|| a.cookies.get("p_uin"))?;
    let u = raw.trim_start_matches('o').to_string();
    if u.is_empty() { None } else { Some(u) }
}

pub fn status_value(cfg: &Config, provider: &str) -> Value {
    match load(cfg, provider) {
        Some(a) if !a.cookies.is_empty() => json!({
            "provider": provider,
            "logged_in": true,
            "nickname": a.nickname,
            "uin": a.uin,
            "updated_at": a.updated_at,
        }),
        _ => json!({ "provider": provider, "logged_in": false }),
    }
}

// ---------------------------------------------------------------- cookie helpers

fn collect_set_cookie(resp: &reqwest::Response, into: &mut HashMap<String, String>) {
    for v in resp.headers().get_all(reqwest::header::SET_COOKIE).iter() {
        if let Ok(s) = v.to_str() {
            let first = s.split(';').next().unwrap_or("");
            if let Some((k, val)) = first.split_once('=') {
                let k = k.trim();
                if !k.is_empty() {
                    let val = val.trim().trim_matches('"').to_string();
                    if val.is_empty() || val.eq_ignore_ascii_case("deleted") || val == "null" {
                        into.remove(k);
                    } else {
                        into.insert(k.to_string(), val);
                    }
                }
            }
        }
    }
}

fn header_cookie_value(resp: &reqwest::Response, name: &str) -> Option<String> {
    let mut map = HashMap::new();
    collect_set_cookie(resp, &mut map);
    map.get(name).cloned()
}

fn hash33(s: &str) -> u32 {
    let mut t: u32 = 0;
    for ch in s.chars() {
        t = t
            .wrapping_add(t << 5)
            .wrapping_add(ch as u32)
            & 0x7fff_ffff;
    }
    t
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

fn api_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("client")
}

// ---------------------------------------------------------------- QR pending state

#[derive(Clone, Debug)]
struct QrPending {
    provider: &'static str,
    /// netease: unikey；qq: qrsig
    secret: String,
    token: u32,
    created_at: i64,
}

fn qr_store() -> &'static Mutex<HashMap<String, QrPending>> {
    static M: OnceLock<Mutex<HashMap<String, QrPending>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn gc_pending() {
    let now = now_ms();
    let mut m = qr_store().lock().unwrap();
    m.retain(|_, v| now - v.created_at < 10 * 60 * 1000);
}

// ---------------------------------------------------------------- handlers

pub async fn status(State(st): State<AppState>) -> Json<Value> {
    Json(json!({
        "netease": status_value(&st.cfg, "netease"),
        "qq": status_value(&st.cfg, "qq"),
    }))
}

/// 开始扫码登录：返回 { key, provider, qr_url? , qr_image? }
pub async fn start_qr(
    State(st): State<AppState>,
    Path(provider): Path<String>,
) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
    let err = |m: String| {
        (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "error": m })),
        )
    };
    gc_pending();
    match provider.as_str() {
        "netease" => start_netease(&st.cfg).await.map(Json).map_err(err),
        "qq" => start_qq(&st.cfg).await.map(Json).map_err(err),
        _ => Err(err("不支持的平台（netease / qq）".into())),
    }
}

async fn start_netease(_cfg: &Config) -> Result<Value, String> {
    let resp = api_client()
        .get("https://music.163.com/api/login/qrcode/unikey?type=1")
        .header(reqwest::header::USER_AGENT, NETEAST_UA)
        .header(reqwest::header::REFERER, NETEAST_REFERER)
        .send()
        .await
        .map_err(|e| format!("获取网易云二维码失败: {e}"))?;
    let v: Value = resp.json().await.map_err(|e| format!("网易云二维码响应异常: {e}"))?;
    let code = v.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
    let unikey = v.get("unikey").and_then(|u| u.as_str()).unwrap_or("").to_string();
    if code != 200 || unikey.is_empty() {
        return Err(format!("网易云二维码接口返回异常: {v}"));
    }
    let key = crate::resolver::random_token(20);
    qr_store().lock().unwrap().insert(
        key.clone(),
        QrPending { provider: "netease", secret: unikey.clone(), token: 0, created_at: now_ms() },
    );
    Ok(json!({
        "provider": "netease",
        "key": key,
        "kind": "url",
        "qr_url": format!("https://music.163.com/login?codekey={unikey}"),
    }))
}

async fn start_qq(_cfg: &Config) -> Result<Value, String> {
    let t = rand::random::<f64>();
    let url = format!(
        "https://ssl.ptlogin2.qq.com/ptqrshow?appid=716027609&e=2&l=M&s=3&d=72&v=4&t={t:.16}&daid=383&pt_3rd_aid=100497308"
    );
    let resp = api_client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, QQ_UA)
        .header(reqwest::header::REFERER, QQ_REFERER)
        .send()
        .await
        .map_err(|e| format!("获取 QQ音乐二维码失败: {e}"))?;
    let qrsig = header_cookie_value(&resp, "qrsig")
        .ok_or_else(|| "QQ 二维码响应缺少 qrsig".to_string())?;
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/png")
        .to_string();
    let bytes = resp.bytes().await.map_err(|e| format!("读取二维码图片失败: {e}"))?;
    let token = hash33(&qrsig);
    let key = crate::resolver::random_token(20);
    qr_store().lock().unwrap().insert(
        key.clone(),
        QrPending { provider: "qq", secret: qrsig, token, created_at: now_ms() },
    );
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(json!({
        "provider": "qq",
        "key": key,
        "kind": "image",
        "qr_image": format!("data:{ctype};base64,{b64}"),
    }))
}

#[derive(Deserialize)]
pub struct PollBody {
    pub key: String,
}

/// 轮询登录状态：state = waiting | scanned | confirmed | expired | error
pub async fn poll_qr(
    State(st): State<AppState>,
    Path(provider): Path<String>,
    Json(body): Json<PollBody>,
) -> Json<Value> {
    let pending = qr_store().lock().unwrap().get(&body.key).cloned();
    let Some(p) = pending else {
        return Json(json!({ "state": "expired", "message": "二维码会话已失效，请刷新" }));
    };
    if p.provider != provider.as_str() {
        return Json(json!({ "state": "error", "message": "provider 与二维码不匹配" }));
    }
    let result = match provider.as_str() {
        "netease" => poll_netease(&st.cfg, &body.key, &p).await,
        "qq" => poll_qq(&st.cfg, &body.key, &p).await,
        _ => json!({ "state": "error", "message": "不支持的平台" }),
    };
    if matches!(
        result.get("state").and_then(|v| v.as_str()),
        Some("confirmed") | Some("expired")
    ) {
        qr_store().lock().unwrap().remove(&body.key);
    }
    Json(result)
}

async fn poll_netease(cfg: &Config, key: &str, p: &QrPending) -> Value {
    let url = format!(
        "https://music.163.com/api/login/qrcode/client/login?key={}&type=1",
        urlencode(&p.secret)
    );
    let resp = match api_client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, NETEAST_UA)
        .header(reqwest::header::REFERER, NETEAST_REFERER)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return json!({ "state": "error", "message": format!("轮询失败: {e}") }),
    };
    let mut new_cookies = HashMap::new();
    collect_set_cookie(&resp, &mut new_cookies);
    let body: Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => return json!({ "state": "error", "message": format!("响应异常: {e}") }),
    };
    let code = body.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
    match code {
        800 => json!({ "state": "expired", "message": "二维码已过期，请刷新" }),
        801 => json!({ "state": "waiting", "message": "请用网易云音乐 APP 扫码" }),
        802 => json!({ "state": "scanned", "message": "已扫码，请在手机上确认登录" }),
        8821 => json!({
            "state": "error",
            "message": "网易云账号级风控（8821）：扫码被拒。请改用「粘贴 Cookie」导入（F12 → Network → 任意 music.163.com 请求 → Request Headers → 复制整段 Cookie，必须含 MUSIC_U）"
        }),
        803 => {
            let mut acct = load(cfg, "netease").unwrap_or_default();
            for (k, v) in new_cookies {
                acct.cookies.insert(k, v);
            }
            let old = load(cfg, "netease").map(|a| a.cookies).unwrap_or_default();
            for (k, v) in old {
                acct.cookies.entry(k).or_insert(v);
            }
            acct.nickname = body
                .get("nickname")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .or(acct.nickname);
            acct.uin = body
                .pointer("/account/id")
                .and_then(|x| x.as_i64())
                .map(|x| x.to_string())
                .or(acct.uin);
            acct.updated_at = now_ms();
            let ok = !acct.cookies.is_empty();
            if let Err(e) = save(cfg, "netease", &acct) {
                return json!({ "state": "error", "message": e });
            }
            tracing::info!(key = %key, nickname = ?acct.nickname, cookies = acct.cookies.len(), ok, "netease qr login confirmed");
            json!({
                "state": "confirmed",
                "message": "网易云登录成功",
                "nickname": acct.nickname,
            })
        }
        _ => json!({ "state": "error", "message": format!("网易云返回 code={code}；如持续失败请改用「粘贴 Cookie」") }),
    }
}

/// 解析 ptuiCB('code','x','url','x','msg','nick')
fn parse_ptui_cb(text: &str) -> Option<(String, String, String, String)> {
    let start = text.find("ptuiCB(")? + 7;
    let end = text[start..].find(')')? + start;
    let inner = &text[start..end];
    let mut fields: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    for ch in inner.chars() {
        match ch {
            '\'' => in_quote = !in_quote,
            ',' if !in_quote => {
                fields.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    fields.push(cur.trim().to_string());
    if fields.len() < 5 {
        return None;
    }
    Some((
        fields[0].clone(),
        fields[2].clone(),
        fields[4].clone(),
        fields.get(5).cloned().unwrap_or_default(),
    ))
}

async fn poll_qq(cfg: &Config, _key: &str, p: &QrPending) -> Value {
    let u1 = urlencode("https://y.qq.com/");
    let url = format!(
        "https://ssl.ptlogin2.qq.com/ptqrlogin?u1={u1}&ptqrtoken={}&ptredirect=0&h=1&t=1&g=1&from_u1=1&aid=716027609&daid=383&pt_3rd_aid=100497308&pt_3rd_aid2=100497308&login_sig=&action=0-0-0",
        p.token
    );
    let resp = match api_client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, QQ_UA)
        .header(reqwest::header::REFERER, QQ_REFERER)
        .header(reqwest::header::COOKIE, format!("qrsig={}", p.secret))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return json!({ "state": "error", "message": format!("轮询失败: {e}") }),
    };
    let text = match resp.text().await {
        Ok(t) => t,
        Err(e) => return json!({ "state": "error", "message": format!("读取响应失败: {e}") }),
    };
    if text.trim().is_empty() {
        return json!({
            "state": "error",
            "message": "QQ 扫码登录被腾讯风控拦截（服务器 IP 无响应/403），请改用下方「粘贴 Cookie」"
        });
    }
    let Some((code, redirect, msg, nick)) = parse_ptui_cb(&text) else {
        return json!({ "state": "error", "message": format!("QQ 响应无法解析: {}", text.chars().take(80).collect::<String>()) });
    };
    match code.as_str() {
        "66" => json!({ "state": "waiting", "message": "请用 QQ音乐 APP 扫码" }),
        "67" => json!({ "state": "scanned", "message": "已扫码，请在手机上确认登录" }),
        "65" => json!({ "state": "expired", "message": "二维码已过期，请刷新" }),
        "0" => {
            // 跟随登录跳转链，收集全部 Set-Cookie
            let mut cookies: HashMap<String, String> = HashMap::new();
            cookies.insert("qrsig".into(), p.secret.clone());
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("client");
            let mut next_url = redirect.clone();
            for _ in 0..8 {
                if next_url.is_empty() || !next_url.starts_with("http") {
                    break;
                }
                let ck = cookies
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                let r = match client
                    .get(&next_url)
                    .header(reqwest::header::USER_AGENT, QQ_UA)
                    .header(reqwest::header::REFERER, QQ_REFERER)
                    .header(reqwest::header::COOKIE, ck)
                    .send()
                    .await
                {
                    Ok(r) => r,
                    Err(e) => {
                        return json!({ "state": "error", "message": format!("登录跳转失败: {e}") });
                    }
                };
                collect_set_cookie(&r, &mut cookies);
                let status = r.status();
                if status.is_redirection() {
                    let loc = r
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    next_url = loc;
                } else {
                    break;
                }
            }
            // 补抓 y.qq.com 的站点 cookie（qm_keyst / qqmusic_key / p_uin 等）
            for extra in ["https://y.qq.com/", "https://y.qq.com/portal/profile.html"] {
                let ck = cookies
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                if let Ok(r) = client
                    .get(extra)
                    .header(reqwest::header::USER_AGENT, QQ_UA)
                    .header(reqwest::header::REFERER, QQ_REFERER)
                    .header(reqwest::header::COOKIE, ck)
                    .send()
                    .await
                {
                    collect_set_cookie(&r, &mut cookies);
                }
            }
            let mut acct = StoredAccount { cookies, uin: None, nickname: None, updated_at: now_ms() };
            let uin_raw = acct
                .cookies
                .get("uin")
                .or_else(|| acct.cookies.get("p_uin"))
                .cloned()
                .unwrap_or_default();
            let uin_clean = uin_raw.trim_start_matches('o').to_string();
            if !uin_clean.is_empty() {
                acct.uin = Some(uin_clean);
            }
            let nick_clean = nick.trim().to_string();
            acct.nickname = if nick_clean.is_empty() { acct.uin.clone() } else { Some(nick_clean) };
            let logged = acct.cookies.contains_key("qm_keyst")
                || acct.cookies.contains_key("qqmusic_key")
                || acct.cookies.contains_key("p_skey")
                || acct.cookies.len() > 5;
            if let Err(e) = save(cfg, "qq", &acct) {
                return json!({ "state": "error", "message": e });
            }
            tracing::info!(uin = ?acct.uin, nickname = ?acct.nickname, cookies = acct.cookies.len(), logged, "qq qr login confirmed");
            json!({
                "state": "confirmed",
                "message": if logged { "QQ音乐登录成功" } else { "扫码已确认，但未拿到完整登录态（cookie 不完整）" },
                "nickname": acct.nickname,
                "logged_in": logged,
            })
        }
        other => json!({ "state": "error", "message": format!("QQ 返回状态 {other}：{msg}") }),
    }
}

/// 退出登录：删除 cookie 文件
pub async fn logout(State(st): State<AppState>, Path(provider): Path<String>) -> Json<Value> {
    if provider != "netease" && provider != "qq" {
        return Json(json!({ "ok": false, "error": "不支持的平台" }));
    }
    let removed = std::fs::remove_file(cookie_file(&st.cfg, &provider)).is_ok();
    Json(json!({ "ok": true, "removed": removed }))
}


#[derive(Deserialize)]
pub struct ImportCookieBody {
    pub cookie: String,
}

/// 手动导入 Cookie（浏览器里已登录的 cookie 文本），供扫码被风控时使用。
/// 支持整段 "k=v; k2=v2" 或带 "Cookie:" 前缀；QQ 至少包含 qm_keyst / qqmusic_key / uin 之一。
pub async fn import_cookie(
    State(st): State<AppState>,
    Path(provider): Path<String>,
    Json(body): Json<ImportCookieBody>,
) -> Json<Value> {
    if provider != "netease" && provider != "qq" {
        return Json(json!({ "ok": false, "error": "不支持的平台" }));
    }
    let mut text = body.cookie.trim().to_string();
    if let Some(rest) = text.strip_prefix("Cookie:") {
        text = rest.trim().to_string();
    }
    text = text.trim_matches(|c| c == '"' || c == '\'').to_string();
    let mut cookies: HashMap<String, String> = HashMap::new();
    for part in text.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            let k = k.trim();
            let v = v.trim().trim_matches('"');
            if !k.is_empty() && !v.is_empty() {
                cookies.insert(k.to_string(), v.to_string());
            }
        }
    }
    if cookies.is_empty() {
        return Json(json!({ "ok": false, "error": "没有解析到 cookie（需要 k=v; k2=v2 形式）" }));
    }
    let mut acct = load(&st.cfg, &provider).unwrap_or_default();
    if provider == "qq" {
        let uin_raw = cookies
            .get("uin")
            .or_else(|| cookies.get("p_uin"))
            .or_else(|| cookies.get("p_skey_uin"))
            .cloned();
        let mut new_uin = acct.uin.clone();
        if let Some(u) = uin_raw {
            let u = u.trim_start_matches('o').to_string();
            if !u.is_empty() {
                new_uin = Some(u.clone());
                cookies.entry("uin".into()).or_insert(u.clone());
            }
        }
        let logged = new_uin.is_some()
            || cookies.contains_key("qm_keyst")
            || cookies.contains_key("qqmusic_key")
            || cookies.contains_key("p_skey");
        if !logged {
            return Json(json!({ "ok": false, "error": "Cookie 不完整：至少需要 qm_keyst（或 qqmusic_key）与 uin" }));
        }
        acct.uin = new_uin;
        if acct.nickname.is_none() {
            acct.nickname = acct.uin.clone();
        }
    } else {
        let logged = cookies.contains_key("MUSIC_U");
        if !logged {
            return Json(json!({ "ok": false, "error": "Cookie 不完整：网易云需要包含 MUSIC_U" }));
        }
    }
    let n = cookies.len();
    for (k, v) in cookies {
        acct.cookies.insert(k, v);
    }
    acct.updated_at = now_ms();
    match save(&st.cfg, &provider, &acct) {
        Ok(_) => {
            tracing::info!(provider = %provider, cookies = n, "account cookie imported");
            Json(json!({ "ok": true, "provider": provider, "logged_in": true, "cookies": n, "nickname": acct.nickname, "uin": acct.uin }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}
