<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { usePlayerStore } from '../store'

const store = usePlayerStore()
const activeIdx = ref(-1)
const listEl = ref<HTMLElement | null>(null)
let timer: number | undefined

const payload = computed(() => store.lyrics)
const lines = computed(() => payload.value?.lines ?? [])

function positionMs(): number {
  const s = store.snapshot
  if (!s?.current) return 0
  if (s.paused) return s.position_ms
  const base = s.position_ms + Math.max(0, store.serverNow() - (s.started_at_ms ?? store.serverNow()))
  return Math.max(0, base)
}

function syncIndex() {
  const arr = lines.value
  if (!arr.length) {
    activeIdx.value = -1
    return
  }
  const pos = positionMs()
  let lo = 0, hi = arr.length - 1, ans = -1
  while (lo <= hi) {
    const mid = (lo + hi) >> 1
    if (arr[mid].t <= pos) {
      ans = mid
      lo = mid + 1
    } else hi = mid - 1
  }
  if (ans !== activeIdx.value) {
    activeIdx.value = ans
    if (ans >= 0 && listEl.value) {
      const box = listEl.value
      const el = box.querySelector<HTMLElement>(`[data-idx="${ans}"]`)
      if (el) {
        // 只滚动歌词列表自身，绝不能用 scrollIntoView 带动整页向下滚
        const br = box.getBoundingClientRect()
        const er = el.getBoundingClientRect()
        const target = box.scrollTop + (er.top + er.height / 2) - (br.top + br.height / 2)
        box.scrollTo({ top: Math.max(0, target), behavior: 'smooth' })
      }
    }
  }
}

function tick() {
  syncIndex()
  const s = store.snapshot
  if (s?.current && !s.paused && !document.hidden) {
    timer = window.setTimeout(tick, 300)
  }
}

watch(
  () => [store.snapshot?.current?.id, store.snapshot?.paused, store.lyrics?.lines?.length],
  () => {
    window.clearTimeout(timer)
    activeIdx.value = -1
    syncIndex()
    tick()
  },
  { immediate: true },
)
onBeforeUnmount(() => window.clearTimeout(timer))

function seekTo(t: number) {
  if (t > 0) void store.seek(t)
}
</script>

<template>
  <section class="flex min-h-[150px] flex-col rounded-2xl border border-white/5 bg-[#111a22] p-4 lg:min-h-0 lg:flex-1 lg:overflow-hidden">
    <div class="mb-2 flex items-center justify-between">
      <div class="text-xs font-semibold text-slate-300">歌词</div>
      <div class="text-[11px] text-slate-500">
        <template v-if="payload?.plain">纯文本</template>
        <template v-else-if="lines.length">点击歌词可跳转</template>
      </div>
    </div>
    <p v-if="payload?.message && !lines.length" class="text-xs text-slate-500">{{ payload.message }}</p>
    <div v-else-if="payload?.plain && payload.text" class="max-h-48 overflow-y-auto whitespace-pre-line text-xs leading-6 text-slate-400 lg:max-h-none lg:flex-1">
      {{ payload.text }}
    </div>
    <ol v-else-if="lines.length" ref="listEl" class="max-h-64 min-h-0 flex-1 space-y-1.5 overflow-y-auto pr-1 text-center lg:max-h-none lg:min-h-0">
      <li
        v-for="(l, i) in lines"
        :key="l.t + i"
        :data-idx="i"
        class="cursor-pointer rounded-lg px-2 py-1 text-xs leading-5 transition-colors"
        :class="i === activeIdx ? 'bg-emerald-400/10 font-semibold text-emerald-300' : 'text-slate-500 hover:text-slate-300'"
        @click="seekTo(l.t)"
      >
        <div>{{ l.text }}</div>
        <div v-if="l.tr" class="mt-0.5 text-[11px] opacity-70">{{ l.tr }}</div>
      </li>
    </ol>
    <p v-else class="text-xs text-slate-600">当前歌曲暂无歌词</p>
  </section>
</template>
