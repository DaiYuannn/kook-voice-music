# 安全说明

## 1. 设计前提（重要）

本项目默认是**「朋友共享」的无鉴权模式**：任何能打开你的站点的人都可以点歌、切歌、调音量、清空队列，也能调用 `/api/v1/accounts/*` 触发扫码、导入 Cookie。这适合 10 人以内、地址不完全公开的小圈子。

如果你准备把站点开到公网，至少做下面之一：

- 在反向代理层加访问控制：Cloudflare Access、nginx `auth_basic`、IP 白名单、或只放行内网/Tailnet；
- 或者设置 `KOOK_MUSIC_ACCESS_TOKEN=<口令>` 开启访问口令：除 `/api/v1/health` 外的 API 与 `/ws` 都需要口令（网页首次打开会弹输入框）；改动后重启服务。桌面端如需口令请使用网页或自行在 Go 代理里加 `X-Access-Token`。
- 给 `/api` 加限流（例如在 nginx 层 `limit_req_zone`），防止有人刷接口/刷缓存磁盘。

其它暴露面：

- `/ws` 无鉴权，只读推送（快照），不接收命令，风险低；但会持续占用连接，注意 `LimitNOFILE`。
- `POST /api/v1/cache/evict` 可清空缓存与磁盘文件（仅限缓存目录内），无鉴权时任何人都能触发重新下载，浪费带宽。
- `/api/v1/accounts/*/cookie` 写入的 Cookie 只被服务器使用；接口不回显 Cookie 内容。
- 开启 `KOOK_MUSIC_ACCESS_TOKEN` 后，`/api/v1/health`（纯状态）仍免口令；`/api/v1/stats` 需要口令。

## 2. 凭证与数据在服务器上的存放

| 文件 | 权限 | 说明 |
| --- | --- | --- |
| `/etc/kook-music/secrets.env` | root:kookmusic 640 | KOOK Bot Token、频道/服务器 id、管理员 id 等 |
| `/var/lib/kook-music/cookies/*.json` | kookmusic 600（目录 700） | 网易云 / QQ 音乐登录 Cookie |
| `/var/lib/kook-music/music.db` | kookmusic 644 | 队列、历史、缓存索引（不含 Token） |
| `/etc/systemd/system/kook-music.service` | 644 | 不含密钥 |

- 日志不打印 Token / Cookie；`/api/v1/accounts` 只返回昵称/uin/是否登录。
- 服务器被入侵 = Cookie 泄露：到对应平台「退出所有设备」改密，再删 `cookies/*.json`、重置 KOOK Bot Token。

## 3. 千万不要提交到 GitHub 的内容

仓库根的 `.gitignore` 已拦截下列路径/文件名；**首次 `git add` 前请 `git status` 确认**。

| 路径 | 为什么不能公开 |
| --- | --- |
| `private/`（含 `certs/`、内网方案文档、运维盘点） | `private/certs/music/server.key` 是 TLS 私钥；其余文档含真实公网 IP、服务器用途、内部端口、其它在跑业务名、证书序列号与到期时间等内网拓扑 |
| `.workbuddy/`、`*.log` | 开发过程记忆/日志，通常含 Token、密码、服务器地址、排查细节 |
| `.env.deploy`、`.env`、`secrets.env` | 含部署目标主机、SSH 私钥路径、Bot Token 等 |
| `*.pem` / `*.key` / `*.crt` / `*.p12` | 任何证书私钥、签发的证书文件 |
| `frontend/dist/`、`node_modules/`、`backend/target/` | 构建产物与依赖，无必要且体积大；`dist` 里虽只有公开代码但不随源码提交 |
| `music/`、`media/`、`cookies/`、`*.db` | 本地音频（版权）、下载缓存、登录 Cookie、SQLite 运行数据 |
| 截图（KOOK 后台含 Token 的截图、证书控制台截图等） | 图片不在仓库也会被 `git add .` 进来；**不要放进项目目录**；KOOK 后台截图里的 Token 应视为已泄露并重置 |
| 任何真实域名 + IP + 端口组合的配置/脚本 | 本仓库已把 `tools/*.sh`、`deploy/music.vhost.conf` 改为环境变量/占位符（`music.example.com`、`.env.deploy` 忽略），不要又把真实值写回去 |

**历史提交也算公开**：一旦提交过，删除文件不够，需用 `git filter-repo` 清理并强制推送（可能需要找 GitHub 支持）。最稳妥是：新仓库第一次推送就走干净目录。

**首次推送前自检命令：**

```bash
git init && git add .
git status --short                         # 逐行确认只有源码/文档/模板
git ls-files | grep -Ei 'private/|\.workbuddy|\.env|\.pem$|\.key$|\.crt$|cookie|\.db$|node_modules|dist/|target/'
# 期望无输出
grep -rEI --exclude-dir={node_modules,dist,target,.git} \
  '(BEGIN .*PRIVATE KEY|KOOK_BOT_TOKEN=.+|MUSIC_U=[A-Za-z0-9]|你的真实域名)' .  # 期望无输出
```

> `git log -p | grep` 检查历史：若你已误提交，先不要 push，清历史或用新目录重来。

如果 Token/私钥已经发到过聊天、截图或临时文件：**视为泄露**——KOOK 开发者中心重置 Bot Token；重新申请/替换 TLS 证书；音乐账号退出全部设备重新登录（让旧 Cookie 失效）。

## 4. 第三方接口与合规提醒

- 项目调用的网易云 / QQ 音乐 / B 站接口均为**公开网页接口或非官方逆向出的公开 API**，没有官方授权，可能违反平台用户协议并在平台改版后失效。仓库里只使用了「搜索 / 获取元数据 / 获取可播流」与用户自行登录产生的 Cookie，不包含绕过付费/DRM 的实现。
- 公开仓库建议在 README 保留免责声明（仅学习/自用、不提供内容分发、版权归原作者）。
- 仓库内的代码是 MIT；但平台商标、接口、曲目版权不属于本项目。
- 若你在仓库里放示例 Cookie/Token，请务必替换成占位符；本文档与 README 中所有域名、IP 都是示例。
- 不要将本服务部署为面向公众的收费点歌/刷歌服务。
