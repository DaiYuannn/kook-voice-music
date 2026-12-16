# API 文档

基址：`https://<你的站点>`（反代到 `127.0.0.1:8787`）。

- 请求/响应编码：UTF-8 JSON；带 body 的写接口需 `Content-Type: application/json`。
- **鉴权**：默认「朋友共享模式」，所有接口开放。若服务端设置了 `KOOK_MUSIC_ACCESS_TOKEN`，除 `GET /api/v1/health` 外所有 `/api/*` 与 `/ws` 需携带口令：请求头 `X-Access-Token`、WS 用 `?token=`、或 Cookie `km_access`；不通过返回 `401 {"error":"需要访问口令"}`。
- **并发**：写接口支持 `X-Player-Revision` 请求头（取最近一次快照的 `revision`）；与当前不一致返回 `409 {"error":"其他人已更新播放状态，请确认后再操作"}`。不带该头时行为同旧版（无条件执行）。
- 错误格式：非 2xx 返回 `{"error":"中文原因"}`；状态码语义：`400` 参数/平台解析失败、`403` 遗留权限、`404` 资源不存在、`409` 队列 `revision` 冲突、`500` 内部错误。
- 时间单位：毫秒（`i64`，Unix epoch）；时长字段 `*_ms`。

---

## 1. 健康检查

### `GET /api/v1/health`

用于探活与服务诊断：

```json
{
  "status": "ok",
  "service": "kook-music",
  "version": "0.4.0",
  "queue_len": 0,
  "has_current": false,
  "paused": true,
  "revision": 60,
  "kook_bot": { "connected": true },
  "engine": { "streaming": false },
  "server_time_ms": 1797361086253
}
```

> `/health` 纯内存读取（不做 DB/磁盘 IO），供探活高频调用，即使配置了访问口令也**免口令**。缓存/引擎/配置等细节见下方的 `GET /api/v1/stats`。

> 诊断细节（cache/engine 等）不在 `/health` 里，改由 `GET /api/v1/stats` 提供。

---

## 2. 状态快照

### `GET /api/v1/state`

返回 `Snapshot`（与 WebSocket `hello/state` 的 `data` 同构）：

```json
{
  "revision": 17,
  "current": null,
  "paused": true,
  "position_ms": 0,
  "started_at_ms": null,
  "volume": 55,
  "repeat_mode": "off",
  "shuffle": false,
  "queue": [],
  "notice": null,
  "server_time_ms": 1797360210000
}
```

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `revision` | u64 | 全局单调版本；任何写操作 +1。拖拽排序用做乐观锁 |
| `current` | object\|null | `CurrentTrack` = `Track` 全字段 + `started_at_ms`（该曲实例开始播放的墙钟时间，用于 `repeat-one` 重播判定） |
| `paused` | bool | 暂停即不发送 RTP |
| `position_ms` / `started_at_ms` | i64 / i64? | 当前进度 = `paused ? position_ms : position_ms + (server_now - started_at_ms)` |
| `volume` | u8 | 0–100 公共音量 |
| `repeat_mode` | `"off"\|"one"\|"all"` | `all` 目前与 `off` 行为相同（播完队列即停） |
| `shuffle` | bool | 仅存储/展示，未改变出队顺序 |
| `queue` | Track[] | 待播队列（`current` 不在此列表） |
| `notice` | string\|null | 瞬时提示（如取流失败原因）；成功开播会置空 |

**Track 结构：**

```json
{
  "id": "q-AbC123…",
  "source": "netease | qq_music | bilibili | local",
  "source_id": "492833245 | 002Il7Ya1tZ6UZ | BV1GJ411x7h7 | <local-id>",
  "title": "…", "artist": "…|null", "album": "…|null", "cover_url": "…|null",
  "duration_ms": 213000,
  "local_path": null,
  "stream_url": null,
  "requested_by": "web:friend | kook:<昵称>",
  "broadcast_allowed": true,
  "created_at": 1797360000000
}
```

> `stream_url` 仅 B 站解析卡片可能带 `webpage_url`；播放统一按 `source + source_id` 走 `cache.rs` 取流。

---

## 3. 搜索与解析

### `GET /api/v1/search?q=<关键词>&source=<all|netease|qq_music>&limit=<1-30>`

聚合搜索（并发请求网易云 + QQ 音乐，免登录）。

- `q` 必填（空串直接返回空）；`source` 默认 `all`；`limit` 每源条数，默认 15，范围 1–30；结果交替合并最多 `2*limit`。
- 响应：

```json
{
  "query": "hello",
  "items": [
    { "source": "netease", "source_id": "35847388", "title": "Hello", "artist": "Adele", "album": "25", "duration_ms": 295000, "cover_url": "https://p1.music.126.net/…", "vip": true },
    { "source": "qq_music", "source_id": "002Il7Ya1tZ6UZ", "title": "Hello", "artist": "Adele", "album": "25", "duration_ms": 295000, "cover_url": "https://y.qq.com/music/photo_new/…", "vip": false }
  ],
  "warnings": []
}
```

| 字段 | 说明 |
| --- | --- |
| `vip` | 网易云 `fee∈{1,4}` 且当前**未登录**网易云 → `true`（前端置灰按钮显示「需会员」）；登录后清零 |
| `warnings` | 某个源失败的提示（不影响另一源）；QQ 搜索在 musicu 限流时自动回退 smartbox（此时 `album/cover/duration` 可能为 null） |
| 来源错误 | 两源都失败时 `items=[]` 且 `warnings` 含原因 |

### `POST /api/v1/url/resolve`

解析 B 站视频元数据（不下载媒体），用于展示卡片与获得入队 token。

请求：`{ "url": "https://www.bilibili.com/video/BV1GJ411x7h7" }`（支持视频链接、`b23.tv` 短链、裸 `BV` 号、含 BV 号的任意文本）

响应 `ResolvedMedia`：

```json
{
  "token": "jQOZ2aMa…(24位)",
  "source": "bilibili",
  "source_id": "BV1GJ411x7h7",
  "title": "【官方 MV】…",
  "artist": "索尼音乐中国",
  "duration_ms": 213000,
  "cover_url": "https://i0.hdslb.com/…",
  "webpage_url": "https://www.bilibili.com/video/BV1GJ411x7h7",
  "broadcast_allowed": true,
  "note": null,
  "created_at": 1797360000000
}
```

- 错误：`400 {"error":"暂不支持该网站（目前仅支持 B站 视频链接 / BV 号）"}`、`…没有在链接里找到 BV 号`、`B站返回 code=…（视频不存在/已下架/需要登录）`。token 存内存，进程重启失效。

---

## 4. 队列

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| `POST` | `/api/v1/queue` | 入队（2 种 body 之一：`token` 或 在线曲目字段）；`autoplay:true` 时空闲会原子入队并起播 |
| `PATCH` | `/api/v1/queue/reorder` | 拖拽排序（带乐观锁） |
| `DELETE` | `/api/v1/queue/{id}` | 删除单曲（不在队列则为 no-op 成功） |
| `DELETE` | `/api/v1/queue` | 清空队列 |

所有成功响应都返回最新 **Snapshot**；前端直接 `applySnapshot`。

### `POST /api/v1/queue`

**A. 在线搜索/列表结果直接点歌**

```json
{ "source": "netease", "source_id": "492833245", "title": "Bittersweet Chocolate",
  "artist": "mr. hong", "album": null, "cover_url": null, "duration_ms": null }
```

`source` 仅允许 `netease | qq_music | bilibili`；`source_id` ≤64、`title` ≤300 且非空，否则 400。可选 `requested_by`（默认 `web:friend`）。

**B. B 站解析卡片**

```json
{ "token": "jQOZ2aMa…" }
```

token 过期/不存在 → `400 {"error":"解析结果已过期，请重新粘贴网址解析"}`。


### `PATCH /api/v1/queue/reorder`

```json
{ "ids": ["q-id1", "q-id2"], "revision": 17 }
```

- `revision` 可选；若提供且 ≠ 当前快照 `revision` → **409** `{"error":"队列已被更新，请刷新后重试"}`（前端应重新拉 `/state`）。
- `ids` 中不存在的 id 被忽略；未出现在 `ids` 的队列项按原相对顺序补到末尾（不会丢曲）。

### `DELETE /api/v1/queue/{id}` · `DELETE /api/v1/queue`

按 `Track.id` 移除；`DELETE /api/v1/queue` 清空全部待播。

---

## 5. 播放控制

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| `POST` | `/api/v1/player/play` | 空闲（`current=null`）且有队列 → 取队首开始播放；有当前曲且暂停 → 继续；已在播 → 无变化 |
| `POST` | `/api/v1/player/pause` | 暂停并定格 `position_ms`；音频线程停止发包 |
| `POST` | `/api/v1/player/skip` | 记录当前曲历史；`repeat=one` 重播当前曲；否则取队首；队列空 → 停止并离房 |
| `POST` | `/api/v1/player/stop` | 结束当前曲：把 `current` **放回队列首位**（`queue[0]`，保留列表，下次从这首开始），清空 `current`、暂停；随后进入空闲计时，超时后自动离房并清缓存 |
| `POST` | `/api/v1/player/leave-voice` | 空闲（无 current 或已暂停）时允许：结束本次使用——若还停在暂停曲则放回队首，`voice/leave`，并清空媒体缓存（正在播放中返回 400） |
| `PUT` | `/api/v1/player/seek` | body `{ "position_ms": 60000 }`：调整播放进度。曲目时长已知时 clamp 到 `[0, duration-200]`。实现上让当前曲目实例 `started_at` 变新（引擎据此带 `-ss` 重启解码并继续推流）；`paused` 状态保持不变——暂停中 seek 会停在新位置，点继续从新位置播 |
| `PUT` | `/api/v1/player/volume` | body `{ "value": 0-100 }`（越界 clamp）。PCM 增益实时生效，不断流 |
| `PUT` | `/api/v1/player/mode` | body `{ "repeat": "off|one|all", "shuffle": true|false }`（均可选） |

以上请求 body 为空对象 `{}` 即可（POST 不带 body 也可）。响应均为最新 Snapshot。

**行为说明**
- 停止/队列播完后 `current=null`、`paused=true`；**空闲计时开始**（无 current 或 paused 均算空闲，每 5s 检查）。持续 `KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS` 秒（默认 300，0=永不）→ 若停在暂停曲则先放回队首 → `voice/leave` → 清空 `cache/media`（文件+`media_cache` 记录）。期间有歌开始/恢复播放则计时归零。队列（含被放回的当前曲）一直存于 SQLite，重启/下次打开仍在。
- 取流失败：Snapshot 会先推一条 `notice="「歌名」无法播放：原因"`，随后自动 skip 到下一首（`revision` 连续增加）。
- 进度条前端：点击/拖动松手后调用 `PUT /player/seek`；`duration_ms` 为空（如 QQ smartbox 回退结果）时不可拖动。
- seek 会重启 FFmpeg（约百毫秒级短暂停顿），UDP 源端口与语音会话不变，不会重新 `voice/join`。

---

## 6. 历史与曲库

### `GET /api/v1/history?limit=30`

```json
{ "items": [ { "track_id": "q-…", "title": "…", "artist": "…", "source": "netease",
  "source_id": "492833245", "album": "…|null", "cover_url": "…|null", "duration_ms": 213000,
  "by": "web:friend", "played_at": 1797360000000 } ] }
```

> 重播：前端「最近播放」点击条目会用 `source + source_id + title/artist/album/cover_url/duration_ms` 重新 `POST /api/v1/queue`（空闲自动 `play`，在播则入队）。旧记录若缺 `source_id`（列上线前写入的）则按钮置灰。

按 `played_at DESC`；`limit` 1–200，默认 30。**写入时机：仅在曲目开始播放时记一次**（`play` 取新曲、`skip`/自动切歌到新曲、repeat-one 重播）；`stop` 不再重复写。前端队列面板底部「最近播放」每 250ms 去抖刷新该接口（随 WS 快照 `revision` 变化触发）。


---

## 7. 媒体缓存

### `POST /api/v1/cache/evict`

手动触发 LRU 淘汰（运维/测试）。

```json
{ "max_bytes": 1024 }     // 可选；不传=按配置上限（默认 5 GiB）
```

响应：`{ "removed": 2, "stats": { …同 health.cache… } }`。

排序规则：`ORDER BY last_played_at ASC, cached_at ASC`（最久未播先删）；命中缓存会刷新 `last_played_at`。注意传很小的 `max_bytes` 会把缓存清到该值以下（测试用），之后播放在线歌会重新下载。

---

## 8. 音乐账号（扫码 / Cookie）

`provider` 仅支持 `netease`、`qq`。

### `GET /api/v1/accounts`

```json
{
  "netease": { "provider": "netease", "logged_in": false },
  "qq": { "provider": "qq", "logged_in": true, "nickname": "…", "uin": "123456", "updated_at": 1797360000000 }
}
```

### `POST /api/v1/accounts/{provider}/qr` — 获取二维码

- 网易云：`{ "provider": "netease", "key": "<20位>", "kind": "url", "qr_url": "https://music.163.com/login?codekey=<unikey>" }`
- QQ：`{ "provider": "qq", "key": "<20位>", "kind": "image", "qr_image": "data:image/png;base64,…" }`

前端：`kind=url` 用二维码库生成图片（`qrcode` npm），`image` 直接展示 dataURL。二维码会话存内存，10 分钟自动 GC。

### `POST /api/v1/accounts/{provider}/qr/poll`

body：`{ "key": "<上面的key>" }`

响应 `{ "state": "...", "message": "中文提示", "nickname"?: "...", "logged_in"?: true }`：

| state | 含义 | 前端动作 |
| --- | --- | --- |
| `waiting` | 等待扫码（网易 801 / QQ 66） | 继续 2s 轮询 |
| `scanned` | 已扫待手机确认（802 / 67） | 继续轮询 |
| `confirmed` | 成功并已写入 Cookie 文件（803 / 0） | 刷新账号状态并关闭弹窗 |
| `expired` | 二维码过期（800 / 65）或会话丢失 | 停轮询，提示刷新二维码 |
| `error` | 风控或异常：网易 `8821`（账号级风控）/ QQ 空响应（服务器 IP 403） | 停轮询，自动展开「粘贴 Cookie」 |

### `POST /api/v1/accounts/{provider}/cookie` — 手动导入 Cookie（推荐兜底）

body：`{ "cookie": "k1=v1; k2=v2; …" }`（支持带 `Cookie:` 前缀/引号）

- 网易云：至少需要 `MUSIC_U=…`（HttpOnly，须从浏览器 F12 → Network → 请求头 Cookie 复制）。
- QQ 音乐：需要 `qm_keyst=…`（或 `qqmusic_key`）+ `uin=o…`（`p_uin` 亦可）；uin 自动去掉 `o` 前缀。
- 响应：`{ "ok": true, "provider": "qq", "logged_in": true, "cookies": 12, "nickname": "…", "uin": "…" }`；校验不过 `{ok:false,"error":"…"}`。

### `POST /api/v1/accounts/{provider}/logout`

删除对应 Cookie 文件，返回 `{ "ok": true, "removed": true }`。

### 登录后带来的变化（resolver）
- 网易云搜索不再标 `vip`；取流 `br=320000` 且带 Cookie → 会员歌可播。
- QQ 取流 `comm.uin`/`param.uin` 用真实 uin 并带 Cookie → 会员歌 `purl` 正常。

---

## 9. 访问口令（可选）

服务端设置 `KOOK_MUSIC_ACCESS_TOKEN` 后：

| 场景 | 方式 |
| --- | --- |
| 网页 / REST | 请求头 `X-Access-Token: <口令>`（前端首次 401 时弹口令框，存 localStorage） |
| WebSocket | `wss://<站点>/ws?token=<口令>` |
| 其它客户端 | Cookie `km_access=<口令>` 或查询参数 `?token=` |

豁免：`GET /api/v1/health` 与静态页面/资源。未配置口令时完全不校验。原 `/api/v1/auth/*` 接口已移除。

---

## 10. WebSocket

### `GET /ws`（升级 WebSocket，`wss://<站点>/ws`）

- 连接后服务端立即发送一条 `hello`，随后每次状态变更广播一条 `state`；客户端不通过 WS 发送业务命令（命令走 REST）。
- 消息格式：

```json
{ "type": "hello", "revision": 17, "heartbeat_ms": 20000, "data": { /* Snapshot */ } }
{ "type": "state", "revision": 18, "heartbeat_ms": 20000, "data": { /* Snapshot */ } }
{ "type": "beat" }   /* 每 20s 一次，客户端超过 55s 无帧应重连 */
```

- 服务端会回应 Ping（Pong），也接受 Close。客户端仅在 `hello/state` 时整包替换本地快照即可；断线 1.5s 自动重连（重连后重新收 `hello`）。
- 若客户端消费过慢导致广播丢弃（`Lagged`），服务端会重发当前完整快照，不丢终态。

---

## 11. 静态资源兜底

非 `/api/*`、非 `/ws` 的 GET 请求交给静态目录（`KOOK_MUSIC_WEB_ROOT`，默认 `/opt/kook-music/web/dist`）：命中文件则返回；未命中返回 `index.html`（SPA 路由回退，状态 200）。所有响应含 `Cache-Control: no-cache, must-revalidate`（防止发版后浏览器用旧 JS）。

---

## 12. KOOK 文本指令（机器人 `kook.rs`）

在机器人可见的 `GROUP` 文字频道发送，`(met)…(met)` @ 会被剔除；机器人自己的消息忽略。

| 指令（精确/前缀） | 行为 | 回复示例 |
| --- | --- | --- |
| `点歌 <歌名>` | 聚合搜索（网易云+QQ）取第一条入队；空闲则立即播 | `正在播放（网易云）：晴天 - 周杰伦` / `已加入队列（QQ音乐）：…` |
| `点歌 <B站链接/BV号/b23.tv>` | B站解析取元数据后入队；空闲立即播 | 同上（B站） |
| `点歌`（空） | 用法提示 | `点歌用法：点歌 歌名（网易云/QQ音乐）或 点歌 B站链接/BV号` |
| `队列` / `播放队列` | 正在播放 + 待播前 8 首 | 多行文本 |
| `切歌` / `下一首` / `跳过` | `core::skip` | `已切歌 → xxx` / `队列已空，已停止播放` |
| `暂停` | `core::pause` | `已暂停` |
| `继续` / `播放` | `core::play` | `继续播放：xxx` |
| `停止` / `关掉` | `core::stop`（离房） | `已停止播放` |
| `音量 N` | 0–100，越界 clamp | `音量已设为 N%` |
| `面板` / `遥控器` | 发送/刷新 KOOK 共享控制卡片（含暂停/继续/下一首/音量加减/接下来 3 首；按钮回调走 `message_btn_click`，多次点击约 700ms 合并刷新） | `在配置的频道（KOOK_MUSIC_PANEL_CHANNEL_ID）内可用` |
| `搜歌 关键词` | 搜索并回复一个临时选歌卡片（最多 4 条、仅发起者可见、2 分钟有效、单次提交） | — |
| `帮助` | 指令表 | 说明文本 |

权限：`KOOK_ADMIN_IDS`（逗号分隔 KOOK 用户 id）留空 → 所有人可用切歌/暂停/停止/音量；非空 → 仅名单内；点歌/队列/继续/帮助对所有人开放。

内部用到的 KOOK REST（非公开接口，仅记录）：

| 用途 | 方法与路径 | 关键参数 |
| --- | --- | --- |
| 获取机器人 | `GET /api/v3/user/me` | — |
| 取网关 | `GET /api/v3/gateway/index?compress=0` | `data.url` |
| 加入语音 | `POST /api/v3/voice/join` | `{channel_id, rtcp_mux:true}` → `ip/port/rtcp_port/rtcp_mux/bitrate/audio_ssrc/audio_pt` |
| 语音保活 | `POST /api/v3/voice/keep-alive` | `{channel_id}`（空闲/暂停时每 45s） |
| 离开语音 | `POST /api/v3/voice/leave` | `{channel_id}` |
| 发消息 | `POST /api/v3/message/create` | `{target_id, content, type:1}` |
| 列频道 | `GET /api/v3/channel/list?guild_id=` | 运维查频道 id（`type=2` 为语音） |


### `GET /api/v1/stats`（诊断，低频调用）

返回 `queue_len / has_current / revision / cache{dir,files_on_disk,disk_bytes,entries,db_bytes,max_bytes,oldest_last_played_at} / cache_max_bytes / voice_idle_leave_secs / access_token_enabled / kook_bot / engine / server_time_ms`。