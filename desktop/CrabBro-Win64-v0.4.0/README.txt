蟹Bro 0.4 · KOOK 桌面遥控器
Windows 10/11 x64，推荐新版 Edge 或 Chrome。解压运行 CrabBro.exe。可右键发送快捷方式到桌面。
每人独立运行一份。**首次使用需指定服务器地址**（三选一）：
  1) 命令行：CrabBro.exe --server https://你的站点
  2) 环境变量：CRABBRO_SERVER=https://你的站点
  3) %APPDATA%\CrabBro\config.json 写入 {"server":"https://你的站点"}
未指定时会生成 CrabBro-config.txt 提示；也可在编译时用 -ldflags "-X main.defaultSite=https://你的站点" 写死默认值。
与网页共用队列，WebSocket 实时推送，在线不轮询状态，断开后自动重连并按需轮询。已同步只表示能读取点歌台，不代表机器人已经进频道。
搜歌或粘贴 B 站链接/BV 号，点「＋ 点歌」。空闲时请求开始播放。扬声器键静音/恢复，全频道生效。拖动进度、音量松手后提交。播放或切歌也影响所有人。
迷你打开悬浮条，右侧箭头展开。置顶使用浏览器文档画中画。保留原窗口，关闭浮窗即可还原。独占全屏游戏可能遮挡，建议无边框窗口模式。
关闭所有遥控器窗口后本机辅助进程约 3 分钟退出，不停止频道播放。若电脑休眠后失联请重新打开程序。
本程序未签名。无需管理员权限，无需输入机器人密钥或音乐平台 Cookie。若服务开启密码，只使用原点歌台密码。
部署配套服务端后，新版遥控器对同版本重复切歌只执行一次。旧版入口仍可能连跳。没有添加权限管理。Windows 实机及 KOOK 出声需联调。
源码基于 DaiYuannn/kook-voice-music 的 1324d5a 接口独立实现。desktop 目录下使用 Go 1.24.4 或更新版本编译
go build -buildvcs=false -trimpath -ldflags="-H windowsgui -s -w" -o CrabBro.exe .

测试与截图
KookRemote.png、Search.png 为 Chromium 400×650 模拟数据实拍，未连接真实语音。
运行离线集成测试需 Go 1.24+、Python 3.10+，进入 desktop 目录执行
python -m pip install playwright
python -m playwright install chromium
python test.py
测试临时编译本机版本，将服务指向本机模拟 API，使用两个浏览器上下文验证同步。仅在浏览器支持文档画中画时能完成置顶用例。

相同关键词的成功搜索结果仅在本机内存保留 60 秒，最多 12 项。未缓存 B 站解析令牌或登录凭据。第一次搜歌仍使用已有服务器接口。
