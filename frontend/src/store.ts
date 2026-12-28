import { defineStore } from 'pinia'
import { ref } from 'vue'
import { api, ApiError, getAccessToken, setAccessToken } from './api'
import type { AudioMeta, FavoriteItem, HistoryItem, LyricsPayload, Playlist, PlaylistItem, PlaysReport, ResolvedMedia, SearchItem, Snapshot, Track, TrackRef } from './types'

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
  const userId = ref('朋友')
  try {
    const saved = localStorage.getItem('km_user')
    if (saved) userId.value = saved
    else {
      const generated = '朋友' + Math.floor(1000 + Math.random() * 9000)
      userId.value = generated
      localStorage.setItem('km_user', generated)
    }
  } catch {}
  function setUser(name: string) {
    const v = name.trim().slice(0, 24)
    if (!v) return
    userId.value = v
    try { localStorage.setItem('km_user', v) } catch {}
  }
  const favorites = ref<FavoriteItem[]>([])
  const playlists = ref<Playlist[]>([])
  const activePlaylistId = ref('')
  const activePlaylistItems = ref<PlaylistItem[]>([])
  const lyrics = ref<LyricsPayload | null>(null)
  const audioMeta = ref<AudioMeta | null>(null)
  const playsReport = ref<PlaysReport | null>(null)
  let lyricsKey = ''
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
    const lk = s.current ? `${s.current.source}:${s.current.source_id || s.current.title}` : ''
    if (lk !== lyricsKey) {
      lyricsKey = lk
      lyrics.value = null
      if (s.current && s.current.source_id && (s.current.source === 'netease' || s.current.source === 'qq_music')) {
        const cur = s.current
        void loadLyrics(cur.source, cur.source_id)
      }
    }
  }

  async function loadLyrics(source: string, sourceId: string) {
    const key = `${source}:${sourceId}`
    try {
      const r = await api.lyrics(source, sourceId)
      if (lyricsKey === key) lyrics.value = r
    } catch {
      if (lyricsKey === key) lyrics.value = null
    }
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
    try {
      const u = new URL(location.href)
      const invite = u.searchParams.get('invite')
      if (invite) {
        try {
          await api.redeemInvite(invite)
          notify('已通过扫码链接进入')
        } catch (e) {
          notify((e as Error).message || '邀请链接已失效', 'err')
        }
        u.searchParams.delete('invite')
        history.replaceState(null, '', u.pathname + (u.searchParams.toString() ? '?' + u.searchParams.toString() : '') + u.hash)
      }
    } catch {}
    connectWs()
    void refreshHistory()
    void refreshFavorites()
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

  const searchCache = new Map<string, { expires: number, items: SearchItem[], hasMore: boolean }>()
  async function search(q: string, page = 1, source = 'all'): Promise<{ items: SearchItem[]; hasMore: boolean }> {
    const cacheKey = `${source}|${q}|${page}`
    const cached = searchCache.get(cacheKey)
    if (cached && cached.expires > Date.now()) return { items: cached.items, hasMore: cached.hasMore }
    const r = await run(api.search(q, source, page, 10))
    if (!r) return { items: [], hasMore: false }
    if (r.warnings && r.warnings.length) notify(r.warnings.join('；'), 'err')
    if (r.items.length && !r.warnings?.length) {
      searchCache.delete(cacheKey)
      if (searchCache.size >= 24) searchCache.delete(searchCache.keys().next().value!)
      searchCache.set(cacheKey, { expires: Date.now() + 60_000, items: r.items, hasMore: !!r.has_more })
    }
    return { items: r.items, hasMore: !!r.has_more }
  }

  async function addTrack(item: SearchItem | TrackRef, mode: 'append' | 'next' | 'now' = 'append') {
    const hadCurrent = !!snapshot.value?.current
    const s = await run(
      api.queueAdd({
        source: item.source,
        source_id: item.source_id || '',
        title: item.title,
        artist: item.artist,
        album: item.album,
        cover_url: item.cover_url,
        duration_ms: item.duration_ms,
        requested_by: userId.value,
        mode,
      }),
    )
    if (!s) return
    applySnapshot(s)
    if (mode === 'next') notify('下一首播放')
    else if (mode === 'now') notify('已开始播放')
    else if (!hadCurrent && s.current) notify('已开始播放')
    else notify('已加入队列')
  }

  async function addBatch(items: TrackRef[], mode: 'append' | 'next' = 'append') {
    if (!items.length) return
    const s = await run(api.queueBatch(items, mode, userId.value), mode === 'next' ? '已加入下一首播放' : '已批量加入队列')
    if (s) applySnapshot(s)
  }

  async function queueAction(id: string, action: 'top' | 'up' | 'down') {
    const s = await run(api.queueAction(id, action, snapshot.value?.revision))
    if (s) applySnapshot(s)
    else await refresh()
  }

  async function refreshFavorites() {
    try { favorites.value = (await api.favorites()).items } catch {}
  }
  function isFavorite(item: { source: string; source_id?: string | null }) {
    return favorites.value.some((f) => f.source === item.source && f.source_id === item.source_id)
  }
  async function addFavorite(item: TrackRef) {
    const r = await run(api.favoriteAdd(item, userId.value), '已收藏')
    if (r) await refreshFavorites()
  }
  async function removeFavorite(id: number) {
    const r = await run(api.favoriteDelete(id), '已取消收藏')
    if (r) await refreshFavorites()
  }
  async function toggleFavorite(item: TrackRef) {
    const found = favorites.value.find((f) => f.source === item.source && f.source_id === item.source_id)
    if (found) await removeFavorite(found.id)
    else await addFavorite(item)
  }

  async function refreshPlaylists() {
    try { playlists.value = (await api.playlists()).items } catch {}
  }
  async function createPlaylist(name: string) {
    const r = await run(api.playlistCreate(name, userId.value), '已创建歌单')
    if (r) await refreshPlaylists()
    return r
  }
  async function renamePlaylist(id: string, name: string) {
    const r = await run(api.playlistRename(id, name), '已重命名')
    if (r) await refreshPlaylists()
  }
  async function deletePlaylist(id: string) {
    const r = await run(api.playlistDelete(id), '已删除歌单')
    if (r) {
      if (activePlaylistId.value === id) { activePlaylistId.value = ''; activePlaylistItems.value = [] }
      await refreshPlaylists()
    }
  }
  async function openPlaylist(id: string) {
    activePlaylistId.value = id
    try { activePlaylistItems.value = (await api.playlistItems(id)).items } catch { activePlaylistItems.value = [] }
  }
  async function addToPlaylist(playlistId: string, items: TrackRef[]) {
    const r = await run(api.playlistAddItems(playlistId, items))
    if (r) {
      notify(r.added ? `已加入歌单（${r.added} 首）` : '歌单里已存在这些歌曲')
      await refreshPlaylists()
      if (activePlaylistId.value === playlistId) await openPlaylist(playlistId)
    }
  }
  async function removePlaylistItem(playlistId: string, itemId: number) {
    const r = await run(api.playlistRemoveItem(playlistId, itemId))
    if (r) { await openPlaylist(playlistId); await refreshPlaylists() }
  }
  async function reorderPlaylist(playlistId: string, ids: number[]) {
    const r = await run(api.playlistReorder(playlistId, ids))
    if (r) await openPlaylist(playlistId)
  }
  async function enqueuePlaylist(id: string, mode: 'append' | 'next' = 'append') {
    const s = await run(api.playlistEnqueue(id, mode, userId.value), mode === 'next' ? '歌单已加入下一首' : '歌单已全部加入队列')
    if (s) applySnapshot(s)
  }

  async function deleteHistoryItem(id: number) {
    const r = await run(api.historyDelete(id), '已删除记录')
    if (r) { await refreshHistory() }
  }
  async function clearHistory() {
    const r = await run(api.historyClear(), '已清空最近播放')
    if (r) recent.value = []
  }

  async function loadAudio() {
    try { audioMeta.value = await api.audioGet() } catch {}
  }
  async function saveAudio(body: Partial<{ normalize: boolean; target_lufs: number; eq_preset: string; eq_gains: number[]; bass_boost: number }>, okMsg = '音效已应用') {
    const r = await run(api.audioPut(body), okMsg)
    if (r) audioMeta.value = r
  }
  async function loadPlays(range = '7d') {
    try { playsReport.value = await api.plays(range, 20, userId.value) } catch {}
  }
  async function importPlaylist(platform: 'netease' | 'qq_music' | 'huawei', url: string) {
    const r = await run(api.importPlaylist(platform, url, userId.value))
    if (r) {
      await refreshPlaylists()
      const extra = [
        r.skipped ? `跳过会员/失效 ${r.skipped} 首` : '',
        r.truncated ? `仅导入前 ${r.fetched} 首` : '',
      ].filter(Boolean).join('，')
      notify(`已导入「${r.name}」${r.added} 首${extra ? '（' + extra + '）' : ''}`)
    }
    return r ?? null
  }

  async function createInvite(ttlHours = 24) {
    return await run(api.invite(ttlHours, 0))
  }

  async function resolve(url: string): Promise<ResolvedMedia | null> {
    const r = await run(api.resolve(url))
    return r ?? null
  }

  /** 最近播放点一下：按记录里的来源信息重新点歌（空闲即播，在播则入队） */
  async function replayHistory(h: HistoryItem, mode: 'append' | 'next' | 'now' = 'append') {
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
    }, mode)
  }

  async function addToken(token: string, mode: 'append' | 'next' | 'now' = 'append') {
    const s = await run(api.queueAdd({ token, mode, requested_by: userId.value }))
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
    userId,
    setUser,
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
    addBatch,
    replayHistory,
    resolve,
    addToken,
    reorder,
    queueAction,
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
    favorites,
    refreshFavorites,
    isFavorite,
    addFavorite,
    removeFavorite,
    toggleFavorite,
    playlists,
    activePlaylistId,
    activePlaylistItems,
    refreshPlaylists,
    createPlaylist,
    renamePlaylist,
    deletePlaylist,
    openPlaylist,
    addToPlaylist,
    removePlaylistItem,
    reorderPlaylist,
    enqueuePlaylist,
    deleteHistoryItem,
    clearHistory,
    lyrics,
    loadLyrics,
    audioMeta,
    loadAudio,
    saveAudio,
    playsReport,
    loadPlays,
    createInvite,
    importPlaylist,
  }
})

export type { Snapshot, Track }
