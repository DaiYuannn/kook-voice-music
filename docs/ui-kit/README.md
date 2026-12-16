# KOOK 音乐界面接入指南

未获取仓库源码。以下是独立示例，文件名、控件名和状态字段需要映射到现有项目。先解压，双击 web/preview.html 可离线演示，歌曲和按钮都是模拟数据。不要用演示页覆盖业务页面，也不要修改编译后的 EXE。

## 1　找修改点

在解压后的 kook-ui 目录运行以下命令，把路径换成项目源码根目录。需要 Python 3.8+。脚本只读，按关键词输出候选文件和行号，每类每文件最多十处，跳过常见依赖目录和超过 2 MB 的文件。结果需人工核对。

    python locate.py "D:\projects\kook-voice-music"

先看网页入口和桌面框架，再看刷新与列表。搜索不到时手动查找显示歌曲名称的模板或控件。改前单独建分支，分开提交样式和显示刷新修改，便于回退。

## 2　网页、Electron、WebView 等 HTML 界面

1. 把 web/music.css 放进原项目静态目录，原样式之后引入。若使用打包器，在渲染端入口 import './music.css'。若 EXE 加载同一网页，只改一次。若 EXE 内嵌独立资源，更新资源清单并按原流程重新打包。
2. 保留原节点、id、事件和权限判断，给播放器容器追加 km，歌曲区域追加 km-panel，歌名 km-title，艺人 km-meta，操作栏 km-controls，按钮 km-btn，播放按钮再加 km-primary。队列使用 km-list、km-row、km-name。参考 preview.html 的层级。仅用样式时到此即可。
3. 如果原代码高频重建整个播放器，在普通 DOM 页面引入 music.js，放在初始化脚本之前。按示例为五个独立显示节点添加 data-km 属性。title、artist、elapsed、total 必须是纯文本节点的容器，fill 是 km-track 内的 km-fill。现有可拖动滑块保留原逻辑，不把 fill 绑定到滑块。React/Vue 管理的节点只用 CSS，并在框架内按秒取整、按稳定队列项 ID 复用行，避免两套代码同时改 DOM。

    <link rel="stylesheet" href="./music.css">
    <script src="./music.js"></script>

在节点挂载后创建一次。用原状态回调替换旧的显示写入，保留请求、音频、进度拖动和队列操作。传完整快照，毫秒要除以 1000。

    const view = window.createKookView(document.querySelector('.km'));
    function renderFromState(s) {
      view.update({title:s.name, artist:s.artist,
                   position:s.positionMs/1000, duration:s.durationMs/1000});
    }
    // 页面卸载时先解除原渲染订阅，再调用 view.dispose()

进度只显示整秒。仅有进度变化时无需重建队列，队列有增删、重排或元数据变化才更新相应行。不要复制预览页计时器。隐藏页面时仅暂缓显示，保留音频和连接。移除播放器原有的大面积模糊和循环装饰动画，保留加载和错误反馈。

## 3　原生桌面端按实际框架选用

以下 Python 片段假设 desktop 内的文件已复制到窗口模块旁。所有控件操作在 GUI 主线程执行。不要替换工作线程、音频定时器或连接保活逻辑。

### Qt Widgets

在窗口初始化完成后应用一次 desktop/music.qss。样式按 objectName 匹配，请把 QSS 中的 kmPanel、kmTitle、kmArtist、kmPlay 改成原有对象名，避免更改原自动绑定。进度条适合纯显示用途。将 QSS 加入打包资源。C++ Qt 也可以用同一份 QSS。

    from pathlib import Path
    from display import Display
    css = Path(__file__).with_name('music.qss').read_text(encoding='utf8')
    panel.setStyleSheet(panel.styleSheet() + '\n' + css)
    bar.setRange(0, 1000)
    bar.setTextVisible(False)
    self.view = Display(title.setText, artist.setText, bar.setValue)

### Tkinter ttk

运行 python desktop/tk_music.py 可查看静态示例。现有窗口初始化时添加以下代码。系统主题可能忽略部分进度条颜色。该示例只适用于 ttk 控件。

    from tk_music import setup
    from display import Display
    setup(root)
    panel.configure(style='KM.TFrame')
    title.configure(style='Title.KM.TLabel')
    artist.configure(style='KM.TLabel')
    play.configure(style='KM.TButton')
    bar.configure(style='KM.Horizontal.TProgressbar', maximum=1000)
    self.view = Display(lambda s:title.configure(text=s),
                        lambda s:artist.configure(text=s),
                        lambda v:bar.configure(value=v))

两种 Python 窗口均在原有状态回调中执行以下一行。显示控件由这个实例独占写入，时间按秒传数值。

    self.view.update(song_name, artist_name, elapsed_seconds, duration_seconds)

若是 WPF、WinForms、Go 原生控件等，请仅参考配色和按值更新策略，勿引入 Python 或重写框架。背景 #10151e，面板 #192230，正文 #f3f7fc，次要信息 #a7b5c8，主按钮 #68e4c0 配 #082921 文字。

## 4　验证和回退

- node test_view.cjs 测试模拟节点的合并刷新、重复状态、隐藏恢复和卸载。
- 可选浏览器测试需要 Python Playwright 和 Chromium。在本目录运行 python check_web.py，检查四种宽度、上一首、下一首、暂停及重复写入。此测试只覆盖预览页。
- 在实际项目验证空队列、长歌名、未知时长、切歌、拖动、最小化恢复、窗口缩放和高 DPI。检查按钮事件只执行一次。
- 同机同队列对比改前改后各 60 秒的空闲、播放、最小化 CPU 和内存，网页 Performance 面板观察布局与绘制。未做真实项目性能测量。
- 如有问题，先撤销显示订阅改动并恢复原渲染函数，再撤销样式引入、控件样式和资源清单，按原方式构建。
