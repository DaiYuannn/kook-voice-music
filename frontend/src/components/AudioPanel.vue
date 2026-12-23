<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { usePlayerStore } from '../store'

const store = usePlayerStore()
const normalize = ref(true)
const targetLufs = ref(-16)
const preset = ref('flat')
const gains = ref<number[]>(Array(10).fill(0))
const bass = ref(0)
const saving = ref(false)

function syncFromStore() {
  const s = store.audioMeta?.settings
  if (!s) return
  normalize.value = s.normalize
  targetLufs.value = s.target_lufs
  preset.value = s.eq_preset
  gains.value = [...s.eq_gains]
  bass.value = s.bass_boost
}

onMounted(async () => {
  await store.loadAudio()
  syncFromStore()
})
watch(() => store.audioMeta, syncFromStore)

const bands = computed(() => store.audioMeta?.bands ?? [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000])
const presets = computed(() => store.audioMeta?.presets ?? [])

async function applyPreset(id: string) {
  preset.value = id
  const p = presets.value.find((x) => x.id === id)
  if (p) gains.value = [...p.gains]
  saving.value = true
  try {
    await store.saveAudio({ eq_preset: id, normalize: normalize.value, target_lufs: targetLufs.value, bass_boost: bass.value }, `已切换到「${p?.name || id}」预设`)
    syncFromStore()
  } finally { saving.value = false }
}

async function save() {
  saving.value = true
  try {
    await store.saveAudio({
      normalize: normalize.value,
      target_lufs: targetLufs.value,
      eq_preset: preset.value === 'custom' || preset.value === 'flat' ? preset.value : 'custom',
      eq_gains: gains.value,
      bass_boost: bass.value,
    }, '音效设置已应用')
    if (preset.value !== 'flat') preset.value = 'custom'
    syncFromStore()
  } finally { saving.value = false }
}

async function reset() {
  preset.value = 'flat'
  gains.value = Array(10).fill(0)
  bass.value = 0
  normalize.value = true
  targetLufs.value = -16
  saving.value = true
  try {
    await store.saveAudio({ normalize: true, target_lufs: -16, eq_preset: 'flat', eq_gains: Array(10).fill(0), bass_boost: 0 }, '已恢复默认音效')
    syncFromStore()
  } finally { saving.value = false }
}

function fmtBand(f: number) { return f >= 1000 ? `${f / 1000}k` : `${f}` }
</script>

<template>
  <section class="space-y-4">
    <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div class="text-sm font-semibold">响度归一化 / 自动音量平衡</div>
          <div class="mt-0.5 text-[11px] text-slate-500">不同平台响度不同时自动拉齐音量；首次播放新歌后台分析一次并缓存</div>
        </div>
        <label class="inline-flex cursor-pointer items-center gap-2 text-xs text-slate-300">
          <input v-model="normalize" type="checkbox" class="h-4 w-4 accent-emerald-400" />
          {{ normalize ? '已开启' : '已关闭' }}
        </label>
      </div>
      <div class="mt-3 flex flex-wrap items-center gap-3 text-xs text-slate-400">
        <span>目标响度：</span>
        <select v-model.number="targetLufs" class="rounded-lg border border-white/10 bg-[#0c131a] px-2 py-1.5 text-xs text-slate-200">
          <option :value="-18">-18 LUFS（偏小/宽松）</option>
          <option :value="-16">-16 LUFS（推荐）</option>
          <option :value="-14">-14 LUFS（偏响）</option>
        </select>
        <span class="text-slate-600">当前值 {{ targetLufs }} LUFS，峰值自动限制在 -1dBTP</span>
      </div>
    </div>

    <div class="rounded-2xl border border-white/5 bg-[#111a22] p-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="text-sm font-semibold">均衡器 / 低音增强 / 音效预设</div>
          <div class="mt-0.5 text-[11px] text-slate-500">改动实时作用于当前播放（服务端逐样本处理）；预设组合可保存</div>
        </div>
        <div class="flex flex-wrap gap-1.5">
          <button
            v-for="p in presets"
            :key="p.id"
            class="rounded-lg px-2.5 py-1.5 text-[11px]"
            :class="preset === p.id ? 'bg-emerald-400 text-[#062a22]' : 'bg-white/5 text-slate-300 hover:bg-white/10'"
            :disabled="saving"
            @click="applyPreset(p.id)"
          >{{ p.name }}</button>
        </div>
      </div>

      <div class="mt-4 grid grid-cols-2 gap-x-4 gap-y-2 sm:grid-cols-5">
        <label v-for="(f, i) in bands" :key="f" class="flex flex-col gap-1">
          <span class="text-[11px] text-slate-400">{{ fmtBand(f) }}Hz <span class="tabular-nums text-slate-500">{{ gains[i]?.toFixed(1) }}dB</span></span>
          <input
            v-model.number="gains[i]"
            type="range"
            min="-12"
            max="12"
            step="0.5"
            class="accent-emerald-400"
            @input="preset = 'custom'"
          />
        </label>
      </div>

      <div class="mt-4 flex flex-wrap items-center gap-4">
        <label class="flex min-w-[180px] flex-1 items-center gap-2 text-xs text-slate-400">
          <span class="shrink-0">低音增强</span>
          <input v-model.number="bass" type="range" min="0" max="12" step="0.5" class="flex-1 accent-emerald-400" />
          <span class="w-12 tabular-nums text-slate-300">{{ bass.toFixed(1) }}dB</span>
        </label>
        <button class="rounded-lg bg-emerald-400 px-4 py-2 text-xs font-medium text-[#062a22] hover:bg-emerald-300 disabled:opacity-50" :disabled="saving" @click="save">
          {{ saving ? '保存中…' : '应用设置' }}
        </button>
        <button class="rounded-lg border border-white/10 px-3 py-2 text-xs text-slate-300 hover:bg-white/5" :disabled="saving" @click="reset">恢复默认</button>
      </div>
      <p class="mt-2 text-[11px] text-slate-500">当前预设：{{ preset }}<template v-if="normalize"> · 响度归一化开启（目标 {{ targetLufs }} LUFS）</template></p>
    </div>
  </section>
</template>
