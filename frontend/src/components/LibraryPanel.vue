<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { usePlayerStore } from '../store'
import { fmtTime, sourceLabel } from '../format'
import type { FavoriteItem, TrackRef } from '../types'

const store = usePlayerStore()
/** 单一列表：favorites=收藏夹，其它值为歌单 id */
const activeList = ref('favorites')
const checked = ref<Record<string, boolean>>({})
const newName = ref('')
const targetPlaylist = ref('')
const loading = ref(false)
const showImport = ref(false)
const importPlatform = ref<'netease' | 'qq_music' | 'huawei'>('netease')
const importUrl = ref('')
const importing = ref(false)
const importOptions: { id: 'netease' | 'qq_music' | 'huawei'; label: string; placeholder: string }[] = [
  { id: 'netease', label: '网易云音乐', placeholder: '粘贴网易云歌单链接，如 https://music.163.com/playlist?id=...' },
  { id: 'qq_music', label: 'QQ音乐', placeholder: '粘贴QQ音乐歌单链接，如 https://y.qq.com/n/ryqq/playlist/...' },
  { id: 'huawei', label: '华为音乐', placeholder: '粘贴华为音乐歌单分享链接（支持短链）' },
]
const importPlaceholder = computed(() => importOptions.find((x) => x.id === importPlatform.value)?.placeholder || '')

const isFavorites = computed(() => activeList.value === 'favorites')
const items = computed<FavoriteItem[]>(() =>
  isFavorites.value ? store.favorites : (store.activePlaylistItems as FavoriteItem[]),
)
const selectedItems = computed(() => items.value.filter((it) => !!checked.value[String(it.id)]))
const currentPlaylist = computed(() => store.playlists.find((p) => p.id === activeList.value))

function refOf(it: FavoriteItem): TrackRef {
  return {
    source: it.source, source_id: it.source_id, title: it.title, artist: it.artist,
    album: it.album, cover_url: it.cover_url, duration_ms: it.duration_ms,
  }
}
function toggle(id: number) { checked.value[String(id)] = !checked.value[String(id)] }
function clearChecked() { checked.value = {} }

async function loadList() {
  clearChecked()
  loading.value = true
  try {
    if (!isFavorites.value) await store.openPlaylist(activeList.value)
  } finally {
    loading.value = false
  }
}
async function onListChange(e: Event) {
  activeList.value = (e.target as HTMLSelectElement).value
  await loadList()
}
function selectFavorites() {
  activeList.value = 'favorites'
  void loadList()
}
function selectPlaylist(id: string) {
  activeList.value = id
  void loadList()
}
onMounted(async () => {
  await Promise.all([store.refreshFavorites(), store.refreshPlaylists()])
  if (store.playlists.length) targetPlaylist.value = store.playlists[0].id
})

async function createPl() {
  const name = newName.value.trim()
  if (!name) return
  const pl = await store.createPlaylist(name)
  if (pl) {
    newName.value = ''
    await store.refreshPlaylists()
    targetPlaylist.value = targetPlaylist.value || pl.id
    selectPlaylist(pl.id)
  }
}
async function renamePl() {
  const pl = currentPlaylist.value
  if (!pl) return
  const name = window.prompt('重命名歌单', pl.name)?.trim()
  if (name) {
    await store.renamePlaylist(pl.id, name)
    await store.refreshPlaylists()
  }
}
async function deletePl() {
  const pl = currentPlaylist.value
  if (!pl) return
  await store.deletePlaylist(pl.id)
  await store.refreshPlaylists()
  if (targetPlaylist.value === pl.id) targetPlaylist.value = store.playlists[0]?.id || ''
  selectFavorites()
}

async function addItems(refs: TrackRef[], mode: 'append' | 'next' = 'append') {
  if (!refs.length) { store.notify('先勾选歌曲', 'err'); return }
  await store.addBatch(refs, mode)
  clearChecked()
}
async function addAll(mode: 'append' | 'next') {
  await addItems(items.value.map(refOf), mode)
}
async function addSelected(mode: 'append' | 'next') {
  await addItems(selectedItems.value.map(refOf), mode)
}
async function addSelectedToPlaylist() {
  if (!selectedItems.value.length) { store.notify('先勾选歌曲', 'err'); return }
  let pid = targetPlaylist.value
  if (!pid) {
    const pl = await store.createPlaylist('默认歌单')
    if (!pl) return
    await store.refreshPlaylists()
    pid = pl.id
    targetPlaylist.value = pid
  }
  await store.addToPlaylist(pid, selectedItems.value.map(refOf))
  clearChecked()
}
async function unfavoriteSelected() {
  if (!selectedItems.value.length) return
  for (const it of selectedItems.value) await store.removeFavorite(it.id)
  clearChecked()
}
async function removeSelectedFromPlaylist() {
  if (!selectedItems.value.length || isFavorites.value) return
  for (const it of selectedItems.value) await store.removePlaylistItem(activeList.value, it.id)
  await store.refreshPlaylists()
  clearChecked()
}
async function enqueueAll(mode: 'append' | 'next') {
  if (isFavorites.value) { await addAll(mode); return }
  if (!items.value.length) { store.notify('歌单是空的', 'err'); return }
  await store.enqueuePlaylist(activeList.value, mode)
}
async function doImport() {
  const url = importUrl.value.trim()
  if (!url || importing.value) return
  importing.value = true
  try {
    const r = await store.importPlaylist(importPlatform.value, url)
    if (r) {
      importUrl.value = ''
      showImport.value = false
      activeList.value = r.id
      targetPlaylist.value = r.id
      await store.openPlaylist(r.id)
    }
  } finally {
    importing.value = false
  }
}
</script>

<template>
  <section class="min-w-0">
    <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
      <!-- 顶部：单个列表 + 选择/新建歌单 -->
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-sm font-semibold">收藏列表</span>
        <select
          :value="activeList"
          class="max-w-[200px] rounded-lg border border-white/10 bg-[#0c131a] px-2.5 py-1.5 text-xs text-slate-200 outline-none"
          @change="onListChange"
        >
          <option value="favorites">收藏夹（{{ store.favorites.length }} 首）</option>
          <option v-for="pl in store.playlists" :key="pl.id" :value="pl.id">{{ pl.name }}（{{ pl.item_count }} 首）</option>
        </select>
        <input
          v-model="newName"
          placeholder="新歌单名称"
          class="w-32 rounded-lg border border-white/10 bg-[#0c131a] px-2.5 py-1.5 text-xs outline-none placeholder:text-slate-500 focus:border-emerald-400/60"
          @keyup.enter="createPl"
        />
        <button class="btn-primary" @click="createPl">新建歌单</button>
        <button class="btn-ghost" @click="showImport = !showImport">导入歌单</button>
        <template v-if="!isFavorites && currentPlaylist">
          <button class="btn-ghost" @click="renamePl">重命名</button>
          <button class="btn-ghost text-red-300" @click="deletePl">删除歌单</button>
        </template>
        <div class="flex-1"></div>
        <button class="btn-ghost" :disabled="!items.length" @click="enqueueAll('append')">全部点歌</button>
        <button class="btn-ghost" :disabled="!items.length" @click="enqueueAll('next')">全部下一首</button>
      </div>

      <!-- 导入外部歌单 -->
      <div v-if="showImport" class="mt-3 rounded-xl border border-emerald-400/20 bg-emerald-400/5 p-3">
        <div class="flex flex-wrap items-center gap-2">
          <span class="text-xs font-medium text-emerald-200">导入歌单</span>
          <select v-model="importPlatform" class="rounded-lg border border-white/10 bg-[#0c131a] px-2.5 py-1.5 text-xs text-slate-200 outline-none">
            <option v-for="op in importOptions" :key="op.id" :value="op.id">{{ op.label }}</option>
          </select>
          <input
            v-model="importUrl"
            :placeholder="importPlaceholder"
            class="min-w-[180px] flex-1 rounded-lg border border-white/10 bg-[#0c131a] px-2.5 py-1.5 text-xs outline-none placeholder:text-slate-500 focus:border-emerald-400/60"
            @keyup.enter="doImport"
          />
          <button class="btn-primary" :disabled="importing || !importUrl.trim()" @click="doImport">{{ importing ? '导入中…' : '开始导入' }}</button>
          <button class="btn-ghost" :disabled="importing" @click="showImport = false">取消</button>
        </div>
        <p class="mt-2 text-[11px] text-slate-500">
          支持网易云音乐、QQ音乐、华为音乐公开歌单分享链接（或歌单 ID）；仅导入歌曲列表，不下载音频。华为音乐曲目播放时会自动匹配网易云/QQ 音源。
        </p>
      </div>

      <!-- 勾选后的批量操作 -->
      <div v-if="selectedItems.length" class="mt-3 flex flex-wrap items-center gap-2 rounded-xl border border-emerald-400/20 bg-emerald-400/5 px-3 py-2">
        <span class="text-[11px] text-emerald-200">已选 {{ selectedItems.length }} 首</span>
        <button class="btn-primary" @click="addSelected('append')">加入队列</button>
        <button class="btn-ghost" @click="addSelected('next')">下一首</button>
        <template v-if="isFavorites">
          <select v-model="targetPlaylist" class="max-w-[140px] rounded-lg border border-white/10 bg-[#0c131a] px-2 py-1 text-[11px] text-slate-300">
            <option value="">自动新建歌单</option>
            <option v-for="pl in store.playlists" :key="pl.id" :value="pl.id">{{ pl.name }}</option>
          </select>
          <button class="btn-ghost" @click="addSelectedToPlaylist">加入歌单</button>
          <button class="btn-ghost text-red-300" @click="unfavoriteSelected">取消收藏</button>
        </template>
        <button v-else class="btn-ghost text-red-300" @click="removeSelectedFromPlaylist">移出歌单</button>
      </div>

      <p v-if="loading" class="py-10 text-center text-xs text-slate-500">加载中…</p>
      <p v-else-if="!items.length" class="py-10 text-center text-xs text-slate-500">
        {{ isFavorites ? '还没有收藏，在搜索、播放卡片或队列里点 ☆ 收藏' : '这个歌单还是空的：在收藏夹勾选歌曲后「加入歌单」' }}
      </p>
      <ul v-else class="mt-3 space-y-1">
        <li v-for="it in items" :key="it.id" class="flex items-center gap-2 rounded-xl px-2 py-2 hover:bg-white/[0.03]">
          <input
            type="checkbox"
            :checked="!!checked[String(it.id)]"
            class="h-4 w-4 shrink-0 accent-emerald-400"
            @change="toggle(it.id)"
          />
          <div class="min-w-0 flex-1">
            <div class="truncate text-sm">
              {{ it.title }}
              <span v-if="it.duration_ms" class="text-[11px] text-slate-500">· {{ fmtTime(it.duration_ms) }}</span>
            </div>
            <div class="truncate text-[11px] text-slate-500">{{ it.artist || '未知歌手' }} · {{ sourceLabel(it.source) }}</div>
          </div>
          <button class="btn-mini" @click="store.addTrack(it, 'append')">点歌</button>
          <button class="btn-mini" @click="store.addTrack(it, 'next')">下一首</button>
          <button v-if="isFavorites" class="btn-mini text-red-300" @click="store.removeFavorite(it.id)">取消收藏</button>
          <button v-else class="btn-mini text-red-300" @click="store.removePlaylistItem(activeList, it.id)">移出</button>
        </li>
      </ul>
    </div>
  </section>
</template>
