#!/usr/bin/env bash
# 只读：第二轮盘点——找出 80/443 入口（mining-nginx 容器）的配置与证书挂载路径、
# 各容器实际内存、以及本机是否已有 ffmpeg/opus/yt-dlp/rust 等运行时。
# 用法：sudo bash server-followup.sh > /tmp/followup.txt 2>&1 ; cat /tmp/followup.txt

echo "===== FOLLOWUP $(date -Is) ====="
echo
echo "## A. 容器资源占用（当前快照）"
docker stats --no-stream --format '{{.Name}}\t{{.MemUsage}}\t{{.MemPerc}}\t{{.CPUPerc}}' 2>/dev/null | column -t -s $'\t'
echo
echo "## B. mining-nginx 挂载（source => destination）"
docker inspect mining-nginx --format '{{range .Mounts}}{{.Type}} | {{.Source}} => {{.Destination}} | rw={{.RW}}{{"\n"}}{{end}}' 2>/dev/null
echo
echo "## C. mining-nginx 启动命令 / compose 线索"
docker inspect mining-nginx --format '{{.Config.Cmd}} | image={{.Config.Image}} | labels={{index .Config.Labels "com.docker.compose.project.config_files"}} {{index .Config.Labels "com.docker.compose.project.working_dir"}}' 2>/dev/null
echo
echo "## D. 入口 nginx 的站点与上游（只摘关键行，隐藏证书私钥路径外的内容）"
docker exec mining-nginx sh -c '
  nginx -v 2>&1
  for f in $(grep -rlE "server_name|ssl_certificate|proxy_pass|listen" /etc/nginx/ 2>/dev/null | sort -u); do
    echo "---- $f"
    grep -nE "^\s*(server_name|listen|ssl_certificate |ssl_certificate_key|proxy_pass|root|return|location|client_max_body_size|http2)\b" "$f" 2>/dev/null | sed "s/[[:space:]]\+/ /g" | cut -c1-180
  done
' 2>&1 | head -160
echo
echo "## E. 容器内证书文件与到期（只看 x509 摘要，不输出私钥）"
docker exec mining-nginx sh -c '
  for f in $(find /etc/nginx /etc/letsencrypt /etc/ssl -type f \( -name "*.crt" -o -name "*.pem" -o -name "fullchain*" \) 2>/dev/null); do
    if openssl x509 -in "$f" -noout >/dev/null 2>&1; then
      printf "%s | " "$f"; openssl x509 -in "$f" -noout -subject -enddate 2>/dev/null | tr "\n" " "; echo
    fi
  done
' 2>&1 | head -40
echo
echo "## F. host 上 nginx 配置所在目录（按挂载点反推）"
for d in /opt/mining-blend /opt/team-management-small; do
  echo "-- $d"; ls -la "$d" 2>/dev/null | head -25
done
echo
echo "## G. 运行时可用性（KOOK Music 依赖）"
for c in ffmpeg ffprobe yt-dlp rustc cargo node npm pnpm sqlite3 openssl systemctl; do printf "%-10s %s\n" "$c" "$(command -v $c 2>/dev/null || echo MISSING)"; done
ldconfig -p 2>/dev/null | grep -E 'libopus|libssl\.so|libsqlite3' | head -8
ffmpeg -hide_banner -encoders 2>/dev/null | grep -i opus | head -4
echo
echo "## H. 端口 28456（ai-teaching）对应的容器与反代线索"
docker inspect ai-teaching-frontend ai-teaching-backend --format '{{.Name}} | {{.Config.Image}} | {{.NetworkSettings.Ports}} | cmd={{.Config.Cmd}}' 2>/dev/null
echo
echo "## I. 即将到期证书 / 系统时间"
date -Is; timedatectl 2>/dev/null | grep -E 'Time zone|synchronized' 
echo
echo "## K. 容器网络（决定 host 上的 Rust 怎么被 mining-nginx 访问到）"
docker inspect mining-nginx --format 'network_mode={{.HostConfig.NetworkMode}} | {{range $k,$v := .NetworkSettings.Networks}}{{$k}} ip={{$v.IPAddress}} gw={{$v.Gateway}} {{end}}' 2>/dev/null
docker network ls 2>/dev/null
ip -4 route 2>/dev/null | head -10
docker exec mining-nginx sh -c 'getent hosts host.docker.internal 2>/dev/null || echo "host.docker.internal: unset"' 2>/dev/null
echo
echo "## L. 现有 mining-nginx compose 文件位置"
docker inspect mining-nginx --format '{{index .Config.Labels "com.docker.compose.project.config_files"}} | wd={{index .Config.Labels "com.docker.compose.project.working_dir"}}' 2>/dev/null
ls -la /opt/mining-blend 2>/dev/null | head -20
echo
echo "## J. 现有磁盘与目录容量"
du -sh /opt/* /srv/* /var/lib/docker 2>/dev/null | sort -h | tail -12
echo "===== END ====="
