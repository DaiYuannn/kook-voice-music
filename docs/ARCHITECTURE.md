# 架构说明

## 1. 全景

```
                      ┌──────────────────────────────┐
                      │  浏览器（Vue 3 SPA，静态）       │
                      │  三栏：播放 / 搜索+B站 / 队列    │
                      └──────────────┬───────────────┘
                       HTTPS / WSS   │
                      ┌──────────────▼───────────────┐
                      │  nginx（TLS 终止 + 反代）       │
                      │  /、/assets → 可选静态        │
                      │  /api/*、/ws → 127.0.0.1:8787 │
                      └──────────────┬───────────────┘
                                     │
┌────────────────────────────────────▼────────────────────────────────────┐
│                        kook-music（单进程 Rust）                          │
│                                                                         │
│  main.rs  入口：配置 → SQLite → 载入快照 → 启动 Gateway/Engine → 监听     │
│                                                                         │
│  ┌──────────────┐   ┌─────────────────────────────┐   ┌───────────────┐  │
│  │ api.rs HTTP  │   │ core.rs 状态机（唯一写入口）   │   │ ws.rs 广播     │  │
│  │ 只读 / 控制   │──▶│ Snapshot + revision + 持久化  │──▶│ hello + state  │  │
│  └──────────────┘   └─────────────┬───────────────┘   └───────────────┘  │
│                                    │ broadcast::Sender<Snapshot>         │
│  ┌──────────────┐   ┌─────────────▼───────────────┐                     │
│  │ kook.rs      │   │ engine.rs 音频引擎 supervisor  │                     │
│  │ Gateway 指令 │──▶│  key 变化 → abort 旧任务起新任务 │                     │
│  └──────────────┘   └───────┬─────────────────────┘                     │
│                             │ 命中缓存 / 未命中下载                        │
│  ┌──────────────────────────▼─────────────────────┐                     │
│  │ cache.rs（LRU 5GiB）   cache/media/*.m4a|mp3    │                     │
│  └──────────────────────────┬─────────────────────┘                     │
│                             │ 取流（带 Cookie）                            │
│  ┌──────────────────────────▼─────────────────────┐                     │
│  │ resolver.rs  B站 / 网易云 / QQ音乐 搜索与取流    │                     │
│  └──────────────────────────┬─────────────────────┘                     │
│                             │ Cookie（/var/lib/kook-music/cookies）        │
│  ┌──────────────────────────▼─────────────────────┐                     │
│  │ accounts.rs 扫码登录 / 粘贴 Cookie 导入 / 状态   │                     │
│  └────────────────────────────────────────────────┘                     │
│                                                                         │
│  音频线程： FFmpeg(解码→48k stereo s16le) → Rust增益 → libopus(20ms)      │
│            → RTP(12B头+payload) → 单 UDP socket → KOOK 媒体服务器         │
└─────────────────────────────────────────────────────────────────────────┘
```

常驻进程：反向代理（nginx/caddy）+ `kook-music` 各 1 个；播放时按需 1 个 FFmpeg（本地解码由 FFmpeg 承担；引擎设计上预留了走纯 Rust 解码的替换点）。

## 2. 模块职责（backend/src）

| 文件 | 职责 | 关键点 |
| --- | --- | --- |
| `main.rs` | 初始化日志、配置、DB、恢复快照；启动 KOOK Gateway、音频 supervisor、缓存 sweep；绑定监听；组装 Axum 路由；静态文件兜底；优雅退出 | 监听 `127.0.0.1:port` + 可选网桥地址；中间件：`/assets/*` 强缓存 immutable，其余 `no-cache`；可选访问口令（`access_guard`，豁免 `/api/v1/health` 与静态） |
| `config.rs` | 读取环境变量 | 见 CONFIG.md；无配置文件 |
| `state.rs` | `Snapshot / Track / CurrentTrack / Session / ResolvedMedia` 数据结构；`SharedState`（`tokio::Mutex<Snapshot>` + `broadcast::Sender<Snapshot>` + 会话表 + 解析缓存）；`update()` 串行改状态并落库、广播；原子变量 `audio_paused/audio_volume` 供音频线程无锁读取 | 每次 `update()` 都会 `revision += 1`；失败持久化只记日志不阻断广播 |
| `core.rs` | 状态迁移：`add_track / enqueue / reorder / delete_item / clear_queue / play / pause / skip / skip_if_current / stop / seek / set_volume / set_mode`（带 `_at`/`update_if` 版本条件的同名封装）；各来源 Track 构造器；`source_label` | HTTP、KOOK 指令、引擎自动切歌**都只通过 core**，避免状态分叉；历史记录用独立 `tokio::spawn`，避免任务被 abort 时丢失 |
| `api.rs` | REST 处理器 + 错误类型 `ApiError`；`/health` 纯内存，`/stats` 诊断 | 写接口支持 `X-Player-Revision`（`core::*_at`/`update_if`），冲突 409；错误 `{"error":"..."}` |
| `ws.rs` | `/ws`：先订阅再取快照发 `hello`，随后每条广播发 `state`（`heartbeat_ms:20000`），每 20s 发 `{"type":"beat"}`；处理 Ping/Close/Lagged | 广播负载 `Arc<Change>` 预编码一次共享；支持 `?token=` 访问口令 |
| `engine.rs` | 音频引擎（详见 §3） | `supervisor` 按「曲目实例键 = `track.id:started_at`」切换任务；`ensure_voice` 重试 3 次并处理 2.6s 离开冷却；唯一 UDP socket 存在会话内；45s `keep-alive` 仅在空闲/暂停时发 |
| `cache.rs` | 下载缓存 `ensure_media(kind,id)`、命中刷新 `last_played_at`、`enforce_limit`（默认 5 GiB，按最久未播淘汰）、`purge_all`（空闲离房清空）、启动清理、`stats()` | key=`{source}:{id}`；文件名 `{source}-{sanitized}.{ext}`；单文件上限 500MB；下载后先写 `.{...}.part` 再 rename |
| `resolver.rs` | 三类平台：B站（公开 API+buvid 指纹）、网易云（web 搜索 + player/url）、QQ音乐（musicu 搜索+smartbox 回退、vkey 取流）；`search_all` 并发聚合 | 全部带 UA/Referer/Cookie；不抓 HTML；超时 12~15s；取流异常返回中文原因给引擎写 notice |
| `accounts.rs` | 二维码登录与 Cookie 管理：网易云 QR（unikey/login/poll 803）、QQ QR（ptqrshow/hash33/ptqrlogin）、Cookie 导入、状态、登出 | QR 会话内存态（10 分钟 GC）；Cookie 存 `cookies/{netease,qq}.json`（0600） |
| `kook.rs` | Gateway WebSocket（30s 心跳、`s=0/1/3/5`）、`message_btn_click` 卡片回调、指令（含 `面板`/`搜歌`）、`message/create`、语音 REST |
| `kook/panel.rs` | KOOK 原生控制卡片：更新同一条消息（约 700ms 合并刷新），按钮操作（暂停/继续/下一首/音量±） |
| `kook/picker.rs` | `搜歌` 候选卡片：最多 4 条、仅发起者可见、2 分钟有效、一次性令牌 | 状态 `KookStatus` 暴露给 `/health`；忽略 bot 自己的消息；`KOOK_ADMIN_IDS` 控制管理指令 |
| `db.rs` | SQLite 初始化（WAL/NORMAL/外键/busy_timeout=5s）、执行幂等 DDL、历史表列升级与去重、`load_snapshot` | 表 `settings/users/local_files` 为遗留（不再读写）；业务表见 CONFIG.md |
| `migrations/0001_init.sql` | 幂等建表 + 默认 playback_state 行 | 每次启动 `raw_sql` 执行 |

## 3. 音频引擎（最需要小心的一块）

### 3.1 状态驱动

`engine::supervisor` 订阅 `SharedState::tx`，维护 `cur_key`：

```
key_of(snapshot) = current ? "{track.id}:{track.started_at_ms}" : ""
key 变化时：
  1) abort 旧的播放任务（其 FFmpeg 子进程 kill_on_drop 随之终止）
  2) current 为空 → voice_leave，释放会话
  3) current 非空 → 启动 playback_task
key 不变（仅 paused / volume / queue 变化）→ 什么也不做：
  暂停/音量的变化通过原子变量被正在跑的任务实时读取，不重启进程、不断流
```

关键性质：
- **暂停**：任务读到 `audio_paused=true` 时在发送循环顶部轮询等待。FFmpeg stdout 管道因无人读取自然阻塞 → 没有丢帧，恢复后从原位置继续。
- **音量**：`audio_volume` 每帧读取（0..100 → 线性增益），为 1.0 时跳过乘法；不重启编码器。
- **repeat-one 的「下一首」**：`core::skip` 会生成新的 `started_at_ms`（同曲目新实例）→ key 变化 → 从头重播。
- **拖动进度（seek）**：`core::seek(position_ms)` 更新 `position_ms` 并把当前曲目实例的 `started_at_ms` 设为 now → key 变化 → supervisor 以快照里的 `position_ms` 重启 `playback_task(…, start_ms)`；FFmpeg 在 `-i` 之前加 `-ss start_ms/1000`，RTP 时间戳起点按 `start_ms*48` 对齐。语音会话和 UDP socket 复用（不重新 join）；暂停中 seek 时新任务会在暂停等待处停住，继续后从新位置播放。
- **自然播完**：读 PCM 到 EOF → `core::skip_if_current(expected)`：仅当仍播放该曲时推进（防止与用户手动切歌冲突）→ 队列空则 `current=None` → supervisor 离房。

### 3.2 一段播放的生命周期（playback_task）

1. **取本地可播文件**
   - `local_path` 存在 → 直接用（legacy 本地库）。
   - `source ∈ {bilibili, netease, qq_music}` → `cache::ensure_media(source, source_id)`：命中缓存直接返回；未命中调用 `resolver` 取流 → `download`（UA + Referer，流式落盘 `.part`，≤500MB）→ rename → 写 `media_cache` → `enforce_limit`。
   - 取不到 → `st.update(|s| s.notice = Some("「歌名」无法播放：原因"))` 后 skip 下一首。
2. **语音会话** `ensure_voice`：
   - 已在该频道 → 复用会话（UDP socket 源端口不变，避免 KOOK 端口绑定导致的二次推流失败）。
   - 否则 `voice/leave`（若占着别的频道）→ 等待 `last_leave` 后 2600ms（KOOK 要求退出后 2–3s 再 join）→ `POST /api/v3/voice/join {channel_id, rtcp_mux:true}` → 解析 `ip/port/rtcp_port/rtcp_mux/bitrate/audio_ssrc/audio_pt` → 绑定一个 `0.0.0.0:0` UDP socket 存进会话。
   - join 失败重试 3 次（间隔 1.5s），仍失败则中止本次播放（记日志）。
3. **解码**：`ffmpeg -hide_banner -loglevel error -nostdin -i <file> -vn -f s16le -ar 48000 -ac 2 pipe:1`；stderr 由子任务收集，仅在非空时打 warn 日志（截断）。
4. **编码与封包**：每帧固定读 3840 字节（960 samples × 2ch × 2B = 20ms）：
   - 音量增益（i16→f32→clamp）
   - libopus 编码：`Encoder::new(48000, Stereo, Application::Audio)`；`bitrate = clamp(join.bitrate, 8000..256000)`（实测房间常给 32000）；`set_vbr(false)`、`complexity=5`、`inband_fec=false`
   - RTP 头 12 字节：`0x80`（V=2）、第二字节 = `payload_type`（首包置 Marker 位 0x80）、`seq` u16 递增、`ts` u32 每包 +960、`ssrc`（join 返回的 `audio_ssrc`）
   - `send_to(ip:port)`（rtcp_mux 默认 true，推流地址为 `rtp://ip:port`）
   - 20ms `interval` 节拍发送（`MissedTickBehavior::Delay`），计数 `packets_sent` 暴露在 `/health.engine`
5. **保活**：`keepalive_loop` 每 45s 检查：若已加入语音且（没在推流 或 处于暂停）→ `POST voice/keep-alive {channel_id}`，避免 KOOK 回收端口。
6. **空闲与自动退房**：`current=None`（队列播完/停止）或 `paused=true` 即视为空闲；`idle_loop` 每 5s 检查，持续 `KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS`（默认 300s，0=永不）后执行 `end_session`：若当前曲还在（暂停）→ `core::stop` 把它插回队列首位 → `voice/leave` → `cache::purge_all` 清空媒体缓存文件与记录。再次播放（空闲期内）`ensure_voice` 复用会话不重新 join；`POST /api/v1/player/leave-voice` 手动触发同一 `end_session`（仅空闲/暂停允许）。队列和 current 均在 SQLite，重启/下次使用继续存在；只保留元数据，音频内容重新拉取。

### 3.3 设计取舍与已知局限

- 语音入口只有一个活动会话：KOOK 限制同一 Bot 同一时间只能加入一个语音频道。多频道需要多 Bot 实例（未实现）。
- `notices` 是瞬时提示：成功后会被清空；同一文案连续失败时靠前端去重。
- 直播进度是「墙钟推算」：`position = position_ms + (server_now - started_at_ms)`，未对接解码器的真实 PTS；暂停会定格。
- 本地曲目时长 `duration_ms` 暂未解析（显示 `-:--`）。
- `engine` 状态里的 `paused` 字段为占位，不用于判断。

## 4. 数据与持久化

- SQLite 单文件 `/var/lib/kook-music/music.db`，WAL。`playback_state` 单行保存 revision/当前曲目 JSON/位置/暂停/音量/模式/随机；`queue_items` 每次 `update()` 全量重写（队列很小，几十行以内，简单可靠）。
- 启动顺序：建库/DDL → `load_snapshot` 恢复队列与播放状态 → `sync_audio_atomics` → 启动 Gateway/Engine（若恢复时 `current` 非空，会从头开始播放该曲）。
- `queue_items` 与 `playback_state` 每次 `update()` 落库；`core::stop` 会把当前曲插回 `queue[0]`，因此「没听完就结束」的歌不会丢。
- `play_history` **只在「新曲目开始」时插入一次**：`core::play` 取到新曲目、`core::skip` 切到下一首（含 repeat-one 重播、引擎自动切歌）都会调用 `spawn_history`；`stop` 不写，避免同一曲重复。前端「最近播放」列表读 `/api/v1/history` 并随快照 `revision` 变化去抖刷新；点击条目用记录里的 `source/source_id/…` 重新入队（`store.replayHistory` → `addTrack`）。
- `media_cache`：`id(path key)`、`path`、`size`、`cached_at`、`last_played_at`。淘汰只按 `last_played_at ASC, cached_at ASC`。
- `url_cache` 未落库：`ResolvedMedia` 存内存 `RwLock<HashMap<token, ResolvedMedia>>`（B站解析卡片用，24 位随机 token，不设过期）。

## 5. 在线音源设计

### 5.1 Bilibili（`resolver.rs`）
- 指纹：GET `api.bilibili.com/x/frontend/finger/spi` → `b_3/b_4` 缓存在进程内，之后所有请求带 `Cookie: buvid3=…; buvid4=…`（避免机房 IP 抓 HTML 页面的 412）。
- 元数据：`x/web-interface/view?bvid=…`（标题/UP 主/封面/时长/`cid`）。
- 取流：`x/player/playurl?bvid=…&cid=…&fnval=16&fourk=1` → `data.dash.audio[]` 选 `bandwidth` 最大项 → `baseUrl`（PCDN 随机域名如 `*.edge.*.cn`，因此只校验「非 localhost/内网前缀」而非域名白名单）。
- 链接处理：`b23.tv` 短链用带重定向的 client 展开；任意文本中扫描 `BV` + 10 位字母数字。
- 不支持：付费/会员/DRM 视频；直播；番剧（需 `ep` 解析，可扩展）。

### 5.2 网易云（免登录 + 登录）
- 搜索：`music.163.com/api/search/get/web?s=&type=1&limit=&offset=0`，`fee=1/4` 且未登录 → `vip:true`（前端禁点，显示「需会员」）。
- 取流：`api/song/enhance/player/url?ids=[id]&br=<128000 匿名 | 320000 已登录>`，带 Cookie（如已登录）。`url` 为空（code 404/-110）→ 返回中文失败原因。
- 登录：QR `api/login/qrcode/unikey?type=1` → 前端渲染 `https://music.163.com/login?codekey=…` → 轮询 `api/login/qrcode/client/login?key=…&type=1`。`800` 过期 / `801` 待扫 / `802` 待确认 / `803` 成功（收集 Set-Cookie）/ `8821` 账号级风控（提示改用粘贴 Cookie）。

### 5.3 QQ 音乐（免登录 + 登录）
- 搜索：优先 `u.y.qq.com/cgi-bin/musicu.fcg` 的 `DoSearchForQQMusicDesktop`；被限流（`req.code=2001`）→ 回退 `c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg`（只有 mid/名/歌手，无时长封面）。
- 取流：`musicu.fcg` 的 `vkey.GetVkeyServer / CgiGetVkey`（`uin` 匿名 0，登录后为真实 uin 且带 Cookie）→ `sip[0] + midurlinfo[0].purl`；`purl` 为空（tip=104003 等）→ 会员/无版权。
- 登录：QR `ssl.ptlogin2.qq.com/ptqrshow?...appid=716027609&daid=383&pt_3rd_aid=100497308` 得 PNG + `qrsig`；`ptqrtoken = hash33(qrsig)`；轮询 `ptqrlogin`。**云服务器 IP 通常被 TAPISIX 403**，因此以 Cookie 导入为兜底：解析 `k=v; …`，要求含 `qm_keyst`/`qqmusic_key` 与 `uin`（去前缀 `o`）。

## 6. 账号与风控

- Cookie 文件：`/var/lib/kook-music/cookies/{netease,qq}.json`（0600，目录 0700），结构 `{cookies:{}, uin, nickname, updated_at}`。由 systemd 用户 `kookmusic` 读写。
- `accounts::cookie_header(cfg, provider)` 每次读文件拼接成 Cookie 头（文件极小，省掉缓存一致性问题）。
- 已知风控：云 IP 扫码（网易 8821 / QQ 403）、B 站 412（已用 API+指纹绕过）、QQ 搜索限流（已有回退）。这些都是平台行为，不是 bug；替代路径是 Cookie 导入。
- 不做的事：不绕过付费墙/DRM、不破解会员鉴权；仅使用「用户自己登录的 Cookie」调用平台自己的网页接口。

## 7. 前端结构（frontend/src）

| 文件 | 说明 |
| --- | --- |
| `api.ts` | 统一 `fetch` 封装，`credentials:'include'`，非 2xx 抛 `ApiError`；列出全部接口方法 |
| `types.ts` | `Track/CurrentTrack/Snapshot/SearchItem/ResolvedMedia/AccountStatus/HistoryItem` |
| `store.ts` | Pinia setup store：快照、WS 自动重连（1.5s）、server_time 偏差 `skew`、`applySnapshot`（notice 去重 toast）、搜索/点歌/队列/播放/音量/模式动作；`addTrack`/`addToken` 在空闲时自动 `play` |
| `App.vue` | 顶栏（在线状态）+ `AccountBar` + 三栏布局（PlayerCard / SearchPanel / QueuePanel）+ toast |
| `components/AccountBar.vue` | 音乐账号状态与扫码弹窗：网易云 URL 由 `qrcode` 生成 dataURL，QQ 用后端返回 PNG dataURL；2s 轮询；错误自动展开「粘贴 Cookie」 |
| `components/SearchPanel.vue` | 在线搜索（结果含来源徽标/VIP 徽标）+ B 站链接解析卡片 |
| `components/QueuePanel.vue` | HTML5 拖拽排序 + 上移/下移/删除/清空 |
| `components/PlayerCard.vue` | 封面、进度（250ms tick + 服务端 skew）、播放/暂停/切歌/停止、音量滑杆（输入本地更新、change 提交）、循环/随机 |
| `format.ts` | 时间与来源中文标签 |

构建产物 `frontend/dist` 由 Rust `ServeDir` 兜底服务（SPA 未知路由回退 `index.html`），响应带 `no-cache`。

## 8. KOOK 侧

- Gateway：`GET /api/v3/gateway/index?compress=0` → `wss://nws.kaiheila.cn/gateway?...`；`connect_async`；读循环用 `tokio::time::interval(30s)` 发 `{"s":2,"sn":<最新sn>}`；50s 无任何文本帧判超时重连；`s=1 hello`（`d.code==0` 记录 session）；`s=0` 更新 `sn` 并处理事件；`s=5` 断开重连；断线 3s 后重取 gateway。账号 `/user/me` 用于 `KookStatus` 诊断。
- 事件过滤：`channel_type == "GROUP"`、`type ∈ {1,9}`、`extra.author.bot != true`、`(met)xxx(met)` 提去后取命令前缀；非指令闲聊不回复。
- 回复：`POST /api/v3/message/create {target_id: 频道id, content, type:1}`；失败只记 warn。
- 语音 REST：`voice/join`（`rtcp_mux:true`）、`voice/keep-alive`、`voice/leave`，返回结构见 CONFIG.md 的 VoiceInfo。

## 9. 后续可扩展点

- 更多音源：在 `resolver.rs` 增加搜索/取流函数 + 在 `cache.rs` 的 `ext_for`/`ensure_media` 与 `core.rs` 的构造器登记 `source` 即可（前端按 `sourceLabel` 显示）。
- 队列投票/权限：`kook.rs` 已有 `admin` 判定，可换成 KOOK 角色或投票模块。
- 歌词/均衡器/多 Bot：单进程内加模块即可；多 Bot 需要把 `engine`/`kook` 的全局静态改为按实例持有（当前是进程级静态：`VOICE/PLAYTASK/QR/FINGERPRINT`）。
- 持久化升级：`playback_state` 与 `queue_items` 可平滑迁到 PostgreSQL；SQLx 已抽象连接池。


## 10. 客户端与访问口令（v0.4）

- **网页**：`frontend/src/store.ts` 带版本号发写请求（`X-Player-Revision`），WS 心跳看门狗 55s；`needToken` 时显示口令输入框，口令存 `localStorage.km_access_token`，REST 走 `X-Access-Token`、WS 走 `?token=`。
- **桌面 EXE（`desktop/`）**：Go 单文件在 `127.0.0.1` 随机端口起本地反代（随机路径前缀 + 同源/CSP 检查），用 Edge/Chrome 应用窗口打开内嵌页面；服务器地址解析顺序 `--server` > `CRABBRO_SERVER` > `%APPDATA%\CrabBro\config.json` > 编译期 `-ldflags -X main.defaultSite=`；全部渲染/交互/缓存均在本机。
- **访问口令**：`main.rs::access_guard` 中间件，默认关闭；开启后 `/api/*`（除 health）与 `/ws` 校验 `X-Access-Token` / `?token=` / Cookie `km_access`。
- **反代注意**：`/ws` 保留 Upgrade，`X-Player-Revision`、`X-Access-Token` 头需透传（nginx 默认透传自定义头）。
