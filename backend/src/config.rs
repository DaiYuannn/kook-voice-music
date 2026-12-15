use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub web_root: PathBuf,
    pub db_path: PathBuf,
    pub library_dir: PathBuf,
    pub yt_dlp: PathBuf,
    pub admin_password: Option<String>,
    // ---- KOOK ----
    pub bot_token: Option<String>,
    pub guild_id: Option<String>,
    pub voice_channel_id: Option<String>,
    pub text_channel_id: Option<String>,
    /// 允许执行管理指令（切歌/停止/音量等）的 KOOK 用户 id；留空 = 不限制（开发期）。
    pub admin_ids: Vec<String>,
    // ---- 媒体缓存（默认 /var/lib/kook-music/cache）----
    pub cache_dir: PathBuf,
    /// 缓存上限字节数，默认 10 GiB；超出按最久未播（LRU）删除
    pub cache_max_bytes: u64,
    /// 空闲（无歌在播 / 已停止）多久后自动离开语音频道（秒）。默认 300（5 分钟）；0 = 永不自动离开
    pub voice_idle_leave_secs: u64,
}

impl Config {
    pub fn from_env() -> Self {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        let opt = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
        Self {
            port: env("KOOK_MUSIC_PORT", "8787").parse().unwrap_or(8787),
            web_root: PathBuf::from(env("KOOK_MUSIC_WEB_ROOT", "/opt/kook-music/web/dist")),
            db_path: PathBuf::from(env("KOOK_MUSIC_DB", "/var/lib/kook-music/music.db")),
            library_dir: PathBuf::from(env("KOOK_MUSIC_LIBRARY", "/srv/kook-music/library")),
            yt_dlp: PathBuf::from(env("KOOK_MUSIC_YTDLP", "/opt/kook-music/bin/yt-dlp")),
            admin_password: opt("KOOK_MUSIC_ADMIN_PASSWORD"),
            bot_token: opt("KOOK_BOT_TOKEN"),
            guild_id: opt("KOOK_GUILD_ID"),
            voice_channel_id: opt("KOOK_VOICE_CHANNEL_ID"),
            text_channel_id: opt("KOOK_TEXT_CHANNEL_ID"),
            admin_ids: opt("KOOK_ADMIN_IDS")
                .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
                .unwrap_or_default(),
            cache_dir: PathBuf::from(env("KOOK_MUSIC_CACHE_DIR", "/var/lib/kook-music/cache")),
            cache_max_bytes: env("KOOK_MUSIC_CACHE_MAX_BYTES", &(10u64 * 1024 * 1024 * 1024).to_string())
                .parse()
                .unwrap_or(10 * 1024 * 1024 * 1024),
            voice_idle_leave_secs: env("KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS", "300").parse().unwrap_or(300),
        }
    }
}
