export interface Track {
  id: string
  source: string
  source_id: string | null
  title: string
  artist: string | null
  album: string | null
  cover_url: string | null
  duration_ms: number | null
  local_path: string | null
  stream_url: string | null
  requested_by: string
  broadcast_allowed: boolean
  created_at: number
  count?: number
}

export interface CurrentTrack extends Track {
  started_at_ms: number
}

export interface Snapshot {
  revision: number
  current: CurrentTrack | null
  paused: boolean
  position_ms: number
  started_at_ms: number | null
  volume: number
  repeat_mode: 'off' | 'one' | 'all'
  shuffle: boolean
  queue: Track[]
  notice?: string | null
  server_time_ms: number
}

export interface LocalTrack {
  id: string
  path: string
  title: string
  artist: string | null
  album: string | null
  duration_ms: number | null
  ext: string
}

export interface ResolvedMedia {
  token: string
  source: string
  source_id: string | null
  title: string
  artist: string | null
  duration_ms: number | null
  cover_url: string | null
  webpage_url: string
  broadcast_allowed: boolean
  note: string | null
  created_at: number
}

export interface HistoryItem {
  id?: number
  track_id: string | null
  title: string
  artist: string | null
  source: string | null
  source_id?: string | null
  album?: string | null
  cover_url?: string | null
  duration_ms?: number | null
  by: string | null
  played_at: number
}

export interface SearchItem {
  source: string
  source_id: string
  title: string
  artist: string | null
  album: string | null
  duration_ms: number | null
  cover_url: string | null
  vip?: boolean
}


export interface TrackRef {
  source: string
  source_id?: string | null
  title: string
  artist?: string | null
  album?: string | null
  cover_url?: string | null
  duration_ms?: number | null
}

export interface FavoriteItem extends TrackRef {
  id: number
  source_id: string
  created_at?: number | null
}

export interface Playlist {
  id: string
  name: string
  created_by?: string | null
  created_at: number
  updated_at: number
  item_count: number
}

export interface PlaylistItem extends FavoriteItem {}

export interface LyricLine {
  t: number
  text: string
  tr?: string
}

export interface LyricsPayload {
  supported: boolean
  source: string
  source_id: string
  plain: boolean
  lines: LyricLine[]
  text?: string
  message?: string
}

export interface AudioSettings {
  normalize: boolean
  target_lufs: number
  eq_preset: string
  eq_gains: number[]
  bass_boost: number
}

export interface AudioMeta {
  settings: AudioSettings
  presets: { id: string; name: string; gains: number[] }[]
  bands: number[]
}

export interface InviteInfo {
  token: string
  url: string
  expires_at: number
  max_uses: number
  qr_data_url: string
  qr_png_base64: string
  auth_required: boolean
}

export interface PlaysReport {
  range: string
  total_plays: number
  completed_plays: number
  unique_tracks: number
  completion_rate: number
  top_tracks: {
    source: string
    source_id: string | null
    title: string
    artist: string | null
    plays: number
    completed: number
    last_played?: number | null
  }[]
  top_requesters: { requester: string; plays: number; tracks: number }[]
  me?: {
    requester: string
    plays: number
    completed: number
    top_tracks: { source: string; source_id: string | null; title: string; artist: string | null; plays: number }[]
  }
}
