-- 收藏夹 / 歌单 / 歌词 / 响度 / 播放统计 / 手机扫码邀请 / 音频设置

CREATE TABLE IF NOT EXISTS favorites (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    source      TEXT NOT NULL,
    source_id   TEXT NOT NULL,
    title       TEXT NOT NULL,
    artist      TEXT,
    album       TEXT,
    cover_url   TEXT,
    duration_ms INTEGER,
    created_by  TEXT,
    created_at  INTEGER NOT NULL,
    UNIQUE(source, source_id)
);

CREATE TABLE IF NOT EXISTS playlists (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    created_by TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS playlist_items (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    source      TEXT NOT NULL,
    source_id   TEXT NOT NULL,
    title       TEXT NOT NULL,
    artist      TEXT,
    album       TEXT,
    cover_url   TEXT,
    duration_ms INTEGER,
    created_at  INTEGER NOT NULL,
    UNIQUE(playlist_id, source, source_id)
);
CREATE INDEX IF NOT EXISTS idx_playlist_items_pos ON playlist_items(playlist_id, position);

CREATE TABLE IF NOT EXISTS lyrics (
    source      TEXT NOT NULL,
    source_id   TEXT NOT NULL,
    raw         TEXT,
    translation TEXT,
    fetched_at  INTEGER NOT NULL,
    PRIMARY KEY(source, source_id)
);

CREATE TABLE IF NOT EXISTS media_loudness (
    cache_key   TEXT PRIMARY KEY,
    lufs        REAL NOT NULL,
    true_peak   REAL NOT NULL,
    analyzed_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS play_events (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id     TEXT,
    source       TEXT,
    source_id    TEXT,
    title        TEXT NOT NULL,
    artist       TEXT,
    requested_by TEXT,
    started_at   INTEGER NOT NULL,
    ended_at     INTEGER,
    played_ms    INTEGER,
    completed    INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_play_events_started ON play_events(started_at);
CREATE INDEX IF NOT EXISTS idx_play_events_track ON play_events(source, source_id);
CREATE INDEX IF NOT EXISTS idx_play_events_by ON play_events(requested_by, started_at);

CREATE TABLE IF NOT EXISTS invites (
    token      TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    max_uses   INTEGER NOT NULL DEFAULT 0,
    uses       INTEGER NOT NULL DEFAULT 0,
    revoked    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS player_audio (
    id   INTEGER PRIMARY KEY CHECK (id = 1),
    json TEXT NOT NULL
);
