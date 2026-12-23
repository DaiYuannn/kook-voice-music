<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { usePlayerStore } from '../store'
import { coverSrc, fmtTime, sourceLabel } from '../format'

const store = usePlayerStore()
const now = ref(Date.now())
let timer: number | undefined

const snap = computed(() => store.snapshot)
const cur = computed(() => snap.value?.current ?? null)
const isFav = computed(() => !!cur.value && store.isFavorite(cur.value))
const playing = computed(() => !!cur.value && !snap.value?.paused)

// 仅在「播放中且页面可见」时刷新进度（暂停/隐藏页面零定时器）
function syncTimer() {
  const want = playing.value && !document.hidden
  if (want && timer === undefined) {
    timer = window.setInterval(() => (now.value = Date.now()), 250)
  } else if (!want && timer !== undefined) {
    window.clearInterval(timer)
    timer = undefined
  }
}
function onVisibility() {
  if (!document.hidden) now.value = Date.now()
  syncTimer()
}
watch(playing, syncTimer, { immediate: true })
onMounted(() => document.addEventListener('visibilitychange', onVisibility))
onUnmounted(() => {
  document.removeEventListener('visibilitychange', onVisibility)
  if (timer !== undefined) {
    window.clearInterval(timer)
    timer = undefined
  }
})

const positionMs = computed(() => {
  const s = snap.value
  if (!s || !s.current) return 0
  if (s.paused) return s.position_ms
  const start = s.started_at_ms ?? s.current.started_at_ms ?? now.value + store.skew
  return s.position_ms + Math.max(0, now.value + store.skew - start)
})

// ---------- 进度条拖动（点击/拖动调整播放进度） ----------
const durationMs = computed(() => cur.value?.duration_ms ?? 0)
const seekable = computed(() => durationMs.value > 1000)
const barEl = ref<HTMLElement | null>(null)
let seekRevision: number | undefined
const dragging = ref(false)
const dragPos = ref<number | null>(null)
const shownMs = computed(() => (dragPos.value !== null ? dragPos.value : positionMs.value))
const pct = computed(() => {
  const d = durationMs.value
  if (!d) return 0
  return Math.max(0, Math.min(100, (shownMs.value / d) * 100))
})

function posFromEvent(e: PointerEvent): number {
  const el = barEl.value
  if (!el || !durationMs.value) return 0
  const r = el.getBoundingClientRect()
  const ratio = Math.max(0, Math.min(1, (e.clientX - r.left) / Math.max(1, r.width)))
  return Math.round(ratio * durationMs.value)
}
function onBarDown(e: PointerEvent) {
  if (!seekable.value || !cur.value) return
  seekRevision = snap.value?.revision
  dragging.value = true
  dragPos.value = posFromEvent(e)
  ;(e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId)
}
function onBarMove(e: PointerEvent) {
  if (!dragging.value) return
  dragPos.value = posFromEvent(e)
}
function onBarUp(e: PointerEvent) {
  if (!dragging.value) return
  const target = dragPos.value ?? posFromEvent(e)
  dragging.value = false
  dragPos.value = null
  store.seek(target,seekRevision)
}

const repeatLabel = computed(
  () => ({ off: '循环：关', one: '循环：单曲', all: '循环：列表' }[snap.value?.repeat_mode || 'off']),
)

function onVolInput(e: Event) {
  store.setVolumeLocal(Number((e.target as HTMLInputElement).value))
}
function onVolCommit(e: Event) {
  store.commitVolume(Number((e.target as HTMLInputElement).value))
}
</script>

<template>
  <section class="flex min-w-0 shrink-0 flex-col gap-4 rounded-2xl border border-white/5 bg-[#111a22] p-4">
    <div class="relative aspect-square w-full overflow-hidden rounded-xl bg-gradient-to-br from-emerald-500/15 via-[#15202a] to-teal-500/10">
      <img v-if="cur?.cover_url" :src="coverSrc(cur.cover_url)" referrerpolicy="no-referrer" class="absolute inset-0 h-full w-full object-cover" alt="" />
      <div v-else class="absolute inset-0 grid place-items-center text-slate-500">
        <svg viewBox="0 0 24 24" class="h-16 w-16 opacity-60" fill="none" stroke="currentColor" stroke-width="1.5">
          <path d="M9 18V6l10-2v12" />
          <circle cx="6.5" cy="18" r="2.5" />
          <circle cx="16.5" cy="16" r="2.5" />
        </svg>
      </div>
      <span
        class="absolute left-3 top-3 rounded-full bg-black/60 px-2.5 py-0.5 text-[11px]"
        :class="playing ? 'text-emerald-300' : 'text-slate-300'"
      >
        {{ playing ? '播放中' : cur ? '已暂停' : '空闲' }}
      </span>
    </div>

    <div class="min-h-[54px]">
      <div class="flex items-start gap-2">
        <div class="min-w-0 flex-1 truncate text-[17px] font-semibold" :title="cur?.title">{{ cur?.title || '还没有正在播放的歌曲' }}</div>
        <button
          v-if="cur && cur.source_id"
          class="grid h-9 w-9 shrink-0 place-items-center rounded-lg border text-xl leading-none transition-colors"
          :class="isFav ? 'border-amber-300/40 bg-amber-400/10 text-amber-300' : 'border-white/10 text-slate-400 hover:border-amber-300/30 hover:text-amber-300'"
          :title="isFav ? '取消收藏' : '收藏当前歌曲'"
          @click="store.toggleFavorite(cur)"
        >{{ isFav ? '★' : '☆' }}</button>
      </div>
      <div class="mt-0.5 flex items-center gap-2 text-xs text-slate-400">
        <span class="truncate">{{ cur?.artist || (cur ? '未知歌手' : '去中间搜索并点一首') }}</span>
        <span v-if="cur" class="shrink-0 rounded bg-white/8 px-1.5 py-0.5 text-[10px] text-slate-300">{{ sourceLabel(cur.source) }}</span>
      </div>
    </div>

    <div>
      <div
        ref="barEl"
        class="group relative -my-2 touch-none select-none py-2"
        :class="seekable ? 'cursor-pointer' : 'cursor-default'"
        :title="seekable ? '点击或拖动调整播放进度' : '该曲目缺少时长信息，暂不支持拖动进度'"
        @pointerdown="onBarDown"
        @pointermove="onBarMove"
        @pointerup="onBarUp"
        @pointercancel="onBarUp"
      >
        <div
          class="h-1.5 w-full overflow-hidden rounded-full bg-white/10 transition-[height] group-hover:h-2"
          :class="dragging ? '!h-2' : ''"
        >
          <div class="h-full rounded-full bg-gradient-to-r from-emerald-400 to-teal-200" :style="{ width: pct + '%' }"></div>
        </div>
        <span
          v-if="seekable"
          class="absolute top-1/2 h-2.5 w-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white opacity-0 shadow transition-opacity group-hover:opacity-100"
          :class="dragging ? '!opacity-100' : ''"
          :style="{ left: pct + '%' }"
        ></span>
      </div>
      <div class="mt-1 flex justify-between text-[11px] tabular-nums text-slate-400">
        <span>{{ fmtTime(shownMs) }}</span>
        <span>{{ durationMs ? fmtTime(durationMs) : '-:--' }}</span>
      </div>
    </div>

    <div class="flex items-center justify-center gap-3">
      <button
        class="grid h-10 w-10 place-items-center rounded-full border border-white/10 text-slate-300 hover:bg-white/5 disabled:opacity-40"
        :disabled="!store.authed || !cur"
        title="停止"
        @click="store.stop()"
      >
        <svg viewBox="0 0 24 24" class="h-4 w-4" fill="currentColor"><rect x="6" y="6" width="12" height="12" rx="1.5" /></svg>
      </button>
      <button
        class="grid h-12 w-12 place-items-center rounded-full bg-emerald-400 text-[#062a22] shadow-lg shadow-emerald-400/20 hover:bg-emerald-300 disabled:opacity-40"
        
        :title="playing ? '暂停' : '播放'"
        @click="playing ? store.pause() : store.play()"
      >
        <svg v-if="!playing" viewBox="0 0 24 24" class="ml-0.5 h-5 w-5" fill="currentColor"><path d="M8 5.5v13l11-6.5z" /></svg>
        <svg v-else viewBox="0 0 24 24" class="h-5 w-5" fill="currentColor">
          <rect x="6.5" y="5" width="4" height="14" rx="1" />
          <rect x="13.5" y="5" width="4" height="14" rx="1" />
        </svg>
      </button>
      <button
        class="grid h-10 w-10 place-items-center rounded-full border border-white/10 text-slate-300 hover:bg-white/5 disabled:opacity-40"
        
        title="下一首"
        @click="store.skip()"
      >
        <svg viewBox="0 0 24 24" class="h-4 w-4" fill="currentColor"><path d="M6 5.5v13l9-6.5zM16 5.5h2v13h-2z" /></svg>
      </button>
    </div>

    <div class="flex items-center gap-2">
      <svg viewBox="0 0 24 24" class="h-4 w-4 shrink-0 text-slate-400" fill="none" stroke="currentColor" stroke-width="1.8">
        <path d="M4 9v6h4l5 4V5L8 9H4z" />
      </svg>
      <input
        type="range"
        min="0"
        max="100"
        step="1"
        class="h-1.5 w-full cursor-pointer"
        :value="snap?.volume ?? 80"
        
        @input="onVolInput"
        @change="onVolCommit"
      />
      <span class="w-9 shrink-0 text-right text-xs tabular-nums text-slate-300">{{ snap?.volume ?? 80 }}%</span>
    </div>

    <div class="flex gap-2">
      <button
        class="flex-1 rounded-lg border border-white/10 px-2 py-1.5 text-xs text-slate-300 hover:bg-white/5 disabled:opacity-40"
        
        @click="store.cycleRepeat()"
      >
        {{ repeatLabel }}
      </button>
      <button
        class="flex-1 rounded-lg border px-2 py-1.5 text-xs hover:bg-white/5 disabled:opacity-40"
        :class="snap?.shuffle ? 'border-emerald-400/50 bg-emerald-400/10 text-emerald-200' : 'border-white/10 text-slate-300'"
        
        @click="store.toggleShuffle()"
      >
        随机：{{ snap?.shuffle ? '开' : '关' }}
      </button>
    </div>
  </section>
</template>
