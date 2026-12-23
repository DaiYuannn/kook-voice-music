<script setup lang="ts">
import { computed, ref } from 'vue'
import { usePlayerStore } from '../store'
import { fmtTime, sourceLabel, timeAgo } from '../format'
import type { Track } from '../types'

const store = usePlayerStore()
const items = computed<Track[]>(() => store.snapshot?.queue ?? [])
const dragFrom = ref<number | null>(null)
const dragOver = ref<number | null>(null)

function onDragStart(i: number, e: DragEvent) {
  dragFrom.value = i
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = 'move'
    e.dataTransfer.setData('text/plain', String(i))
  }
}
function onDragOver(i: number, e: DragEvent) {
  e.preventDefault()
  dragOver.value = i
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
}
function onDrop(i: number, e: DragEvent) {
  e.preventDefault()
  const from = dragFrom.value
  dragFrom.value = null
  dragOver.value = null
  if (from === null || from === i) return
  const arr = items.value.slice()
  const [moved] = arr.splice(from, 1)
  arr.splice(i, 0, moved)
  store.reorder(arr.map((t) => t.id))
}
function move(i: number, d: number) {
  const j = i + d
  if (j < 0 || j >= items.value.length) return
  const arr = items.value.slice()
  const tmp = arr[i]
  arr[i] = arr[j]
  arr[j] = tmp
  store.reorder(arr.map((t) => t.id))
}
function moveTop(id: string) {
  void store.queueAction(id, 'top')
}
function moveOne(id: string, action: 'up' | 'down') {
  void store.queueAction(id, action)
}
</script>

<template>
  <section class="flex min-h-[480px] min-w-0 flex-col gap-3 rounded-2xl border border-white/5 bg-[#111a22] p-4 lg:h-full lg:min-h-0 lg:overflow-hidden">
    <div class="flex items-center justify-between">
      <div class="text-sm font-semibold">
        播放队列 <span class="ml-1 text-xs font-normal text-slate-400">{{ items.length }} 首</span>
      </div>
      <div class="flex items-center gap-2">
        <span class="text-[11px] text-slate-500">拖动排序</span>
        <button
          class="rounded-lg border border-white/10 px-2.5 py-1 text-[11px] text-slate-300 hover:bg-white/5 disabled:opacity-40"
          :disabled="!store.authed || items.length === 0"
          @click="store.clearQueue()"
        >
          清空
        </button>
      </div>
    </div>

    <div
      v-if="items.length === 0"
      class="flex flex-1 flex-col items-center justify-center gap-1 rounded-xl border border-dashed border-white/10 p-6 text-center text-sm text-slate-500"
    >
      <span>队列是空的</span>
      <span>在中间粘贴 B站 链接解析后点「加入队列」</span>
    </div>

    <ol v-else class="min-h-0 flex-1 space-y-1.5 overflow-y-auto pr-1">
      <li
        v-for="(it, i) in items"
        :key="it.id"
        draggable="true"
        class="flex cursor-grab items-center gap-2.5 rounded-xl border px-2.5 py-2 transition-colors active:cursor-grabbing"
        :class="
          dragOver === i && dragFrom !== null && dragFrom !== i
            ? 'border-emerald-400/60/60 bg-emerald-400/10'
            : 'border-transparent bg-white/[0.02] hover:border-white/5 hover:bg-white/[0.05]'
        "
        @dragstart="onDragStart(i, $event)"
        @dragover="onDragOver(i, $event)"
        @dragend="dragFrom = null; dragOver = null"
        @drop="onDrop(i, $event)"
      >
        <span class="flex w-4 shrink-0 items-center justify-center text-slate-600">
          <svg viewBox="0 0 8 12" class="h-3 w-2" fill="currentColor">
            <circle cx="2" cy="2" r="1" /><circle cx="6" cy="2" r="1" />
            <circle cx="2" cy="6" r="1" /><circle cx="6" cy="6" r="1" />
            <circle cx="2" cy="10" r="1" /><circle cx="6" cy="10" r="1" />
          </svg>
        </span>
        <span class="w-4 shrink-0 text-center text-xs tabular-nums text-slate-500">{{ i + 1 }}</span>
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-1.5">
            <span class="truncate text-sm font-medium">{{ it.title }}</span>
            <span v-if="(it.count ?? 1) > 1" class="shrink-0 rounded-full bg-emerald-400/15 px-1.5 py-0.5 text-[10px] font-medium text-emerald-300">×{{ it.count }}</span>
          </div>
          <div class="mt-0.5 truncate text-[11px] text-slate-400">
            {{ it.artist || '未知歌手' }} · {{ sourceLabel(it.source) }} · 点歌人 {{ it.requested_by }}
          </div>
        </div>
        <span class="hidden w-9 shrink-0 text-right text-[11px] tabular-nums text-slate-500 sm:inline">
          {{ it.duration_ms ? fmtTime(it.duration_ms) : '-:--' }}
        </span>
        <div class="flex shrink-0 items-center gap-0.5">
          <button
            class="grid h-7 w-7 place-items-center rounded-md text-slate-400 hover:bg-white/8 hover:text-emerald-300 disabled:opacity-30"
            :disabled="!store.authed || i === 0"
            title="置顶（下一首播放）"
            @click="moveTop(it.id)"
          >
            <svg viewBox="0 0 24 24" class="h-3.5 w-3.5" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 4h14M12 20V9m0 0l-4 4m4-4l4 4" /></svg>
          </button>
          <button
            class="grid h-7 w-7 place-items-center rounded-md text-slate-400 hover:bg-white/8 hover:text-slate-100 disabled:opacity-30"
            :disabled="!store.authed || i === 0"
            title="上移"
            @click="moveOne(it.id, 'up')"
          >
            <svg viewBox="0 0 24 24" class="h-3.5 w-3.5" fill="none" stroke="currentColor" stroke-width="2"><path d="M6 14l6-6 6 6" /></svg>
          </button>
          <button
            class="grid h-7 w-7 place-items-center rounded-md text-slate-400 hover:bg-white/8 hover:text-slate-100 disabled:opacity-30"
            :disabled="!store.authed || i === items.length - 1"
            title="下移"
            @click="moveOne(it.id, 'down')"
          >
            <svg viewBox="0 0 24 24" class="h-3.5 w-3.5" fill="none" stroke="currentColor" stroke-width="2"><path d="M6 10l6 6 6-6" /></svg>
          </button>
          <button
            class="grid h-7 w-7 place-items-center rounded-md text-slate-500 hover:bg-red-500/15 hover:text-red-300 disabled:opacity-30"
            :disabled="!store.authed"
            title="移除"
            @click="store.remove(it.id)"
          >
            <svg viewBox="0 0 24 24" class="h-3.5 w-3.5" fill="none" stroke="currentColor" stroke-width="2"><path d="M6 6l12 12M18 6L6 18" /></svg>
          </button>
        </div>
      </li>
    </ol>

    <div class="border-t border-white/5 pt-3">
      <div class="flex items-baseline justify-between">
        <div class="text-sm font-semibold">
          最近播放 <span class="ml-1 text-xs font-normal text-slate-400">{{ store.recent.length }} 首</span>
        </div>
        <span class="text-[11px] text-slate-500">播完不消失 · 点条目再播一次</span>
      </div>
      <ol v-if="store.recent.length" class="mt-2 max-h-52 space-y-1 overflow-y-auto pr-1">
        <li v-for="(h, i) in store.recent" :key="i">
          <button
            class="group flex w-full items-center gap-2 rounded-lg bg-white/[0.02] px-2 py-1.5 text-left transition-colors hover:bg-emerald-400/10 disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:bg-white/[0.02]"
            :disabled="!h.source_id"
            :title="h.source_id ? '点击再播一次（空闲直接播放，在播则加入队列）' : '旧记录缺少来源信息，重新点歌一次后可点击重播'"
            @click="store.replayHistory(h)"
          >
            <span class="grid h-5 w-5 shrink-0 place-items-center text-slate-600 group-hover:text-emerald-300">
              <svg viewBox="0 0 24 24" class="h-3 w-3" fill="currentColor"><path d="M8 5.5v13l11-6.5z" /></svg>
            </span>
            <div class="min-w-0 flex-1">
              <div class="truncate text-xs text-slate-200 group-hover:text-white">{{ h.title }}</div>
              <div class="truncate text-[11px] text-slate-500">
                {{ h.artist || '未知歌手' }} · {{ sourceLabel(h.source) }}<template v-if="h.by"> · {{ h.by }}</template>
              </div>
            </div>
            <span class="shrink-0 text-[10px] text-slate-600">{{ timeAgo(h.played_at) }}</span>
          </button>
        </li>
      </ol>
      <p v-else class="mt-2 text-[11px] text-slate-600">还没有播放记录</p>
    </div>
  </section>
</template>
