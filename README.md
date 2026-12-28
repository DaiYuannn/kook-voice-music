# KOOK Music

在 KOOK 语音频道里和大家一起听歌：Rust 单体后端 + Vue 3 网页台，同一队列、实时同步、由服务器直接把音频转码成 Opus 推给 KOOK 语音。

支持：**网易云音乐 / QQ 音乐** 搜索点歌、**B 站** 粘贴链接点歌、扫码 / Cookie 登录解锁会员歌曲、10 GB LRU 媒体缓存、KOOK 文本频道指令。默认「朋友共享模式」——网页无登录、打开即可点歌。

> 仅供个人 / 小圈子自用与学习交流。使用的均是各平台**公开网页接口**（非官方 SDK，随时可能变更），可能受平台用户协议约束；请勿运营公开商业服务，不要用来分发或传播无版权内容。详见 [docs/MAINTENANCE.md](docs/MAINTENANCE.md) 与 [docs/SECURITY.md](docs/SECURITY.md)。

---

## 功能一览

| 模块 | 能力 |
| --- | --- |
| 网页播放台 | 三栏（当前播放 / 搜索与 B 站链接 / 队列），**进度条点击/拖动跳转**、音量、暂停/继续/切歌/停止、循环（关/单曲/列表）、随机、拖动排序、上/下移、置顶、清空；搜索「点歌 / 下一首 / 立即播 / 收藏」；队列同曲去重合并 `×N` 计数 |
| 收藏 / 歌单 | 收藏夹、自建歌单（新建/重命名/删除/排序/移除）、歌单整单或勾选批量点歌/下一首/收藏；搜索、收藏、歌单内均可勾选批量加入队列 |
| 歌单导入 | 粘贴分享链接或歌单 ID，导入 **网易云音乐 / QQ音乐 / 华为音乐** 公开歌单到自建歌单；华为音乐曲目播放时自动按歌名+歌手匹配网易云/QQ 音源 |
| 歌词同步 | 网易云 / QQ 音乐 LRC 搜索+翻译抓取、服务端缓存 7 天；网页歌词面板随播放进度高亮、点击歌词跳转；桌面端主卡片/迷你条显示当前歌词行 |
| 响度归一化 / 音效 | 离线 LUFS/TruePeak 分析缓存 + 播放时零额外开销的音量拉齐；10 段均衡器（31Hz–16kHz）、低音增强与 7 套预设（原声/流行/摇滚/人声/重低音/现场/电子），实时生效 |
| 播放统计 | 每次播放记录事件；今日/7 天/30 天/全部热门歌曲榜、点歌达人榜、个人点歌记录与播完率 |
| 手机 PWA / 扫码 | 响应式手机网页 + PWA(manifest/service worker/图标，可添加到主屏幕)；网页/桌面生成限时邀请二维码，微信/手机扫码打开，支持邀请 token 换 HttpOnly Cookie 自动通过访问口令 |
| 实时同步 | WebSocket 推送全量快照（带 `revision`），多人同时操作以服务端 `revision` 串行化，冲突返回 409 |
| 搜索 | 网易云 + QQ 音乐聚合搜索（免登录），VIP 歌曲未登录时标记「需会员」 |
| B 站点歌 | 视频链接 / `b23.tv` 短链 / `BV` 号 → 标题、UP 主、封面、时长 → 仅取最高码率音频流 |
| 音乐账号 | 网易云 / QQ 音乐 **扫码登录**；云端 IP 被风控时支持 **粘贴浏览器 Cookie 导入**；Cookie 只存在服务器本机 |
| 音频引擎 | FFmpeg 解码为 PCM → Rust 音量增益 → libopus 编码（码率取 KOOK `voice/join` 返回值，关 VBR）→ 20ms RTP → 单 UDP socket 直发 KOOK 媒体服务器 |
| 缓存 | `{source}:{id}` 键，下载到本地后播放；默认 **5 GiB**，超出按「最久未播」淘汰；命中刷新最近播放时间；空闲离房/手动结束即清空 |
| KOOK 机器人 | Gateway WebSocket（重连 / 心跳 / `sn`）；文本频道指令：`点歌`、`队列`、`切歌`、`暂停`、`继续`、`停止`、`音量`、`帮助` |
| 历史留存 | 播完/切歌后曲目进入「最近播放」列表（最近 30 首，不随播完消失）；**点条目可再播一次**；每首曲目开始时记录一次，不重复 |
| 访问保护（可选） | 配置 `KOOK_MUSIC_ACCESS_TOKEN` 后，除 `/api/v1/health` 外的 API 与 `/ws` 需要口令（Header `X-Access-Token` / WS `?token=` / Cookie `km_access`）；网页会弹口令框。默认关闭 |
| 空闲自动退房 | 无歌在播/暂停超过 **5 分钟**（`KOOK_MUSIC_VOICE_IDLE_LEAVE_SECS`，默认 300）→ 自动 `voice/leave` 并清空已下载的媒体缓存；**队列歌曲与正在播放的歌（放回队首）都保留**，下次打开直接在列表里继续拉取 |
| 失败兜底 | 某首歌取流失败（会员/无版权/风控）→ 页面提示原因 → 自动跳到队列下一首 |

## 架构速览

```
浏览器  https://music.example.com
  │  (Vue 3 静态页 + REST + WebSocket)
  ▼
nginx（HTTPS 终止，反代）
  │  http://<host>:8787
  ▼
kook-music（单个 Rust 进程，systemd 托管）
  ├─ Axum API + WebSocket（/api/v1/*, /ws）
  ├─ core 状态机（唯一的写入口，revision 乐观锁）
  ├─ 在线解析：B站 view+playurl、网易云 search/player/url、QQ musicu/smartbox
  ├─ 账号 Cookie：/var/lib/kook-music/cookies/{netease,qq}.json
  ├─ 媒体缓存：cache/media/（5GiB LRU）
  ├─ 音频引擎：FFmpeg → PCM 48k stereo → 增益 → libopus → RTP/UDP
  └─ KOOK：Gateway WebSocket 指令 + voice/join、keep-alive、leave、message/create
        │
        ▼ UDP/RTP（出站）
     KOOK 媒体服务器
```

细节见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## 技术栈

- 后端：Rust（edition 2021）+ Tokio + Axum 0.8 + Tower-HTTP + Serde + Reqwest(rustls) + tokio-tungstenite + SQLx(SQLite WAL) + opus(libopus)
- 前端：Vue 3 + TypeScript + Vite + Pinia + Tailwind CSS v4 + qrcode
- 运行时：FFmpeg（解码）、libopus（编码）、systemd、nginx（或 Caddy 等价反代）、SQLite
- 不依赖：Redis / Docker（服务本身）/ 云数据库 / 对象存储

## 仓库结构

```
backend/                Rust 服务
  Cargo.toml
  migrations/0001_init.sql
  src/
    main.rs             入口、路由、监听、优雅退出
    config.rs           环境变量配置
    state.rs            Snapshot / 共享状态 / 持久化
    core.rs             状态机（play/pause/skip/stop/queue…）
    api.rs              HTTP API
    ws.rs               WebSocket 广播
    engine.rs           音频引擎（supervisor + 推流任务 + keepalive）
    cache.rs            媒体缓存与 LRU 淘汰
    resolver.rs         B站/网易云/QQ 解析、搜索、取流
    accounts.rs         扫码登录 / Cookie 导入与管理
    kook.rs             KOOK Gateway、指令、语音 REST
    kook/panel.rs       KOOK 控制卡片（状态面板）
    kook/picker.rs      频道内「搜歌」候选选择
    db.rs               SQLite 初始化、迁移、快照读写
frontend/               Vue 3 网页台
desktop/                Windows 桌面遥控器（Go 启动器 + 内嵌页面，需自行配置服务器地址）
tests/                  隔离环境多端同步测试（sync.py / load_check.py）
deploy/                 systemd、nginx vhost 模板、vhost 补丁脚本、secrets.env.example
tools/                  部署与测试脚本（读取 .env.deploy 里的 HOST/KEY）
docs/                   本文档目录（panel/ 为 KOOK 卡片设计资料）
```

## 桌面端（可选）

- **推荐：原生版 `desktop-native/`**（Windows 10/11 x64，纯 Win32 单窗口，无 WebView/浏览器内核/运行库依赖）：单 exe 约 7MB，常驻内存约 30MB，空闲 CPU≈0；首启填一次服务器地址（或邀请链接），之后双击即用。**主窗口 420×760 固定尺寸**（搜索/点歌/队列/设置/引导都在这里；不可缩放、已禁用拖到屏幕边缘变成半屏/四分之一屏；拖到屏幕任一边缘会磁吸贴边）；点「迷你」缩成 **300×60 无边框圆角置顶迷你条**（封面/歌名/播放/下一首/展开，可拖进度条、滚轮调音量、右键菜单）；把迷你条拖到屏幕左/右最边上会缩成 **54×54 超小封面图标**；关闭默认收起到托盘。
- 预编译包见 [GitHub Releases](https://github.com/DaiYuannn/kook-voice-music/releases)：`CrabBro-Native-Win64-v0.5.0.zip`（未签名，SmartScreen 提示属正常）。
- 源码构建（Go 1.24+，仅标准库）：`cd desktop-native && go build -buildvcs=false -trimpath -ldflags="-H windowsgui -s -w" -o CrabBro.exe .`
- 旧版过渡包 `desktop/`（Go + Edge 应用窗口 + PiP）保留作兼容，不再推荐。

## 快速开始（开发）

前置：Rust stable、Node 20+、FFmpeg（带 libopus 编码器）、libopus 开发包。

```bash
# 后端
cd backend
cargo build --release
KOOK_BOT_TOKEN=... KOOK_VOICE_CHANNEL_ID=... \
  ./target/release/kook-music          # 默认监听 127.0.0.1:8787

# 前端
cd ../frontend
npm install
npm run build                          # 产物 frontend/dist
```

环境变量完整列表见 [docs/CONFIG.md](docs/CONFIG.md)；上线步骤见 [docs/DEPLOY.md](docs/DEPLOY.md)。

## 文档索引

| 文档 | 内容 |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 模块划分、状态机、音频链路、缓存、账号、KOOK 协议与设计取舍 |
| [docs/API.md](docs/API.md) | 全部 HTTP 接口、WebSocket 协议、KOOK 文本指令、错误结构 |
| [docs/CONFIG.md](docs/CONFIG.md) | 环境变量、目录、数据库表结构、RTP/Opus 参数 |
| [docs/DEPLOY.md](docs/DEPLOY.md) | 服务器准备、反向代理、TLS、systemd、发布脚本、回滚 |
| [docs/MAINTENANCE.md](docs/MAINTENANCE.md) | 日志、缓存、备份、排障（含平台风控说明）、接口失效时的修法 |
| [docs/SECURITY.md](docs/SECURITY.md) | 无鉴权模式的风险、Cookie 与凭证管理、不要提交的文件清单 |
| [docs/DESKTOP_PLAN.md](docs/DESKTOP_PLAN.md) | 桌面端方案与实现基线（原生 Go+Win32 单窗口，已落地） |
| [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md) | 网页/原生界面重构的性能硬约束、配色方向与验收清单（含 docs/ui-kit 参考包说明） |

## KOOK 指令

在机器人可见的文字频道发送（去掉 @ 后匹配）：

| 指令 | 说明 |
| --- | --- |
| `点歌 歌名` | 聚合搜索网易云/QQ音乐取第一条，空闲立即播放，否则入队 |
| `点歌 <B站链接/BV号>` | 解析 B 站视频仅取音频 |
| `队列` | 显示正在播放 + 待播前 8 首 |
| `切歌` / `下一首` / `跳过` | 切到下一首 |
| `暂停` / `继续` / `播放` / `停止` | 播放控制 |
| `音量 0-100` | 设置公共音量 |
| `帮助` | 指令说明 |

`KOOK_ADMIN_IDS` 留空时所有成员都可用控制类指令；设置后仅名单内用户可切歌/暂停/停止/调音量。

## 已知限制

- 所有音乐平台接口都是公开网页接口或反向解析，**非官方授权**；平台改版或风控会导致暂时不可用（排查方式见 MAINTENANCE）。
- 云服务器 IP 扫码登录常被风控：网易云返回 `8821`、QQ 音乐 `ptqrlogin` 返回 `403`。用「粘贴 Cookie」导入最稳。
- 无登录时网易云 `fee=1/4` 的 VIP 歌曲不可播（页面标 VIP）；QQ 音乐会员曲 `purl` 为空。登录后按账号权益播放。
- 单机器人同一时间只能加入一个语音房间、一路推流（KOOK 平台限制）。
- 已移除本地曲库与旧管理员登录；默认无鉴权（朋友共享），可选用 `KOOK_MUSIC_ACCESS_TOKEN` 给公网实例加访问口令。
- 无多租户、无计费、无限流（面向可信小圈子，详见 SECURITY）。

## 许可

MIT（见 [LICENSE](LICENSE)）。第三方接口、商标与内容版权归各自权利人所有。
