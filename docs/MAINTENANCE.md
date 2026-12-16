# 运维与排障

## 1. 日常观测

| 看什么 | 命令 / 接口 |
| --- | --- |
| 服务状态 | `systemctl status kook-music`；`journalctl -u kook-music -f -o cat` |
| 健康全貌（Bot/引擎/缓存/曲库） | `curl -s http://127.0.0.1:8787/api/v1/health \| python3 -m json.tool` |
| 当前状态 | `curl -s http://127.0.0.1:8787/api/v1/state` |
| 资源占用 | `systemctl show kook-music -p MemoryCurrent -p CPUUsageNSec`；`systemd-cgtop` |
| 推流是否在跑 | `/health.engine.streaming`、`packets_sent` 是否在涨（≈50 包/秒） |
| 缓存 | `/health.cache`（entries/db_bytes/max_bytes）、`ls -lh /var/lib/kook-music/cache/media` |
| Gateway 在线 | `/health.kook_bot`（connected / last_error / last_event_ms）；KOOK 开发者中心也会显示在线 |

**日志关键字（`journalctl -u kook-music -o cat | grep ...`）**

- `voice joined ... media=<ip>:<port> bitrate=... ssrc=... pt=...`：语音会话建立
- `playback started / playback ended title=... eof=true`：曲目起止（被 abort 的曲目没有 ended 日志）
- `cached (download)` / `cache hit` / `媒体缓存淘汰（最久未播）`：缓存行为
- `获取在线音频失败，跳过`：取流失败（跟 error 原因）
- `KOOK gateway connected` / `KOOK hello OK` / `KOOK gateway 断开`：Gateway 连接周期
- `kook text message received`：KOOK 指令事件到达（若发指令没反应先看有没有这行）
- `ffmpeg`（warn，ffmpeg_stderr）：解码错误

## 2. 备份与恢复

```bash
# 每日在线备份（WAL 安全）——建议 root crontab 或 systemd timer，5 00 * * *
sudo -u kookmusic sqlite3 /var/lib/kook-music/music.db ".backup '/var/backups/kook-music/database/music-$(date +\%F).db'"
find /var/backups/kook-music/database -name 'music-*.db' -mtime +14 -delete
```

恢复：`systemctl stop kook-music` → 覆盖 `music.db`（并删除同目录 `-wal/-shm`）→ `systemctl start`。恢复后 `revision` 可能回退，无影响。

缓存目录、曲库无需备份（可重新下载/已有原件）。`cookies/` 含登录态，备份请当作敏感文件（0600）。

## 3. 常见问题

### 3.1 KOOK 指令没反应
1. `/health.kook_bot.connected` 是否 true；`last_error` 有无。
2. 给机器人可见的文字频道发指令后，日志有没有 `kook text message received`：
   - 没有：Bot 不在该频道/无查看权限；或发了别的频道/私聊（当前只处理 `GROUP`）；或 Content 类型不是文本。
   - 有但没回复：`KOOK_VOICE_CHANNEL_ID` 缺失会导致播放失败但点歌回复仍应有；看是否有「KOOK 回复失败」warn（Token 失效/被禁言/频道无权限）。
3. `commands_handled` 只在收到消息后 +1。

### 3.2 网页显示「播放中」但频道里没声音
按顺序查：
1. `/health.engine.voice_channel` 是否非空、`voice_target` 是否为 KOOK 返回的地址；否则看日志 `voice join 失败`（权限/频道 id/冷却）。
2. `packets_sent` 是否增长：不涨 → 取流/解码卡住（看 `获取在线音频失败` / `ffmpeg` 日志）。
3. 加速排查：直接 `tail -f` journal 看 `playback started` 后有没有 `playback ended ... eof=true` 紧接着 `voice leave`（说明瞬间播完：文件为空/流极短）。
4. 若日志报码率/推流被关：房间码率取 `join.bitrate` 已用且 VBR 关闭，一般不会超标。
5. 注意：**同一机器人同一时间只能在一个语音频道**；别的机器人/会话占了语音功能会 join 失败。

### 3.3 点歌后秒跳过 / 页面提示「无法播放」
Toast 会写明原因（来自引擎 `notice`）：

| 提示 | 含义与处理 |
| --- | --- |
| 网易云该歌曲无版权/需会员（code=-110/404） | 匿名不可播；点顶部「网易云 → 扫码登录」（被 8821 就只能 Cookie 导入），登录后重新搜 |
| QQ音乐该歌曲需会员/无版权（tip=104003 等） | 需要登录 QQ 音乐（Cookie 导入）或换一首非会员 |
| 暂不支持该网站 | 只支持 bilibili.com / b23.tv / BV 号；其它平台待扩展 |
| 没有在链接里找到 BV 号 | 粘贴的是分享短链以外的形式，直接发 BV 号试试 |
| 下载音频失败 HTTP 403/412 | B 站风控或链接失效；重启后重试/更新 UA；持续失败检查 `resolver.rs` 的 API 是否变更 |
| 音频文件超过 500MB 上限 | 视频音频异常大（排查是否解析错流） |

### 3.4 扫码登录报错
- 网易云 **8821**：账号级风控（常见于云服务器 IP），链路本身 801/802 正常。等几分钟可再试，但最稳是 **Cookie 导入**（F12 → Network → 任意 music.163.com 请求 → Request Headers → 复制整段 Cookie，**必须含 `MUSIC_U`**；它是 HttpOnly，`document.cookie` 读不到）。
- QQ 扫码轮询空响应/403：`ptqrlogin` 对云 IP 风控（TAPISIX 403），参数补全也无效。改用 **Cookie 导入**（y.qq.com 已登录 → F12 → Network → 任意 y.qq.com 请求 → 复制 Cookie，需 `qm_keyst` 或 `qqmusic_key`，以及 `uin=o...`）。
- 登录成功后状态不绿：`/api/v1/accounts` 看 `logged_in`；`ls -l /var/lib/kook-music/cookies/` 看文件；`journalctl` 看 `"account cookie imported"` / `"qr login confirmed"`。Cookie 过期后重复导入即可。
- 登出：`POST /api/v1/accounts/{netease|qq}/logout` 或页面账号条「退出」。

### 3.5 搜索为空 / 只有一半来源
- `GET /api/v1/search?q=xxx` 的 `warnings` 数组会给出哪个源失败。
- QQ 搜索：musicu 被限流（`req.code=2001`）时自动回退 smartbox；smartbox 结果没有时长/封面属正常。登录 Cookie 后通常能恢复 musicu。
- 网易云/QQ/ B站接口是网页端非官方接口，平台改版需同步改 `resolver.rs`（对照 CONFIG.md §7 的 URL 与字段，先用 curl 验证新响应）。

### 3.6 证书 / HTTPS
- 证书到期：`echo | openssl s_client -connect 127.0.0.1:443 -servername <域名> 2>/dev/null | openssl x509 -noout -dates`；到控制台/ACME 续期并覆盖证书文件，然后 `nginx -s reload`（容器内：`docker exec <容器> nginx -t && docker exec <容器> nginx -s reload`）。
- 云厂商免费证书自动续费只负责签发，**部署仍要自己替换文件**（写个到期前 30 天提醒）。
- 浏览器仍加载旧页面：服务端已统一 `Cache-Control: no-cache`；首次打开旧版页面需硬刷新一次（Ctrl+F5）。

### 3.7 其它
- 内存持续偏高：`/health.cache` 不对应内存；查 FFmpeg 是否残留（`pgrep -a ffmpeg`，播放任务 abort 会 kill_on_drop），必要时 `systemctl restart kook-music`。
- 端口被占/监听失败：`ss -lntp | grep 8787`；注意服务会尝试绑 `172.20.0.1`、`172.19.0.1`（不存在会 warn 跳过，属正常）。
- 改了 `KOOK_BOT_TOKEN`：重启服务；旧 Token 作废后原会话断开。
- 磁盘满：缓存上限 10G 但 `cache/media` 之外还有日志/数据库；`du -sh /var/lib/kook-music/* /var/log/journal`。

## 4. 升级平台解析（维护者向）

1. 先用 curl 复现接口（带 UA/Referer/Cookie），确认字段变化；
2. 只改 `resolver.rs` 对应函数；缓存键/文件名不用动；
3. `bash tools/deploy-backend.sh` 部署，`/health` 与点一首歌验证；
4. 若新增平台：`resolver.rs` 加搜索/取流、`cache.rs` 的 `ext_for` 加后缀、`core.rs::source_label` 加名字、前端 `format.ts` 加标签；其余状态机/引擎无需改动。

## 5. 性能参考（实测于 4C8G 云主机）

| 指标 | 数值 |
| --- | --- |
| 空载内存（cgroup） | ~10–50 MB |
| 连续播放 50s 内存 | ~50 MB |
| 发包 | ≈50 包/秒（20ms/包），CPU 占用极低（累计 0.44s / 50s 音频编码） |
| 首次 B 站播放启动延迟 | 下载 5.4MB 音频约 1s + join ~0.5s |
| 前端体积 | JS ≈40 KB gzip，CSS ≈6 KB gzip |

## 6. 进度跳转（seek）与最近播放

- 网页进度条：点击/拖动松手后发 `PUT /api/v1/player/seek`；缺少 `duration_ms` 的曲目（如 QQ 搜索回退 smartbox 的结果）进度条不可拖动。
- 引擎会重启 FFmpeg（带 `-ss`），语音会话/UDP 源端口不重建；日志出现新的 `playback started … start_ms=…`，旧任务没有 `playback ended` 属正常（被 abort）。
- 播完的曲目不会消失：队列面板底部「最近播放」来自 `/api/v1/history`（最近 30 首，去重：只在开始时记录一次）。


## 7. 空闲自动离开与列表保留

- 行为：无歌在播（`current=null`，如队列播完或点了停止）或处于暂停，持续 `KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS`（默认 300 秒）→ 若停在暂停曲则先把它放回队列首位 → 机器人离开语音频道（`voice/list` 变空）→ 清空 `/var/lib/kook-music/cache/media`。
- 保留内容：`queue_items`（队首就是被放回的正在播放的歌）与 `playback_state` 在 SQLite 里；重启服务、隔天再来打开网页，列表仍在，直接点播放/继续即重新拉取音频。
- 日志标志：`voice idle timeout: leaving channel & purging cache (queue kept) idle_secs=...`、`media cache purged (idle end) files=...`。
- 调整：`KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS=600`（10 分钟）或 `0`（永不自动离开，留在频道用 45s keep-alive 维持）；改完重启服务。
- 手动提前结束：`POST /api/v1/player/leave-voice`（仅当无歌播放中或已暂停时可用），同样保留队列并清缓存。


## 8. 访问口令 / 面板 / 桌面端（v0.4）

- **访问口令**：`KOOK_MUSIC_ACCESS_TOKEN`（secrets.env），默认不设=开放；设置后网页弹口令框，监控探活 `/api/v1/health` 仍免口令。忘记口令直接删掉该行重启。
- **KOOK 面板卡片**：`KOOK_MUSIC_PANEL_CHANNEL_ID` 限定可用频道（建议在「点歌」频道（`KOOK_MUSIC_PANEL_CHANNEL_ID`））；频道里发 `面板` 或 `遥控器`。收不到卡片/按钮没反应：确认 Bot 有发消息权限、卡片消息能力可用、日志无 `KOOK 回复失败`；`journalctl` 关键字 `KOOK 控制面板已就绪`、`面板同步失败`。重复发 `面板` 会更新/复用同一条消息；旧消息被手动删除后重发一次即可。
- **`搜歌 歌名`**：临时选歌卡 2 分钟有效、仅发起者可见、只能点一次；过期重新发指令。
- **桌面 EXE（CrabBro）**：源码在 `desktop/`，Go 1.24+ 编译：`go build -buildvcs=false -trimpath -ldflags="-H windowsgui -s -w" -o CrabBro.exe .`。运行需指定服务器：`CrabBro.exe --server https://<站点>` 或环境变量 `CRABBRO_SERVER` 或 `%APPDATA%\CrabBro\config.json`。依赖系统 Edge/Chrome；未签名会有 SmartScreen 提示。
- **缓存默认 5 GiB**：`KOOK_MUSIC_CACHE_MAX_BYTES=5368709120`；空闲离房仍会全部清空；同一曲并发只下一次（单键锁）。
- **CPU 调节**：`KOOK_MUSIC_OPUS_COMPLEXITY`（默认 8，可 0–10；偏低会在大动态音乐上出现刺耳毛刺）；FFmpeg 固定单线程 `-threads 1`。
