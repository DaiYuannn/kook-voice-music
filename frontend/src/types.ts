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
