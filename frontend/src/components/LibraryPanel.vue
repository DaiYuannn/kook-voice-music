<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { usePlayerStore } from '../store'
import { fmtTime, sourceLabel } from '../format'
import type { TrackRef } from '../types'

const store = usePlayerStore()
const tab = ref<'favorites' | 'playlists'>('favorites')
const checked = ref<Record<string, boolean>>({})
const newPlaylist = ref('')
const targetPlaylist = ref('')
const busy = ref(false)

onMounted(async () => {
  await Promise.all([store.refreshFavorites(), store.refreshPlaylists()])
  if (!targetPlaylist.value && store.playlists.length) targetPlaylist.value = store.playlists[0].id
})

function key(prefix: string, id: number | string) { return `${prefix}:${id}` }
function isChecked(prefix: string, id: number | string) { return !!checked.value[key(prefix, id)] }
function toggle(prefix: string, id: number | string) { const k = key(prefix, id); checked.value[k] = !checked.value[k] }
function checkedIds(prefix: string): string[] {
  return Object.keys(checked.value).filter((k) => k.startsWith(prefix + ':') && checked.value[k]).map((k) => k.slice(prefix.length + 1))
}
function clearChecked(prefix?: string) {
  if (!prefix) { checked.value = {}; return }
  for (const k of Object.keys(checked.value)) if (k.startsWith(prefix + ':')) checked.value[k] = false
}

const favChecked = computed(() => store.favorites.filter((f) => isChecked('fav', f.id)))
const playlistChecked = computed(() => store.activePlaylistItems.filter((it) => isChecked('pl', it.id)))

async function batchAdd(items: TrackRef[], mode: 'append' | 'next' = 'append') {
  if (!items.length) { store.notify('先勾选歌曲', 'err'); return }
  await store.addBatch(items, mode)
  clearChecked()
}
async function batchFav(items: TrackRef[]) {
  if (!items.length) { store.notify('先勾选歌曲', 'err'); return }
  for (const it of items) await store.addFavorite(it)
  clearChecked()
}
async function batchToPlaylist(items: TrackRef[]) {
  if (!items.length) { store.notify('先勾选歌曲', 'err'); return }
  let pid = targetPlaylist.value
  if (!pid) {
    const pl = await store.createPlaylist('默认歌单')
    if (!pl) return
    pid = pl.id
    await store.refreshPlaylists()
    targetPlaylist.value = pid
  }
  await store.addToPlaylist(pid, items)
  clearChecked()
}
async function createPl() {
  const name = newPlaylist.value.trim()
  if (!name) return
  const pl = await store.createPlaylist(name)
  if (pl) {
    newPlaylist.value = ''
    targetPlaylist.value = pl.id
  }
}
async function renamePl(id: string, old: string) {
  const name = window.prompt('重命名歌单', old)?.trim()
  if (name) await store.renamePlaylist(id, name)
}
async function openPl(id: string) {
  clearChecked('pl')
  await store.openPlaylist(id)
}
async function addAllFavorites(mode: 'append' | 'next') {
  const items = store.favorites.map((f) => ({
    source: f.source, source_id: f.source_id, title: f.title, artist: f.artist,
    album: f.album, cover_url: f.cover_url, duration_ms: f.duration_ms,
  }))
  await batchAdd(items, mode)
}
</script>

<template>
  <section class="min-w-0 space-y-4">
    <div class="flex flex-wrap items-center gap-2">
      <button
        v-for="t in ([['favorites','收藏夹'],['playlists','歌单']] as const)"
        :key="t[0]"
        class="rounded-lg px-3 py-1.5 text-xs font-medium"
        :class="tab === t[0] ? 'bg-emerald-400 text-[#062a22]' : 'bg-white/5 text-slate-300 hover:bg-white/10'"
        @click="tab = t[0]; clearChecked()"
      >{{ t[1] }}</button>
      <span class="text-[11px] text-slate-500">当前点歌人：{{ store.userId }}</span>
    </div>

    <!-- 收藏夹 -->
    <div v-if="tab === 'favorites'" class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
      <div class="mb-3 flex flex-wrap items-center gap-2">
        <span class="text-sm font-semibold">收藏夹 <span class="text-xs font-normal text-slate-400">{{ store.favorites.length }} 首</span></span>
        <div class="flex flex-wrap items-center gap-1.5">
          <button class="btn-ghost" :disabled="!store.favorites.length" @click="addAllFavorites('append')">全部加入队列</button>
          <button class="btn-ghost" :disabled="!store.favorites.length" @click="addAllFavorites('next')">全部下一首</button>
          <template v-if="favChecked.length">
            <button class="btn-primary" @click="batchAdd(favChecked, 'append')">加入队列({{ favChecked.length }})</button>
            <button class="btn-ghost" @click="batchAdd(favChecked, 'next')">下一首播放</button>
            <button class="btn-ghost" @click="batchFav(favChecked.map(f => ({ ...f })))">收藏</button>
            <button class="btn-ghost" @click="batchToPlaylist(favChecked)">加入歌单</button>
          </template>
        </div>
      </div>
      <p v-if="!store.favorites.length" class="py-8 text-center text-xs text-slate-500">还没有收藏，在搜索/队列/最近播放里点星标收藏</p>
      <ul v-else class="space-y-1">
        <li v-for="f in store.favorites" :key="f.id" class="flex items-center gap-2 rounded-xl px-2 py-2 hover:bg-white/[0.03]">
          <input type="checkbox" :checked="isChecked('fav', f.id)" class="accent-emerald-400" @change="toggle('fav', f.id)" />
          <div class="min-w-0 flex-1">
            <div class="truncate text-sm">{{ f.title }} <span v-if="f.duration_ms" class="text-[11px] text-slate-500">· {{ fmtTime(f.duration_ms) }}</span></div>
            <div class="truncate text-[11px] text-slate-500">{{ f.artist || '未知歌手' }} · {{ sourceLabel(f.source) }}</div>
          </div>
          <button class="btn-mini" @click="store.addTrack(f, 'append')">点歌</button>
          <button class="btn-mini" @click="store.addTrack(f, 'next')">下一首</button>
          <button class="btn-mini text-red-300" @click="store.removeFavorite(f.id)">取消收藏</button>
        </li>
      </ul>
    </div>

    <!-- 歌单 -->
    <div v-else-if="tab === 'playlists'" class="grid gap-4 lg:grid-cols-[300px_minmax(0,1fr)]">
      <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
        <div class="mb-3 text-sm font-semibold">自建歌单 <span class="text-xs font-normal text-slate-400">{{ store.playlists.length }} 个</span></div>
        <div class="mb-3 flex gap-2">
          <input v-model="newPlaylist" placeholder="新歌单名称" class="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#0c131a] px-2.5 py-1.5 text-xs outline-none focus:border-emerald-400/60" @keyup.enter="createPl" />
          <button class="btn-primary" @click="createPl">新建</button>
        </div>
        <ul class="space-y-1">
          <li
            v-for="pl in store.playlists"
            :key="pl.id"
            class="flex cursor-pointer items-center gap-2 rounded-lg px-2 py-2 text-xs"
            :class="store.activePlaylistId === pl.id ? 'bg-emerald-400/10 text-emerald-200' : 'text-slate-300 hover:bg-white/5'"
            @click="openPl(pl.id)"
          >
            <span class="min-w-0 flex-1 truncate">{{ pl.name }}</span>
            <span class="text-[11px] text-slate-500">{{ pl.item_count }} 首</span>
          </li>
        </ul>
        <p v-if="!store.playlists.length" class="mt-3 text-xs text-slate-500">还没有歌单，先新建一个</p>
      </div>
      <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
        <template v-if="store.activePlaylistId">
          <div class="mb-3 flex flex-wrap items-center gap-2">
            <span class="text-sm font-semibold">{{ store.playlists.find(p => p.id === store.activePlaylistId)?.name || '歌单' }}</span>
            <button class="btn-ghost" @click="store.enqueuePlaylist(store.activePlaylistId, 'append')">全部点歌</button>
            <button class="btn-ghost" @click="store.enqueuePlaylist(store.activePlaylistId, 'next')">全部下一首</button>
            <button v-if="playlistChecked.length" class="btn-primary" @click="batchAdd(playlistChecked, 'append')">加入队列({{ playlistChecked.length }})</button>
            <button v-if="playlistChecked.length" class="btn-ghost" @click="batchFav(playlistChecked.map(p => ({ ...p })))">收藏勾选</button>
            <button class="btn-ghost" @click="renamePl(store.activePlaylistId, store.playlists.find(p => p.id === store.activePlaylistId)?.name || '')">重命名</button>
            <button class="btn-ghost text-red-300" @click="store.deletePlaylist(store.activePlaylistId)">删除歌单</button>
          </div>
          <p v-if="!store.activePlaylistItems.length" class="py-8 text-center text-xs text-slate-500">歌单是空的：在搜索/收藏/最近里勾选后「加入歌单」</p>
          <ul v-else class="space-y-1">
            <li v-for="it in store.activePlaylistItems" :key="it.id" class="flex items-center gap-2 rounded-xl px-2 py-2 hover:bg-white/[0.03]">
              <input type="checkbox" :checked="isChecked('pl', it.id)" class="accent-emerald-400" @change="toggle('pl', it.id)" />
              <span class="w-5 text-center text-[11px] text-slate-500">{{ store.activePlaylistItems.indexOf(it) + 1 }}</span>
              <div class="min-w-0 flex-1">
                <div class="truncate text-sm">{{ it.title }}</div>
                <div class="truncate text-[11px] text-slate-500">{{ it.artist || '未知歌手' }} · {{ sourceLabel(it.source) }}</div>
              </div>
              <button class="btn-mini" @click="store.addTrack(it, 'append')">点歌</button>
              <button class="btn-mini" @click="store.addTrack(it, 'next')">下一首</button>
              <button class="btn-mini text-red-300" @click="store.removePlaylistItem(store.activePlaylistId, it.id)">移除</button>
            </li>
          </ul>
        </template>
        <p v-else class="py-8 text-center text-xs text-slate-500">在左侧选择或新建歌单</p>
      </div>
    </div>

    <!-- 批量目标歌单 -->
    <div class="flex flex-wrap items-center gap-2 text-[11px] text-slate-400">
      <span>批量加入歌单目标：</span>
      <select v-model="targetPlaylist" class="rounded-lg border border-white/10 bg-[#0c131a] px-2 py-1 text-xs text-slate-200">
        <option value="">新建「默认歌单」</option>
        <option v-for="pl in store.playlists" :key="pl.id" :value="pl.id">{{ pl.name }}</option>
      </select>
      <span class="text-slate-600">在勾选歌曲后点「加入歌单」使用</span>
    </div>
  </section>
</template>
