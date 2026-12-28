import type { AudioMeta, FavoriteItem, HistoryItem, InviteInfo, LyricsPayload, Playlist, PlaylistItem, PlaysReport, ResolvedMedia, SearchItem, Snapshot, TrackRef } from './types'

export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

// ---- 可选访问口令（服务端配置 KOOK_MUSIC_ACCESS_TOKEN 时启用）----
let accessToken = ''
try {
  accessToken = localStorage.getItem('km_access_token') || ''
} catch {}

export function getAccessToken(): string {
  return accessToken
}
export function setAccessToken(token: string) {
  accessToken = token.trim()
  try {
    if (accessToken) localStorage.setItem('km_access_token', accessToken)
    else localStorage.removeItem('km_access_token')
  } catch {}
}

async function req<T>(method: string, path: string, body?: unknown, revision?: number): Promise<T> {
  const hasBody = body !== undefined
  let r: Response
  try {
    r = await fetch(path, {
      method,
      credentials: 'include',
      headers: {
        ...(hasBody ? {'Content-Type':'application/json'} : {}),
        ...(revision == null ? {} : {'X-Player-Revision':String(revision)}),
        ...(accessToken ? {'X-Access-Token': accessToken} : {}),
      },
      body: hasBody ? JSON.stringify(body) : undefined,
    })
  } catch {
    throw new ApiError(0, '网络异常，请检查服务器连通性')
  }
  const text = await r.text()
  let data: any = null
  if (text) {
    try {
      data = JSON.parse(text)
    } catch {
      data = text
    }
  }
  if (!r.ok) {
    const msg = (data && (data.error || data.message)) || `请求失败（${r.status}）`
    throw new ApiError(r.status, String(msg))
  }
  return data as T
}

export interface AccountStatus {
  provider: string
  logged_in: boolean
  nickname?: string | null
  uin?: string | null
  updated_at?: number
}

export const api = {
  getState: () => req<Snapshot>('GET', '/api/v1/state'),
  search: (q: string, source = 'all', page = 1, limit = 15) =>
    req<{ query: string; items: SearchItem[]; warnings?: string[]; page?: number; has_more?: boolean }>(
      'GET',
      `/api/v1/search?q=${encodeURIComponent(q)}&source=${encodeURIComponent(source)}&page=${page}&limit=${limit}`,
    ),
  resolve: (url: string) => req<ResolvedMedia>('POST', '/api/v1/url/resolve', { url }),
  queueAdd: (body: {
    token?: string
    requested_by?: string
    mode?: 'append' | 'next' | 'now'
    autoplay?: boolean
    source?: string
    source_id?: string
    title?: string
    artist?: string | null
    album?: string | null
    cover_url?: string | null
    duration_ms?: number | null
  }) => req<Snapshot>('POST', '/api/v1/queue', {...body,autoplay: body.autoplay ?? true}),
  queueBatch: (items: TrackRef[], mode: 'append' | 'next' = 'append', requested_by?: string) =>
    req<Snapshot>('POST', '/api/v1/queue/batch', { items, mode, requested_by }),
  queueAction: (id: string, action: 'top' | 'up' | 'down', revision?: number) =>
    req<Snapshot>('PATCH', `/api/v1/queue/${encodeURIComponent(id)}`, { action, revision }, revision),
  reorder: (ids: string[], revision?: number) =>
    req<Snapshot>('PATCH', '/api/v1/queue/reorder', { ids, revision }),
  queueDelete: (id: string) => req<Snapshot>('DELETE', `/api/v1/queue/${encodeURIComponent(id)}`),
  queueClear: () => req<Snapshot>('DELETE', '/api/v1/queue'),
  play: (rev?: number) => req<Snapshot>('POST', '/api/v1/player/play', {}, rev),
  pause: (rev?: number) => req<Snapshot>('POST', '/api/v1/player/pause', {}, rev),
  skip: (rev?: number) => req<Snapshot>('POST', '/api/v1/player/skip', {}, rev),
  stop: (rev?: number) => req<Snapshot>('POST', '/api/v1/player/stop', {}, rev),
  seek: (position_ms: number, rev?: number) => req<Snapshot>('PUT', '/api/v1/player/seek', { position_ms }, rev),
  volume: (value: number, rev?: number) => req<Snapshot>('PUT', '/api/v1/player/volume', { value }, rev),
  mode: (body: { repeat?: string; shuffle?: boolean }) =>
    req<Snapshot>('PUT', '/api/v1/player/mode', body),
  history: (limit = 30) => req<{ items: HistoryItem[] }>('GET', `/api/v1/history?limit=${limit}`),
  accounts: () => req<{ netease: AccountStatus; qq: AccountStatus }>('GET', '/api/v1/accounts'),
  startQr: (provider: string) =>
    req<{ provider: string; key: string; kind: 'url' | 'image'; qr_url?: string; qr_image?: string }>(
      'POST',
      `/api/v1/accounts/${provider}/qr`,
      {},
    ),
  pollQr: (provider: string, key: string) =>
    req<{ state: string; message?: string; nickname?: string | null; logged_in?: boolean }>(
      'POST',
      `/api/v1/accounts/${provider}/qr/poll`,
      { key },
    ),
  logoutAccount: (provider: string) => req<{ ok: boolean }>('POST', `/api/v1/accounts/${provider}/logout`, {}),
  importCookie: (provider: string, cookie: string) =>
    req<{ ok: boolean; logged_in?: boolean; cookies?: number; nickname?: string | null; error?: string }>(
      'POST',
      `/api/v1/accounts/${provider}/cookie`,
      { cookie },
    ),
  historyDelete: (id: number) => req<{ ok: boolean }>('DELETE', `/api/v1/history/${id}`),
  historyClear: () => req<{ ok: boolean }>('DELETE', '/api/v1/history'),
  favorites: () => req<{ items: FavoriteItem[] }>('GET', '/api/v1/favorites'),
  favoriteAdd: (item: TrackRef, requested_by?: string) =>
    req<FavoriteItem>('POST', '/api/v1/favorites', { ...item, requested_by }),
  favoriteDelete: (id: number) => req<{ ok: boolean }>('DELETE', `/api/v1/favorites/${id}`),
  playlists: () => req<{ items: Playlist[] }>('GET', '/api/v1/playlists'),
  importPlaylist: (platform: 'netease' | 'qq_music' | 'huawei', url: string, requested_by?: string) =>
    req<{ id: string; name: string; platform: string; total: number; fetched: number; added: number; skipped: number; truncated: boolean }>(
      'POST', '/api/v1/playlists/import', { platform, url, requested_by },
    ),
  playlistCreate: (name: string, requested_by?: string) =>
    req<Playlist>('POST', '/api/v1/playlists', { name, requested_by }),
  playlistRename: (id: string, name: string) => req<{ ok: boolean }>('PATCH', `/api/v1/playlists/${encodeURIComponent(id)}`, { name }),
  playlistDelete: (id: string) => req<{ ok: boolean }>('DELETE', `/api/v1/playlists/${encodeURIComponent(id)}`),
  playlistItems: (id: string) =>
    req<{ id: string; name: string; items: PlaylistItem[] }>('GET', `/api/v1/playlists/${encodeURIComponent(id)}/items`),
  playlistAddItems: (id: string, items: TrackRef[]) =>
    req<{ added: number }>('POST', `/api/v1/playlists/${encodeURIComponent(id)}/items`, { items }),
  playlistRemoveItem: (id: string, itemId: number) =>
    req<{ ok: boolean }>('DELETE', `/api/v1/playlists/${encodeURIComponent(id)}/items/${itemId}`),
  playlistReorder: (id: string, ids: number[]) =>
    req<{ ok: boolean }>('PATCH', `/api/v1/playlists/${encodeURIComponent(id)}/reorder`, { ids }),
  playlistEnqueue: (id: string, mode: 'append' | 'next' = 'append', requested_by?: string) =>
    req<Snapshot>('POST', `/api/v1/playlists/${encodeURIComponent(id)}/enqueue`, { mode, requested_by }),
  lyrics: (source: string, source_id: string) =>
    req<LyricsPayload>('GET', `/api/v1/lyrics?source=${encodeURIComponent(source)}&source_id=${encodeURIComponent(source_id)}`),
  audioGet: () => req<AudioMeta>('GET', '/api/v1/player/audio'),
  audioPut: (body: Partial<{ normalize: boolean; target_lufs: number; eq_preset: string; eq_gains: number[]; bass_boost: number }>) =>
    req<AudioMeta>('PUT', '/api/v1/player/audio', body),
  plays: (range = '7d', limit = 20, user?: string) =>
    req<PlaysReport>('GET', `/api/v1/stats/plays?range=${encodeURIComponent(range)}&limit=${limit}${user ? `&user=${encodeURIComponent(user)}` : ''}`),
  invite: (ttlHours = 24, maxUses = 0) =>
    req<InviteInfo>('POST', '/api/v1/invite', { ttl_hours: ttlHours, max_uses: maxUses }),
  redeemInvite: (token: string) => req<{ ok: boolean; auth_required: boolean }>('POST', '/api/v1/invite/redeem', { token }),
}
