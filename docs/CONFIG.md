# 配置参考

所有配置来自环境变量（systemd `Environment=` / `EnvironmentFile=`，或进程环境）。没有配置文件。

## 1. 环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `KOOK_MUSIC_PORT` | `8787` | 监听端口（绑 `127.0.0.1` 以及 `172.20.0.1`、`172.19.0.1`，后两者不存在时跳过并 warn，用于容器化 nginx 反代） |
| `KOOK_MUSIC_WEB_ROOT` | `/opt/kook-music/web/dist` | 前端构建产物目录（静态兜底 + SPA 回退 `index.html`） |
| `KOOK_MUSIC_DB` | `/var/lib/kook-music/music.db` | SQLite 文件路径；其所在目录也用于 `cookies/` |
| `KOOK_MUSIC_CACHE_DIR` | `/var/lib/kook-music/cache` | 媒体缓存根目录；实际文件在 `cache/media/` |
| `KOOK_MUSIC_CACHE_MAX_BYTES` | `5368709120`（5 GiB） | 缓存上限字节数，超出按最久未播淘汰；`0` 表示不淘汰（空闲离房时总会清空） |
| `KOOK_MUSIC_OPUS_COMPLEXITY` | `8` | Opus 编码复杂度 0–10（越高音质越好；32kbps 音乐建议 ≥6，默认 8） |
| `KOOK_MUSIC_ACCESS_TOKEN` | 空 | 可选访问口令；设置后除 `/api/v1/health` 外的 `/api/*` 与 `/ws` 都需要口令。空 = 关闭（朋友共享） |
| `KOOK_MUSIC_PANEL_CHANNEL_ID` | 空 | KOOK 控制卡片允许使用的文字频道 id；空 = 任意频道可用 |
| `KOOK_MUSIC_PANEL_MESSAGE_ID` | 空 | 可选：重启后复用原面板消息 id（需同时配置 PANEL_CHANNEL_ID） |
| `KOOK_MUSIC_PUBLIC_URL` | 空 | 对外公开地址（如 `https://music.example.com/`）：KOOK 控制卡片「网页点歌」按钮 + 手机扫码邀请链接/二维码的基地址 |
| `KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS` | `300` | 空闲（无歌在播/暂停）多少秒后自动 `voice/leave` 并清空媒体缓存（只保留队列歌曲）；`0` = 不自动离开（留在频道，每 45s `keep-alive` 保活） |
| `KOOK_MUSIC_FFMPEG` | `ffmpeg` | FFmpeg 可执行文件（需带 libopus 编码器、能解码 mp3/aac/m4a/flac 等） |
| `KOOK_BOT_TOKEN` | 空 | KOOK 机器人 Token（**必填**，否则 Gateway 不启动） |
| `KOOK_GUILD_ID` | 空 | 机器人所在服务器 id（仅信息用途；当前代码未强依赖） |
| `KOOK_VOICE_CHANNEL_ID` | 空 | 要加入的语音频道 id；**必填**，否则播放时 `voice join` 报未配置 |
| `KOOK_TEXT_CHANNEL_ID` | 空 | 默认文字频道 id（当前回复按事件 `target_id`，仅配置留存） |
| `KOOK_ADMIN_IDS` | 空 | 逗号分隔的 KOOK 用户 id；空=所有成员可切歌/暂停/停止/音量 |
| `RUST_LOG` | `kook_music=info,tower_http=warn` | tracing 过滤串 |

## 2. 运行目录

| 路径 | 属主 / 权限 | 内容 |
| --- | --- | --- |
| `/opt/kook-music/bin/kook-music` | root:kookmusic 755 | 后端二进制 |
| `/opt/kook-music/web/dist/` | kookmusic 755 | 前端静态文件（每次发布整体替换） |
| `/etc/kook-music/secrets.env` | root:kookmusic 640 | `KOOK_BOT_TOKEN`、`KOOK_VOICE_CHANNEL_ID` 等，`EnvironmentFile` 加载 |
| `/etc/systemd/system/kook-music.service` | 644 | systemd 单元 |
| `/var/lib/kook-music/music.db`（+`-wal`/`-shm`） | kookmusic 644 | SQLite 数据库 |
| `/var/lib/kook-music/cookies/{netease,qq}.json` | kookmusic 600（目录 700） | 音乐账号 Cookie |
| `/var/lib/kook-music/cache/media/` | kookmusic | 在线音源缓存（5 GiB LRU；空闲离房即清空） |
| `/var/backups/kook-music/database/` | kookmusic | 备份目录（建议 cron 存放 `music-YYYYMMDD.db`） |

## 3. systemd 资源限制（示例，按机器规格调整）

```ini
[Service]
User=kookmusic
Group=kookmusic
Environment=RUST_LOG=kook_music=info,tower_http=warn
EnvironmentFile=-/etc/kook-music/secrets.env
ExecStart=/opt/kook-music/bin/kook-music
Restart=always
RestartSec=5
CPUQuota=150%
MemoryHigh=512M
MemoryMax=1G
TasksMax=128
LimitNOFILE=8192
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=/var/lib/kook-music /var/backups/kook-music
```

注意 `ProtectHome=true` 下服务读不到 `/home/…`；曲库必须放在 `/srv` 一类可读路径。

## 4. 数据库表结构（`backend/migrations/0001_init.sql`，幂等）

| 表 | 主要列 | 用途 |
| --- | --- | --- |
| `playback_state`（单行 id=1） | `revision, current_json, position_ms, paused, volume, repeat_mode, shuffle, updated_at` | 播放状态持久化与重启恢复 |
| `queue_items` | `id, position, source, source_id, title, artist, album, cover_url, duration_ms, local_path, stream_url, requested_by, broadcast_allowed, created_at` | 待播队列（每次状态更新全量重写） |
| `play_history` | `id, track_id, title, artist, source, source_id, album, cover_url, duration_ms, by, played_at` | 播放历史（含重播信息）；旧库启动时自动 `ALTER TABLE` 补列 |
| `media_cache` | `id (source:id), path, size, cached_at, last_played_at` | 缓存索引 + LRU；索引 `last_played_at` |
| `users` / `local_files` | — | 历史遗留表，服务不再读写（保留以兼容旧库，可手动 DROP） |
| `settings` | `key, value` | 预留，未使用 |

SQLite 参数：`journal_mode=WAL, synchronous=NORMAL, foreign_keys=ON, busy_timeout=5s`，连接池 4。

## 5. 音频参数（写死在 `engine.rs`）

| 参数 | 值 | 说明 |
| --- | --- | --- |
| 解码输出 | `s16le`, 48000 Hz, 2ch | `ffmpeg -f s16le -ar 48000 -ac 2 pipe:1` |
| 帧长 | 20 ms（960 采样/声道，3840 字节 PCM） | 循环读满一帧再编码 |
| Opus 编码 | `Application::Audio`，`VBR=false`，`complexity=KOOK_MUSIC_OPUS_COMPLEXITY`（默认 8）、`set_signal=Music`，`inband_fec=false` | 码率 = `join.bitrate` clamp 到 8000–256000（实测房间 32000） |
| FFmpeg 参数 | `-threads 1 -nostats -nostdin -hide_banner -loglevel error` | 限制单线程解码，避免瞬时多核抢占；`-ss` 用于 seek |
| RTP | V=2，PT=`audio_pt`，SSRC=`audio_ssrc`，首包 Marker，`seq` 随机起始递增，`ts` 每包 +960 | 12 字节头 + Opus payload，`send_to(join.ip:join.port)` |
| 发送节拍 | `tokio::interval(20ms)`，`MissedTickBehavior::Delay` | 背压由 FFmpeg 管道阻塞实现 |
| 音量 | 0–100 → 线性增益 0.0–1.0，i16→f32→clamp→i16 | 每帧读取原子变量，100 时跳过多余运算 |
| 语音保活 | 45 s（空闲或暂停时调用 `voice/keep-alive`） | 加入后即由 `keepalive_loop` 负责；队列播完不自动离房，靠保活维持端口 |
| 离房冷却 | `voice/leave` 后 ≥ 2600 ms 才允许再次 `voice/join` | KOOK 要求 2–3 秒；默认只有空闲超时或手动 `/player/leave-voice` 才离房 |
| voice join 重试 | 3 次，间隔 1.5 s | 失败中止播放并打 error 日志 |

## 6. 缓存与清理策略

- **空闲结束清空**：空闲超时自动离房（或 `POST /player/leave-voice`）→ 删 `cache/media/*` 与 `media_cache` 全部记录；队列/当前曲元数据保留，下次播放重新下载。
- **并发去重**：同一 `{source}:{id}` 并发 `ensure_media` 用进程内单键锁串行化（后到者等前一个下载完直接命中）；全进程共享一个 reqwest Client。
- 命中：`media_cache` 有记录且文件存在且大小 >0 → `UPDATE last_played_at=now`，直接返回路径。
- 未命中：取流 → 写 `.{kind}-{id}.part` → rename 为 `{kind}-{id}.{ext}` → upsert 记录 → `enforce_limit`（SUM(size) ≤ max，按 `last_played_at ASC, cached_at ASC` 逐条删文件+记录）。
- 启动：删除 `*.part` 与隐藏文件、删除表里无记录的文件、补跑一次 `enforce_limit`。
- 扩展名：`netease→mp3`，`qq_music/bilibili→m4a`；下载上限 500 MiB/首。
- 配置调整后重启服务生效。`POST /api/v1/cache/evict` 可立即执行（可传 `max_bytes` 测试）。

## 7. 平台接口要点（便于日后修）

| 平台 | 步骤 | 关键 URL / 字段 |
| --- | --- | --- |
| B站 指纹 | buvid | `GET api.bilibili.com/x/frontend/finger/spi` → `data.b_3 / b_4` |
| B站 元数据 | view | `GET api.bilibili.com/x/web-interface/view?bvid=` → `title, owner.name, pic, duration(s), cid` |
| B站 取流 | playurl | `GET api.bilibili.com/x/player/playurl?bvid=&cid=&fnval=16&fourk=1` → `data.dash.audio[].{bandwidth,baseUrl}` 取最大 |
| 网易云 搜索 | web search | `GET music.163.com/api/search/get/web?s=&type=1&limit=&offset=` → `result.songs[]`（`fee` 判 VIP） |
| 网易云 取流 | player/url | `GET music.163.com/api/song/enhance/player/url?ids=[id]&br=128000/320000` → `data[0].url`（空则 code -110/404） |
| 网易云 登录 | QR | `unikey?type=1` → `https://music.163.com/login?codekey=` → `api/login/qrcode/client/login?key=&type=1`（800/801/802/803/8821） |
| QQ 搜索 | musicu | `POST u.y.qq.com/cgi-bin/musicu.fcg` `DoSearchForQQMusicDesktop`（限流回退 smartbox）→ `req.data.body.song.list[]` |
| QQ 搜索回退 | smartbox | `GET c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg?format=json&key=` → `data.song.itemlist[]` |
| QQ 取流 | vkey | `POST u.y.qq.com/cgi-bin/musicu.fcg` `vkey.GetVkeyServer/CgiGetVkey` → `sip[0] + midurlinfo[0].purl`（空即会员/无版权） |
| QQ 登录 | QR | `ssl.ptlogin2.qq.com/ptqrshow?...appid=716027609&daid=383&pt_3rd_aid=100497308` → `qrsig`；`ptqrtoken=hash33(qrsig)`；`ptqrlogin`（云 IP 多 403） |

客户端伪装：统一桌面 Chrome UA + 对应 `Referer`（`music.163.com/`、`y.qq.com/`、`www.bilibili.com/`）。请求超时 12–15 s。
