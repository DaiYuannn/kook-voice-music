<script setup lang="ts">
import { onMounted, ref } from 'vue'
import QRCode from 'qrcode'
import { api } from '../api'
import { usePlayerStore } from '../store'

const store = usePlayerStore()

type Provider = 'qq' | 'netease'
interface Acct {
  logged_in: boolean
  nickname?: string | null
  uin?: string | null
}

const accts = ref<Record<Provider, Acct>>({
  qq: { logged_in: false },
  netease: { logged_in: false },
})

const PROVIDERS: { id: Provider; label: string }[] = [
  { id: 'qq', label: 'QQ音乐' },
  { id: 'netease', label: '网易云' },
]

async function refresh() {
  try {
    const r = await api.accounts()
    accts.value = { qq: r.qq, netease: r.netease }
  } catch {}
}
onMounted(refresh)

// ---- 扫码弹窗 ----
const modal = ref<{
  provider: Provider
  key: string
  qrImage: string
  state: string
  message: string
} | null>(null)
let timer: number | undefined

const showCookie = ref(false)
const cookieText = ref('')
const importing = ref(false)

async function doImportCookie() {
  if (!modal.value || !cookieText.value.trim() || importing.value) return
  importing.value = true
  try {
    const r = await api.importCookie(modal.value.provider, cookieText.value)
    if (r.ok) {
      store.notify('Cookie 导入成功，已登录')
      stopPoll()
      modal.value = null
      cookieText.value = ''
      showCookie.value = false
      await refresh()
    } else {
      store.notify(r.error || 'Cookie 无效', 'err')
    }
  } catch (e) {
    store.notify((e as Error).message || '导入失败', 'err')
  } finally {
    importing.value = false
  }
}

function stopPoll() {
  window.clearInterval(timer)
  timer = undefined
}

async function startLogin(provider: Provider) {
  stopPoll()
  try {
    const r = await api.startQr(provider)
    let img = r.qr_image || ''
    if (r.kind === 'url' && r.qr_url) {
      img = await QRCode.toDataURL(r.qr_url, { width: 240, margin: 1 })
    }
    modal.value = { provider, key: r.key, qrImage: img, state: 'waiting', message: '请用手机 APP 扫码' }
    showCookie.value = false
    cookieText.value = ''
    timer = window.setInterval(async () => {
      if (!modal.value) return
      try {
        const p = await api.pollQr(modal.value.provider, modal.value.key)
        if (!modal.value) return
        modal.value.state = p.state
        modal.value.message = p.message || ''
        if (p.state === 'confirmed') {
          stopPoll()
          store.notify(p.message || '登录成功')
          await refresh()
          window.setTimeout(() => (modal.value = null), 900)
        } else if (p.state === 'error') {
          stopPoll()
          showCookie.value = true
        } else if (p.state === 'expired') {
          stopPoll()
        }
      } catch {}
    }, 2000)
  } catch (e) {
    store.notify((e as Error).message || '获取二维码失败', 'err')
  }
}

function closeModal() {
  stopPoll()
  modal.value = null
  showCookie.value = false
  cookieText.value = ''
}

async function logout(provider: Provider) {
  try {
    await api.logoutAccount(provider)
    store.notify('已退出登录')
    await refresh()
  } catch (e) {
    store.notify((e as Error).message || '退出失败', 'err')
  }
}
</script>

<template>
  <div class="flex flex-wrap items-center gap-2 rounded-2xl border border-white/5 bg-[#111a22] px-3 py-2 text-xs">
    <span class="mr-1 text-slate-500">音乐账号</span>
    <div
      v-for="p in PROVIDERS"
      :key="p.id"
      class="flex items-center gap-2 rounded-xl border border-white/10 bg-[#0c131a] px-2.5 py-1.5"
    >
      <span class="inline-block h-1.5 w-1.5 rounded-full" :class="accts[p.id].logged_in ? 'bg-emerald-400' : 'bg-slate-600'"></span>
      <span class="text-slate-300">{{ p.label }}</span>
      <template v-if="accts[p.id].logged_in">
        <span class="max-w-[120px] truncate text-emerald-300">{{ accts[p.id].nickname || accts[p.id].uin || '已登录' }}</span>
        <button class="text-[11px] text-slate-500 hover:text-red-300" @click="logout(p.id)">退出</button>
      </template>
      <button
        v-else
        class="rounded-md bg-emerald-400/90 px-2 py-0.5 text-[11px] text-[#062a22] hover:bg-emerald-300"
        @click="startLogin(p.id)"
      >
        扫码登录
      </button>
    </div>
    <span class="ml-auto hidden text-[11px] text-slate-600 md:inline">登录后可用对应平台的会员歌曲（VIP 标记的也能播）</span>
  </div>

  <div v-if="modal" class="fixed inset-0 z-50 grid place-items-center bg-black/70 p-4" @click.self="closeModal">
    <div class="w-full max-w-xs rounded-2xl border border-white/10 bg-[#101830] p-5 text-center shadow-2xl">
      <div class="text-sm font-semibold">
        扫码登录 {{ modal.provider === 'qq' ? 'QQ音乐' : '网易云音乐' }}
      </div>
      <div class="mx-auto mt-4 w-[240px] overflow-hidden rounded-xl bg-white p-2">
        <img v-if="modal.qrImage" :src="modal.qrImage" class="block h-[224px] w-[224px]" alt="二维码" />
      </div>
      <div
        class="mt-3 text-xs"
        :class="modal.state === 'confirmed' ? 'text-emerald-300' : modal.state === 'error' || modal.state === 'expired' ? 'text-red-300' : 'text-slate-300'"
      >
        {{ modal.message || '请用手机 APP 扫码' }}
      </div>
      <div class="mt-4 flex justify-center gap-2">
        <button class="rounded-lg border border-white/10 px-3 py-1.5 text-xs text-slate-300 hover:bg-white/5" @click="startLogin(modal.provider)">
          刷新二维码
        </button>
        <button class="rounded-lg px-3 py-1.5 text-xs text-slate-400 hover:bg-white/5" @click="closeModal">关闭</button>
      </div>

      <div class="mt-3 border-t border-white/5 pt-3 text-left">
        <button class="text-[11px] text-slate-400 underline decoration-dotted hover:text-slate-200" @click="showCookie = !showCookie">
          {{ showCookie ? '收起' : '扫码被风控？改用粘贴 Cookie 导入' }}
        </button>
        <div v-if="showCookie" class="mt-2">
          <textarea
            v-model="cookieText"
            rows="4"
            :placeholder="modal.provider === 'qq' ? '已登录 y.qq.com 后按 F12 → Network → 点任意 y.qq.com 请求 → 复制 Request Headers 里的整段 Cookie（需含 qm_keyst 与 uin）' : '已登录 music.163.com 后按 F12 → Network → 点任意 music.163.com 请求 → 复制 Request Headers 里的整段 Cookie（必须含 MUSIC_U；它 HttpOnly，document.cookie 拿不到）'"
            class="w-full resize-none rounded-lg border border-white/10 bg-black/30 p-2 text-[11px] leading-4 text-slate-200 outline-none placeholder:text-slate-600 focus:border-emerald-400/70"
          ></textarea>
          <button
            class="mt-2 w-full rounded-lg bg-emerald-400 px-3 py-1.5 text-xs font-medium text-[#062a22] hover:bg-emerald-300 disabled:opacity-50"
            :disabled="importing || !cookieText.trim()"
            @click="doImportCookie"
          >
            {{ importing ? '导入中…' : '导入 Cookie' }}
          </button>
        </div>
      </div>
      <p class="mt-3 text-[11px] leading-4 text-slate-600">
        Cookie 只保存在服务器本机（/var/lib/kook-music/cookies，0600），不会下发到浏览器。<br />
        服务器 IP 易触发扫码风控（网易 8821 / QQ 403），「粘贴 Cookie」最稳。
      </p>
    </div>
  </div>
</template>
