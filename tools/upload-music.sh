#!/usr/bin/env bash
# 上传本地音乐到服务器曲库并触发重新扫描（重启服务时自动 scan）。
# 用法：bash tools/upload-music.sh [本地目录，默认 <工作区>/music]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${1:-$ROOT/music}"
[ -f "$ROOT/.env.deploy" ] && . "$ROOT/.env.deploy"
KEY="${KEY:-$HOME/.ssh/id_rsa}"
HOST="${HOST:-}"
[ -n "$HOST" ] || { echo "请先在项目根目录创建 .env.deploy：HOST=user@你的服务器  KEY=~/.ssh/你的密钥"; exit 1; }

[[ -d "$SRC" ]] || { echo "目录不存在: $SRC"; exit 1; }
COUNT=$(find "$SRC" -type f \( -iname '*.mp3' -o -iname '*.flac' -o -iname '*.wav' -o -iname '*.ogg' -o -iname '*.opus' -o -iname '*.m4a' -o -iname '*.aac' \) | wc -l | tr -d ' ')
[[ "$COUNT" -gt 0 ]] || { echo "$SRC 下没有可上传的音频文件"; exit 1; }
echo "发现 $COUNT 个音频文件，开始上传…"

tar czf - -C "$SRC" . \
  | ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 "$HOST" \
    'rm -rf /tmp/km-music && mkdir -p /tmp/km-music && tar xzf - -C /tmp/km-music && sudo -n mkdir -p /srv/kook-music/library && sudo -n cp -rn /tmp/km-music/. /srv/kook-music/library/ && sudo -n chown -R kookmusic:kookmusic /srv/kook-music/library && rm -rf /tmp/km-music'

echo "触发重新扫描（重启服务）…"
ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 "$HOST" \
  'sudo -n systemctl restart kook-music; sleep 2; curl -sS -m 8 http://127.0.0.1:8787/api/v1/health; echo'

echo "完成。刷新你的网页端即可搜索到新曲目。"
