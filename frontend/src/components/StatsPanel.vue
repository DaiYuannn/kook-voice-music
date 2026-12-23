<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { usePlayerStore } from '../store'
import { sourceLabel } from '../format'

const store = usePlayerStore()
const range = ref<'today' | '7d' | '30d' | 'all'>('7d')
const loading = ref(false)

async function load() {
  loading.value = true
  try { await store.loadPlays(range.value) } finally { loading.value = false }
}
function setRange(r: 'today' | '7d' | '30d' | 'all') {
  range.value = r
  void load()
}
onMounted(load)
</script>

<template>
  <section class="space-y-4">
    <div class="flex flex-wrap items-center gap-2 rounded-2xl border border-white/5 bg-[#111a22] p-4">
      <span class="text-sm font-semibold">播放统计</span>
      <div class="flex gap-1">
        <button
          v-for="r in ([['today','今日'],['7d','7天'],['30d','30天'],['all','全部']] as const)"
          :key="r[0]"
          class="rounded-lg px-3 py-1.5 text-xs"
          :class="range === r[0] ? 'bg-emerald-400 text-[#062a22]' : 'bg-white/5 text-slate-300 hover:bg-white/10'"
          @click="setRange(r[0])"
        >{{ r[1] }}</button>
      </div>
      <span v-if="loading" class="text-xs text-slate-500">加载中…</span>
      <div class="flex-1"></div>
      <div class="text-xs text-slate-400">
        当前点歌人：<span class="text-slate-200">{{ store.userId }}</span>
        <button class="ml-2 text-emerald-300 hover:underline" @click="load">刷新</button>
      </div>
    </div>

    <template v-if="store.playsReport">
      <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
          <div class="text-[11px] text-slate-500">总播放次数</div>
          <div class="mt-1 text-2xl font-semibold text-emerald-300">{{ store.playsReport.total_plays }}</div>
        </div>
        <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
          <div class="text-[11px] text-slate-500">自然播完</div>
          <div class="mt-1 text-2xl font-semibold">{{ store.playsReport.completed_plays }}</div>
        </div>
        <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
          <div class="text-[11px] text-slate-500">不同歌曲</div>
          <div class="mt-1 text-2xl font-semibold">{{ store.playsReport.unique_tracks }}</div>
        </div>
        <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
          <div class="text-[11px] text-slate-500">播完率</div>
          <div class="mt-1 text-2xl font-semibold">{{ store.playsReport.completion_rate }}%</div>
        </div>
      </div>

      <div class="grid gap-4 lg:grid-cols-2">
        <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
          <div class="mb-3 text-sm font-semibold">热门歌曲榜</div>
          <p v-if="!store.playsReport.top_tracks.length" class="py-6 text-center text-xs text-slate-500">暂无播放数据</p>
          <ol v-else class="max-h-[60vh] space-y-1 overflow-y-auto pr-1 lg:max-h-[calc(100vh-390px)]">
            <li v-for="(t, i) in store.playsReport.top_tracks" :key="t.source + (t.source_id || t.title)" class="flex items-center gap-2 rounded-lg px-2 py-1.5 hover:bg-white/[0.03]">
              <span class="w-5 text-center text-xs tabular-nums" :class="i < 3 ? 'text-emerald-300' : 'text-slate-500'">{{ i + 1 }}</span>
              <div class="min-w-0 flex-1">
                <div class="truncate text-sm">{{ t.title }}</div>
                <div class="truncate text-[11px] text-slate-500">{{ t.artist || '未知歌手' }} · {{ sourceLabel(t.source) }}</div>
              </div>
              <span class="text-xs tabular-nums text-slate-300">{{ t.plays }} 次</span>
            </li>
          </ol>
        </div>

        <div class="space-y-4">
          <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
            <div class="mb-3 text-sm font-semibold">点歌达人榜</div>
            <p v-if="!store.playsReport.top_requesters.length" class="py-4 text-center text-xs text-slate-500">暂无数据</p>
            <ol v-else class="space-y-1">
              <li v-for="(u, i) in store.playsReport.top_requesters" :key="u.requester" class="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs">
                <span class="w-5 text-center" :class="i < 3 ? 'text-emerald-300' : 'text-slate-500'">{{ i + 1 }}</span>
                <span class="min-w-0 flex-1 truncate text-slate-200">{{ u.requester }}</span>
                <span class="text-slate-400">{{ u.plays }} 次 · {{ u.tracks }} 首</span>
              </li>
            </ol>
          </div>

          <div v-if="store.playsReport.me" class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
            <div class="mb-2 text-sm font-semibold">我的点歌记录</div>
            <div class="text-xs text-slate-400">点歌 {{ store.playsReport.me.plays }} 次，自然播完 {{ store.playsReport.me.completed }} 次</div>
            <ol v-if="store.playsReport.me.top_tracks.length" class="mt-2 space-y-1">
              <li v-for="t in store.playsReport.me.top_tracks" :key="t.source + (t.source_id || t.title)" class="flex items-center gap-2 text-xs">
                <span class="min-w-0 flex-1 truncate">{{ t.title }} <span class="text-slate-500">· {{ t.artist || '' }}</span></span>
                <span class="text-slate-400">{{ t.plays }} 次</span>
              </li>
            </ol>
            <p v-else class="mt-2 text-xs text-slate-500">你还没有点过歌</p>
          </div>
        </div>
      </div>
    </template>
  </section>
</template>
