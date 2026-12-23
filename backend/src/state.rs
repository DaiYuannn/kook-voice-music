use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::{broadcast, Mutex};

use crate::config::Config;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    One,
    All,
}
impl Default for RepeatMode {
    fn default() -> Self {
        RepeatMode::Off
    }
}
impl RepeatMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            RepeatMode::Off => "off",
            RepeatMode::One => "one",
            RepeatMode::All => "all",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "one" => RepeatMode::One,
            "all" => RepeatMode::All,
            _ => RepeatMode::Off,
        }
    }
}

fn default_count() -> u32 { 1 }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub id: String,
    pub source: String,
    pub source_id: Option<String>,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub duration_ms: Option<i64>,
    pub local_path: Option<String>,
    pub stream_url: Option<String>,
    pub requested_by: String,
    pub broadcast_allowed: bool,
    pub created_at: i64,
    /// 队列中同曲合并的待播次数（当前播放中的曲目恒为 1）
    #[serde(default = "default_count")]
    pub count: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrackRef {
    pub source: String,
    pub source_id: Option<String>,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub count: u32,
}

impl TrackRef {
    pub fn to_track(&self, by: &str) -> Track {
        Track {
            id: format!("q-{}", crate::resolver::random_token(12)),
            source: self.source.clone(),
            source_id: self.source_id.clone().filter(|s| !s.is_empty()),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            cover_url: self.cover_url.clone(),
            duration_ms: self.duration_ms,
            local_path: None,
            stream_url: None,
            requested_by: by.to_string(),
            broadcast_allowed: true,
            created_at: now_ms(),
            count: 1,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AudioSettings {
    pub normalize: bool,
    pub target_lufs: f32,
    pub eq_preset: String,
    pub eq_gains: [f32; 10],
    pub bass_boost: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            normalize: true,
            target_lufs: -16.0,
            eq_preset: "flat".into(),
            eq_gains: [0.0; 10],
            bass_boost: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CurrentTrack {
    #[serde(flatten)]
    pub track: Track,
    /// 开始/恢复播放的墙钟毫秒；进度 = position_ms + (now - started_at_ms) / 1000…
    pub started_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub revision: u64,
    pub current: Option<CurrentTrack>,
    pub paused: bool,
    /// 已播放基准毫秒（暂停时定格；播放中为起点偏移）
    pub position_ms: i64,
    pub started_at_ms: Option<i64>,
    pub volume: u8,
    pub repeat_mode: RepeatMode,
    pub shuffle: bool,
    pub queue: Vec<Track>,
    /// 给前端的瞬时提示（如某首歌取流失败被跳过）；为空表示无
    #[serde(default)]
    pub notice: Option<String>,
    pub server_time_ms: i64,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            current: None,
            paused: true,
            position_ms: 0,
            started_at_ms: None,
            volume: 80,
            repeat_mode: RepeatMode::Off,
            shuffle: false,
            queue: Vec::new(),
            notice: None,
            server_time_ms: now_ms(),
        }
    }
}

impl Snapshot {
    /// 当前播放进度（毫秒），基于 started_at 推算。
    pub fn current_position_ms(&self) -> i64 {
        if self.paused || self.current.is_none() {
            return self.position_ms;
        }
        match self.started_at_ms {
            Some(t0) => (self.position_ms + (now_ms() - t0).max(0)).max(0),
            None => self.position_ms,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub username: String,
    pub role: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResolvedMedia {
    pub token: String,
    pub source: String,
    pub source_id: Option<String>,
    pub title: String,
    pub artist: Option<String>,
    pub duration_ms: Option<i64>,
    pub cover_url: Option<String>,
    pub webpage_url: String,
    pub broadcast_allowed: bool,
    pub note: Option<String>,
    pub created_at: i64,
}

// One immutable payload per revision, serialized lazily only for live WS clients.
pub struct Change {
    pub snap: Snapshot,
    pub wire: std::sync::OnceLock<axum::extract::ws::Utf8Bytes>,
}

pub struct SharedState {
    queue_dirty: AtomicBool,
    pub db: SqlitePool,
    pub cfg: Config,
    pub snap: Mutex<Snapshot>,
    pub tx: broadcast::Sender<Arc<Change>>,
    pub sessions: RwLock<HashMap<String, Session>>,
    pub resolved: RwLock<HashMap<String, ResolvedMedia>>,
    /// 音频线程无锁读取：暂停态 / 音量（由 update() 与启动时同步）
    pub audio_paused: AtomicBool,
    resumed: tokio::sync::Notify,
    pub audio_volume: AtomicU8,
    /// 响度归一化 / 均衡器设置（引擎每帧读取，变更由 API 持锁写入）
    pub audio: RwLock<AudioSettings>,
}

pub type AppState = Arc<SharedState>;

impl SharedState {
    pub fn new(db: SqlitePool, cfg: Config) -> Self {
        let (tx, _) = broadcast::channel(8);
        Self {
            queue_dirty: AtomicBool::new(false),
            db,
            cfg,
            snap: Mutex::new(Snapshot::default()),
            tx,
            sessions: RwLock::new(HashMap::new()),
            resolved: RwLock::new(HashMap::new()),
            audio_paused: AtomicBool::new(true),
            resumed: tokio::sync::Notify::new(),
            audio_volume: AtomicU8::new(80),
            audio: RwLock::new(AudioSettings::default()),
        }
    }

    pub fn sync_audio_atomics(&self, s: &Snapshot) {
        self.audio_volume.store(s.volume, Ordering::Relaxed);
        if self.audio_paused.swap(s.paused, Ordering::AcqRel) && !s.paused {
            self.resumed.notify_waiters();
        }
    }

    pub async fn wait_until_playing(&self) {
        loop {
            // Register before reading the flag so a simultaneous resume cannot be lost.
            let signal = self.resumed.notified();
            if !self.audio_paused.load(Ordering::Acquire) { return; }
            signal.await;
        }
    }

    /// 串行改状态 → 自增 revision → 落库 → 广播。所有写操作都要走这里。
    pub async fn update<F>(&self, f: F) -> Snapshot
    where
        F: FnOnce(&mut Snapshot),
    {
        self.update_if(|_| true, f).await.expect("unconditional update")
    }

    pub async fn update_if(&self, allow: impl FnOnce(&Snapshot) -> bool,
                           f: impl FnOnce(&mut Snapshot)) -> Option<Snapshot> {
        let mut guard = self.snap.lock().await;
        if !allow(&guard) { return None; }
        let mut snap = guard.clone();
        f(&mut snap);
        let dirty = self.queue_dirty.load(Ordering::Relaxed);
        if snap == *guard && !dirty { return Some(snap); }
        snap.revision += 1;
        // Keep the old snapshot intact until the transaction completes.
        // A cancelled or failed transaction forces a full repair on the next write.
        self.queue_dirty.store(true, Ordering::Relaxed);
        let old = (!dirty).then_some(guard.queue.as_slice());
        match persist_snapshot(&self.db, &snap, old).await {
            Ok(()) => self.queue_dirty.store(false, Ordering::Relaxed),
            Err(e) => tracing::error!(error = %e, "persist snapshot failed"),
        }
        snap.server_time_ms = now_ms();
        self.sync_audio_atomics(&snap);
        *guard = snap.clone();
        if self.tx.receiver_count() > 0 {
            let _ = self.tx.send(Arc::new(Change { snap: snap.clone(), wire: Default::default() }));
        }
        drop(guard);
        Some(snap)
    }

    pub fn snapshot_of(&self, s: &Snapshot) -> Snapshot {
        let mut c = s.clone();
        c.server_time_ms = now_ms();
        c
    }
}

async fn persist_snapshot(db: &SqlitePool, s: &Snapshot, old: Option<&[Track]>) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    // Preserve unchanged rows. Appending one track now inserts exactly one row.
    let prefix = old.map_or(0, |q| q.iter().zip(&s.queue).take_while(|(a,b)| a==b).count());
    if old.is_none_or(|q| q.len() > prefix) {
        sqlx::query("DELETE FROM queue_items WHERE position >= ?")
            .bind(prefix as i64).execute(&mut *tx).await?;
    }
    for (i, t) in s.queue.iter().enumerate().skip(prefix) {
        sqlx::query(
            "INSERT INTO queue_items (id, position, source, source_id, title, artist, album, cover_url, duration_ms, local_path, stream_url, requested_by, broadcast_allowed, created_at, count)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(i as i64)
        .bind(&t.source)
        .bind(&t.source_id)
        .bind(&t.title)
        .bind(&t.artist)
        .bind(&t.album)
        .bind(&t.cover_url)
        .bind(t.duration_ms)
        .bind(&t.local_path)
        .bind(&t.stream_url)
        .bind(&t.requested_by)
        .bind(if t.broadcast_allowed { 1_i64 } else { 0_i64 })
        .bind(t.created_at)
        .bind(t.count.max(1) as i64)
        .execute(&mut *tx)
        .await?;
    }
    let current_json = match &s.current {
        Some(c) => Some(serde_json::to_string(c)?),
        None => None,
    };
    sqlx::query(
        "UPDATE playback_state SET revision=?, current_json=?, position_ms=?, paused=?, volume=?, repeat_mode=?, shuffle=?, updated_at=? WHERE id=1",
    )
    .bind(s.revision as i64)
    .bind(current_json)
    .bind(s.current_position_ms())
    .bind(if s.paused { 1_i64 } else { 0_i64 })
    .bind(s.volume as i64)
    .bind(s.repeat_mode.as_str())
    .bind(if s.shuffle { 1_i64 } else { 0_i64 })
    .bind(now_ms())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn record_history(db: &SqlitePool, t: &Track) {
    // 同一首歌只保留最近一次：「最近播放」去重（有 source_id 按 source+source_id，否则按 标题+歌手+来源）
    let sid = t.source_id.clone().unwrap_or_default();
    if !sid.is_empty() {
        let _ = sqlx::query("DELETE FROM play_history WHERE source = ? AND source_id = ?")
            .bind(&t.source)
            .bind(&sid)
            .execute(db)
            .await;
    } else {
        let _ = sqlx::query(
            "DELETE FROM play_history WHERE (source_id IS NULL OR source_id = '') AND title = ? AND IFNULL(artist,'') = ? AND IFNULL(source,'') = ?",
        )
        .bind(&t.title)
        .bind(t.artist.clone().unwrap_or_default())
        .bind(&t.source)
        .execute(db)
        .await;
    }
    let r = sqlx::query(
        "INSERT INTO play_history (track_id, title, artist, source, source_id, album, cover_url, duration_ms, by, played_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&t.id)
    .bind(&t.title)
    .bind(&t.artist)
    .bind(&t.source)
    .bind(&t.source_id)
    .bind(&t.album)
    .bind(&t.cover_url)
    .bind(t.duration_ms)
    .bind(&t.requested_by)
    .bind(now_ms())
    .execute(db)
    .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, "insert history failed");
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;
    async fn setup() -> SharedState {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1)
            .connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(include_str!("../migrations/0001_init.sql")).execute(&pool).await.unwrap();
        sqlx::raw_sql(include_str!("../migrations/0002_plus.sql")).execute(&pool).await.unwrap();
        sqlx::raw_sql("ALTER TABLE queue_items ADD COLUMN count INTEGER NOT NULL DEFAULT 1").execute(&pool).await.unwrap();
        SharedState::new(pool, Config::from_env())
    }

    fn track(id: &str) -> Track {
        Track {id:id.into(), source:"local".into(), source_id:None, title:id.into(),
            artist:None, album:None, cover_url:None, duration_ms:None, local_path:None,
            stream_url:None, requested_by:"test".into(), broadcast_allowed:true, created_at:0, count:1}
    }

    #[tokio::test]
    async fn append_reorder_remove_and_repair() {
        let st=setup().await;
        for id in ["a","b","c"] {st.update(|s|s.queue.push(track(id))).await;}
        st.update(|s|s.queue.swap(1,2)).await;
        st.update(|s|{s.queue.pop();}).await;
        let load=||crate::db::load_snapshot(&st.db);
        assert_eq!(load().await.unwrap().queue,vec![track("a"),track("c")]);
        sqlx::query("CREATE TRIGGER fail BEFORE INSERT ON queue_items BEGIN SELECT RAISE(ABORT,'test'); END")
            .execute(&st.db).await.unwrap();
        st.update(|s|s.queue.push(track("d"))).await;
        assert!(st.queue_dirty.load(Ordering::Relaxed));
        sqlx::query("DROP TRIGGER fail").execute(&st.db).await.unwrap();
        let fixed=st.update(|s|s.volume=50).await;
        assert_eq!(load().await.unwrap().queue,fixed.queue);
        assert!(!st.queue_dirty.load(Ordering::Relaxed));
        st.update(|s|s.queue.clear()).await;
        assert!(load().await.unwrap().queue.is_empty());
    }

    #[tokio::test]
    async fn no_op_and_resume() {
        let st=setup().await;
        let mut rx=st.tx.subscribe();
        assert_eq!(st.update(|s|s.paused=true).await.revision,0);
        assert!(rx.try_recv().is_err());
        let resumed=async {
            tokio::task::yield_now().await;
            st.update(|s|s.paused=false).await
        };
        let (_,s)=tokio::time::timeout(std::time::Duration::from_secs(2),async{
            tokio::join!(st.wait_until_playing(),resumed)
        }).await.unwrap();
        assert_eq!(rx.recv().await.unwrap().snap,s);
        st.wait_until_playing().await;
    }
}
