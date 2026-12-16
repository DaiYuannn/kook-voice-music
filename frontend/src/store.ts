import { defineStore } from 'pinia'
import { ref } from 'vue'
import { api, ApiError, getAccessToken, setAccessToken } from './api'
import type { HistoryItem, ResolvedMedia, SearchItem, Snapshot, Track } from './types'

export const usePlayerStore = defineStore('player', () => {
  const snapshot = ref<Snapshot | null>(null)
  const authed = ref(true)
  const username = ref('')
  const wsStatus = ref<'connecting' | 'online' | 'offline'>('connecting')
  const toast = ref<{ id: number; text: string; kind: 'ok' | 'err' } | null>(null)
  /** server_time_ms - Date.now()，用来对齐服务端计时 */
  const skew = ref(0)
  const lastNotice = ref('')
  const recent = ref<HistoryItem[]>([])
  /** 服务端启用访问口令且未通过校验时为 true */
  const needToken = ref(false)
  let historyTimer: number | undefined

  /** 最近播放列表（来自 /history；曲目开始/切歌/播完时自动刷新） */
  async function refreshHistory() {
    try {
      const items = (await api.history(40)).items
      // 二次去重兜底：同一首歌只保留最新一条
      const seen = new Set<string>()
      recent.value = items.filter((h) => {
        const key = h.source_id ? `${h.source || ''}:${h.source_id}` : `${h.source || ''}:t:${h.title}:${h.artist || ''}`
        if (seen.has(key)) return false
        seen.add(key)
        return true
      }).slice(0, 30)
    } catch {}
  }
  function scheduleHistory() {
    window.clearTimeout(historyTimer)
    historyTimer = window.setTimeout(refreshHistory, 250)
  }

  let ws: WebSocket | null = null
  let retryTimer: number | undefined
  let toastTimer: number | undefined

  function notify(text: string, kind: 'ok' | 'err' = 'ok') {
    toast.value = { id: Date.now(), text, kind }
    window.clearTimeout(toastTimer)
    toastTimer = window.setTimeout(() => (toast.value = null), 2800)
  }

  function applySnapshot(s: Snapshot) {
    if (!s || (snapshot.value && s.revision < snapshot.value.revision)) return
    const previous = snapshot.value
    const changedSong = previous && s.current && previous.current?.id !== s.current.id
    snapshot.value = s
    if (s.server_time_ms) skew.value = s.server_time_ms - Date.now()
    if (s.notice) {
      if (s.notice !== lastNotice.value) {
        lastNotice.value = s.notice
        notify(s.notice, 'err')
      }
    } else {
      lastNotice.value = ''
    }
    if (changedSong) scheduleHistory()
  }

  function serverNow(): number {
    return Date.now() + skew.value
  }

  async function refresh() {
    try {
      applySnapshot(await api.getState())
      needToken.value = false
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        needToken.value = true
        return
      }
      notify((e as Error).message || '获取状态失败', 'err')
    }
  }

  /** 提交访问口令：正确则继续连 WS，错误返回 false */
  async function submitToken(token: string): Promise<boolean> {
    setAccessToken(token)
    try {
      const s = await api.getState()
      applySnapshot(s)
      needToken.value = false
      connectWs()
      void refreshHistory()
      return true
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        needToken.value = true
        return false
      }
      notify((e as Error).message || '网络异常', 'err')
      return false
    }
  }

  let watchdog: number | undefined
  let backoff = 1500
  function reconnect() {
    wsStatus.value = 'offline'
    window.clearTimeout(retryTimer)
    retryTimer = window.setTimeout(connectWs, backoff)
    backoff = Math.min(15000, backoff * 2)
  }
  function connectWs() {
    window.clearTimeout(retryTimer)
    window.clearTimeout(watchdog)
    if (needToken.value) return
    try {
      ws?.close()
    } catch {}
    const proto = location.protocol === 'https:' ? 'wss' : 'ws'
    wsStatus.value = 'connecting'
    const token = getAccessToken()
    try {
      ws = new WebSocket(`${proto}://${location.host}/ws${token ? `?token=${encodeURIComponent(token)}` : ''}`)
    } catch {
      reconnect()
      return
    }
    const socket = ws
    let beats = false
    watchdog = window.setTimeout(() => socket.close(), 6000)
    ws.onmessage = (ev) => {
      if (socket !== ws) return
      try {
        const m = JSON.parse(ev.data)
        if (m.heartbeat_ms) beats = true
        window.clearTimeout(watchdog)
        if (beats) watchdog = window.setTimeout(() => socket.close(), 55000)
        if ((m.type === 'hello' || m.type === 'state') && m.data) {
          wsStatus.value = 'online'
          backoff = 1500
          applySnapshot(m.data)
        }
      } catch {}
    }
    ws.onclose = () => {
      if (socket !== ws) return
      window.clearTimeout(watchdog)
      reconnect()
    }
    ws.onerror = () => {
      if (socket !== ws) return
      try {
        ws?.close()
      } catch {}
    }
  }

  async function init() {
    connectWs()
    void refreshHistory()
    let pending = false
    let timer: number | undefined
    let delay = 1000
    // WS 正常在线时完全不轮询；只有断线兜底走指数退避（1s→2s→…→30s），页面隐藏时暂停
    async function fallback() {
      window.clearTimeout(timer)
      if (pending || wsStatus.value === 'online' || needToken.value || document.hidden) return
      pending = true
      try {
        await refresh()
      } finally {
        pending = false
      }
      if (wsStatus.value !== 'online' && !needToken.value) {
        timer = window.setTimeout(fallback, delay)
        delay = Math.min(30000, delay * 2)
      }
    }
    function retryNow() {
      delay = 1000
      window.clearTimeout(timer)
      void fallback()
    }
    window.addEventListener('online', () => {
      connectWs()
      retryNow()
    })
    window.addEventListener('focus', retryNow)
    document.addEventListener('visibilitychange', () => {
      if (!document.hidden) retryNow()
    })
    timer = window.setTimeout(fallback, 1000)
  }

  async function run<T>(p: Promise<T>, okMsg?: string): Promise<T | undefined> {
    try {
      const r = await p
      if (okMsg) notify(okMsg)
      return r
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) await refresh()
      if (e instanceof ApiError && e.status === 401) {
        needToken.value = true
      } else {
        notify((e as Error).message || '操作失败', 'err')
      }
      return undefined
    }
  }

  const searchCache = new Map<string, { expires: number, items: SearchItem[] }>()
  async function search(q: string): Promise<SearchItem[]> {
    const cached = searchCache.get(q)
    if (cached && cached.expires > Date.now()) return cached.items
    const r = await run(api.search(q))
    if (!r) return []
    if (r.warnings && r.warnings.length) notify(r.warnings.join('；'), 'err')
    if (r.items.length && !r.warnings?.length) {
      searchCache.delete(q)
      if (searchCache.size >= 12) searchCache.delete(searchCache.keys().next().value!)
      searchCache.set(q, { expires: Date.now() + 60_000, items: r.items })
    }
    return r.items
  }

  async function addTrack(item: SearchItem) {
    const s = await run(
      api.queueAdd({
        source: item.source,
        source_id: item.source_id,
        title: item.title,
        artist: item.artist,
        album: item.album,
        cover_url: item.cover_url,
        duration_ms: item.duration_ms,
      }),
    )
    if (!s) return
    applySnapshot(s)
    if (!s.current) {
      const p = await run(api.play(s.revision))
      if (p) { applySnapshot(p); notify('已开始播放') }
    } else {
      notify('已加入队列')
    }
  }

  async function resolve(url: string): Promise<ResolvedMedia | null> {
    const r = await run(api.resolve(url))
    return r ?? null
  }

  /** 最近播放点一下：按记录里的来源信息重新点歌（空闲即播，在播则入队） */
  async function replayHistory(h: HistoryItem) {
    if (!h.source || !h.source_id) {
      notify('这条播放记录缺少来源信息，无法重播（重新搜索点歌一次即可生成可重播记录）', 'err')
      return
    }
    await addTrack({
      source: h.source,
      source_id: h.source_id,
      title: h.title,
      artist: h.artist ?? null,
      album: h.album ?? null,
      cover_url: h.cover_url ?? null,
      duration_ms: h.duration_ms ?? null,
    })
  }

  async function addToken(token: string) {
    const s = await run(api.queueAdd({ token }))
    if (!s) return
    applySnapshot(s)
    if (!s.current) {
      // 空闲时直接开播
      const p = await run(api.play(s.revision))
      if (p) { applySnapshot(p); notify('已开始播放') }
    } else {
      notify('已加入队列')
    }
  }

  async function reorder(ids: string[]) {
    const s = await run(api.reorder(ids, snapshot.value?.revision))
    if (s) applySnapshot(s)
    else await refresh()
  }

  async function remove(id: string) {
    const s = await run(api.queueDelete(id))
    if (s) applySnapshot(s)
  }

  async function clearQueue() {
    const s = await run(api.queueClear(), '已清空队列')
    if (s) applySnapshot(s)
  }

  async function play() {
    const s = await run(api.play(snapshot.value?.revision))
    if (s) applySnapshot(s)
  }
  async function pause() {
    const s = await run(api.pause(snapshot.value?.revision))
    if (s) applySnapshot(s)
  }
  async function skip() {
    const s = await run(api.skip(snapshot.value?.revision))
    if (s) applySnapshot(s)
  }
  async function stop() {
    const s = await run(api.stop(snapshot.value?.revision))
    if (s) applySnapshot(s)
  }

  async function seek(ms: number, revision = snapshot.value?.revision) {
    const s = await run(api.seek(Math.round(ms),revision))
    if (s) applySnapshot(s)
  }

  function setVolumeLocal(v: number) {
    if (snapshot.value) snapshot.value.volume = Math.max(0, Math.min(100, Math.round(v)))
  }

  async function commitVolume(v: number) {
    const s = await run(api.volume(v,snapshot.value?.revision))
    if (s) applySnapshot(s)
  }

  async function cycleRepeat() {
    const cur = snapshot.value?.repeat_mode || 'off'
    const next = cur === 'off' ? 'one' : cur === 'one' ? 'all' : 'off'
    const s = await run(api.mode({ repeat: next }))
    if (s) applySnapshot(s)
  }

  async function toggleShuffle() {
    const next = !(snapshot.value?.shuffle ?? false)
    const s = await run(api.mode({ shuffle: next }))
    if (s) applySnapshot(s)
  }

  async function history(limit = 30): Promise<HistoryItem[]> {
    try {
      return (await api.history(limit)).items
    } catch {
      return []
    }
  }

  return {
    snapshot,
    recent,
    needToken,
    authed,
    username,
    wsStatus,
    toast,
    skew,
    serverNow,
    notify,
    init,
    refresh,
    refreshHistory,
    submitToken,
    search,
    addTrack,
    replayHistory,
    resolve,
    addToken,
    reorder,
    remove,
    clearQueue,
    play,
    pause,
    skip,
    stop,
    seek,
    setVolumeLocal,
    commitVolume,
    cycleRepeat,
    toggleShuffle,
    history,
  }
})

export type { Snapshot, Track }
