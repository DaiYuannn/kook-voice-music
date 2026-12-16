# 性能优化与开源化设计方案（已确认并实施）

> 决定：缓存默认开启 5 GiB；搜索留在服务器；加可选访问口令（默认关闭）；音频保持 20ms 逐包；桌面 EXE 走 GitHub Releases（源码已去硬编码，构建/发布见 README/CI）。  
> 已落地：CrabBro v0.4 服务端补丁合入；`/health` 纯内存 + `/stats`；`/assets/*` 强缓存；删除 legacy（library/auth/yt-dlp/argon2）；`KOOK_MUSIC_ACCESS_TOKEN制作完成后进行测试然后推到github`；缓存默认 5 GiB 且服务器已设 5 GiB。

目标：**服务器只做非它不可的事（KOOK 机器人、语音推流、公共队列状态、音源取流/转码、凭证保管）**；UI、渲染、交互、搜索缓存、封面/动画/悬浮窗全部放在客户端（网页/桌面 EXE）。开源优先、可自托管、零个人配置写死。

## 0. 基线判断（现状里真正的开销点）

| 位置               | 现状                                                                                | 代价                                                           | 处理方向                                                                                              |
| ---------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------- |
| 静态前端             | Rust `ServeDir` 每次请求走进程                                                           | 每资源一次 syscall + 用户态拷贝；仅首次加载                                  | 生产由反代（nginx/Caddy）直出并强缓存；Rust 保留兜底仅供开发/单进程自包含                                                     |
| `/api/v1/health` | 每次 `COUNT(*)` + `read_dir(cache)` + `SUM(size)`                                   | 监控/探活频繁时变成磁盘 IO + 锁竞争                                        | 改为纯内存快照；详细诊断移到 `/api/v1/stats`（低频）                                                                |
| 最近播放             | 前端每次 `revision` 变化都 `GET /history`                                                | 每次音量/排序/切歌都打一次 DB                                            | 快照加 `history_rev`（仅新歌开始 +1），客户端只在它变时拉一次；或把最近 5 首直接塞进快照（体积换请求）                                     |
| 状态广播             | 每次变更全量 Snapshot JSON                                                              | 多客户端 × 频繁变更                                                  | 已完成：`Arc<Change>` 预编码一次共享；再加合并窗口（见下）                                                              |
| 状态落库             | 每次 `update()` 都 `UPDATE playback_state`；队列整表重写                                    | 写放大                                                          | 采用 CrabBro 0.4 的队列增量写；音量/进度落库做 1–2s 去抖（内存立即生效，崩溃最多丢 2s 设置）                                        |
| 搜索/解析            | 每次请求实时调网易/QQ/B站                                                                   | 纯网络等待，不占 CPU；重复搜索浪费出口连接                                      | 客户端 60s/12 条缓存（v0.4 已有）；服务端不做缓存（省内存），或仅进程内 LRU 32 条（可选）                                           |
| 媒体缓存             | 10 GiB LRU，播一次下载一次                                                                | 磁盘写 + 占空间；重复播放省网络                                            | 保持；空闲离房即 `purge_all`；`CACHE_MAX_BYTES=0` 可完全关闭缓存换最小磁盘写入                                           |
| 音频引擎             | FFmpeg 解码 + libopus 32k + 20ms tick                                               | 唯一持续 CPU 消耗（实测 50s 音频累计 CPU ~0.44s，已很低）；FFmpeg 进程内存 ~30–60MB | 保留；微调：`-threads 1`、`-nostats`、opus complexity 5→3 可选、发送循环 5×20ms 合批减少定时器唤醒（可选）                    |
| 空闲后台             | 空闲 30s 自动离房（已实现）；keepalive 45s；idle_loop 5s tick；WS 心跳 20s/客户端                    | 几乎为 0；仍有固定唤醒                                                 | idle 计时改 `sleep_until(deadline)`（0 轮询）；离房后 keepalive 自动停；心跳保留（保活+断线检测）                            |
| 历史遗留             | `library.rs` 启动扫描本地目录、`/library/rescan`、`users/auth`（argon2）、`yt-dlp` 配置、本地曲目播放分支 | 启动 IO、死代码、依赖体积、文档负担                                          | **删除**（UI 已下线）：本地曲库、auth 路由/legacy 管理员、yt-dlp 字段；旧表保留在库里不读即可；依赖去掉 argon2/rand 仅保留 random_token 所需 |

## 1. 职责切分（Thin Server / Fat Client）

| 职责                                               | 放哪                      | 说明                                         |
| ------------------------------------------------ | ----------------------- | ------------------------------------------ |
| KOOK Gateway / 指令 / 卡片                           | 服务器                     | 需要 Bot Token 与 7×24 在线                     |
| 语音 RTP 推流（解码+Opus+RTP）                           | 服务器                     | KOOK 只接受 Bot 的 UDP 源端口，无法下放                |
| 公共队列 / 当前状态 / revision 仲裁                        | 服务器（SQLite）             | 单一事实源；客户端只发意图，不各自改状态                       |
| 搜索 / 解析 / 取流 / 下载缓存                              | 服务器                     | 统一 UA/Cookie/IP；客户端直连会遇 CORS（网页）与平台风控差异    |
| 音乐账号 Cookie、登录                                   | 服务器                     | 不向客户端分发；开源部署者各自登录                          |
| 静态前端                                             | 反代（生产）                  | 首屏一次拉取，之后 `index.html` no-cache、assets 强缓存 |
| WebSocket 状态推送                                   | 服务器 → 各客户端              | 预编码一次共享；20s 心跳；无变更不推送                      |
| 界面渲染、输入、拖拽、进度插值、封面加载、搜索缓存、动画、悬浮窗、全局快捷键、本地收藏/历史视图 | 客户端（浏览器 / 桌面 EXE）       | 全部本机 CPU/GPU；服务器不接触                        |
| 封面图片                                             | 客户端直连平台 CDN             | 服务器不代理图片（KOOK 卡片里的图由 KOOK 服务器去拉 CDN）       |
| 进度显示                                             | 客户端本地按 `server_time` 插值 | 服务器不周期写 position（目前暂停/seek 才写）             |

## 2. 协议层优化

1. **单一事实源**：WS `hello/state` 只带完整快照（体积：空队列 < 1KB，50 首队列约 10–15KB）。合并窗口：`volume/seek/排序` 这类高频操作在服务端广播前 100–300ms 去抖（内存态即时生效，落库与广播合并为一次），单次用户操作不变。
2. **`history_rev`**：快照增加 `history_rev`（仅新曲开始 +1）。客户端只在 `history_rev` 变化时 `GET /history`，把 N 次状态变化 → 1 次 DB 读。
3. **心跳**：保持 20s WS heartbeat；客户端 55s 无帧重连；**不再提供任何轮询**（v0.4 已把 idle 轮询清零）。
4. **版本化写入**：保留 `X-Player-Revision` 乐观锁（CrabBro 0.4 方案）——并发安全且不引入锁服务。
5. **错误最小化**：`/health` 纯内存；`/api/v1/stats` 才返回 cache/DB 统计（调用方：运维）。
6. **HTTP 缓存策略**：`index.html` `no-cache`；`/assets/*`（带 hash）`public, max-age=31536000, immutable`；API 一律 `no-store`。

## 3. 服务器运行时资源目标

| 场景              | 目标                                                                                            |
| --------------- | --------------------------------------------------------------------------------------------- |
| 空闲（0 客户端，未在语音）  | CPU ≈ 0（无定时器轮询）、RSS < 15 MB、0 写入                                                              |
| 空闲（WS 客户端在线）    | 每 20s 每客户端 1 个 `<1KB` 心跳；0 HTTP、0 写库                                                          |
| 空闲（留在语音 ≤30s）   | 仅 30s 到期一次 `voice/leave` + 清缓存；期间不发包                                                          |
| 播放中（1 路 32kbps） | 进程组 CPU ≤ 单核 3%（FFmpeg 解码 + Opus + 50 包/秒）；RSS（含 FFmpeg）< 80 MB；写库仅：开播 1 次、暂停/seek 1 次、结束 1 次 |
| 10 个客户端在线       | 每次状态变化只序列化 1 次；每客户端一次 send（~几十 KB/s 峰值）                                                       |
| 队列 100 首增删改     | 单次事务；写行数与变化量成正比（v0.4 增量写）                                                                     |

度量方式：`systemctl show kook-music -p CPUUsageNSec -p MemoryCurrent`、`/proc/<pid>/stat` 采样、`voluntary_ctxt_switches`（唤醒次数）、`strace -c`、`systemd-cgtop`；场景脚本用现有 `tests/sync.py` 思路（隔离 fixture，不碰线上库）。

## 4. 客户端侧（网页 + EXE）

- 所有重活本机：渲染、搜索输入去抖（300ms）、结果缓存（60s / 12 条，v0.4 已有）、封面直连 CDN、进度本地插值、拖拽/悬浮窗/画中画/置顶/快捷键。
- 桌面 EXE：保留 Go 启动器 + 本地回环反代（127.0.0.1 随机端口 + 随机前缀 + CSP/Origin 校验）——本机开销可忽略；**去掉写死的个人站点地址**，改为：
  - 启动参数 `--server <url>` / 环境变量 / 首次运行弹窗输入；
  - 保存到 `%APPDATA%\CrabBro\config.json`（仅服务器地址，不存 Cookie/密钥）；
  - 默认值留空并提示，不在开源代码里出现任何个人域名。
- EXE 不打包浏览器内核（用系统 Edge/Chrome），安装包 ~6MB；提供 GitHub Releases 构建（可选签名）。
- 客户端只发意图（REST）+ 读推送（WS），不做业务判断；重连后以 `hello` 快照为准。

## 5. 开源化整理

1. **去除个人/部署痕迹**：桌面默认服务器地址、文档里的真实域名、`private/` 目录（保持 gitignore）、docs 示例域名统一 `music.example.com`。
2. **代码清理**：删除 `library.rs`、`auth/*`、`yt-dlp`、`users`/`library` 前端残留；`Cargo.toml` 去 argon2 等无用依赖；`backend` 保持单二进制。
3. **配置即文档**：`deploy/secrets.env.example`（全部可选项 + 默认值）、`koom-music.service`、Caddyfile / nginx 片段、`docker-compose`（可选，不强制）。
4. **桌面端开源**：`desktop/` 纳入仓库（Go 单文件 + 嵌入式 HTML），提供 `go build` 说明与 Windows 交叉编译脚本；不提交编译出的 exe。
5. **文档**：README（功能矩阵 / 5 分钟自托管 / 截图）、ARCHITECTURE、API、CONFIG、DEPLOY、MAINTENANCE、SECURITY、PERF（含实测数字），中文为主可加英文摘要。
6. **许可证/合规**：MIT 保留；README 写明非官方接口、仅供自用学习、Cookie 只在部署者自己的服务器。
7. **可选安全开关**（默认关闭，不影响朋友共享）：`KOOK_MUSIC_ACCESS_TOKEN`（首次打开输入一次，存在 localStorage，REST/WS 都带；反代也可做 Basic Auth）。仅为开源部署者兜底，不引入账号体系。

## 6. 实施阶段（建议顺序）

| 阶段 | 内容                                                                                                                                    | 收益                       | 风险                  |
| -- | ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------ | ------------------- |
| P0 | 合入 CrabBro 0.4（并发版本锁、WS 心跳/预编码、增量落库、卡片/搜歌、桌面包）并在测试频道验收                                                                                | 体验 + 并发正确性 + 已去掉主要轮询     | 需真实 KOOK/Windows 联调 |
| P1 | 静态前端交给反代；`/health` 纯内存 + `/stats`；`history_rev` 取代 revision 触发拉历史；服务端写库去抖（音量/进度 1–2s）                                                 | 数据库/IO 读写显著下降；Rust 零静态流量 | 低                   |
| P2 | 删除 legacy（library/auth/yt-dlp/argon2）；idle 计时改 deadline sleep；FFmpeg `-threads 1 -nostats`、Opus complexity 可配（默认 3–5）、发送 100ms 合批（可选） | 启动更快、体积更小、唤醒更少           | 低；删代码需回归播放/点歌       |
| P3 | 客户端重构（网页 Spotify 风格、EXE 设置页/服务器地址可配、本地收藏/历史、快捷键）                                                                                      | 全部本机性能，服务器 0 增量          | 前端工作量大，可后做          |
| P4 | 开源发布：清理/模板/CI（Rust test+build、前端 build、Go build）/Releases/文档数字复测                                                                      | 可分发自托管                   | 需再跑一次 SECURITY 自检   |

## 7. 待拍板

1. 缓存策略（已定）：保留「5 GiB LRU + 空闲清空」；`CACHE_MAX_BYTES=0` 作为极限省磁盘模式。
2. 搜索放服务器（网页/桌面统一、能用服务器 Cookie）还是桌面 EXE 直连平台（更省服务器出口，但网页仍需服务器、两套逻辑）？建议：**保持服务器统一**（开销本来就是几个 HTTP 往返）。
3. 开源是否加可选访问口令（`KOOK_MUSIC_ACCESS_TOKEN`，默认关闭）？建议加，成本几乎为零。
4. 音频发送 20ms 逐包（现有）是否保持？100ms 合批能再省一点定时器开销，但极端网络下抖动略增，建议保持 20ms、不做。
5. 桌面 EXE 是否随 GitHub Releases 发布（未签名，SmartScreen 提示）？建议发，并在 README 说明自编译方式。
