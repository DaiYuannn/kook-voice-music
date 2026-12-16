# 界面重构约束（性能优先 · 给后续 UI 重构使用）

> 适用：网页端（frontend/ Vue 3）与原生桌面端（desktop-native/ Go + Win32）。
> 参考素材：`docs/ui-kit/`（来自外部的通用 UI 示例包，含 CSS/伪 DOM 刷新器/Qt QSS/Tk 示例；**不是本项目技术栈**，只取配色与"按值更新/可见才刷新"策略，禁止直接拿 preview.html 当业务页面，也不要引入 Qt/Tk/Python）。

## 1. 硬约束（不允许回退）

### 原生桌面端 `desktop-native/`（纯 Win32 单窗口，无 WebView）
| 约束 | 说明 |
| --- | --- |
| 单窗口 | 主界面 420×760 ↔ 迷你条 380×98 是同一个 HWND 改尺寸 + 置顶；不开第二个窗口/PiP/托盘浮窗 |
| 唯一原生控件 | 只允许 1 个 `EDIT`（搜索/服务器/口令共用）保证中文 IME 与粘贴；其余全部 GDI 自绘 |
| 绘制 | 双缓冲内存 DC + 仅按脏区 BitBlt；`WM_ERASEBKGND` 返回 1；`WM_PAINT` 先整帧重绘到内存再拷脏区 |
| 定时器 | 进度只按整秒（1000ms）刷新；**只在 播放中 且 窗口可见未最小化** 时存在；隐藏到托盘/最小化/暂停时零定时器、零重绘（`invalidate()` 见 `app.go::uiActive`） |
| 协议 | HTTP `/api/v1/*` + 手写 WS（`api.go`）；必须带 `X-Player-Revision`、`X-Access-Token`、`?token=`；断线指数退避；空闲不轮询 |
| 封面 | 直连平台 CDN（按域名带 Referer），`image/jpeg|png` 解码后 DIB 内存缓存 ≤24 张；不落盘、不进服务器 |
| 分层 | 协议/WS 只改 `api.go`；状态与动作 `app.go`；绘制/命中区 `ui.go`；鼠标/滚轮/托盘/输入框同步 `interact.go`；窗口与消息 `main.go`/`win32.go` |
| 性能红线 | 常驻 WorkingSet ≤ 40MB；空闲 CPU ≈0；播放时仅 1 次/秒局部脏区重绘；启动显示 <0.2s |

### 网页端 `frontend/`
| 约束 | 说明 |
| --- | --- |
| 无轮询 | 正常在线只靠 WS 推送；断线兜底指数退避 1s→30s，页面隐藏时暂停（`store.ts`） |
| 无高开销特效 | 禁止 `backdrop-filter/blur`、持续装饰动画、循环 `requestAnimationFrame`；进度条不要用 width/height 过渡动画（布局） |
| 定时器 | 进度定时器只在「播放中 且 `document.hidden=false`」存在（`PlayerCard.vue::syncTimer`），暂停/隐藏即清 |
| 更新粒度 | Vue 响应式按值更新；只在当前曲变化时拉 `/history`（`changedSong` → 250ms 去抖）；搜索本机缓存 60s/12 条 |
| 图片 | 封面直连 CDN，`loading="lazy" decoding="async"`（列表重构时保持）；服务器不代理图片 |
| 体积 | 保持单页 + 哈希静态产物（当前 ~140KB JS / 32KB CSS，gzip 约 55/7KB）；新增依赖需说明理由 |

## 2. 视觉方向（可参考 ui-kit 配色，不强制）

- 深色双表面（2026-12-16 已统一为薄荷 accents）：网页 背景 `#0b1117` / 卡片 `#111a22` / 描边 `white/5` / 强调 `emerald-400→teal-200`；原生 背景 `#0c1218` / 卡片 `#121b23` / 强调 `#5ee6c0`（`ui.go` 顶部常量）。
- 主操作只保留一个强调色按钮；其余 ghost/border；系统字体（`Microsoft YaHei UI` / `system-ui`）。
- 信息层级：状态条 → 当前播放（封面/标题/控制/进度/音量）→ 搜索 → 列表（搜索结果 / 队列切换）；设置放覆盖层/抽屉，不常驻占位。

## 3. 重构验收清单

1. 原生：启动窗口 <0.2s 显示、首帧完整不空白；点「迷你」→ 380×98 置顶、展开还原 420×760；隐藏到托盘再唤起首帧正常；最小化/托盘/暂停时定时器为 0（任务管理器 CPU 0）。
2. 原生内存 ≤40MB（当前约 32MB，含 Go 运行时）；网页空队列/长标题/未知时长/拖动 seek/滚轮均正常。
3. 网页隐藏标签页后无定时器/请求；恢复时进度立即对齐；断线后请求间隔按 1/2/4…30s。
4. 任何新增功能：不改服务端口/字段；不新增常驻进程/轮询/WebView；新依赖需要说明体积/内存代价。
5. 构建：`cd desktop-native && go build -buildvcs=false -trimpath -ldflags="-H windowsgui -s -w" -o CrabBro.exe .`；`cd frontend && npm run build`；`go vet` 仅允许 syscall 指针常规提示。
