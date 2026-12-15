#!/usr/bin/env bash
# 本地构建前端 → 同步 dist 到服务器 /opt/kook-music/web/dist（替换整个目录内容）
# 用法：bash tools/deploy-frontend.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[ -f "$ROOT/.env.deploy" ] && . "$ROOT/.env.deploy"
KEY="${KEY:-$HOME/.ssh/id_rsa}"
HOST="${HOST:-}"
[ -n "$HOST" ] || { echo "请先在项目根目录创建 .env.deploy：HOST=user@你的服务器  KEY=~/.ssh/你的密钥"; exit 1; }

echo "[1/3] npm run build"
cd "$ROOT/frontend"
npm run build 2>&1 | tail -6

echo "[2/3] upload dist"
tar czf - -C "$ROOT/frontend/dist" . \
  | ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 "$HOST" \
    'rm -rf /tmp/km-web && mkdir -p /tmp/km-web && tar xzf - -C /tmp/km-web && sudo -n rm -rf /opt/kook-music/web/dist && sudo -n mkdir -p /opt/kook-music/web/dist && sudo -n cp -r /tmp/km-web/. /opt/kook-music/web/dist/ && sudo -n chown -R kookmusic:kookmusic /opt/kook-music/web/dist && ls -la /opt/kook-music/web/dist'

echo "[3/3] external check"
if [ -n "${SITE_URL:-}" ]; then
  curl --noproxy '*' -sS -m 10 -o /dev/null -w "$SITE_URL -> %{http_code} sslv=%{ssl_verify_result}\n" "$SITE_URL/"
else
  echo "跳过（未配置 SITE_URL）"
fi
