//! 音频引擎：状态变化 → 语音会话（voice/join 一次）→ FFmpeg 解码 PCM → 增益 → libopus → RTP(UDP)。

use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::net::UdpSocket;
use tokio::process::Command;

use crate::core;
use crate::kook::{self, VoiceInfo};
use crate::state::{AppState, CurrentTrack, Snapshot};

struct VoiceSession {
    channel_id: String,
    info: VoiceInfo,
    sock: Arc<UdpSocket>,
    joined_at_ms: i64,
}

static VOICE: OnceLock<tokio::sync::Mutex<Option<VoiceSession>>> = OnceLock::new();
static PLAYTASK: OnceLock<tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> = OnceLock::new();
static LAST_LEAVE: OnceLock<tokio::sync::Mutex<Option<Instant>>> = OnceLock::new();
static CUR_KEY: OnceLock<std::sync::Mutex<String>> = OnceLock::new();
static STREAMING: AtomicBool = AtomicBool::new(false);
static PACKETS_SENT: AtomicU64 = AtomicU64::new(0);
/// 同一语音会话内 RTP 序号/时间戳必须连续（切歌只换内容，不重置 SSRC）。
/// 每次新 voice/join 时随机一次初值，之后所有曲目/seek 共用同一组递增计数器。
static RTP_SEQ: AtomicU32 = AtomicU32::new(0);
static RTP_TS: AtomicU32 = AtomicU32::new(0);

fn voice_cell() -> &'static tokio::sync::Mutex<Option<VoiceSession>> {
    VOICE.get_or_init(|| tokio::sync::Mutex::new(None))
}
fn play_cell() -> &'static tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>> {
    PLAYTASK.get_or_init(|| tokio::sync::Mutex::new(None))
}
fn last_leave_cell() -> &'static tokio::sync::Mutex<Option<Instant>> {
    LAST_LEAVE.get_or_init(|| tokio::sync::Mutex::new(None))
}
fn cur_key_cell() -> &'static std::sync::Mutex<String> {
    CUR_KEY.get_or_init(|| std::sync::Mutex::new(String::new()))
}

pub async fn status_snapshot() -> Value {
    let (ch, target) = {
        let g = voice_cell().lock().await;
        match g.as_ref() {
            Some(v) => (
                Some(v.channel_id.clone()),
                Some(format!("{}:{}", v.info.ip, v.info.port)),
            ),
            None => (None, None),
        }
    };
    let key = cur_key_cell().lock().unwrap().clone();
    json!({
        "current_key": key,
        "streaming": STREAMING.load(Ordering::Relaxed),
        "paused": false,
        "packets_sent": PACKETS_SENT.load(Ordering::Relaxed),
        "voice_channel": ch,
        "voice_target": target,
    })
}

pub fn spawn_supervisor(st: AppState) {
    let st2 = st.clone();
    let st3 = st.clone();
    tokio::spawn(async move { supervisor(st).await });
    tokio::spawn(async move { keepalive_loop(st2).await });
    tokio::spawn(async move { idle_loop(st3).await });
}

/// 以「当前曲目实例」为键：track_id + 曲目实例开始时间（重播同曲也会重新开始；暂停/恢复不变）。
fn key_of(s: &Snapshot) -> String {
    match &s.current {
        Some(c) => format!("{}:{}", c.track.id, c.started_at_ms),
        None => String::new(),
    }
}

async fn supervisor(st: AppState) {
    let mut rx = st.tx.subscribe();
    let init = {
        let g = st.snap.lock().await;
        st.snapshot_of(&g)
    };
    let mut delivered = init.revision;
    let mut cur_key = String::new();
    apply(&st, &init, &mut cur_key).await;
    loop {
        let change = match rx.recv().await {
            Ok(ev) => ev,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                let snap = st.snap.lock().await.clone();
                delivered = snap.revision;
                apply(&st, &snap, &mut cur_key).await;
                continue;
            }
            Err(_) => break,
        };
        if change.snap.revision <= delivered {continue;}
        delivered = change.snap.revision;
        let snap = &change.snap;
        apply(&st, snap, &mut cur_key).await;
    }
}

async fn apply(st: &AppState, s: &Snapshot, cur_key: &mut String) {
    let k = key_of(s);
    if k == *cur_key {
        return;
    }
    *cur_key = k.clone();
    *cur_key_cell().lock().unwrap() = k;

    let prev_task = { play_cell().lock().await.take() };
    if let Some(h) = prev_task {
        h.abort();
        let _ = h.await;
        STREAMING.store(false, Ordering::Relaxed);
    }

    match &s.current {
        Some(cur) => {
            let cur = cur.clone();
            let st2 = st.clone();
            // 从快照的 position_ms 起播（seek 后 key 变化会带着新位置重启解码）
            let start_ms = s.position_ms.clamp(0, 24 * 3600 * 1000);
            let h = tokio::spawn(async move { playback_task(st2, cur, start_ms).await });
            *play_cell().lock().await = Some(h);
        }
        None => {
            // 空闲（无歌在播）后先留在频道里（keep-alive 45s），由 idle_loop 计时到点再离房并清缓存；
            // 期间若来了新歌则由新任务接管，计时自动归零。
            tracing::debug!("playback task ended; idle timer is handled by idle_loop");
        }
    }
}

/// 空闲超时 / 手动离开语音频道：先离开语音，再清空媒体缓存（只保留队列歌曲元数据，下次播放重新拉取）。
/// 手动触发要求处于空闲（无歌播放中）；空闲计时由 idle_loop 在超时后直接调用内部版本。
pub async fn force_leave(st: &AppState) -> Result<(), String> {
    {
        let g = st.snap.lock().await;
        if g.current.is_some() && !g.paused {
            return Err("正在播放中，不能离开语音频道（可先停止/暂停）".to_string());
        }
    }
    end_session(st).await;
    Ok(())
}

/// 结束一次使用：若还停在暂停曲上则把它放回队首（保留列表），离房，清缓存。
async fn end_session(st: &AppState) {
    {
        let (has_current, paused) = {
            let g = st.snap.lock().await;
            (g.current.is_some(), g.paused)
        };
        if has_current {
            let _ = paused;
            let _ = crate::core::stop(st).await; // current -> queue 首位
        }
    }
    drop_voice(st).await;
    crate::cache::purge_all(st).await;
}

/// 空闲计时器：已加入语音且（没有在播的曲目 或 处于暂停）持续 N 秒 → 自动离房 + 清缓存。
/// 队列歌曲 / 当前曲目（放回队首）都保留在 SQLite，下次使用直接从列表继续。
async fn idle_loop(st: AppState) {
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    tick.tick().await;
    let mut idle_since: Option<i64> = None;
    loop {
        tick.tick().await;
        let secs = st.cfg.voice_idle_leave_secs;
        let joined = { voice_cell().lock().await.is_some() };
        if !joined {
            idle_since = None;
            continue;
        }
        let (has_current, paused) = {
            let g = st.snap.lock().await;
            (g.current.is_some(), g.paused)
        };
        let idle = !has_current || paused;
        if !idle {
            idle_since = None;
            continue;
        }
        let now = crate::state::now_ms();
        let since = *idle_since.get_or_insert(now);
        if secs == 0 {
            continue;
        }
        if now - since >= (secs as i64) * 1000 {
            tracing::info!(idle_secs = secs, "voice idle timeout: leaving channel & purging cache (queue kept)");
            end_session(&st).await;
            idle_since = None;
        }
    }
}

async fn drop_voice(st: &AppState) {
    let taken = { voice_cell().lock().await.take() };
    if let Some(v) = taken {
        let ch = v.channel_id.clone();
        tracing::info!(channel = %ch, "voice leave");
        if let Err(e) = kook::voice_leave(&st.cfg, &ch).await {
            tracing::warn!(error = %e, "voice/leave failed");
        }
        *last_leave_cell().lock().await = Some(Instant::now());
    }
}

async fn ensure_voice(st: &AppState) -> Result<(VoiceInfo, Arc<UdpSocket>), String> {
    let ch = st
        .cfg
        .voice_channel_id
        .clone()
        .ok_or_else(|| "KOOK_VOICE_CHANNEL_ID 未配置".to_string())?;
    {
        let g = voice_cell().lock().await;
        if let Some(v) = g.as_ref() {
            if v.channel_id == ch {
                return Ok((v.info.clone(), v.sock.clone()));
            }
        }
    }
    drop_voice(st).await;
    // 官方：退出后有一定时间留给断线重连，2-3s 内再次 join 容易报错
    if let Some(t0) = *last_leave_cell().lock().await {
        let el = t0.elapsed();
        if el < Duration::from_millis(2600) {
            tokio::time::sleep(Duration::from_millis(2600) - el).await;
        }
    }
    let info = kook::voice_join(&st.cfg, &ch).await?;
    let std_sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("udp bind: {e}"))?;
    std_sock.set_nonblocking(true).map_err(|e| format!("udp nonblocking: {e}"))?;
    let sock = Arc::new(UdpSocket::from_std(std_sock).map_err(|e| format!("udp from_std: {e}"))?);
    let local = sock.local_addr().map(|a| a.to_string()).unwrap_or_default();
    tracing::info!(
        channel = %ch, media = %format!("{}:{}", info.ip, info.port),
        local_udp = %local, bitrate = info.bitrate, ssrc = %info.audio_ssrc,
        pt = %info.audio_pt, rtcp_mux = info.rtcp_mux, "voice joined"
    );
    // 新语音会话：随机初始化一次 RTP 序号/时间戳；之后切歌/seek 都沿用递增计数器
    RTP_SEQ.store((rand::random::<u16>()) as u32, Ordering::Relaxed);
    RTP_TS.store(rand::random::<u32>(), Ordering::Relaxed);
    let mut g = voice_cell().lock().await;
    *g = Some(VoiceSession {
        channel_id: ch,
        info: info.clone(),
        sock: sock.clone(),
        joined_at_ms: crate::state::now_ms(),
    });
    Ok((info, sock))
}

async fn playback_task(st: AppState, cur: CurrentTrack, start_ms: i64) {
    // 输入源：本地路径 | 在线音源（B站/网易云/QQ音乐，命中 10G 缓存或现场下载）| 直链
    let referer: Option<String> = None;
    let is_online = matches!(cur.track.source.as_str(), "bilibili" | "netease" | "qq_music");
    let input: String = if let Some(p) = cur.track.local_path.clone() {
        p
    } else if is_online {
        let mut sid = cur.track.source_id.clone().unwrap_or_default();
        if cur.track.source == "bilibili" && sid.is_empty() {
            sid = crate::resolver::extract_bvid(cur.track.stream_url.as_deref().unwrap_or(""))
                .unwrap_or_default();
        }
        if sid.is_empty() {
            tracing::error!(title = %cur.track.title, source = %cur.track.source, "在线曲目缺少来源 id，跳过");
            let _ = core::skip_if_current(&st, &cur.track.id).await;
            return;
        }
        match crate::cache::ensure_media(&st, &cur.track.source, &sid).await {
            Ok(path) => path,
            Err(e) => {
                tracing::error!(error = %e, source = %cur.track.source, sid = %sid, title = %cur.track.title, "获取在线音频失败，跳过");
                let msg = format!("「{}」无法播放：{}", cur.track.title, e);
                st.update(|sn| sn.notice = Some(msg)).await;
                let _ = core::skip_if_current(&st, &cur.track.id).await;
                return;
            }
        }
    } else if cur.track.source == "huawei" {
        // 华为音乐导入曲目：按歌名+歌手匹配网易云/QQ音乐可播放音源
        let m = crate::resolver::match_song(&st.cfg, &cur.track.title, cur.track.artist.as_deref()).await;
        let Some(m) = m else {
            tracing::error!(title = %cur.track.title, artist = ?cur.track.artist, "华为音乐曲目未匹配到可播放音源，跳过");
            let msg = format!("「{}」未在网易云/QQ音乐找到可播放版本", cur.track.title);
            st.update(|sn| sn.notice = Some(msg)).await;
            let _ = core::skip_if_current(&st, &cur.track.id).await;
            return;
        };
        tracing::info!(title = %cur.track.title, matched_source = %m.source, matched_id = %m.source_id, "huawei track matched");
        match crate::cache::ensure_media(&st, &m.source, &m.source_id).await {
            Ok(path) => path,
            Err(e) => {
                tracing::error!(error = %e, title = %cur.track.title, "华为音乐匹配音源获取失败，跳过");
                let msg = format!("「{}」无法播放：{}", cur.track.title, e);
                st.update(|sn| sn.notice = Some(msg)).await;
                let _ = core::skip_if_current(&st, &cur.track.id).await;
                return;
            }
        }
    } else if let Some(u) = cur.track.stream_url.clone() {
        u
    } else {
        tracing::error!(title = %cur.track.title, "曲目没有可播放地址，跳过");
        let _ = core::skip_if_current(&st, &cur.track.id).await;
        return;
    };

    // 语音会话（最多重试 3 次）
    let mut last_err = String::new();
    let mut joined: Option<(VoiceInfo, Arc<UdpSocket>)> = None;
    for attempt in 1..=3u32 {
        match ensure_voice(&st).await {
            Ok(v) => {
                joined = Some(v);
                break;
            }
            Err(e) => {
                last_err = e;
                tracing::warn!(attempt, error = %last_err, "voice join 失败");
                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
        }
    }
    let (info, sock) = match joined {
        Some(v) => v,
        None => {
            tracing::error!(error = %last_err, "无法加入语音频道，播放中止（请检查 Bot 是否在语音频道且有权限）");
            return;
        }
    };
    let target = format!("{}:{}", info.ip, info.port);

    // FFmpeg：解码 → s16le 48k stereo stdout（只做解码/重采样，不碰网络）
    let ffmpeg_bin = std::env::var("KOOK_MUSIC_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_string());

    // 响度归一化：离线分析结果命中则直接得到线性增益；缺失则后台异步分析（当前按 0dB）
    let audio_cfg = st.audio.read().map(|g| g.clone()).unwrap_or_default();
    let norm_mult = if audio_cfg.normalize {
        match crate::loudness::ensure_gain(&st.db, &cur.track, &input, audio_cfg.target_lufs, &ffmpeg_bin).await {
            Some(db) => 10f32.powf(db / 20.0).clamp(0.1, 4.0),
            None => 1.0,
        }
    } else {
        1.0
    };

    let mut cmd = Command::new(&ffmpeg_bin);
    cmd.arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostats")
        .arg("-nostdin")
        .arg("-threads")
        .arg("1");
    if start_ms > 300 {
        // 输入侧快速 seek（FFmpeg 会定位到最近关键帧后解码丢弃至目标位置）
        cmd.arg("-ss").arg(format!("{:.3}", start_ms as f64 / 1000.0));
    }
    if let Some(r) = &referer {
        cmd.arg("-user_agent").arg(crate::resolver::BILI_UA);
        cmd.arg("-headers").arg(format!("Referer: {r}\r\n"));
    }
    cmd.arg("-i")
        .arg(&input)
        .arg("-vn")
        .arg("-f")
        .arg("s16le")
        .arg("-ar")
        .arg("48000")
        .arg("-ac")
        .arg("2")
        .arg("pipe:1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "启动 ffmpeg 失败");
            let _ = core::skip_if_current(&st, &cur.track.id).await;
            return;
        }
    };
    let mut stdout = match child.stdout.take() {
        Some(s) => s,
        None => return,
    };
    if let Some(mut stderr) = child.stderr.take() {
        tokio::spawn(async move {
            let mut acc = String::new();
            let mut buf = [0u8; 256];
            loop {
                match stderr.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if acc.len() > 4000 {
                            let keep = acc.len() - 2000;
                            acc = acc[keep..].to_string();
                        }
                    }
                }
            }
            let t = acc.trim();
            if !t.is_empty() {
                tracing::warn!(ffmpeg_stderr = %t.chars().take(300).collect::<String>(), "ffmpeg");
            }
        });
    }

    // libopus：48k stereo / 20ms 帧 / 码率=join.bitrate / 关 VBR（避免超 120% 被关流）
    let bitrate = (info.bitrate as i32).clamp(8_000, 256_000);
    let mut enc = match opus::Encoder::new(48000, opus::Channels::Stereo, opus::Application::Audio) {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(error = %e, "创建 opus 编码器失败");
            return;
        }
    };
    let _ = enc.set_bitrate(opus::Bitrate::Bits(bitrate));
    let _ = enc.set_vbr(false);
    let _ = enc.set_complexity(st.cfg.opus_complexity.clamp(0, 10) as i32);
    let _ = enc.set_signal(opus::Signal::Music);
    let _ = enc.set_inband_fec(false);

    let ssrc: u32 = info.audio_ssrc.parse().unwrap_or(1111);
    let pt: u8 = info.audio_pt.parse().unwrap_or(111).min(127);
    let mut first = true;

    let mut buf = vec![0u8; 3840]; // 960 采样 × 2ch × 2byte
    let mut pcm = vec![0i16; 1920];
    let mut packet = vec![0u8; 4012]; // RTP header followed by Opus output
    let mut ticker = tokio::time::interval(Duration::from_millis(20));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await;
    let mut audio_last = audio_cfg.clone();
    let mut eq_chain = crate::dsp::Chain::new(&audio_last, 48000.0);

    STREAMING.store(true, Ordering::Relaxed);
    st.update(|sn| sn.notice = None).await;
    tracing::info!(title = %cur.track.title, input = %input, target = %target, bitrate, ssrc, pt, start_ms, "playback started");

    let mut eof = false;
    loop {
        // 暂停：停止读/发（不丢已解码帧；FFmpeg 管道反压自然阻塞）
        if st.audio_paused.load(Ordering::Acquire) {
            st.wait_until_playing().await;
        }
        match stdout.read_exact(&mut buf).await {
            Ok(_) => {}
            Err(e) => {
                if e.kind() != std::io::ErrorKind::UnexpectedEof {
                    tracing::warn!(error = %e, "pcm read error");
                }
                eof = true;
                break;
            }
        }
        let cur_audio = st.audio.read().map(|g| g.clone()).unwrap_or_default();
        if cur_audio != audio_last {
            eq_chain = crate::dsp::Chain::new(&cur_audio, 48000.0);
            audio_last = cur_audio;
        }
        let vol = st.audio_volume.load(Ordering::Relaxed) as f32 / 100.0 * norm_mult;
        if eq_chain.flat {
            if (vol - 1.0).abs() < 0.001 {
                for i in 0..1920 {
                    pcm[i] = i16::from_le_bytes([buf[i * 2], buf[i * 2 + 1]]);
                }
            } else {
                for i in 0..1920 {
                    let s = i16::from_le_bytes([buf[i * 2], buf[i * 2 + 1]]) as f32;
                    pcm[i] = (s * vol).round().clamp(-32768.0, 32767.0) as i16;
                }
            }
        } else {
            for f in 0..960 {
                let l = i16::from_le_bytes([buf[f * 4], buf[f * 4 + 1]]) as f32;
                let r = i16::from_le_bytes([buf[f * 4 + 2], buf[f * 4 + 3]]) as f32;
                let (l, r) = eq_chain.process(l, r);
                pcm[f * 2] = (l * vol).round().clamp(-32768.0, 32767.0) as i16;
                pcm[f * 2 + 1] = (r * vol).round().clamp(-32768.0, 32767.0) as i16;
            }
        }
        let len = match enc.encode(&pcm, &mut packet[12..]) {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(error = %e, "opus encode failed");
                continue;
            }
        };
        // 序号/时间戳原子递增：切歌、seek、旧任务残留包都不会造成同 SSRC 下跳变/重号
        let seq = (RTP_SEQ.fetch_add(1, Ordering::Relaxed) & 0xFFFF) as u16;
        let ts = RTP_TS.fetch_add(960, Ordering::Relaxed);
        packet[0] = 0x80;
        packet[1] = if first {0x80 | pt} else {pt};
        packet[2..4].copy_from_slice(&seq.to_be_bytes());
        packet[4..8].copy_from_slice(&ts.to_be_bytes());
        packet[8..12].copy_from_slice(&ssrc.to_be_bytes());
        match sock.send_to(&packet[..12+len], &target).await {
            Ok(_) => {
                PACKETS_SENT.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => tracing::warn!(error = %e, target = %target, "udp send failed"),
        }
        first = false;
        ticker.tick().await;
    }

    STREAMING.store(false, Ordering::Relaxed);
    let _ = child.kill().await;
    tracing::info!(title = %cur.track.title, eof, "playback ended");

    if eof {
        let db = st.db.clone();
        let tr = cur.track.clone();
        tokio::spawn(async move { crate::stats::mark_completed(&db, &tr).await; });
        let _ = core::skip_if_current(&st, &cur.track.id).await;
    }
}

async fn keepalive_loop(st: AppState) {
    let mut tick = tokio::time::interval(Duration::from_secs(45));
    tick.tick().await;
    loop {
        tick.tick().await;
        let ch = {
            let g = voice_cell().lock().await;
            g.as_ref().map(|v| v.channel_id.clone())
        };
        if let Some(ch) = ch {
            let idle = !STREAMING.load(Ordering::Relaxed) || st.audio_paused.load(Ordering::Relaxed);
            if idle {
                if let Err(e) = kook::voice_keepalive(&st.cfg, &ch).await {
                    tracing::warn!(error = %e, "voice/keep-alive failed");
                }
            }
        }
    }
}
