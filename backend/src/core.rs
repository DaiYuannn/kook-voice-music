//! 播放状态机的唯一写入口：HTTP API、KOOK 指令、音频引擎自动切歌都走这里。

use crate::resolver::random_token;
use crate::state::{
    now_ms, record_history, CurrentTrack, RepeatMode, ResolvedMedia, Snapshot, Track,
};
use crate::state::AppState;

pub const MAX_QUEUE_LEN: usize = 500;

fn spawn_history(st: &AppState, t: Track) {
    let db = st.db.clone();
    let t1 = t.clone();
    // 独立 spawn：避免调用方（如音频任务）被 abort 时丢历史/统计
    tokio::spawn(async move {
        crate::stats::record_start(&db, &t1).await;
    });
    let db2 = st.db.clone();
    tokio::spawn(async move {
        record_history(&db2, &t).await;
    });
}

pub fn track_from_resolved(m: &ResolvedMedia, by: &str) -> Track {
    Track {
        id: format!("q-{}", random_token(12)),
        source: m.source.clone(),
        source_id: m.source_id.clone(),
        title: m.title.clone(),
        artist: m.artist.clone(),
        album: None,
        cover_url: m.cover_url.clone(),
        duration_ms: m.duration_ms,
        local_path: None,
        stream_url: Some(m.webpage_url.clone()),
        requested_by: by.to_string(),
        broadcast_allowed: m.broadcast_allowed,
        created_at: now_ms(),
        count: 1,
    }
}

pub fn track_from_search(it: &crate::resolver::SearchItem, by: &str) -> Track {
    Track {
        id: format!("q-{}", random_token(12)),
        source: it.source.clone(),
        source_id: Some(it.source_id.clone()),
        title: it.title.clone(),
        artist: it.artist.clone(),
        album: it.album.clone(),
        cover_url: it.cover_url.clone(),
        duration_ms: it.duration_ms,
        local_path: None,
        stream_url: None,
        requested_by: by.to_string(),
        broadcast_allowed: true,
        created_at: now_ms(),
        count: 1,
    }
}

/// 曲目身份键：source + source_id；无 source_id 时按 标题+歌手+来源
pub fn track_key(t: &Track) -> String {
    match t.source_id.as_deref().filter(|s| !s.is_empty()) {
        Some(id) => format!("{}:{}", t.source, id),
        None => format!("{}:t:{}:{}", t.source, t.title, t.artist.clone().unwrap_or_default()),
    }
}

fn merge_append(queue: &mut Vec<Track>, mut track: Track) {
    track.count = track.count.max(1);
    if let Some(existing) = queue.iter_mut().find(|x| track_key(x) == track_key(&track)) {
        existing.count = existing.count.saturating_add(1).min(99);
        return;
    }
    if queue.len() < MAX_QUEUE_LEN {
        queue.push(track);
    }
}

fn merge_front(queue: &mut Vec<Track>, mut track: Track, boost: bool) {
    track.count = track.count.max(1);
    if let Some(pos) = queue.iter().position(|x| track_key(x) == track_key(&track)) {
        let mut existing = queue.remove(pos);
        if boost {
            existing.count = existing.count.saturating_add(1).min(99);
        }
        queue.insert(0, existing);
        return;
    }
    if queue.len() < MAX_QUEUE_LEN {
        queue.insert(0, track);
    }
}

/// 从队首取一首成为当前曲：count>1 时剩余次数放回队尾（避免连续重复）。
fn take_next(queue: &mut Vec<Track>) -> Option<Track> {
    if queue.is_empty() {
        return None;
    }
    let mut t = queue.remove(0);
    if t.count > 1 {
        let mut extra = t.clone();
        extra.count = t.count - 1;
        if queue.len() < MAX_QUEUE_LEN {
            queue.push(extra);
        }
    }
    t.count = 1;
    Some(t)
}

fn start_current(s: &mut Snapshot, t: Track, now: i64) {
    let mut t = t;
    t.count = 1;
    s.current = Some(CurrentTrack { track: t, started_at_ms: now });
    s.position_ms = 0;
    s.paused = false;
    s.started_at_ms = Some(now);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueMode {
    Append,
    Next,
    Now,
}

impl QueueMode {
    pub fn parse(s: Option<&str>) -> Self {
        match s.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "next" | "play_next" => QueueMode::Next,
            "now" | "play_now" => QueueMode::Now,
            _ => QueueMode::Append,
        }
    }
}

pub async fn add_track(st: &AppState, track: Track) -> Snapshot {
    st.update(|s| merge_append(&mut s.queue, track.clone())).await
}

/// Enqueue and start an idle room in one transaction. Never resume a paused song.
pub async fn enqueue(st: &AppState, track: Track) -> Snapshot {
    enqueue_mode(st, track, QueueMode::Append, true).await
}

pub async fn enqueue_mode(st: &AppState, track: Track, mode: QueueMode, autoplay: bool) -> Snapshot {
    let mut started: Option<Track> = None;
    let started_now = track.clone();
    let snap = st
        .update(|s| {
            let now = now_ms();
            match mode {
                QueueMode::Now => {
                    if let Some(cur) = s.current.take() {
                        let mut old = cur.track;
                        old.count = 1;
                        merge_append(&mut s.queue, old);
                    }
                    started = Some(started_now.clone());
                    start_current(s, started_now.clone(), now);
                }
                QueueMode::Next => {
                    let mut t = started_now.clone();
                    t.count = 1;
                    merge_front(&mut s.queue, t, true);
                    if autoplay && s.current.is_none() {
                        if let Some(next) = take_next(&mut s.queue) {
                            started = Some(next.clone());
                            start_current(s, next, now);
                        }
                    }
                }
                QueueMode::Append => {
                    let mut t = started_now.clone();
                    t.count = 1;
                    merge_append(&mut s.queue, t);
                    if autoplay && s.current.is_none() {
                        if let Some(next) = take_next(&mut s.queue) {
                            started = Some(next.clone());
                            start_current(s, next, now);
                        }
                    }
                }
            }
        })
        .await;
    if let Some(t) = started {
        spawn_history(st, t);
    }
    snap
}

pub async fn enqueue_many(st: &AppState, tracks: Vec<Track>, mode: QueueMode, autoplay: bool) -> Snapshot {
    if tracks.is_empty() {
        let g = st.snap.lock().await;
        return st.snapshot_of(&g);
    }
    let mut started: Option<Track> = None;
    let snap = st
        .update(|s| {
            let now = now_ms();
            match mode {
                QueueMode::Next => {
                    let mut front: Vec<Track> = Vec::new();
                    for t in &tracks {
                        let mut t = t.clone();
                        t.count = 1;
                        merge_append(&mut front, t);
                        if front.len() >= MAX_QUEUE_LEN {
                            break;
                        }
                    }
                    let mut rest: Vec<Track> = Vec::new();
                    for mut old in s.queue.drain(..) {
                        if let Some(existing) = front.iter_mut().find(|x| track_key(x) == track_key(&old)) {
                            existing.count = existing.count.saturating_add(old.count.max(1)).min(99);
                        } else {
                            old.count = old.count.max(1);
                            rest.push(old);
                        }
                    }
                    front.extend(rest);
                    front.truncate(MAX_QUEUE_LEN);
                    s.queue = front;
                }
                QueueMode::Append | QueueMode::Now => {
                    for t in &tracks {
                        let mut t = t.clone();
                        t.count = 1;
                        merge_append(&mut s.queue, t);
                        if s.queue.len() >= MAX_QUEUE_LEN {
                            break;
                        }
                    }
                }
            }
            if autoplay && s.current.is_none() {
                if let Some(next) = take_next(&mut s.queue) {
                    started = Some(next.clone());
                    start_current(s, next, now);
                }
            }
        })
        .await;
    if let Some(t) = started {
        spawn_history(st, t);
    }
    snap
}

pub async fn reorder_at(st: &AppState, ids: &[String], rev: Option<u64>) -> Option<Snapshot> {
    let ids = ids.to_vec();
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), move |s| {
        let mut map: std::collections::HashMap<String, Track> =
            s.queue.drain(..).map(|t| (t.id.clone(), t)).collect();
        let mut newq = Vec::with_capacity(map.len());
        for id in &ids {
            if let Some(t) = map.remove(id) {
                newq.push(t);
            }
        }
        for t in map.into_values() {
            newq.push(t);
        }
        s.queue = newq;
    })
    .await
}

/// 把指定队列项移到队首（置顶）。
pub async fn queue_top_at(st: &AppState, id: &str, rev: Option<u64>) -> Option<Snapshot> {
    let id = id.to_string();
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), move |s| {
        if let Some(pos) = s.queue.iter().position(|t| t.id == id) {
            let t = s.queue.remove(pos);
            s.queue.insert(0, t);
        }
    })
    .await
}

/// 上移/下移队列项（delta = -1 / +1）。
pub async fn queue_move_at(st: &AppState, id: &str, delta: i32, rev: Option<u64>) -> Option<Snapshot> {
    let id = id.to_string();
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), move |s| {
        if let Some(pos) = s.queue.iter().position(|t| t.id == id) {
            let target = (pos as i32 + delta).clamp(0, s.queue.len().saturating_sub(1) as i32) as usize;
            if target != pos {
                s.queue.swap(pos, target);
            }
        }
    })
    .await
}

pub async fn delete_item(st: &AppState, id: &str) -> Snapshot {
    let id = id.to_string();
    st.update(move |s| s.queue.retain(|t| t.id != id)).await
}

pub async fn clear_queue(st: &AppState) -> Snapshot {
    st.update(|s| s.queue.clear()).await
}

pub async fn play(st: &AppState) -> Snapshot {
    play_at(st, None).await.expect("unconditional update")
}

pub async fn play_at(st: &AppState, rev: Option<u64>) -> Option<Snapshot> {
    let mut started: Option<Track> = None;
    let snap = st
        .update_if(|s| rev.is_none_or(|r| r == s.revision), |s| {
            let now = now_ms();
            if s.current.is_none() {
                if let Some(t) = take_next(&mut s.queue) {
                    started = Some(t.clone());
                    start_current(s, t, now);
                }
            } else if s.paused {
                s.paused = false;
                s.started_at_ms = Some(now);
            } else {
                s.started_at_ms.get_or_insert(now);
            }
        })
        .await?;
    if let Some(t) = started {
        spawn_history(st, t);
    }
    Some(snap)
}

pub async fn pause(st: &AppState) -> Snapshot {
    pause_at(st, None).await.expect("unconditional update")
}

pub async fn pause_at(st: &AppState, rev: Option<u64>) -> Option<Snapshot> {
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), |s| {
        if s.current.is_some() && !s.paused {
            let pos = s.current_position_ms();
            s.position_ms = pos;
            s.paused = true;
            s.started_at_ms = None;
        }
    })
    .await
}

pub async fn skip(st: &AppState) -> Snapshot {
    skip_when(st, |_| true).await.expect("unconditional skip")
}

pub async fn skip_when(st: &AppState, allow: impl FnOnce(&Snapshot) -> bool) -> Option<Snapshot> {
    let mut started: Option<Track> = None;
    let snap = st
        .update_if(allow, |s| {
            let now = now_ms();
            if let Some(cur) = s.current.clone() {
                if s.repeat_mode == RepeatMode::One {
                    started = Some(cur.track.clone());
                    start_current(s, cur.track, now);
                    return;
                }
            }
            if let Some(next) = take_next(&mut s.queue) {
                started = Some(next.clone());
                start_current(s, next, now);
            } else {
                s.current = None;
                s.paused = true;
                s.position_ms = 0;
                s.started_at_ms = None;
            }
        })
        .await?;
    if let Some(t) = started {
        spawn_history(st, t);
    }
    Some(snap)
}

/// Check and advance under the same snapshot lock.
pub async fn skip_if_current(st: &AppState, expected_id: &str) -> Option<Snapshot> {
    skip_when(st, |s| s.current.as_ref().map(|c| c.track.id.as_str()) == Some(expected_id)).await
}

/// 结束当前播放：把正在播放的曲目放回队列首位（保留列表，下次直接从这首开始），清空 current。
pub async fn stop(st: &AppState) -> Snapshot {
    stop_at(st, None).await.expect("unconditional update")
}

pub async fn stop_at(st: &AppState, rev: Option<u64>) -> Option<Snapshot> {
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), |s| {
        if let Some(cur) = s.current.take() {
            let mut t = cur.track;
            t.count = 1;
            s.queue.insert(0, t);
        }
        s.paused = true;
        s.position_ms = 0;
        s.started_at_ms = None;
    })
    .await
}

/// 调整播放进度
pub async fn seek_at(st: &AppState, pos_ms: i64, rev: Option<u64>) -> Option<Snapshot> {
    let pos = pos_ms.max(0);
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), |s| {
        let Some(cur) = s.current.as_mut() else { return; };
        let now = now_ms();
        let dur = cur.track.duration_ms.unwrap_or(0);
        let target = if dur > 1000 { pos.min(dur - 200) } else { pos };
        cur.started_at_ms = now;
        s.position_ms = target;
        s.started_at_ms = Some(now);
    })
    .await
}

pub async fn set_volume(st: &AppState, v: i64) -> Snapshot {
    set_volume_at(st, v, None).await.expect("unconditional update")
}

pub async fn set_volume_at(st: &AppState, v: i64, rev: Option<u64>) -> Option<Snapshot> {
    let v = v.clamp(0, 100) as u8;
    st.update_if(|s| rev.is_none_or(|r| r == s.revision), |s| s.volume = v).await
}

pub async fn set_mode(st: &AppState, repeat: Option<RepeatMode>, shuffle: Option<bool>) -> Snapshot {
    st.update(|s| {
        if let Some(r) = repeat {
            s.repeat_mode = r;
        }
        if let Some(sh) = shuffle {
            s.shuffle = sh;
        }
    })
    .await
}

pub fn source_label(source: &str) -> &'static str {
    match source {
        "netease" => "网易云",
        "qq_music" => "QQ音乐",
        "bilibili" => "B站",
        "huawei" => "华为音乐",
        "local" => "本地",
        _ => "在线",
    }
}
