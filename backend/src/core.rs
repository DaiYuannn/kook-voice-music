//! 播放状态机的唯一写入口：HTTP API、KOOK 指令、音频引擎自动切歌都走这里。

use crate::library::LocalTrack;
use crate::resolver::random_token;
use crate::state::{
    now_ms, record_history, CurrentTrack, RepeatMode, ResolvedMedia, Snapshot, Track,
};
use crate::state::AppState;

fn spawn_history(st: &AppState, t: Track) {
    let db = st.db.clone();
    // 独立 spawn：避免调用方（如音频任务）被 abort 时丢历史
    tokio::spawn(async move {
        record_history(&db, &t).await;
    });
}

pub fn track_from_local(f: &LocalTrack, by: &str) -> Track {
    Track {
        id: format!("q-{}", random_token(12)),
        source: "local".into(),
        source_id: Some(f.id.clone()),
        title: f.title.clone(),
        artist: f.artist.clone(),
        album: f.album.clone(),
        cover_url: None,
        duration_ms: f.duration_ms,
        local_path: Some(f.path.clone()),
        stream_url: None,
        requested_by: by.to_string(),
        broadcast_allowed: true,
        created_at: now_ms(),
    }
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
    }
}

pub async fn add_track(st: &AppState, t: Track) -> Snapshot {
    st.update(|s| s.queue.push(t)).await
}

pub async fn reorder(st: &AppState, ids: &[String]) -> Snapshot {
    let ids = ids.to_vec();
    st.update(move |s| {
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

pub async fn delete_item(st: &AppState, id: &str) -> Snapshot {
    let id = id.to_string();
    st.update(move |s| s.queue.retain(|t| t.id != id)).await
}

pub async fn clear_queue(st: &AppState) -> Snapshot {
    st.update(|s| s.queue.clear()).await
}

pub async fn play(st: &AppState) -> Snapshot {
    let mut started: Option<Track> = None;
    let snap = st
        .update(|s| {
            let now = now_ms();
            if s.current.is_none() {
                if !s.queue.is_empty() {
                    let t = s.queue.remove(0);
                    started = Some(t.clone());
                    s.current = Some(CurrentTrack { track: t, started_at_ms: now });
                    s.position_ms = 0;
                    s.paused = false;
                    s.started_at_ms = Some(now);
                }
            } else if s.paused {
                s.paused = false;
                s.started_at_ms = Some(now);
            } else {
                s.started_at_ms.get_or_insert(now);
            }
        })
        .await;
    if let Some(t) = started {
        spawn_history(st, t);
    }
    snap
}

pub async fn pause(st: &AppState) -> Snapshot {
    st.update(|s| {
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
    let mut started: Option<Track> = None;
    let snap = st
        .update(|s| {
            let now = now_ms();
            if let Some(cur) = s.current.clone() {
                if s.repeat_mode == RepeatMode::One {
                    started = Some(cur.track.clone());
                    s.current = Some(CurrentTrack { track: cur.track, started_at_ms: now });
                    s.position_ms = 0;
                    s.paused = false;
                    s.started_at_ms = Some(now);
                    return;
                }
            }
            if !s.queue.is_empty() {
                let next = s.queue.remove(0);
                started = Some(next.clone());
                s.current = Some(CurrentTrack { track: next, started_at_ms: now });
                s.position_ms = 0;
                s.paused = false;
                s.started_at_ms = Some(now);
            } else {
                s.current = None;
                s.paused = true;
                s.position_ms = 0;
                s.started_at_ms = None;
            }
        })
        .await;
    // 历史只在「新曲目开始」时记一次（避免播完/切歌各记一次导致重复）
    if let Some(t) = started {
        spawn_history(st, t);
    }
    snap
}

/// 曲目自然播完：仅当仍是 `expected_id` 时推进（避免和用户手动操作竞争）。
pub async fn skip_if_current(st: &AppState, expected_id: &str) -> Option<Snapshot> {
    {
        let g = st.snap.lock().await;
        let same = g.current.as_ref().map(|c| c.track.id.as_str()) == Some(expected_id);
        if !same {
            return None;
        }
    }
    Some(skip(st).await)
}

/// 结束当前播放：把正在播放的曲目放回队列首位（保留列表，下次直接从这首开始），清空 current。
/// 历史在开始时已记录，不再重复写。
pub async fn stop(st: &AppState) -> Snapshot {
    st.update(|s| {
        if let Some(cur) = s.current.take() {
            s.queue.insert(0, cur.track);
        }
        s.paused = true;
        s.position_ms = 0;
        s.started_at_ms = None;
    })
    .await
}

/// 调整播放进度：更新当前曲目实例的 started_at（触发音频引擎从新位置重启解码），
/// 保持暂停状态不变；若音乐时长已知会 clamp 到 [0, duration-200ms]。
pub async fn seek(st: &AppState, pos_ms: i64) -> Snapshot {
    let pos = pos_ms.max(0);
    st.update(|s| {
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
    let v = v.clamp(0, 100) as u8;
    st.update(|s| s.volume = v).await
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
        "local" => "本地",
        _ => "在线",
    }
}
