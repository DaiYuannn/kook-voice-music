use super::{api, core, json, panel::short, resolver, s_of, AppState, Value};
use crate::state::Track;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Offer {
    channel: String,
    user: String,
    key: String,
    tracks: Vec<Track>,
    expires: Instant,
}
fn offers() -> &'static Mutex<Vec<Offer>> {
    static LIST: OnceLock<Mutex<Vec<Offer>>> = OnceLock::new();
    LIST.get_or_init(Default::default)
}
fn card(query: &str, key: &str, rows: &[(Track, bool)]) -> Value {
    let plain = |s: &str| json!({"type":"plain-text","content":s});
    let mut modules = vec![
        json!({"type":"header","text":plain(&format!("选一个版本 · {}",short(query,20)))}),
        json!({"type":"context","elements":[plain("仅你可见   ·   2 分钟内任选一首")]}),
    ];
    for (i, (t, vip)) in rows.iter().enumerate() {
        let duration = t
            .duration_ms
            .filter(|n| *n > 0)
            .map(|n| format!("  ·  {}:{:02}", n / 60000, n / 1000 % 60))
            .unwrap_or_default();
        let title = format!(
            "{}  ·  {}\n{}{}{}",
            short(&t.title, 24),
            short(t.artist.as_deref().unwrap_or("未知歌手"), 14),
            core::source_label(&t.source),
            duration,
            if *vip { "  ·  VIP" } else { "" }
        );
        modules.push(json!({"type":"section","mode":"right","text":plain(&title),"accessory":{
 "type":"button","theme":"success","click":"return-val","value":format!("pick:{key}:{i}"),"text":plain("＋ 点歌")}}));
    }
    json!([{"type":"card","color":"#1ED760","theme":"success","size":"lg","modules":modules}])
}
async fn send(st: &AppState, ch: &str, user: &str, kind: i32, text: &str) -> bool {
    let result = api(
        &st.cfg,
        reqwest::Method::POST,
        "/message/create",
        Some(json!({
 "target_id":ch,"temp_target_id":user,"type":kind,"content":text})),
    )
    .await;
    if let Err(e) = result {
        tracing::warn!(error=%e,"发送选歌提示失败");
        return false;
    }
    true
}
pub(super) async fn search(st: &AppState, channel: String, user: String, name: String, q: String) {
    if q.is_empty() {
        send(st, &channel, &user, 1, "试试「搜歌 晴天」").await;
        return;
    }
    let (items, errs) = resolver::search_all(&st.cfg, &q, "all", 4).await;
    let rows: Vec<_> = items
        .iter()
        .take(4)
        .map(|x| (core::track_from_search(x, &name), x.vip))
        .collect();
    if rows.is_empty() {
        send(
            st,
            &channel,
            &user,
            1,
            if errs.is_empty() {
                "没有找到，换个关键词试试"
            } else {
                "音源暂时不可用，请稍后再试"
            },
        )
        .await;
        return;
    }
    let key = resolver::random_token(20);
    let content = card(&q, &key, &rows).to_string();
    {
        let mut list = offers().lock().unwrap();
        list.retain(|o| o.expires > Instant::now());
        if list.len() >= 128 {
            list.remove(0);
        }
        list.push(Offer {
            channel: channel.clone(),
            user: user.clone(),
            key: key.clone(),
            tracks: rows.into_iter().map(|x| x.0).collect(),
            expires: Instant::now() + Duration::from_secs(120),
        });
    }
    if !send(st, &channel, &user, 10, &content).await {
        offers().lock().unwrap().retain(|o| o.key != key);
    }
}
fn take(list: &mut Vec<Offer>, ch: &str, user: &str, value: &str) -> Option<Track> {
    let (key, idx) = value.strip_prefix("pick:")?.split_once(':')?;
    let i = idx.parse::<usize>().ok()?;
    let pos = list.iter().position(|o| {
        o.key == key
            && o.user == user
            && o.channel == ch
            && o.expires > Instant::now()
            && i < o.tracks.len()
    })?;
    Some(list.swap_remove(pos).tracks.swap_remove(i))
}
pub(super) async fn choose(st: &AppState, body: &Value) {
    let ch = s_of(body, "target_id");
    let user = s_of(body, "user_id");
    if user.is_empty() || ch.is_empty() {
        return;
    }
    let track = take(
        &mut offers().lock().unwrap(),
        &ch,
        &user,
        &s_of(body, "value"),
    );
    let msg = if let Some(t) = track {
        let title = short(&t.title, 32);
        let id = t.id.clone();
        let s = core::enqueue(st,t).await;
        if s.current.as_ref().is_some_and(|c| c.track.id == id) {
            format!("已提交播放 · {title}")
        } else {
            format!("已加入队列 · {title}")
        }
    } else {
        "这张选歌卡已使用或过期，请重新搜歌".into()
    };
    tokio::spawn({
        let st = st.clone();
        async move {
            send(&st, &ch, &user, 1, &msg).await;
        }
    });
}
#[cfg(test)]
fn samples() -> Vec<(Track, bool)> {
    [
        ("晴天", "qq_music", 269000),
        ("晴天 (Live)", "netease", 285000),
        ("晴天 (伴奏)", "qq_music", 270000),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, src, d))| {
        let it = resolver::SearchItem {
            source: src.into(),
            source_id: i.to_string(),
            title: title.into(),
            artist: Some("周杰伦".into()),
            album: None,
            duration_ms: Some(d),
            cover_url: None,
            vip: i == 0,
        };
        (core::track_from_search(&it, "阿夏"), it.vip)
    })
    .collect()
}
#[cfg(test)]
pub(super) fn example() -> Value {
    card("晴天", "demo", &samples())
}
#[test]
fn single_use() {
    let offer = || Offer {
        channel: "c".into(),
        user: "u".into(),
        key: "k".into(),
        tracks: samples().into_iter().map(|x| x.0).collect(),
        expires: Instant::now() + Duration::from_secs(120),
    };
    let mut l = vec![offer()];
    for (ch, user, v) in [
        ("c", "x", "pick:k:1"),
        ("x", "u", "pick:k:1"),
        ("c", "u", "pick:k:9"),
        ("c", "u", "pick:bad:0"),
    ] {
        assert!(take(&mut l, ch, user, v).is_none());
    }
    assert_eq!(
        take(&mut l, "c", "u", "pick:k:1").unwrap().title,
        "晴天 (Live)"
    );
    assert!(take(&mut l, "c", "u", "pick:k:0").is_none());
    l.push(offer());
    l[0].expires = Instant::now();
    assert!(take(&mut l, "c", "u", "pick:k:0").is_none());
}
