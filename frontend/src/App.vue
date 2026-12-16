<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { usePlayerStore } from './store'
import PlayerCard from './components/PlayerCard.vue'
import SearchPanel from './components/SearchPanel.vue'
import QueuePanel from './components/QueuePanel.vue'
import AccountBar from './components/AccountBar.vue'

const store = usePlayerStore()
onMounted(() => store.init())

// 可选访问口令（服务端配置 KOOK_MUSIC_ACCESS_TOKEN 时启用）
const tokenInput = ref('')
const tokenErr = ref('')
const checking = ref(false)
async function submitToken() {
  if (!tokenInput.value.trim() || checking.value) return
  checking.value = true
  tokenErr.value = ''
  const ok = await store.submitToken(tokenInput.value)
  checking.value = false
  if (ok) tokenInput.value = ''
  else tokenErr.value = '口令不正确，请重试'
}
</script>

<template>
  <div class="flex min-h-screen flex-col lg:h-screen lg:overflow-hidden">
    <div v-if="store.needToken" class="fixed inset-0 z-[100] grid place-items-center bg-[#070b16]/95 p-4">
      <div class="w-full max-w-xs rounded-2xl border border-white/10 bg-[#101830] p-6 text-center shadow-2xl">
        <div class="text-sm font-semibold">需要访问口令</div>
        <p class="mt-1 text-xs text-slate-400">这个点歌台开启了访问保护，输入口令后进入</p>
        <input
          v-model="tokenInput"
          type="password"
          placeholder="访问口令"
          class="mt-4 w-full rounded-xl border border-white/10 bg-black/30 px-3 py-2.5 text-sm outline-none focus:border-indigo-400"
          @keyup.enter="submitToken"
        />
        <p v-if="tokenErr" class="mt-2 text-xs text-red-300">{{ tokenErr }}</p>
        <button
          class="mt-3 w-full rounded-lg bg-indigo-500 px-4 py-2 text-sm font-medium text-white hover:bg-indigo-400 disabled:opacity-50"
          :disabled="checking || !tokenInput.trim()"
          @click="submitToken"
        >{{ checking ? '验证中…' : '进入' }}</button>
      </div>
    </div>

    <header class="sticky top-0 z-20 border-b border-white/5 bg-[#0b1020]">
      <div class="mx-auto flex h-14 w-full max-w-[1500px] items-center gap-3 px-4">
        <div class="flex items-center gap-2">
          <span class="grid h-8 w-8 place-items-center rounded-lg bg-gradient-to-br from-indigo-500 to-sky-400 text-sm font-bold text-white">K</span>
          <div class="leading-tight">
            <div class="text-sm font-semibold tracking-wide">KOOK Music</div>
            <div class="text-[11px] text-slate-400">共享播放器</div>
          </div>
        </div>
        <span
          class="ml-2 inline-flex items-center gap-1.5 rounded-full border border-white/10 px-2 py-0.5 text-[11px]"
          :class="store.wsStatus === 'online' ? 'text-emerald-300' : 'text-amber-300'"
        >
          <span class="inline-block h-1.5 w-1.5 rounded-full" :class="store.wsStatus === 'online' ? 'bg-emerald-400' : 'bg-amber-400'"></span>
          {{ store.wsStatus === 'online' ? '实时连接' : '重连中' }}
        </span>
        <div class="flex-1"></div>
        <span class="hidden text-xs text-slate-400 sm:inline">朋友共享 · 复制链接就能一起听</span>
      </div>
    </header>

    <div class="mx-auto w-full max-w-[1500px] px-4 pt-4">
      <AccountBar />
    </div>

    <main class="mx-auto grid w-full max-w-[1500px] flex-1 grid-cols-1 gap-4 p-4 lg:min-h-0 lg:grid-cols-[300px_minmax(0,1fr)_360px] lg:grid-rows-1">
      <PlayerCard />
      <SearchPanel />
      <QueuePanel />
    </main>

    <transition name="fade">
      <div
        v-if="store.toast"
        class="fixed bottom-6 left-1/2 z-50 -translate-x-1/2 rounded-xl border px-4 py-2 text-sm shadow-xl"
        :class="store.toast.kind === 'err' ? 'border-red-400/30 bg-red-500/15 text-red-200' : 'border-emerald-400/30 bg-emerald-500/15 text-emerald-200'"
      >
        {{ store.toast.text }}
      </div>
    </transition>
  </div>
</template>
