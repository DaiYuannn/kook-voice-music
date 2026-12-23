<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { usePlayerStore } from '../store'
import type { InviteInfo } from '../types'

const emit = defineEmits<{ (e: 'close'): void }>()
const store = usePlayerStore()
const info = ref<InviteInfo | null>(null)
const loading = ref(false)
const err = ref('')
const copied = ref(false)

async function create() {
  loading.value = true
  err.value = ''
  try {
    const r = await store.createInvite(24)
    if (r) info.value = r
    else err.value = '生成失败，请检查服务器是否可用'
  } finally { loading.value = false }
}

async function copy() {
  if (!info.value) return
  try {
    await navigator.clipboard.writeText(info.value.url)
    copied.value = true
    setTimeout(() => (copied.value = false), 1800)
  } catch {
    store.notify('复制失败，请长按链接手动复制', 'err')
  }
}

function expiresText() {
  if (!info.value) return ''
  const t = new Date(info.value.expires_at).toLocaleString()
  return `有效期至 ${t}`
}
onMounted(create)
</script>

<template>
  <div class="fixed inset-0 z-[90] grid place-items-center bg-black/70 p-4" @click.self="emit('close')">
    <div class="w-full max-w-sm rounded-2xl border border-white/10 bg-[#101820] p-5 shadow-2xl">
      <div class="flex items-center justify-between">
        <div class="text-sm font-semibold">手机扫码遥控</div>
        <button class="rounded-lg px-2 py-1 text-xs text-slate-400 hover:bg-white/5" @click="emit('close')">关闭</button>
      </div>
      <p class="mt-1 text-[11px] text-slate-500">微信扫一扫或手机相机扫码即可打开点歌台；同一 Wi-Fi 下用系统浏览器扫码最稳。</p>

      <div v-if="loading" class="grid h-64 place-items-center text-xs text-slate-500">生成二维码中…</div>
      <p v-else-if="err" class="py-10 text-center text-xs text-red-300">{{ err }}</p>
      <template v-else-if="info">
        <div class="mx-auto mt-4 w-fit rounded-2xl bg-white p-3">
          <img :src="info.qr_data_url" alt="扫码打开点歌台" class="h-56 w-56" />
        </div>
        <div class="mt-3 break-all rounded-xl bg-black/30 px-3 py-2 text-[11px] text-emerald-200">{{ info.url }}</div>
        <div class="mt-2 flex items-center justify-between text-[11px] text-slate-500">
          <span>{{ expiresText() }}</span>
          <span v-if="info.auth_required">已启用访问口令 · 扫码自动登录</span>
        </div>
        <div class="mt-3 flex gap-2">
          <button class="flex-1 rounded-lg bg-emerald-400 px-3 py-2 text-xs font-medium text-[#062a22] hover:bg-emerald-300" @click="copy">{{ copied ? '已复制' : '复制链接' }}</button>
          <button class="rounded-lg border border-white/10 px-3 py-2 text-xs text-slate-300 hover:bg-white/5" :disabled="loading" @click="create">刷新二维码</button>
        </div>
        <p class="mt-3 text-[11px] leading-5 text-slate-500">
          微信扫码若提示拦截/需复制链接：点右上角「…」→ 在浏览器打开；或长按复制本页链接。PWA 安装（添加到主屏幕）请在系统浏览器中操作。
        </p>
      </template>
    </div>
  </div>
</template>
