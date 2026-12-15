#!/usr/bin/env bash
# 本地一键发布后端：同步源码 → 服务器 cargo build → 安装二进制 → 重启 → 健康检查
# 用法（Git Bash / WSL）：bash tools/deploy-backend.sh
# 需要在项目根目录 .env.deploy 里配置 HOST=user@server、KEY=私钥路径（本地免密 ssh + 免密 sudo）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[ -f "$ROOT/.env.deploy" ] && . "$ROOT/.env.deploy"
KEY="${KEY:-$HOME/.ssh/id_rsa}"
HOST="${HOST:-}"
[ -n "$HOST" ] || { echo "请先在项目根目录创建 .env.deploy：HOST=user@你的服务器  KEY=~/.ssh/你的密钥"; exit 1; }
SSH=(ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=10 "$HOST")

echo "[1/4] sync backend source"
tar czf - -C "$ROOT/backend" Cargo.toml migrations src \
  | "${SSH[@]}" 'rm -rf ~/kook-music && mkdir -p ~/kook-music && tar xzf - -C ~/kook-music'

echo "[2/4] build release on server"
"${SSH[@]}" 'set -o pipefail; cd ~/kook-music && CARGO_BUILD_JOBS=2 ~/.cargo/bin/cargo build --release 2>&1 | tail -12'

echo "[3/4] install binary + restart"
"${SSH[@]}" 'set -e
sudo -n install -o root -g kookmusic -m 755 ~/kook-music/target/release/kook-music /opt/kook-music/bin/kook-music
sudo -n systemctl restart kook-music
sleep 1
systemctl is-active kook-music'

echo "[4/4] health"
"${SSH[@]}" 'echo -n "loopback: "; curl -sS -m 5 http://127.0.0.1:8787/api/v1/health; echo
echo -n "container: "; docker exec mining-nginx wget -qO- http://172.20.0.1:8787/api/v1/health; echo
echo -n "spa route: "; curl -sS -m 5 -o /dev/null -w "%{http_code}\n" http://127.0.0.1:8787/queue
echo -n "api 404: "; curl -sS -m 5 -o /dev/null -w "%{http_code}\n" http://127.0.0.1:8787/api/v1/nope'
