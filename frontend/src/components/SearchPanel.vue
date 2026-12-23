<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { usePlayerStore } from '../store'
import { coverSrc, fmtTime, sourceLabel } from '../format'
import type { ResolvedMedia, SearchItem } from '../types'

const store = usePlayerStore()
onMounted(() => { void store.refreshFavorites() })

// 在线搜索（网易云 + QQ音乐，免登录）
const q = ref('')
const searching = ref(false)
const loadingPage = ref(false)
const items = ref<SearchItem[]>([])
const searched = ref(false)
const page = ref(1)
const hasMore = ref(false)
const source = ref<'all' | 'netease' | 'qq_music'>('all')
const listBox = ref<HTMLElement | null>(null)
const sourceOptions: { id: 'all' | 'netease' | 'qq_music'; label: string }[] = [
  { id: 'all', label: '合并' },
  { id: 'netease', label: '网易云' },
  { id: 'qq_music', label: 'QQ音乐' },
]

// B站 链接解析
const url = ref('')
const resolving = ref(false)
const resolved = ref<ResolvedMedia | null>(null)
const urlErr = ref('')

async function doSearch() {
  const kw = q.value.trim()
  if (!kw) {
    items.value = []
    searched.value = false
    hasMore.value = false
    page.value = 1
    return
  }
  searching.value = true
  page.value = 1
  try {
    const r = await store.search(kw, 1, source.value)
    items.value = r.items
    hasMore.value = r.hasMore
    searched.value = true
    listBox.value?.scrollTo({ top: 0 })
  } finally {
    searching.value = false
  }
}

async function goPage(target: number) {
  const kw = q.value.trim()
  if (!kw || loadingPage.value || target < 1) return
  loadingPage.value = true
  try {
    const r = await store.search(kw, target, source.value)
    items.value = r.items
    page.value = target
    hasMore.value = r.hasMore && r.items.length > 0
    listBox.value?.scrollTo({ top: 0 })
  } finally {
    loadingPage.value = false
  }
}

async function pickSource(id: 'all' | 'netease' | 'qq_music') {
  if (source.value === id) return
  source.value = id
  if (q.value.trim() && searched.value) await doSearch()
}

async function doResolve() {
  const u = url.value.trim()
  if (!u || resolving.value) return
  resolving.value = true
  urlErr.value = ''
  resolved.value = null
  try {
    const r = await store.resolve(u)
    if (r) resolved.value = r
  } catch (e) {
    urlErr.value = (e as Error).message
  } finally {
    resolving.value = false
  }
}

async function addResolved(mode: 'append' | 'next' = 'append') {
  if (!resolved.value) return
  await store.addToken(resolved.value.token, mode)
  if (mode === 'append') {
    resolved.value = null
    url.value = ''
  }
}
</script>

<template>
  <section class="flex min-h-[480px] min-w-0 flex-col gap-4 rounded-2xl border border-white/5 bg-[#111a22] p-4 lg:h-full lg:min-h-0 lg:overflow-hidden">
    <!-- 搜索歌曲：网易云 + QQ音乐 -->
    <div>
      <div class="mb-2 flex items-center gap-1.5">
        <span class="text-[11px] text-slate-500">搜索来源</span>
        <button
          v-for="sopt in sourceOptions"
          :key="sopt.id"
          class="rounded-lg px-2.5 py-1 text-[11px]"
          :class="source === sopt.id ? 'bg-emerald-400 text-[#062a22] font-medium' : 'bg-white/5 text-slate-300 hover:bg-white/10'"
          :disabled="searching"
          @click="pickSource(sopt.id)"
        >{{ sopt.label }}</button>
      </div>
      <div class="relative">
        <svg viewBox="0 0 24 24" class="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-500" fill="none" stroke="currentColor" stroke-width="2">
          <circle cx="11" cy="11" r="7" />
          <path d="M20 20l-3.5-3.5" />
        </svg>
        <input
          v-model="q"
          placeholder="搜索歌名 / 歌手（网易云 + QQ音乐）…"
          class="w-full rounded-xl border border-white/10 bg-[#0c131a] py-3 pl-10 pr-24 text-sm outline-none placeholder:text-slate-500 focus:border-emerald-400/70"
          @keyup.enter="doSearch"
        />
        <button
          class="absolute right-1.5 top-1/2 -translate-y-1/2 rounded-lg bg-emerald-400 px-4 py-1.5 text-xs font-medium text-[#062a22] hover:bg-emerald-300 disabled:opacity-50"
          :disabled="searching"
          @click="doSearch"
        >
          {{ searching ? '搜索中' : '搜索' }}
        </button>
      </div>
    </div>

    <div ref="listBox" class="min-h-[160px] flex-1 overflow-y-auto pr-1 lg:min-h-0">
      <div v-if="searched && items.length === 0" class="rounded-xl border border-dashed border-white/10 p-6 text-center text-sm text-slate-500">没有找到匹配曲目</div>
      <div v-else-if="!searched" class="rounded-xl border border-dashed border-white/10 p-6 text-center text-sm text-slate-500">输入关键词搜索，或直接在下面粘贴 B站 链接</div>
      <ul v-else class="space-y-1.5">
        <li
          v-for="(it, i) in items"
          :key="it.source + ':' + it.source_id"
          class="group flex items-center gap-3 rounded-xl border border-transparent px-2 py-2 hover:border-white/5 hover:bg-white/[0.04]"
        >
          <span class="w-5 shrink-0 text-center text-xs tabular-nums text-slate-500">{{ i + 1 }}</span>
          <img v-if="it.cover_url" :src="coverSrc(it.cover_url)" referrerpolicy="no-referrer" class="h-10 w-10 shrink-0 rounded-lg object-cover" alt="" />
          <div v-else class="grid h-10 w-10 shrink-0 place-items-center rounded-lg bg-gradient-to-br from-slate-700 to-slate-800 text-slate-400">
            <svg viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="1.8">
              <path d="M9 18V6l10-2v12" />
              <circle cx="6.5" cy="18" r="2.5" />
              <circle cx="16.5" cy="16" r="2.5" />
            </svg>
          </div>
          <div class="min-w-0 flex-1">
            <div class="truncate text-sm font-medium">{{ it.title }}</div>
            <div class="mt-0.5 flex items-center gap-1.5 truncate text-xs text-slate-400">
              <span class="shrink-0 rounded bg-white/8 px-1.5 py-0.5 text-[10px] text-slate-300">{{ sourceLabel(it.source) }}</span>
              <span v-if="it.vip" class="shrink-0 rounded bg-red-500/15 px-1.5 py-0.5 text-[10px] text-red-300">VIP</span>
              <span class="truncate">{{ it.artist || '未知歌手' }}<template v-if="it.album"> · {{ it.album }}</template></span>
            </div>
          </div>
          <span class="hidden w-10 shrink-0 text-right text-xs tabular-nums text-slate-400 sm:inline">{{ it.duration_ms ? fmtTime(it.duration_ms) : '-:--' }}</span>
          <button
            class="grid h-9 w-9 shrink-0 place-items-center rounded-lg border text-xl leading-none transition-colors"
            :class="store.isFavorite(it) ? 'border-amber-300/40 bg-amber-400/10 text-amber-300' : 'border-white/10 text-slate-400 hover:border-amber-300/30 hover:text-amber-300'"
            title="收藏"
            @click="store.toggleFavorite(it)"
          >{{ store.isFavorite(it) ? '★' : '☆' }}</button>
          <button
            class="shrink-0 rounded-lg border border-white/10 px-2.5 py-1.5 text-xs text-slate-200 hover:bg-white/5 disabled:cursor-not-allowed disabled:opacity-35"
            :disabled="!!it.vip"
            title="下一首播放（插队到队首）"
            @click="store.addTrack(it, 'next')"
          >下一首</button>
          <button
            class="hidden shrink-0 rounded-lg border border-emerald-400/30 px-2.5 py-1.5 text-xs text-emerald-200 hover:bg-emerald-400/15 disabled:cursor-not-allowed disabled:opacity-35 sm:inline-block"
            :disabled="!!it.vip"
            title="插队立即播放（当前曲放回队首）"
            @click="store.addTrack(it, 'now')"
          >立即播</button>
          <button
            class="shrink-0 rounded-lg bg-emerald-400/10 px-3 py-1.5 text-xs font-medium text-emerald-200 hover:bg-emerald-400/20 disabled:cursor-not-allowed disabled:opacity-35 disabled:hover:border-white/10 disabled:hover:bg-transparent"
            :disabled="!!it.vip"
            :title="it.vip ? '网易云会员/付费歌曲，免登录不可播放；可去 B站 找同名视频粘贴链接' : '加入队列'"
            @click="store.addTrack(it, 'append')"
          >
            {{ it.vip ? '需会员' : '点歌' }}
          </button>
        </li>
      </ul>
      <div v-if="searched && items.length" class="mt-3 flex items-center justify-center gap-2">
        <button
          class="flex-1 rounded-xl border border-white/10 bg-white/[0.03] px-3 py-2.5 text-xs text-slate-200 hover:bg-white/5 disabled:opacity-30"
          :disabled="page <= 1 || loadingPage"
          @click="goPage(page - 1)"
        >上一页</button>
        <span class="shrink-0 px-1 text-[11px] text-slate-400">第 {{ page }} 页</span>
        <button
          class="flex-1 rounded-xl border border-white/10 bg-white/[0.03] px-3 py-2.5 text-xs font-medium text-emerald-200 hover:bg-emerald-400/10 disabled:opacity-30"
          :disabled="!hasMore || loadingPage"
          @click="goPage(page + 1)"
        >{{ loadingPage ? '加载中…' : '下一页' }}</button>
      </div>
    </div>

    <!-- B站链接 -->
    <div class="border-t border-white/5 pt-4">
      <div class="flex items-baseline justify-between">
        <div class="text-xs font-medium text-slate-300">粘贴 B站 链接点歌</div>
        <span class="text-[11px] text-slate-500">视频链接 / b23.tv 短链 / BV 号</span>
      </div>
      <div class="mt-2 flex gap-2">
        <input
          v-model="url"
          placeholder="https://www.bilibili.com/video/BV…"
          class="min-w-0 flex-1 rounded-xl border border-white/10 bg-[#0c131a] px-3 py-2.5 text-sm outline-none placeholder:text-slate-500 focus:border-emerald-400/70"
          @keyup.enter="doResolve"
        />
        <button
          class="shrink-0 rounded-xl border border-white/10 px-4 py-2 text-xs text-slate-200 hover:bg-white/5 disabled:opacity-50"
          :disabled="resolving"
          @click="doResolve"
        >
          {{ resolving ? '解析中…' : '解析' }}
        </button>
      </div>
      <p v-if="urlErr" class="mt-2 text-xs text-red-300">{{ urlErr }}</p>
      <div v-if="resolved" class="mt-3 flex gap-3 rounded-xl border border-white/10 bg-[#0c131a] p-3">
        <img v-if="resolved.cover_url" :src="coverSrc(resolved.cover_url)" referrerpolicy="no-referrer" class="h-16 w-16 shrink-0 rounded-lg object-cover" alt="" />
        <div v-else class="grid h-16 w-16 shrink-0 place-items-center rounded-lg bg-slate-800 text-slate-500">
          <svg viewBox="0 0 24 24" class="h-6 w-6" fill="none" stroke="currentColor" stroke-width="1.6">
            <rect x="3" y="5" width="18" height="14" rx="2" />
            <path d="M10 9.5l5 2.5-5 2.5z" />
          </svg>
        </div>
        <div class="min-w-0 flex-1">
          <div class="truncate text-sm font-medium">{{ resolved.title }}</div>
          <div class="mt-0.5 truncate text-xs text-slate-400">
            {{ resolved.artist || '未知作者' }} · {{ sourceLabel(resolved.source) }}
            <template v-if="resolved.duration_ms"> · {{ fmtTime(resolved.duration_ms) }}</template>
          </div>
          <div class="mt-1.5 flex items-center gap-2">
            <span class="rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10px] text-emerald-300">仅音频</span>
            <button class="ml-auto rounded-lg border border-white/10 px-2.5 py-1.5 text-xs text-slate-200 hover:bg-white/5" @click="addResolved('next')">下一首</button>
            <button class="rounded-lg bg-emerald-400 px-3 py-1.5 text-xs font-medium text-[#062a22] hover:bg-emerald-300" @click="addResolved('append')">加入队列</button>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
