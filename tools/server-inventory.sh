#!/usr/bin/env bash
# KOOK Music 服务器现状盘点脚本
# 用法（在服务器上，root 或 sudo）：
#   sudo bash server-inventory.sh > /tmp/inventory.txt 2>&1 ; cat /tmp/inventory.txt
# 只读，不修改任何文件；输出不含密码/密钥（nginx 仅摘取结构字段）。

OUT_PID=$$
echo "===== INVENTORY $(date -Is) ====="
echo
echo "## 1. 系统"
hostnamectl 2>/dev/null | head -8
uname -a
echo "uptime: $(uptime)"
echo "cpu: $(nproc) 核  $(grep 'model name' /proc/cpuinfo | head -1 | cut -d: -f2-)"
free -h | head -3
echo
echo "## 2. 磁盘"
df -hT -x tmpfs -x devtmpfs -x overlay 2>/dev/null
echo
echo "## 3. 监听端口（进程）"
ss -tulpnH 2>/dev/null | awk '{print $1,$5,$7}' | sort -u
echo
echo "## 4. 运行中的 systemd 服务（非系统默认）"
systemctl list-units --type=service --state=running --no-pager --no-legend 2>/dev/null \
  | grep -vE ' (systemd-|dbus|ssh|crond|cron|rsyslog|NetworkManager|snapd)' | head -60
echo
echo "## 5. 内存 Top10 / CPU Top10"
ps -eo pid,ppid,%cpu,%mem,rss,etime,comm,args --sort=-rss | head -11 | cut -c1-160
echo "--"
ps -eo pid,%cpu,%mem,comm,args --sort=-%cpu | head -11 | cut -c1-160
echo
echo "## 6. 运行时"
for c in nginx apache2 caddy docker podman java node python3 php mysql mariadb mysqld redis-server postgres mongod pm2 supervisord ffmpeg yt-dlp; do
  p=$(command -v "$c" 2>/dev/null) && printf "%-14s %s\n" "$c" "$p"
done
java -version 2>&1 | head -2
node -v 2>/dev/null; python3 -V 2>/dev/null; nginx -v 2>&1
echo "docker: $(command -v docker >/dev/null && docker ps --format '{{.Names}}\t{{.Image}}\t{{.Ports}}' 2>/dev/null | head -20 || echo none)"
echo
echo "## 7. nginx 站点结构（仅摘取关键行）"
[ -d /etc/nginx ] && {
  echo "-- 配置文件:"; ls -1 /etc/nginx/conf.d /etc/nginx/sites-enabled 2>/dev/null
  echo "-- 关键指令:"
  grep -rnH -E '^\s*(server_name|listen|root|proxy_pass|ssl_certificate |ssl_certificate_key|location)\b' /etc/nginx/conf.d /etc/nginx/sites-enabled /etc/nginx/nginx.conf 2>/dev/null \
    | sed 's/[[:space:]]\+/ /g' | cut -c1-200 | head -120
  echo "-- 证书到期:"
  for f in $(grep -rhoE 'ssl_certificate\s+\S+;' /etc/nginx 2>/dev/null | awk '{print $2}' | tr -d ';' | sort -u); do
    [ -f "$f" ] && printf "%s -> " "$f" && openssl x509 -in "$f" -noout -subject -enddate 2>/dev/null | tr '\n' ' ' && echo
  done
}
echo
echo "## 8. 定时任务"
crontab -l 2>/dev/null | sed 's/^/root: /' | head -20
ls -1 /etc/cron.d 2>/dev/null | sed 's/^/cron.d: /'
grep -rhE '^\s*[^#]' /etc/cron.d 2>/dev/null | cut -c1-160 | head -20
echo "systemd timers:"; systemctl list-timers --no-pager --no-legend 2>/dev/null | head -15
echo
echo "## 9. 防火墙 / 安全组 本机视角"
(command -v ufw >/dev/null && ufw status 2>/dev/null | head -20) || echo "ufw: not installed"
(command -v firewall-cmd >/dev/null && firewall-cmd --list-all 2>/dev/null | head -20) || true
echo "iptables(计数): $(iptables -S 2>/dev/null | wc -l) 条规则"
echo
echo "## 10. 站点目录（nginx root 指向）"
for d in /var/www /srv /opt /usr/share/nginx/html /home; do
  [ -d "$d" ] && ls -ld "$d"/* 2>/dev/null | head -20
done
echo
echo "## 11. 已安装关键包（dpkg 检索）"
dpkg -l 2>/dev/null | grep -E 'nginx|mysql|mariadb|redis|postgres|openjdk|jdk|nodejs|docker|ffmpeg|opus|sqlite|python3 ' | awk '{print $2,$3}' | head -40
echo
echo "===== END ====="
