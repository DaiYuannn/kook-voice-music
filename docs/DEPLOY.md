# 部署指南

目标形态：一台 Ubuntu 服务器，nginx（或已有反向代理）终止 HTTPS 并反代到 `127.0.0.1:8787`，systemd 托管 `kook-music`，静态前端由服务自身提供（也可交给反代）。全链路只需 1 个常驻业务进程 + 反代。

## 1. 准备

**软件**（Ubuntu 24.04 示例）：

```bash
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  ffmpeg libopus0 libopus-dev pkg-config cmake sqlite3 build-essential curl ca-certificates
# Rust（国内可用 rsproxy 镜像）
export RUSTUP_DIST_SERVER=https://rsproxy.cn RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
curl -fsSL https://rsproxy.cn/rustup-init.sh | sh -s -- -y --default-toolchain stable --profile minimal
# 前端构建（Node 20+）可选：本机构建好 dist 上传即可
```

**系统用户与目录：**

```bash
sudo useradd --system --home-dir /var/lib/kook-music --shell /usr/sbin/nologin kookmusic
sudo mkdir -p /opt/kook-music/bin /opt/kook-music/web/dist /etc/kook-music \
  /var/lib/kook-music/cache /var/backups/kook-music/database
sudo chown -R kookmusic:kookmusic /var/lib/kook-music /opt/kook-music /var/backups/kook-music
sudo chown root:kookmusic /etc/kook-music && sudo chmod 750 /etc/kook-music
```

**KOOK 侧：** 在 KOOK 开发者中心创建机器人（连接模式选 WebSocket）→ 邀请进服务器并给「查看频道 / 语音」权限 → 记录 Token、语音频道 id（打开开发者模式后右键频道复制 ID）。`guild_id` 可选。

## 2. 构建与安装

```bash
# 后端（在服务器上，或交叉编译后上传）
cd backend && cargo build --release        # 服务器内存紧可加 CARGO_BUILD_JOBS=2

sudo install -o root -g kookmusic -m 755 target/release/kook-music /opt/kook-music/bin/kook-music

# 前端
cd ../frontend && npm ci && npm run build  # 产出 dist/
sudo rm -rf /opt/kook-music/web/dist && sudo mkdir -p /opt/kook-music/web/dist
sudo cp -r dist/. /opt/kook-music/web/dist/ && sudo chown -R kookmusic:kookmusic /opt/kook-music/web/dist
```

仓库自带脚本（在本地执行，经 SSH 发布，需 `rsync` 非必需）：

```bash
# 仅首次：在项目根目录创建 .env.deploy（已在 .gitignore）
#   HOST=ubuntu@<你的服务器>
#   KEY=~/.ssh/<你的部署私钥>
#   SITE_URL=https://music.example.com      # 可选，用于前端发布后自检
bash tools/deploy-backend.sh    # 打包 backend/src → 服务器编译 → 安装 → 重启 → 健康检查
bash tools/deploy-frontend.sh   # 本地 npm run build → 上传整目录替换 dist
```

脚本需要本地免密 SSH，且远端账号带免密 sudo。

## 3. 密钥配置

`/etc/kook-music/secrets.env`（root:kookmusic，640）：

```env
KOOK_BOT_TOKEN=你的机器人Token
KOOK_GUILD_ID=服务器id（可留空）
KOOK_VOICE_CHANNEL_ID=语音频道id
KOOK_TEXT_CHANNEL_ID=默认文字频道id（可留空）
# KOOK_ADMIN_IDS=用户id1,用户id2     # 留空=所有人可切歌/暂停/停止/音量
# KOOK_MUSIC_CACHE_MAX_BYTES=5368709120   # 默认 5GiB
# KOOK_MUSIC_ACCESS_TOKEN=可选访问口令      # 不设=朋友共享开放模式
# KOOK_MUSIC_PANEL_CHANNEL_ID=频道id       # KOOK 面板卡片限定频道
# KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS=300     # 空闲多久自动离房（秒），0=永不
```

> 修改后 `sudo systemctl restart kook-music`。Token 相当于机器人账号密码，不要提交到仓库或贴在聊天里；泄露后到开发者中心重置。

## 4. systemd

见 `deploy/kook-music.service`（与本仓库 docs/CONFIG.md §3 一致）。安装：

```bash
sudo cp deploy/kook-music.service /etc/systemd/system/kook-music.service
sudo systemctl daemon-reload
sudo systemctl enable --now kook-music
systemctl status kook-music --no-pager
curl -s http://127.0.0.1:8787/api/v1/health
```

验证：`kook_bot.connected == true`；`KOOK_VOICE_CHANNEL_ID` 已配置。播放一首歌时应出现日志 `voice joined` / `playback started`，`/health.engine.streaming == true`。

## 5. 反向代理与 HTTPS

任选其一。

### 5.1 独立 nginx（新机器推荐）

```nginx
server {
    listen 80;
    server_name music.example.com;
    return 301 https://$host$request_uri;
}
server {
    listen 443 ssl;
    http2 on;
    server_name music.example.com;
    ssl_certificate     /etc/nginx/ssl/music.example.com/fullchain.pem;
    ssl_certificate_key /etc/nginx/ssl/music.example.com/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;
    client_max_body_size 4m;

    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options SAMEORIGIN always;
    add_header Strict-Transport-Security "max-age=31536000" always;

    location /ws {
        proxy_pass http://127.0.0.1:8787;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-Proto https;
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
        proxy_buffering off;
    }
    location / {
        proxy_pass http://127.0.0.1:8787;      # 静态文件 + API 全由 Rust 出
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto https;
        proxy_buffering off;
    }
}
```

TLS：域名 A 记录指向服务器 → 证书可用 certbot/`acme.sh`（推荐 DNS-01 或 HTTP-01 自动续期），或云厂商免费证书（注意 90 天手动替换）。

### 5.2 已有 nginx 在容器里（旧机器场景）

`deploy/music.vhost.conf` 是可直接追加的 server 段模板（域名/证书路径/上游 IP 换成自己的）；`deploy/apply-nginx-music.sh` 做「备份 → 在最后一个 `}` 前插入带标记的片段 → `nginx -t` 失败自动回滚 → reload」：

```bash
sudo KOOK_NGINX_CONF=/path/nginx.conf \
     KOOK_NGINX_CERT_DIR=/path/certs/music \
     KOOK_NGINX_CONTAINER=nginx-container \
     bash deploy/apply-nginx-music.sh /tmp/music.vhost.conf
```

要点：证书放到容器可见的挂载目录；上游写宿主在容器网络中可达的地址（如 docker 网桥网关）；`http2 on;` 需 nginx ≥1.25.1（旧版用 `listen 443 ssl http2;`）。

### 5.3 不想用 nginx

Caddy 亦可（`reverse_proxy 127.0.0.1:8787`，注意保留 `/ws` 的 Upgrade 透传，Caddy 默认自动处理）。

## 6. 防火墙 / 安全组

- 入站只需 22（建议限来源）、80（ACME 验证/跳转）、443。
- **不要**放行 8787；服务只监听回环与内网网桥地址。
- 不为 RTP 开 UDP 入站：KOOK 推流是服务器主动出站 UDP，回包按有状态连接放行即可。
- 如机器上有其它业务，确认安全组没有过宽规则（例如意外放行调试端口）。

## 7. 上线检查清单

- [ ] `GET https://<站点>/api/v1/health` → `status=ok`、`kook_bot.connected=true`
- [ ] 浏览器打开首页 → 右上/顶部显示「实时连接」，无控制台错误
- [ ] 搜索 `hello` 有网易云 + QQ 结果；点歌后 `/health.engine.streaming=true`、在语音频道能听到声音
- [ ] 粘贴 B 站链接能解析出标题/时长并播放
- [ ] 队列拖拽后 `revision` 递增、多开页面同步
- [ ] 网易云/QQ 扫码或 Cookie 导入后，会员曲可播（可选）
- [ ] `journalctl -u kook-music -n 50` 无持续 ERROR

## 8. 回滚与升级

- 升级：`deploy-backend.sh` / `deploy-frontend.sh`；二进制旧版本自行留一份 `/opt/kook-music/bin/kook-music.prev` 可秒回滚。
- 前端任意旧 dist 可直接覆盖（`no-cache` 头保证立即生效）。
- 反向代理改动前脚本会留 `nginx.conf.bak-<时间>`，`docker exec <container> nginx -s reload` 回滚。
- 数据库 schema 变更多为 `CREATE TABLE IF NOT EXISTS` 的增量 DDL，旧库可直接启动。


## 9. 桌面端（可选）

`desktop/` 为 Windows 桌面遥控器源码（Go 1.24+，不依赖 WebView2 SDK，使用系统 Edge/Chrome）：

```bash
cd desktop
go build -buildvcs=false -trimpath -ldflags="-H windowsgui -s -w" -o CrabBro.exe .
```

运行需指定服务器地址：`CrabBro.exe --server https://music.example.com`，或环境变量 `CRABBRO_SERVER`，或 `%APPDATA%\CrabBro\config.json`。可选用 `-ldflags "-X main.defaultSite=https://music.example.com"` 写入默认值。
