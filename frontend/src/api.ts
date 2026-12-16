import type { HistoryItem, ResolvedMedia, SearchItem, Snapshot } from './types'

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
  search: (q: string, source = 'all') =>
    req<{ query: string; items: SearchItem[]; warnings?: string[] }>(
      'GET',
      `/api/v1/search?q=${encodeURIComponent(q)}&source=${encodeURIComponent(source)}`,
    ),
  resolve: (url: string) => req<ResolvedMedia>('POST', '/api/v1/url/resolve', { url }),
  queueAdd: (body: {
    token?: string
    requested_by?: string
    source?: string
    source_id?: string
    title?: string
    artist?: string | null
    album?: string | null
    cover_url?: string | null
    duration_ms?: number | null
  }) => req<Snapshot>('POST', '/api/v1/queue', {...body,autoplay:true}),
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
}
