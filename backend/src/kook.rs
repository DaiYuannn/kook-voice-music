//! KOOK 机器人：Gateway(WS) 指令 + HTTP API（voice/join、keep-alive、leave、发消息）。

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message as WsMsg;

use crate::config::Config;
use crate::core;
use crate::resolver;
use crate::state::{now_ms, AppState};

mod panel;
mod picker;

const API_BASE: &str = "https://www.kookapp.cn/api/v3";

#[derive(Clone, Debug, Default, Serialize)]
pub struct KookStatus {
    pub connected: bool,
    pub bot_id: Option<String>,
    pub bot_name: Option<String>,
    pub last_error: Option<String>,
    pub last_event_ms: i64,
    pub commands_handled: u64,
}

fn status_lock() -> &'static Mutex<KookStatus> {
    static S: OnceLock<Mutex<KookStatus>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(KookStatus::default()))
}

pub async fn status_snapshot() -> Value {
    let s = status_lock().lock().unwrap().clone();
    serde_json::to_value(s).unwrap_or(Value::Null)
}

fn set_status<F: FnOnce(&mut KookStatus)>(f: F) {
    let mut g = status_lock().lock().unwrap();
    f(&mut g);
}

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .expect("reqwest client")
    })
}

fn token(cfg: &Config) -> Result<String, String> {
    cfg.bot_token.clone().ok_or_else(|| "KOOK_BOT_TOKEN 未配置".to_string())
}

async fn api(cfg: &Config, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, String> {
    let tok = token(cfg)?;
    let url = format!("{API_BASE}{path}");
    let mut req = client()
        .request(method, &url)
        .header("Authorization", format!("Bot {tok}"));
    if let Some(b) = body {
        req = req.json(&b);
    }
    let resp = req.send().await.map_err(|e| format!("请求 {path} 失败: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取 {path} 响应失败: {e}"))?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| format!("{path} 返回非 JSON（HTTP {status}）: {}", text.chars().take(120).collect::<String>()))?;
    let code = v.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
        return Err(format!("{path} 业务失败 code={code}: {msg}"));
    }
    Ok(v.get("data").cloned().unwrap_or(Value::Null))
}

pub async fn get_me(cfg: &Config) -> Result<(String, String), String> {
    let d = api(cfg, reqwest::Method::GET, "/user/me", None).await?;
    let id = d.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let name = d.get("username").and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ok((id, name))
}

async fn gateway_url(cfg: &Config) -> Result<String, String> {
    let d = api(cfg, reqwest::Method::GET, "/gateway/index?compress=0", None).await?;
    d.get("url")
        .and_then(|u| u.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "gateway 未返回 url".to_string())
}

#[derive(Clone, Debug, Serialize)]
pub struct VoiceInfo {
    pub ip: String,
    pub port: String,
    pub rtcp_port: String,
    pub rtcp_mux: bool,
    pub bitrate: i64,
    pub audio_ssrc: String,
    pub audio_pt: String,
}

fn s_of(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub async fn voice_join(cfg: &Config, channel_id: &str) -> Result<VoiceInfo, String> {
    let d = api(
        cfg,
        reqwest::Method::POST,
        "/voice/join",
        Some(json!({ "channel_id": channel_id, "rtcp_mux": true })),
    )
    .await?;
    let info = VoiceInfo {
        ip: s_of(&d, "ip"),
        port: s_of(&d, "port"),
        rtcp_port: s_of(&d, "rtcp_port"),
        rtcp_mux: d.get("rtcp_mux").and_then(|x| x.as_bool()).unwrap_or(true),
        bitrate: d.get("bitrate").and_then(|x| x.as_i64()).unwrap_or(48000),
        audio_ssrc: {
            let s = s_of(&d, "audio_ssrc");
            if s.is_empty() { "1111".into() } else { s }
        },
        audio_pt: {
            let s = s_of(&d, "audio_pt");
            if s.is_empty() { "111".into() } else { s }
        },
    };
    if info.ip.is_empty() || info.port.is_empty() {
        return Err(format!("voice/join 返回缺少 ip/port: {d}"));
    }
    Ok(info)
}

pub async fn voice_leave(cfg: &Config, channel_id: &str) -> Result<(), String> {
    api(cfg, reqwest::Method::POST, "/voice/leave", Some(json!({ "channel_id": channel_id })))
        .await
        .map(|_| ())
}

pub async fn voice_keepalive(cfg: &Config, channel_id: &str) -> Result<(), String> {
    api(cfg, reqwest::Method::POST, "/voice/keep-alive", Some(json!({ "channel_id": channel_id })))
        .await
        .map(|_| ())
}

pub async fn send_message(cfg: &Config, channel_id: &str, content: &str) -> Result<(), String> {
    api(
        cfg,
        reqwest::Method::POST,
        "/message/create",
        Some(json!({ "target_id": channel_id, "content": content, "type": 1 })),
    )
    .await
    .map(|_| ())
}

// ------------------------------------------------------------------ gateway

pub fn spawn_gateway(st: AppState) {
    panel::start(st.clone());
    tokio::spawn(async move { gateway_forever(st).await });
}

async fn gateway_forever(st: AppState) {
    if st.cfg.bot_token.is_none() {
        tracing::warn!("KOOK_BOT_TOKEN 未配置，Gateway 不启动");
        return;
    }
    // 取一次机器人身份（仅用于诊断展示）
    match get_me(&st.cfg).await {
        Ok((id, name)) => {
            tracing::info!(bot_id = %id, bot_name = %name, "KOOK bot identity");
            set_status(|s| {
                s.bot_id = Some(id);
                s.bot_name = Some(name);
            });
        }
        Err(e) => tracing::warn!(error = %e, "KOOK user/me 失败"),
    }

    loop {
        let url = match gateway_url(&st.cfg).await {
            Ok(u) => {
                set_status(|s| s.last_error = None);
                u
            }
            Err(e) => {
                set_status(|s| {
                    s.connected = false;
                    s.last_error = Some(e.clone());
                });
                tracing::warn!(error = %e, "KOOK gateway URL 获取失败，5s 后重试");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };

        match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok((ws, _)) => {
                tracing::info!("KOOK gateway connected");
                let err = run_gateway_conn(&st, ws).await;
                set_status(|s| {
                    s.connected = false;
                    s.last_error = Some(err.clone());
                });
                tracing::warn!(reason = %err, "KOOK gateway 断开，3s 后重连");
            }
            Err(e) => {
                let m = format!("connect: {e}");
                set_status(|s| {
                    s.connected = false;
                    s.last_error = Some(m.clone());
                });
                tracing::warn!(error = %m, "KOOK gateway 连接失败");
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

async fn run_gateway_conn<S>(st: &AppState, ws: tokio_tungstenite::WebSocketStream<S>) -> String
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut write, mut read) = ws.split();
    let mut sn: i64 = 0;
    let mut last_activity = now_ms();
    let mut hb = tokio::time::interval(Duration::from_secs(30));
    hb.tick().await; // 丢弃立即 tick

    loop {
        tokio::select! {
            _ = hb.tick() => {
                let ping = json!({"s": 2, "sn": sn}).to_string();
                if let Err(e) = write.send(WsMsg::Text(ping)).await {
                    return format!("heartbeat send: {e}");
                }
                if now_ms() - last_activity > 50_000 {
                    return "heartbeat timeout".into();
                }
            }
            incoming = read.next() => {
                match incoming {
                    Some(Ok(WsMsg::Text(txt))) => {
                        last_activity = now_ms();
                        let v: Value = match serde_json::from_str(&txt) {
                            Ok(v) => v,
                            Err(_) => continue,
                        };
                        match v.get("s").and_then(|x| x.as_i64()) {
                            Some(1) => {
                                let code = v.pointer("/d/code").and_then(|x| x.as_i64()).unwrap_or(-1);
                                if code == 0 {
                                    let session = v.pointer("/d/session_id").and_then(|x| x.as_str()).unwrap_or("");
                                    tracing::info!(session_id = %session, "KOOK hello OK");
                                    set_status(|s| s.connected = true);
                                } else {
                                    return format!("hello failed code={code}");
                                }
                            }
                            Some(0) => {
                                if let Some(s) = v.get("sn").and_then(|x| x.as_i64()) {
                                    sn = s;
                                }
                                if let Some(d) = v.get("d") {
                                    handle_event(st, d).await;
                                }
                            }
                            Some(3) => {}
                            Some(5) => return "server requested reconnect (s=5)".into(),
                            _ => {}
                        }
                    }
                    Some(Ok(WsMsg::Ping(p))) => {
                        let _ = write.send(WsMsg::Pong(p)).await;
                    }
                    Some(Ok(WsMsg::Close(_))) | None => return "closed".into(),
                    Some(Err(e)) => return format!("ws error: {e}"),
                    _ => {}
                }
            }
        }
    }
}

/// 去掉 KOOK 的 (met)xxx(met) 提及其他标记
fn strip_mentions(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("(met)") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 5..];
        match after.find("(met)") {
            Some(end) => rest = &after[end + 5..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

async fn reply(st: &AppState, channel_id: &str, text: &str) {
    if let Err(e) = send_message(&st.cfg, channel_id, text).await {
        tracing::warn!(error = %e, channel = %channel_id, "KOOK 回复失败");
    }
}

async fn handle_event(st: &AppState, d: &Value) {
    if d["type"] == 255 && d["extra"]["type"] == "message_btn_click" {
        let body = &d["extra"]["body"];
        if s_of(body, "value").starts_with("pick:") {
            picker::choose(st, body).await;
        } else {
            panel::click(st, body).await;
        }
        return;
    }
    let ctype = d.get("channel_type").and_then(|x| x.as_str()).unwrap_or("");
    let mtype = d.get("type").and_then(|x| x.as_i64()).unwrap_or(0);
    if ctype != "GROUP" || (mtype != 1 && mtype != 9) {
        return;
    }
    if d.pointer("/extra/author/bot").and_then(|x| x.as_bool()) == Some(true) {
        return;
    }
    let content = d.get("content").and_then(|x| x.as_str()).unwrap_or("");
    let text = strip_mentions(content);
    if text.is_empty() {
        return;
    }
    let target = d.get("target_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if target.is_empty() {
        return;
    }
    let author_id = d.get("author_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let author_name = d
        .pointer("/extra/author/username")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    tracing::info!(
        channel = %target,
        author = %author_name,
        text = %text.chars().take(80).collect::<String>(),
        "kook text message received"
    );
    set_status(|s| {
        s.last_event_ms = now_ms();
        s.commands_handled += 1;
    });

    // 只有文本指令才回应（@机器人 时 content 被 strip 后可能是任意闲聊，这里只认指令前缀）
    let admin = st.cfg.admin_ids.is_empty()
        || st.cfg.admin_ids.iter().any(|x| x == &author_id);

    if let Some(query) = text.strip_prefix("搜歌") {
        if !author_id.is_empty() {
            let st = st.clone();
            let q: String = query.trim().chars().take(80).collect();
            tokio::spawn(async move { picker::search(&st, target, author_id, author_name, q).await; });
        }
        return;
    }
    if matches!(text.as_str(), "面板" | "遥控器" | "点歌") {
        panel::show(st, &target).await;
        return;
    }
    if let Some(rest) = text.strip_prefix("点歌") {
        let arg = rest.trim().trim_start_matches(['：', ':', ' ', '\u{3000}']);
        if arg.is_empty() {
            reply(st, &target, "点歌用法：点歌 歌名（网易云/QQ音乐）或 点歌 B站链接/BV号").await;
            return;
        }
        let by = if author_name.is_empty() { format!("kook:{author_id}") } else { author_name.clone() };
        let is_bili = arg.contains("bilibili") || arg.contains("b23.tv") || arg.to_ascii_uppercase().starts_with("BV");
        let track = if is_bili {
            match resolver::resolve(&st.cfg, arg).await {
                Ok(media) => Some(core::track_from_resolved(&media, &by)),
                Err(e) => {
                    reply(st, &target, &format!("解析失败：{e}")).await;
                    None
                }
            }
        } else {
            let (items, errs) = resolver::search_all(&st.cfg, arg, "all", 3).await;
            match items.first() {
                Some(it) => Some(core::track_from_search(it, &by)),
                None => {
                    let hint = if errs.is_empty() { "没有搜到结果".to_string() } else { errs.join("；") };
                    reply(st, &target, &format!("没搜到「{arg}」（{hint}）")).await;
                    None
                }
            }
        };
        if let Some(track) = track {
            let title = track.title.clone();
            let artist = track.artist.clone();
            let src = track.source.clone();
            let id = track.id.clone();
            let s = core::enqueue(st,track).await;
            let idle=s.current.as_ref().is_some_and(|c| c.track.id==id);
            let suffix = artist.map(|a| format!(" - {a}")).unwrap_or_default();
            let tag = crate::core::source_label(&src);
            if idle {
                reply(st, &target, &format!("正在播放（{tag}）：{title}{suffix}")).await;
            } else {
                reply(st, &target, &format!("已加入队列（{tag}）：{title}{suffix}")).await;
            }
        }
        return;
    }

    match text.as_str() {
        "切歌" | "下一首" | "跳过" => {
            if !admin {
                reply(st, &target, "只有管理员可以切歌").await;
                return;
            }
            let s = core::skip(st).await;
            let msg = match s.current {
                Some(c) => format!("已切歌 → {}", c.track.title),
                None => "队列已空，已停止播放".to_string(),
            };
            reply(st, &target, &msg).await;
        }
        "暂停" => {
            if !admin {
                reply(st, &target, "只有管理员可以暂停").await;
                return;
            }
            core::pause(st).await;
            reply(st, &target, "已暂停").await;
        }
        "继续" | "播放" => {
            let s = core::play(st).await;
            let msg = match s.current {
                Some(c) => format!("继续播放：{}", c.track.title),
                None => "队列是空的，先点歌".to_string(),
            };
            reply(st, &target, &msg).await;
        }
        "停止" | "关掉" => {
            if !admin {
                reply(st, &target, "只有管理员可以停止").await;
                return;
            }
            core::stop(st).await;
            reply(st, &target, "已停止播放").await;
        }
        "队列" | "播放队列" => {
            let g = st.snap.lock().await;
            let cur = g.current.as_ref().map(|c| c.track.title.clone());
            let mut lines = Vec::new();
            if let Some(t) = cur {
                lines.push(format!("正在播放：{t}"));
            }
            let q: Vec<String> = g.queue.iter().take(8).map(|t| t.title.clone()).collect();
            if q.is_empty() {
                lines.push("队列暂无待播歌曲".into());
            } else {
                lines.push(format!("待播 {} 首：{}", g.queue.len(), q.join(" / ")));
            }
            drop(g);
            reply(st, &target, &lines.join("\n")).await;
        }
        "帮助" => {
            reply(st, &target, "发送「面板」打开蟹Bro 遥控器。「搜歌 歌名」可先选版本。KOOK Music 指令：\n点歌 歌名 或 点歌 + B站链接/BV号｜队列｜切歌｜暂停｜继续｜停止｜音量 0-100\n也可以打开网页端搜索、粘贴链接点歌、拖动整理队列").await;
        }
        _ => {
            if let Some(rest) = text.strip_prefix("音量") {
                if !admin {
                    reply(st, &target, "只有管理员可以调整音量").await;
                    return;
                }
                if let Ok(n) = rest.trim().parse::<i64>() {
                    let n = n.clamp(0, 100);
                    core::set_volume(st, n).await;
                    reply(st, &target, &format!("音量已设为 {n}%")).await;
                } else {
                    reply(st, &target, "用法：音量 0-100").await;
                }
            }
            // 其他闲聊不回应，避免刷屏
        }
    }
}
