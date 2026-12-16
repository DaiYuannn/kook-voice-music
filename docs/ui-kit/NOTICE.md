# 说明：外部 UI 参考包（docs/ui-kit）

本目录来自外部提供的 kook-ui.zip（通用示例），**不是本项目技术栈，也未做适配**：
- `web/preview.html` + `music.js` 是伪 DOM 预览与极简按值写入器；本项目网页是 Vue 3，不需要引入。
- `desktop/music.qss`、`tk_music.py`、`display.py` 是 Qt/Tkinter 示例；本项目桌面端是纯 Go+Win32 自绘单窗口（`desktop-native/`），不适用，仅保留配色参考。
- `locate.py` 是只读定位脚本，可跑但无需运行。

**实际采纳的规则**（详见 docs/UI_GUIDELINES.md）：
1. 按值/按脏区更新，不整页重建；
2. 播放进度按整秒更新，且只在播放中 + 可见时保留定时器（原生已实现 1s + 隐藏/最小化停表；网页已实现播放+可见才计时）；
3. 去掉高开销模糊/循环动画/进度条 width 过渡（已移除网页 header 的 backdrop-blur 与进度条 transition）；
4. 隐藏页面/最小化暂停刷新；
5. 配色可参考（#10151e/#192230/#68e4c0）但以当前深绿主题为准。
