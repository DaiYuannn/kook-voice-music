<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { usePlayerStore } from './store'
import PlayerCard from './components/PlayerCard.vue'
import SearchPanel from './components/SearchPanel.vue'
import QueuePanel from './components/QueuePanel.vue'
import AccountBar from './components/AccountBar.vue'
import LibraryPanel from './components/LibraryPanel.vue'
import StatsPanel from './components/StatsPanel.vue'
import AudioPanel from './components/AudioPanel.vue'
import LyricsPanel from './components/LyricsPanel.vue'
import ShareModal from './components/ShareModal.vue'

const store = usePlayerStore()
const showAccounts = ref(false)
const showShare = ref(false)
const view = ref<'main' | 'library' | 'stats' | 'audio'>('main')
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
function renameUser() {
  const name = window.prompt('设置你的点歌昵称（用于「我的点歌记录」与统计）', store.userId)
  if (name && name.trim()) store.setUser(name)
}
const navs: { id: typeof view.value; label: string }[] = [
  { id: 'main', label: '播放台' },
  { id: 'library', label: '收藏歌单' },
  { id: 'stats', label: '榜单' },
  { id: 'audio', label: '音效' },
]
</script>

<template>
  <div class="flex min-h-screen flex-col lg:h-screen lg:overflow-hidden">
    <div v-if="store.needToken" class="fixed inset-0 z-[100] grid place-items-center bg-[#070b16]/95 p-4">
      <div class="w-full max-w-xs rounded-2xl border border-white/10 bg-[#101830] p-6 text-center shadow-2xl">
        <div class="text-sm font-semibold">需要访问口令</div>
        <p class="mt-1 text-xs text-slate-400">这个点歌台开启了访问保护，输入口令后进入（手机扫码邀请会自动登录）</p>
        <input
          v-model="tokenInput"
          type="password"
          placeholder="访问口令"
          class="mt-4 w-full rounded-xl border border-white/10 bg-black/30 px-3 py-2.5 text-sm outline-none focus:border-emerald-400/70"
          @keyup.enter="submitToken"
        />
        <p v-if="tokenErr" class="mt-2 text-xs text-red-300">{{ tokenErr }}</p>
        <button
          class="mt-3 w-full rounded-lg bg-emerald-400 px-4 py-2 text-sm font-medium text-[#062a22] hover:bg-emerald-300 disabled:opacity-50"
          :disabled="checking || !tokenInput.trim()"
          @click="submitToken"
        >{{ checking ? '验证中…' : '进入' }}</button>
      </div>
    </div>

    <header class="sticky top-0 z-20 border-b border-white/5 bg-[#0b1117]">
      <div class="mx-auto flex w-full max-w-[1500px] flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2">
        <span class="grid h-7 w-7 place-items-center rounded-lg bg-emerald-400 text-xs font-bold text-[#062a22]">蟹</span>
        <span class="text-sm font-semibold">蟹Bro</span>
        <span class="inline-flex items-center gap-1.5 text-[11px]" :class="store.wsStatus === 'online' ? 'text-emerald-300' : 'text-amber-300'">
          <span class="inline-block h-1.5 w-1.5 rounded-full" :class="store.wsStatus === 'online' ? 'bg-emerald-400' : 'bg-amber-400'"></span>
          {{ store.wsStatus === 'online' ? '实时同步' : '重连中' }}
        </span>
        <div class="flex-1"></div>
        <button class="rounded-lg px-2.5 py-1 text-xs text-slate-300 hover:bg-white/5" title="修改点歌昵称" @click="renameUser">
          {{ store.userId }}
        </button>
        <button class="rounded-lg px-2.5 py-1 text-xs text-slate-300 hover:bg-white/5" :class="showAccounts ? 'bg-white/5 text-white' : ''" @click="showAccounts = !showAccounts">音乐账号</button>
        <button class="rounded-lg bg-emerald-400/15 px-2.5 py-1 text-xs font-medium text-emerald-200 hover:bg-emerald-400/25" @click="showShare = true">手机扫码</button>
        <nav class="flex w-full gap-1 overflow-x-auto pt-0.5 lg:w-auto lg:pt-0">
          <button
            v-for="n in navs"
            :key="n.id"
            class="shrink-0 rounded-lg px-2.5 py-1 text-xs"
            :class="view === n.id ? 'bg-white/10 text-white' : 'text-slate-400 hover:bg-white/5'"
            @click="view = n.id"
          >{{ n.label }}</button>
        </nav>
      </div>
    </header>

    <div v-if="showAccounts" class="mx-auto w-full max-w-[1500px] px-4 pt-3">
      <AccountBar />
    </div>

    <main v-if="view === 'main'" class="mx-auto grid w-full max-w-[1500px] flex-1 grid-cols-1 gap-4 p-4 lg:min-h-0 lg:grid-cols-[300px_minmax(0,1fr)_360px] lg:grid-rows-1">
      <div class="flex min-h-0 min-w-0 flex-col gap-4 lg:overflow-hidden">
        <PlayerCard />
        <LyricsPanel />
      </div>
      <SearchPanel />
      <QueuePanel />
    </main>
    <main v-else class="mx-auto w-full max-w-[1500px] flex-1 overflow-y-auto p-4">
      <LibraryPanel v-if="view === 'library'" />
      <StatsPanel v-else-if="view === 'stats'" />
      <AudioPanel v-else-if="view === 'audio'" />
    </main>

    <ShareModal v-if="showShare" @close="showShare = false" />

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
