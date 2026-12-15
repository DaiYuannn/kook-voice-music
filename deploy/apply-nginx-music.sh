#!/usr/bin/env bash
# 把 music vhost 插入 mining-nginx 挂载的 nginx.conf（/opt/mining-blend/nginx/nginx.conf），
# 校验通过后热重载容器内 nginx；校验失败自动回滚。
# 前置：/opt/mining-blend/certs/music/fullchain.crt 与 server.key 已就位；music DNS 已解析。
# 用法：sudo bash apply-nginx-music.sh /tmp/music.vhost.conf
set -euo pipefail

# 可用环境变量覆写：KOOK_NGINX_CONF / KOOK_NGINX_CERT_DIR / KOOK_NGINX_CONTAINER
CONF="${KOOK_NGINX_CONF:-/opt/mining-blend/nginx/nginx.conf}"
SNIP="${1:-/tmp/music.vhost.conf}"
CERT_DIR="${KOOK_NGINX_CERT_DIR:-/opt/mining-blend/certs/music}"
NGINX_CONTAINER="${KOOK_NGINX_CONTAINER:-mining-nginx}"
MARK="# >>> kook-music vhost >>>"

[[ -f "$CONF" ]] || { echo "FATAL: $CONF not found"; exit 1; }
[[ -f "$SNIP" ]] || { echo "FATAL: snippet $SNIP not found"; exit 1; }
[[ -s "$CERT_DIR/fullchain.crt" && -s "$CERT_DIR/server.key" ]] || {
  echo "FATAL: missing cert files in $CERT_DIR (fullchain.crt / server.key)"; exit 1; }

if grep -q "$MARK" "$CONF"; then
  echo "marker already present, skip patch; validating..."
else
  BAK="$CONF.bak-$(date +%Y%m%d-%H%M%S)"
  cp -a "$CONF" "$BAK"
  echo "backup -> $BAK"
  python3 - "$CONF" "$SNIP" <<'PY'
import sys
conf, snip = sys.argv[1], sys.argv[2]
text = open(conf, encoding='utf-8').read()
snippet = open(snip, encoding='utf-8').read()
idx = text.rstrip().rfind('}')
if idx <= 0:
    raise SystemExit("cannot locate http block closing brace")
new = text[:idx] + "\n" + snippet.rstrip() + "\n" + text[idx:]
open(conf, 'w', encoding='utf-8').write(new)
print("patched", conf)
PY
  if ! docker exec "$NGINX_CONTAINER" nginx -t; then
    echo "nginx -t FAILED, rollback"
    cp -a "$BAK" "$CONF"
    exit 1
  fi
fi

docker exec "$NGINX_CONTAINER" nginx -t
docker exec "$NGINX_CONTAINER" nginx -s reload
echo "OK: nginx reloaded"
