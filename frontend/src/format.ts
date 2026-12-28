export function fmtTime(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return '-:--'
  const total = Math.floor(ms / 1000)
  const m = Math.floor(total / 60)
  const s = total % 60
  return `${m}:${String(s).padStart(2, '0')}`
}

export function sourceLabel(s: string | null | undefined): string {
  switch (s) {
    case 'local':
      return '本地'
    case 'bilibili':
      return 'B站'
    case 'qq_music':
      return 'QQ音乐'
    case 'netease':
      return '网易云'
    case 'huawei':
      return '华为音乐'
    case 'direct_url':
      return '直链'
    case 'multi':
      return '多源'
    default:
      return s || '—'
  }
}

export function timeAgo(ts: number | null | undefined): string {
  if (!ts) return ''
  const d = Date.now() - ts
  if (d < 0) return '刚刚'
  if (d < 60_000) return '刚刚'
  if (d < 3600_000) return `${Math.floor(d / 60_000)} 分钟前`
  if (d < 86400_000) return `${Math.floor(d / 3600_000)} 小时前`
  return `${Math.floor(d / 86400_000)} 天前`
}

/** 把 http 封面升级为 https，避免 HTTPS 页面被混合内容拦截（网易云封面常为 http） */
export function coverSrc(url: string | null | undefined): string {
  if (!url) return ''
  if (url.startsWith('http://')) return 'https://' + url.slice(7)
  if (url.startsWith('//')) return 'https:' + url
  return url
}
