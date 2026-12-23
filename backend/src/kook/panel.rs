use super::{api, core, json, reply, s_of, AppState, Duration, OnceLock, Value};
use crate::state::Snapshot;
use tokio::sync::Mutex;

#[derive(Default)]
struct Panel {
    channel: String,
    id: String,
    sent: String,
    bad_cover: Option<String>,
}

fn panel() -> &'static Mutex<Panel> {
    static INSTANCE: OnceLock<Mutex<Panel>> = OnceLock::new();
    INSTANCE.get_or_init(Default::default)
}

pub(super) fn short(s: &str, n: usize) -> String {
    let mut t: String = s.chars().filter(|c| !c.is_control()).take(n + 1).collect();
    if t.chars().count() > n {
        t.pop();
        t.push('…');
    }
    t
}

fn cover(s: &Snapshot) -> Option<&str> {
    let src = s.current.as_ref()?.track.cover_url.as_deref()?;
    let url = reqwest::Url::parse(src).ok()?;
    let host = url.host_str()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && src.len() <= 512
        && (host == "y.qq.com"
            || host == "y.gtimg.cn"
            || host.ends_with(".music.126.net")
            || host.ends_with(".hdslb.com")))
    .then_some(src)
}
fn render(s: &Snapshot) -> Value {
    layout(s, cover(s))
}
fn layout(s: &Snapshot, image: Option<&str>) -> Value {
    let plain = |s: &str| json!({"type":"plain-text","content":s});
    let context = |s: &str| json!({"type":"context","elements":[plain(s)]});
    let btn = |label: &str, op: &str, theme: &str| {
        json!({
            "type":"button","theme":theme,"click":"return-val",
            "value":format!("crab:{}:{op}",s.revision),"text":plain(label)
        })
    };
    let active = s.current.is_some();
    let status = if !active {
        "等待点歌"
    } else if s.paused {
        "已暂停"
    } else {
        "正在播放"
    };
    let mut modules = vec![context(&format!(
        "●  {status}    ·    频道音量 {}%",
        s.volume
    ))];
    let mut buttons = vec![];
    if let Some(c) = &s.current {
        let t = &c.track;

        let mut parts = vec![];
        if let Some(artist) = &t.artist {
            parts.push(short(artist, 18));
        }
        parts.push(core::source_label(&t.source).to_string());
        if let Some(ms) = t.duration_ms.filter(|x| *x > 0) {
            parts.push(format!("{}:{:02}", ms / 60000, ms / 1000 % 60));
        }
        if !t.requested_by.is_empty() {
            parts.push(format!("{} 点播", short(&t.requested_by, 12)));
        }
        if let Some(url) = image {
            let label = format!("{}\n{}", short(&t.title, 28), parts.join("  ·  "));
            modules.push(json!({"type":"section","mode":"left","text":plain(&label),
              "accessory":{"type":"image","src":url,"size":"lg","circle":false,"alt":"专辑封面"}}));
        } else {
            modules.push(json!({"type":"header","text":plain(&short(&t.title,32))}));
            modules.push(context(&parts.join("  ·  ")));
        }
        buttons.push(if s.paused {
            btn("继续", "play", "success")
        } else {
            btn("暂停", "pause", "success")
        });
        if matches!(s.repeat_mode, crate::state::RepeatMode::One) {
            buttons.push(btn("重播", "skip", "secondary"));
        } else if !s.queue.is_empty() {
            buttons.push(btn("下一首", "skip", "secondary"));
        }
    } else if !s.queue.is_empty() {
        buttons.push(btn("开始播放", "play", "success"));
    } else {
        modules.push(json!({"type":"header","text":plain("想听什么？")}));
    }
    if active || !s.queue.is_empty() {
        if s.volume > 0 {
            buttons.push(btn("音量 −5", "down", "secondary"));
        }
        if s.volume < 100 {
            buttons.push(btn("音量 +5", "up", "secondary"));
        }
    }
    let web_url = std::env::var("KOOK_MUSIC_PUBLIC_URL").unwrap_or_default();
    let link = json!({"type":"button","theme":"secondary","click":"link",
        "value":web_url,"text":plain("网页点歌")});
    if !buttons.is_empty() {
        modules.push(json!({"type":"action-group","elements":buttons}));
    }
    modules.push(json!({"type":"divider"}));
    if !s.queue.is_empty() {
        modules.push(context(&format!("接下来  ·  {} 首", s.queue.len())));
        let lines = s
            .queue
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, t)| {
                let artist = t
                    .artist
                    .as_deref()
                    .filter(|x| !x.is_empty())
                    .map(|x| format!("   ·   {}", short(x, 14)))
                    .unwrap_or_default();
                format!("{:02}    {}{}", i + 1, short(&t.title, 22), artist)
            })
            .collect::<Vec<_>>()
            .join("\n");
        modules.push(json!({"type":"section","text":plain(&lines)}));
    }
    if !s.queue.is_empty() {
        modules.push(json!({"type":"divider"}));
    }
    if !web_url.is_empty() {
        modules.push(json!({"type":"section","mode":"right","text":plain("搜歌 晴天  ·  选版本\n点歌 晴天  ·  直接播"),"accessory":link}));
    } else {
        modules.push(context("搜歌 晴天 · 选版本 ｜ 点歌 晴天 · 直接播"));
    }
    json!([{"type":"card","color":"#1ED760","theme":"success","size":"lg","modules":modules}])
}

async fn refresh(st: &AppState, p: &mut Panel) -> Result<(), String> {
    let snap = st.snap.lock().await.clone();
    let image = cover(&snap);
    let content = if image.is_some() && image == p.bad_cover.as_deref() {
        layout(&snap, None)
    } else {
        render(&snap)
    }
    .to_string();
    if let Err(err) = publish(st, p, content).await {
        if let Some(url) =
            image.filter(|x| Some(*x) != p.bad_cover.as_deref() && err.contains("业务失败"))
        {
            p.bad_cover = Some(url.into());
            return publish(st, p, layout(&snap, None).to_string()).await;
        }
        return Err(err);
    }
    Ok(())
}
async fn publish(st: &AppState, p: &mut Panel, content: String) -> Result<(), String> {
    if p.id.is_empty() {
        let res = api(
            &st.cfg,
            reqwest::Method::POST,
            "/message/create",
            Some(json!({"target_id":p.channel,"type":10,"content":content})),
        )
        .await?;
        p.id = s_of(&res, "msg_id");
        if p.id.is_empty() {
            return Err("缺少消息 ID".into());
        }
    } else if content != p.sent {
        api(
            &st.cfg,
            reqwest::Method::POST,
            "/message/update",
            Some(json!({"msg_id":p.id,"content":content})),
        )
        .await?;
    }
    p.sent = content;
    Ok(())
}

pub(super) fn start(st: AppState) {
    if st.cfg.bot_token.is_none() {return;}
    let mut events = st.tx.subscribe();
    tokio::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        let mut retry = false;
        loop {
            if !retry {
                if matches!(events.recv().await, Err(RecvError::Closed)) { break; }
                if panel().lock().await.id.is_empty() { continue; }
                // Bounded coalescing: continuous changes cannot starve the card.
                tokio::time::sleep(Duration::from_millis(700)).await;
            } else {
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
            events = st.tx.subscribe();
            let mut p = panel().lock().await;
            retry = false;
            if !p.id.is_empty() {
                if let Err(e) = refresh(&st, &mut p).await {
                    tracing::warn!(error=%e,"面板同步失败");
                    retry = true;
                }
            }
        }
    });
}

pub(super) async fn show(st: &AppState, target: &str) {
    let configured = std::env::var("KOOK_MUSIC_PANEL_CHANNEL_ID").unwrap_or_default();
    let mut p = panel().lock().await;
    if (!configured.is_empty() && configured != target) || (!p.id.is_empty() && p.channel != target)
    {
        drop(p);
        reply(st, target, "请到点歌文字频道使用面板").await;
        return;
    }
    p.channel = target.into();
    if p.id.is_empty() {
        p.id = std::env::var("KOOK_MUSIC_PANEL_MESSAGE_ID")
            .ok()
            .filter(|_| !configured.is_empty())
            .unwrap_or_default();
    }
    p.sent.clear();
    if let Err(e) = refresh(st, &mut p).await {
        tracing::warn!(error=%e,"打开面板失败");
        drop(p);
        reply(st, target, "面板暂不可用，可发送「点歌 歌名」").await;
    } else {
        tracing::info!(msg_id=%p.id,"KOOK 控制面板已就绪");
    }
}

fn action(p: &Panel, body: &Value, s: &Snapshot) -> Option<String> {
    if p.id.is_empty()
        || s_of(body, "msg_id") != p.id
        || s_of(body, "target_id") != p.channel
        || s_of(body, "user_id").is_empty()
    {
        return None;
    }
    let v = body["value"].as_str()?;
    let op = v.strip_prefix(&format!("crab:{}:", s.revision))?;
    match op {
        "play" if s.current.is_none() && s.queue.is_empty() => None,
        "play" if s.paused || s.current.is_none() => Some(op.into()),
        "pause" if !s.paused && s.current.is_some() => Some(op.into()),
        "skip" if s.current.is_some() => Some(op.into()),
        "up" | "down" => Some(op.into()),
        _ => None,
    }
}

pub(super) async fn click(st: &AppState, body: &Value) {
    let p = panel().lock().await;
    let s = st.snap.lock().await.clone();
    let Some(op) = action(&p, body, &s) else {
        return;
    };
    let user = s_of(body, "user_id");
    if op != "play" && !st.cfg.admin_ids.is_empty() && !st.cfg.admin_ids.contains(&user) {
        return;
    }
    let rev = Some(s.revision);
    match op.as_str() {
        "play" => core::play_at(st,rev).await,
        "pause" => core::pause_at(st,rev).await,
        "skip" => {
            core::skip_when(st, |now| now.revision == s.revision).await;
            return;
        }
        "up" => core::set_volume_at(st, (s.volume as i64 + 5).min(100),rev).await,
        "down" => core::set_volume_at(st, (s.volume as i64 - 5).max(0),rev).await,
        _ => return,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{CurrentTrack, Track};

    fn demo() -> Snapshot {
        let track = |title: &str, artist: &str| Track {
            id: title.into(),
            title: title.into(),
            artist: Some(artist.into()),
            source: "qq_music".into(),
            requested_by: "阿夏".into(),
            duration_ms: Some(269000),
            source_id: None,
            album: None,
            cover_url: None,
            local_path: None,
            stream_url: None,
            broadcast_allowed: true,
            created_at: 0,
            count: 1,
        };
        Snapshot {
            current: Some(CurrentTrack {
                track: track("晴天", "周杰伦"),
                started_at_ms: 1,
            }),
            queue: vec![
                track("夏夜晚风", "伍佰"),
                track("七里香", "周杰伦"),
                track("海阔天空", "Beyond"),
            ],
            paused: false,
            volume: 30,
            revision: 7,
            ..Default::default()
        }
    }
    #[test]
    fn reject_stale_and_unrelated() {
        let p = Panel {
            channel: "ch".into(),
            id: "msg".into(),
            ..Default::default()
        };
        let mut body =
            json!({"target_id":"ch","msg_id":"msg","user_id":"abc","value":"crab:7:skip"});
        let mut s = demo();
        assert_eq!(action(&p, &body, &s).as_deref(), Some("skip"));
        s.revision += 1;
        assert!(action(&p, &body, &s).is_none());
        s.revision = 7;
        for field in ["target_id", "msg_id", "user_id", "value"] {
            let old = body[field].take();
            assert!(action(&p, &body, &s).is_none());
            body[field] = old;
        }
    }
    #[tokio::test]
    async fn concurrent_skip_only_advances_once() {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../../migrations/0001_init.sql"))
            .execute(&db)
            .await
            .unwrap();
        let st = std::sync::Arc::new(crate::state::SharedState::new(
            db,
            crate::config::Config::from_env(),
        ));
        *st.snap.lock().await = demo();
        let (first, second) = tokio::join!(
            core::skip_when(&st, |s| s.revision == 7),
            core::skip_if_current(&st, "晴天")
        );
        assert_ne!(first.is_some(), second.is_some());
        let s = st.snap.lock().await;
        assert_eq!(s.revision, 8);
        assert_eq!(s.current.as_ref().unwrap().track.title, "夏夜晚风");
        assert_eq!(s.queue.len(), 2);
    }
    #[test]
    fn artwork_and_fallback() {
        let mut s = demo();
        for (src, allowed) in [
            ("https://y.qq.com/album.jpg", true),
            ("https://p1.music.126.net/a.jpg", true),
            ("https://unknown.invalid/a.jpg", false),
            ("http://y.qq.com/a.jpg", false),
        ] {
            s.current.as_mut().unwrap().track.cover_url = Some(src.into());
            assert_eq!(
                render(&s)[0]["modules"][1]["accessory"]["type"] == "image",
                allowed
            );
            assert_eq!(layout(&s, None)[0]["modules"][1]["type"], "header");
        }
    }
    #[test]
    fn boundaries() {
        let mut s = demo();
        s.queue.clear();
        s.volume = 0;
        let card = render(&s).to_string();
        assert!(!card.contains("下一首") && !card.contains("音量 −5"));
        s.volume = 100;
        s.repeat_mode = crate::state::RepeatMode::One;
        let card = render(&s).to_string();
        assert!(!card.contains("音量 +5") && card.contains("重播"));
    }
    #[test]
    fn card_states() {
        let mut s = demo();
        s.current.as_mut().unwrap().track.cover_url =
            Some("https://y.qq.com/music/photo_new/T002R300x300M000000MkMni19ClKG.jpg".into());
        let playing = render(&s);
        s.paused = true;
        let paused = render(&s);
        let idle = render(&Snapshot::default());
        assert!(playing.to_string().contains("暂停"));
        assert!(paused.to_string().contains("继续"));
        assert!(!idle.to_string().contains("下一首"));
        for card in [&playing, &paused, &idle] {
            for m in card[0]["modules"].as_array().unwrap() {
                if m["type"] == "action-group" {
                    assert!((1..=4).contains(&m["elements"].as_array().unwrap().len()));
                }
            }
        }
        if let Ok(dir) = std::env::var("PANEL_FIXTURES") {
            for (name, data) in [
                ("playing", playing),
                ("paused", paused),
                ("idle", idle),
                ("picker", super::super::picker::example()),
            ] {
                std::fs::write(
                    format!("{dir}/{name}.json"),
                    serde_json::to_string_pretty(&data).unwrap(),
                )
                .unwrap();
            }
        }
    }
}
