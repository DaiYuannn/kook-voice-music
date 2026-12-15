-- KOOK Music initial schema (SQLite, WAL). 幂等：可重复执行。

CREATE TABLE IF NOT EXISTS users (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    username      TEXT    NOT NULL UNIQUE,
    password_hash TEXT    NOT NULL,
    role          TEXT    NOT NULL DEFAULT 'admin',
    created_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS local_files (
    id          TEXT PRIMARY KEY,
    path        TEXT NOT NULL UNIQUE,
    title       TEXT NOT NULL,
    artist      TEXT,
    album       TEXT,
    duration_ms INTEGER,
    size        INTEGER,
    mtime       INTEGER,
    ext         TEXT
);

CREATE TABLE IF NOT EXISTS queue_items (
    id          TEXT PRIMARY KEY,
    position    INTEGER NOT NULL,
    source      TEXT NOT NULL,
    source_id   TEXT,
    title       TEXT NOT NULL,
    artist      TEXT,
    album       TEXT,
    cover_url   TEXT,
    duration_ms INTEGER,
    local_path  TEXT,
    stream_url  TEXT,
    requested_by TEXT NOT NULL DEFAULT 'web',
    broadcast_allowed INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_queue_items_position ON queue_items(position);

CREATE TABLE IF NOT EXISTS play_history (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id    TEXT,
    title       TEXT NOT NULL,
    artist      TEXT,
    source      TEXT,
    source_id   TEXT,
    album       TEXT,
    cover_url   TEXT,
    duration_ms INTEGER,
    by          TEXT,
    played_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_played_at ON play_history(played_at DESC);

CREATE TABLE IF NOT EXISTS playback_state (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    revision      INTEGER NOT NULL DEFAULT 0,
    current_json  TEXT,
    position_ms   INTEGER NOT NULL DEFAULT 0,
    paused        INTEGER NOT NULL DEFAULT 1,
    volume        INTEGER NOT NULL DEFAULT 80,
    repeat_mode   TEXT    NOT NULL DEFAULT 'off',
    shuffle       INTEGER NOT NULL DEFAULT 0,
    updated_at    INTEGER NOT NULL
);
INSERT OR IGNORE INTO playback_state (id, revision, current_json, position_ms, paused, volume, repeat_mode, shuffle, updated_at)
VALUES (1, 0, NULL, 0, 1, 80, 'off', 0, 0);

CREATE TABLE IF NOT EXISTS media_cache (
    id             TEXT PRIMARY KEY,
    path           TEXT NOT NULL,
    size           INTEGER NOT NULL DEFAULT 0,
    cached_at      INTEGER NOT NULL,
    last_played_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_media_cache_lru ON media_cache(last_played_at);
