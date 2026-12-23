package main

import (
	"bytes"
	"encoding/json"
	"image"
	_ "image/jpeg"
	_ "image/png"
	"io"
	"net/http"
	"strings"
	"sync"
	"time"
	"unsafe"
)

type Hit struct {
	Rect   RECT
	Action string
	Arg    int
}

type coverArt struct {
	W, H int
	Px   []byte // BGRA
}

type searchEntry struct {
	Exp   time.Time
	Items []ResultItem
}

type App struct {
	hwnd  uintptr
	hEdit uintptr
	hInst uintptr
	dpi   int32

	cfg Config
	cli *Client

	st         State
	skew       int64 // server_time_ms - local now
	wsStatus   string
	needToken  bool
	onboarding bool
	stage      string // "server" | "token"
	onboardCancel bool
	onboardErr    string
	onboardBusy   bool
	pendingServer string
	settingsOpen  bool
	mode          string // "main" | "compact" | "dock"
	mainW, mainH  int32
	lastDpi       int32
	sizeReady     bool

	results      []ResultItem
	resultsErr   string
	searching    bool
	tab          string // "search" | "queue"
	scroll       int
	toastText    string
	toastUntil   time.Time
	hits         []Hit
	hover        string
	seekRect     RECT
	volRect      RECT
	listRect     RECT
	editRect     RECT
	dragKind     string
	dragPreview  int64 // -1 = 无
	dragVol      int   // -1 = 无
	editMode     string
	editVisible  bool
	editCue      string
	editShown    bool
	editCueShown string
	lastEditRect RECT
	editFontDpi  int32
	progressRect RECT

	fonts map[string]uintptr
	editBrush uintptr

	coverCache map[string]*coverArt
	coverBusy  map[string]bool
	coverBad   map[string]bool
	searchMap  map[string]searchEntry

	pending []func()
	mu      sync.Mutex

	timerOn    bool
	needFull   bool
	handCursor uintptr
	arrowCursor uintptr
	trayAdded  bool
	trayBalloon bool
	hIcon      uintptr
	oldEditProc uintptr
	quitting   bool
	hk1, hk2   bool

	memDC  uintptr
	memBmp uintptr
	memW   int32
	memH   int32

	// Windows 集成
	taskbar   uintptr
	iconAppBig, iconAppSmall uintptr
	iconPlayIco, iconPauseIco, iconPrevIco, iconNextIco uintptr
	trayTip   string
	winTitle  string
	autoStart bool
	smtcObj, smtcUpdater, smtcMusic uintptr
	// 媒体键
	mkPrev, mkPlay, mkNext bool
	// 停靠托盘图标（超小图标模式）
	dockDrag  bool
	dockMoved bool
	dockOffX  int32
	dockOffY  int32
	// 主窗口拖动时的光标方向跟踪（用于磁吸：朝边缘移动才吸，反向移动立即脱离）
	mainMoveTrack bool
	mainMoveLastX int32
	mainMoveLastY int32
	// 迷你条/弹窗拖动
	winDrag      bool
	winDragMoved bool
	winDragOffX  int32
	winDragOffY  int32
	winDragStartX int32
	winDragStartY int32
	// 滚轮调音量提示
	volFlash      int
	volFlashUntil time.Time
	// 打开设置/引导前迷你条的位置（关闭后恢复）
	compactBeforeOverlay RECT
	hasCompactOverlayPos bool
	// 歌词（按当前曲目抓取）
	lyrics    []lyricLine
	lyricsKey string
	// 手机扫码分享页
	shareOpen    bool
	shareBusy    bool
	shareErr     string
	shareURL     string
	shareExpires int64
	// 音效设置（桌面端仅提供预设切换/响度开关）
	audioPreset    string
	audioNormalize bool
	audioLoaded    bool
}

var gApp *App
var gWndProc = gWndProcInit()

func gWndProcInit() uintptr { return 0 }

func nowMs() int64 { return time.Now().UnixMilli() }

// goSafe：后台 goroutine 统一兜底 recover，任何异常都不能拖垮整个进程。
func (a *App) goSafe(fn func()) {
	go func() {
		defer func() { _ = recover() }()
		fn()
	}()
}

func (a *App) post(fn func()) {
	a.mu.Lock()
	a.pending = append(a.pending, fn)
	a.mu.Unlock()
	if a.hwnd != 0 {
		pPostMessageW.Call(a.hwnd, wmAppNet, 0, 0)
	}
}

func (a *App) drain() {
	a.mu.Lock()
	list := a.pending
	a.pending = nil
	a.mu.Unlock()
	for _, fn := range list {
		fn()
	}
}

func (a *App) invalidate() {
	if a.hwnd == 0 {
		return
	}
	// 隐藏到托盘/最小化时不触发无意义重绘；恢复显示时由 onShownOrRestored 全量补一帧
	if !a.uiActive() {
		a.needFull = true
		return
	}
	pInvalidateRect.Call(a.hwnd, 0, 0)
}

func (a *App) toast(text string) {
	a.toastText = text
	a.toastUntil = time.Now().Add(2600 * time.Millisecond)
	a.invalidate()
	// 到时自动清掉（单次定时器 id=2）
	pSetTimer.Call(a.hwnd, 2, 2700, 0)
}

func (a *App) applyState(s *State) {
	if s == nil {
		return
	}
	if a.st.Revision > 0 && s.Revision < a.st.Revision {
		return // 旧快照丢弃
	}
	prev := a.st
	a.st = *s
	if s.ServerTimeMs > 0 {
		a.skew = s.ServerTimeMs - nowMs()
	}
	if s.Notice != nil && *s.Notice != "" {
		if prev.Notice == nil || *prev.Notice != *s.Notice {
			a.toast(*s.Notice)
		}
	}
	// 定时刷新进度条：仅「播放中 且 窗口可见未最小化」才走每秒一次定时器
	a.updateTimer()
	if s.Current != nil && s.Current.CoverURL != nil && *s.Current.CoverURL != "" {
		a.ensureCover(*s.Current.CoverURL)
	}
	lk := ""
	if s.Current != nil && s.Current.SourceID != nil {
		lk = s.Current.Source + ":" + *s.Current.SourceID
	}
	if lk != a.lyricsKey {
		a.lyrics = nil
		a.lyricsKey = lk
		if lk != "" && a.cli != nil && s.Current != nil && s.Current.SourceID != nil {
			a.cli.fetchLyrics(s.Current.Source, *s.Current.SourceID)
		}
	}
	// Windows 原生集成（都自带空值守卫，失败静默）
	a.updateSMTC()
	a.updateTaskbarButtons()
	a.updateTaskbarProgress()
	a.updateTrayTipFor(s)
	a.invalidate()
}

// uiActive：窗口可见且未最小化（否则不重绘、停进度定时器）
func (a *App) uiActive() bool {
	if a.hwnd == 0 {
		return false
	}
	if v, _, _ := pIsWindowVisible.Call(a.hwnd); v == 0 {
		return false
	}
	if ic, _, _ := pIsIconic.Call(a.hwnd); ic != 0 {
		return false
	}
	return true
}

// updateTimer：按整秒（1000ms）刷新进度；不在播放 / 隐藏到托盘 / 最小化时零定时器。
func (a *App) updateTimer() {
	want := a.hwnd != 0 && a.st.Current != nil && !a.st.Paused && a.uiActive()
	if want && !a.timerOn {
		pSetTimer.Call(a.hwnd, 1, 1000, 0)
		a.timerOn = true
	} else if !want && a.timerOn {
		pKillTimer.Call(a.hwnd, 1)
		a.timerOn = false
	}
}

func (a *App) onShownOrRestored() {
	a.updateTimer()
	a.needFull = false
	if a.hwnd != 0 {
		pInvalidateRect.Call(a.hwnd, 0, 0)
	}
}

func (a *App) serverNow() int64 { return nowMs() + a.skew }

func (a *App) positionMs() int64 {
	s := &a.st
	if s.Current == nil {
		return 0
	}
	if s.Paused {
		return s.PositionMs
	}
	start := s.Current.StartedAtMs
	if s.StartedAtMs != nil {
		start = *s.StartedAtMs
	}
	pos := s.PositionMs + (a.serverNow() - start)
	if pos < 0 {
		pos = 0
	}
	return pos
}

// currentLyric 返回当前播放进度对应的歌词行；无歌词返回空串。
func (a *App) currentLyric() string {
	if len(a.lyrics) == 0 || a.st.Current == nil {
		return ""
	}
	pos := a.positionMs()
	txt := ""
	for _, l := range a.lyrics {
		if l.T <= pos {
			txt = l.Text
		} else {
			break
		}
	}
	return txt
}

// audioPresetList 与服务端 dsp::PRESETS 对应
var audioPresetList = []struct{ id, name string }{
	{"flat", "原声"}, {"pop", "流行"}, {"rock", "摇滚"}, {"vocal", "人声"},
	{"bass", "重低音"}, {"live", "现场"}, {"electronic", "电子"},
}

func (a *App) audioPresetName() string {
	for _, p := range audioPresetList {
		if p.id == a.audioPreset {
			return p.name
		}
	}
	return "原声"
}

// ---------------- 最近播放（搜索结果缓存） ----------------

func (a *App) cacheSearch(q string, items []ResultItem) {
	if len(items) == 0 || time.Now().After(time.Time{}) {
		return
	}
	if len(a.searchMap) >= 12 {
		for k := range a.searchMap {
			if k != q {
				delete(a.searchMap, k)
				break
			}
		}
	}
	a.searchMap[q] = searchEntry{Exp: time.Now().Add(60 * time.Second), Items: items}
}

func (a *App) cachedSearch(q string) ([]ResultItem, bool) {
	e, ok := a.searchMap[q]
	if !ok || time.Now().After(e.Exp) {
		return nil, false
	}
	return e.Items, true
}

// ---------------- 封面异步加载 ----------------

func (a *App) ensureCover(urlStr string) {
	if urlStr == "" || !strings.HasPrefix(urlStr, "http") {
		return
	}
	if _, ok := a.coverCache[urlStr]; ok {
		return
	}
	if a.coverBusy[urlStr] || a.coverBad[urlStr] {
		return
	}
	a.coverBusy[urlStr] = true
	a.goSafe(func() {
		hc := &http.Client{Timeout: 8 * time.Second}
		req, err := http.NewRequest("GET", urlStr, nil)
		if err == nil {
			req.Header.Set("User-Agent", "Mozilla/5.0 CrabBro-Native")
			switch {
			case strings.Contains(urlStr, "hdslb.com") || strings.Contains(urlStr, "bilibili"):
				req.Header.Set("Referer", "https://www.bilibili.com/")
			case strings.Contains(urlStr, "qq.com"):
				req.Header.Set("Referer", "https://y.qq.com/")
			case strings.Contains(urlStr, "126.net") || strings.Contains(urlStr, "163.com"):
				req.Header.Set("Referer", "https://music.163.com/")
			}
			var resp *http.Response
			resp, err = hc.Do(req)
			if err == nil {
				defer resp.Body.Close()
				if resp.StatusCode == 200 {
					data, e2 := io.ReadAll(io.LimitReader(resp.Body, 2<<20))
					if e2 == nil {
						if img, _, e3 := image.Decode(bytes.NewReader(data)); e3 == nil {
							art := toBGRA(img)
							a.post(func() {
								delete(a.coverBusy, urlStr)
								if len(a.coverCache) >= 24 {
									for k := range a.coverCache {
										delete(a.coverCache, k)
										break
									}
								}
								a.coverCache[urlStr] = art
								a.invalidate()
							})
							return
						}
					}
				}
			}
		}
		a.post(func() {
			delete(a.coverBusy, urlStr)
			a.coverBad[urlStr] = true
		})
	})
}

func toBGRA(img image.Image) *coverArt {
	b := img.Bounds()
	w, h := b.Dx(), b.Dy()
	if w <= 0 || h <= 0 {
		return nil
	}
	// 限到 256px 内，省内存
	if w > 256 || h > 256 {
		nw, nh := 256, 256*h/w
		if nh > 256 {
			nh = 256
			nw = 256 * w / h
		}
		dst := image.NewRGBA(image.Rect(0, 0, nw, nh))
		// 最近邻缩放（封面很小，够用且省 CPU）
		for y := 0; y < nh; y++ {
			sy := b.Min.Y + y*b.Dy()/nh
			for x := 0; x < nw; x++ {
				sx := b.Min.X + x*b.Dx()/nw
				r, g, bl, al := img.At(sx, sy).RGBA()
				i := dst.PixOffset(x, y)
				dst.Pix[i] = byte(r >> 8)
				dst.Pix[i+1] = byte(g >> 8)
				dst.Pix[i+2] = byte(bl >> 8)
				dst.Pix[i+3] = byte(al >> 8)
			}
		}
		img = dst
		b = img.Bounds()
		w, h = b.Dx(), b.Dy()
	}
	px := make([]byte, w*h*4)
	i := 0
	for y := b.Min.Y; y < b.Max.Y; y++ {
		for x := b.Min.X; x < b.Max.X; x++ {
			r, g, bl, _ := img.At(x, y).RGBA()
			px[i] = byte(bl >> 8)
			px[i+1] = byte(g >> 8)
			px[i+2] = byte(r >> 8)
			px[i+3] = 0
			i += 4
		}
	}
	return &coverArt{W: w, H: h, Px: px}
}

// ---------------- 连接 / 引导 ----------------

func (a *App) startClient(server, token string, initial *State) {
	if a.cli != nil {
		a.cli.close()
	}
	cl := newClient(a, server, token)
	a.cli = cl
	a.onboarding = false
	a.settingsOpen = false
	a.needToken = false
	a.onboardErr = ""
	a.wsStatus = "connecting"
	if initial != nil {
		a.applyState(initial)
	} else {
		a.st = State{}
	}
	a.editMode = "search"
	a.results = nil
	a.resultsErr = ""
	a.tab = "queue"
	a.lyrics = nil
	a.lyricsKey = ""
	a.setEditContent("", "搜歌 / 歌手 / 粘贴 B 站链接")
	if cl != nil {
		cl.fetchAudio()
	}
	a.goSafe(cl.run)
	a.invalidate()
}

func (a *App) enterOnboarding(stage string, cancel bool) {
	if a.mode != "main" {
		a.setMode("main")
	}
	a.onboarding = true
	a.stage = stage
	a.onboardCancel = cancel
	a.onboardErr = ""
	a.onboardBusy = false
	a.settingsOpen = false
	a.editMode = stage
	if stage == "server" {
		a.pendingServer = a.cfg.Server
		a.setEditContent(a.cfg.Server, "粘贴服务器地址，例如 https://music.example.com")
	} else {
		if a.pendingServer == "" {
			a.pendingServer = a.cfg.Server
		}
		a.setEditContent("", "输入访问口令")
	}
	pSetFocus.Call(a.hEdit)
	a.invalidate()
}

func (a *App) onboardingConnect(text string) {
	if a.stage == "server" {
		srv := normalizeServer(text)
		if srv == "" {
			a.onboardErr = "请输入服务器地址"
			a.invalidate()
			return
		}
		a.pendingServer = srv
		a.probeServer(srv, "", false)
	} else {
		tok := strings.TrimSpace(text)
		if tok == "" {
			a.onboardErr = "请输入访问口令"
			a.invalidate()
			return
		}
		a.probeServer(a.pendingServer, tok, true)
	}
}

func (a *App) probeServer(server, token string, explicitToken bool) {
	a.onboardBusy = true
	a.onboardErr = ""
	a.invalidate()
	a.goSafe(func() {
		probe := newClient(a, server, token)
		code, data, err := probe.do("GET", "/state", nil, 0)
		a.post(func() {
			a.onboardBusy = false
			if err != nil {
				a.onboardErr = "连接失败：" + shortErr(err)
				a.invalidate()
				return
			}
			if code == 401 {
				a.needToken = true
				a.stage = "token"
				a.editMode = "token"
				a.onboardErr = "该服务器需要访问口令"
				a.setEditContent("", "输入访问口令")
				pSetFocus.Call(a.hEdit)
				a.invalidate()
				return
			}
			if code != 200 {
				a.onboardErr = "服务器返回 " + itoa(code)
				a.invalidate()
				return
			}
			var s State
			if err := json.Unmarshal(data, &s); err != nil {
				a.onboardErr = "服务器响应异常"
				a.invalidate()
				return
			}
			_ = explicitToken
			a.cfg.Server = server
			a.cfg.Token = token
			_ = saveConfig(a.cfg)
			a.startClient(server, token, &s)
		})
	})
}

func shortErr(err error) string {
	s := err.Error()
	if len(s) > 90 {
		s = s[:90]
	}
	return s
}

func itoa(n int) string {
	if n == 0 {
		return "0"
	}
	neg := n < 0
	if neg {
		n = -n
	}
	var b [20]byte
	i := len(b)
	for n > 0 {
		i--
		b[i] = byte('0' + n%10)
		n /= 10
	}
	if neg {
		i--
		b[i] = '-'
	}
	return string(b[i:])
}

// ---------------- 设置 / 模式 ----------------

func (a *App) saveCfg() {
	_ = saveConfig(a.cfg)
}

func (a *App) applyHotkeys() {
	if a.hwnd == 0 {
		return
	}
	if a.hk1 {
		pUnregisterHotKey.Call(a.hwnd, 1)
		a.hk1 = false
	}
	if a.hk2 {
		pUnregisterHotKey.Call(a.hwnd, 2)
		a.hk2 = false
	}
	if a.mkPrev {
		pUnregisterHotKey.Call(a.hwnd, 10)
		a.mkPrev = false
	}
	if a.mkPlay {
		pUnregisterHotKey.Call(a.hwnd, 11)
		a.mkPlay = false
	}
	if a.mkNext {
		pUnregisterHotKey.Call(a.hwnd, 12)
		a.mkNext = false
	}
	if a.cfg.hotkeysEnabled() {
		ok1, _, _ := pRegisterHotKey.Call(a.hwnd, 1, modControl|modAlt, 'M')
		ok2, _, _ := pRegisterHotKey.Call(a.hwnd, 2, modControl|modAlt, 0x20)
		a.hk1 = ok1 != 0
		a.hk2 = ok2 != 0
		if !a.hk1 || !a.hk2 {
			a.toast("全局快捷键被占用（仍可用界面按钮）")
		}
	}
	if a.cfg.mediaKeysEnabled() {
		const noRepeat = 0x4000 // MOD_NOREPEAT
		r1, _, _ := pRegisterHotKey.Call(a.hwnd, 10, noRepeat, 0xB1) // VK_MEDIA_PREV_TRACK
		r2, _, _ := pRegisterHotKey.Call(a.hwnd, 11, noRepeat, 0xB3) // VK_MEDIA_PLAY_PAUSE
		r3, _, _ := pRegisterHotKey.Call(a.hwnd, 12, noRepeat, 0xB0) // VK_MEDIA_NEXT_TRACK
		a.mkPrev, a.mkPlay, a.mkNext = r1 != 0, r2 != 0, r3 != 0
		if a.mkPlay {
			// 注册成功说明媒体键已由本程序接管
		}
	}
}

func (a *App) openWeb() {
	if a.cfg.Server == "" {
		return
	}
	pShellExecuteW.Call(0, uintptr(unsafe.Pointer(u16("open"))), uintptr(unsafe.Pointer(u16(a.cfg.Server+"/"))), 0, 0, 1)
}

var pShellExecuteW = shell32.NewProc("ShellExecuteW")

func (a *App) hasOverlay() bool {
	return a.onboarding || a.settingsOpen || a.shareOpen
}

func (a *App) openShare() {
	if a.cli == nil {
		return
	}
	if a.mode != "main" {
		a.setMode("main")
	}
	a.shareOpen = true
	a.shareBusy = true
	a.shareErr = ""
	a.invalidate()
	a.cli.fetchInvite()
}

// 鼠标点击/动作分发
func (a *App) doAction(h Hit) {
	switch {
	case h.Action == "mini":
		if !a.hasOverlay() {
			a.setMode("compact")
		}
	case h.Action == "expand":
		if !a.hasOverlay() {
			a.setMode("main")
		}
	case h.Action == "settings":
		a.openSettings()
	case h.Action == "settings_close":
		a.settingsOpen = false
		a.invalidate()
	case h.Action == "settings_server":
		a.enterOnboarding("server", true)
	case h.Action == "settings_web":
		a.openWeb()
	case h.Action == "settings_tray":
		v := !a.cfg.closeToTray()
		a.cfg.CloseToTray = &v
		a.saveCfg()
		a.toast(map[bool]string{true: "关闭按钮：收起到托盘", false: "关闭按钮：直接退出"}[v])
	case h.Action == "settings_hotkey":
		v := !a.cfg.hotkeysEnabled()
		a.cfg.Hotkeys = &v
		a.saveCfg()
		a.applyHotkeys()
		a.toast(map[bool]string{true: "已启用全局快捷键", false: "已关闭全局快捷键"}[v])
	case h.Action == "queue_remove":
		if a.cli != nil && h.Arg >= 0 && h.Arg < len(a.st.Queue) {
			a.cli.queueDelete(a.st.Queue[h.Arg].ID, a.st.Revision)
		}
	case h.Action == "onboard_connect":
		if a.onboardBusy {
			return
		}
		a.onboardingConnect(getWindowText(a.hEdit))
	case h.Action == "onboard_cancel":
		if a.onboardCancel {
			a.onboarding = false
			a.onboardErr = ""
			a.editMode = "search"
			a.setEditContent("", "搜歌 / 歌手 / 粘贴 B 站链接")
			a.invalidate()
		}
	case h.Action == "onboard_quit":
		a.quitting = true
		pDestroyWindow.Call(a.hwnd)
	case strings.HasPrefix(h.Action, "result_add:"):
		if a.cli == nil {
			return
		}
		idx := h.Arg
		if idx >= 0 && idx < len(a.results) {
			a.cli.queueAddMode(a.results[idx], a.st.Revision, "append", "已点歌")
		}
	case strings.HasPrefix(h.Action, "result_next:"):
		if a.cli == nil {
			return
		}
		idx := h.Arg
		if idx >= 0 && idx < len(a.results) {
			a.cli.queueAddMode(a.results[idx], a.st.Revision, "next", "下一首播放")
		}
	case strings.HasPrefix(h.Action, "result_fav:"):
		if a.cli == nil {
			return
		}
		idx := h.Arg
		if idx >= 0 && idx < len(a.results) {
			a.cli.favorite(a.results[idx])
		}
	case strings.HasPrefix(h.Action, "queue_top:"):
		if a.cli != nil && h.Arg >= 0 && h.Arg < len(a.st.Queue) {
			a.cli.queueAction(a.st.Queue[h.Arg].ID, "top", a.st.Revision)
		}
	case h.Action == "share_open":
		a.openShare()
	case h.Action == "share_refresh":
		if a.cli != nil {
			a.shareBusy = true
			a.shareErr = ""
			a.invalidate()
			a.cli.fetchInvite()
		}
	case h.Action == "share_close":
		a.shareOpen = false
		a.invalidate()
	case h.Action == "settings_audio_cycle":
		if a.cli != nil {
			next := "flat"
			for i, p := range audioPresetList {
				if p.id == a.audioPreset {
					next = audioPresetList[(i+1)%len(audioPresetList)].id
					break
				}
			}
			a.cli.putAudio(map[string]any{"eq_preset": next, "normalize": a.audioNormalize}, "音效预设已切换")
		}
	case h.Action == "settings_audio_norm":
		if a.cli != nil {
			a.cli.putAudio(map[string]any{"normalize": !a.audioNormalize, "eq_preset": a.audioPreset}, "响度归一化已切换")
		}
	case h.Action == "tab": // Arg: 0=search 1=queue
		if h.Arg == 0 {
			a.tab = "search"
		} else {
			a.tab = "queue"
		}
		a.scroll = 0
		a.invalidate()
	case h.Action == "play":
		a.togglePlay()
	case h.Action == "skip":
		if a.cli != nil {
			if a.st.Current == nil && len(a.st.Queue) == 0 {
				return
			}
			a.cli.skip(a.st.Revision)
		}
	case h.Action == "search_btn":
		a.onEditEnter()
	case h.Action == "settings_token":
		a.pendingServer = a.cfg.Server
		a.enterOnboarding("token", true)
	case h.Action == "settings_mediakeys":
		v := !a.cfg.mediaKeysEnabled()
		a.cfg.MediaKeys = &v
		a.saveCfg()
		a.applyHotkeys()
		a.toast(map[bool]string{true: "已启用媒体键控制（播放键/上一首/下一首）", false: "已关闭媒体键控制"}[v])
	case h.Action == "settings_autostart":
		want := !a.autoStart
		if a.setAutoStart(want) {
			a.autoStart = want
			a.toast(map[bool]string{true: "已开启开机自动启动", false: "已关闭开机自动启动"}[want])
		} else {
			a.toast("修改开机自启失败（注册表不可写）")
		}
		a.invalidate()
	case h.Action == "menu_settings":
		a.openSettings()
	case h.Action == "menu_hide":
		pShowWindow.Call(a.hwnd, swHide)
	case h.Action == "menu_quit":
		a.quitting = true
		pDestroyWindow.Call(a.hwnd)
	}
}

func (a *App) togglePlay() {
	if a.cli == nil {
		return
	}
	cur := a.st.Current
	if cur == nil && len(a.st.Queue) == 0 {
		a.toast("先搜一首歌吧")
		return
	}
	playing := cur != nil && !a.st.Paused
	a.cli.playPause(a.st.Revision, playing)
}

// 编辑框回车分发
func (a *App) onEditEnter() {
	if a.onboarding {
		if !a.onboardBusy {
			a.onboardingConnect(getWindowText(a.hEdit))
		}
		return
	}
	txt := strings.TrimSpace(getWindowText(a.hEdit))
	if a.settingsOpen {
		return
	}
	if txt == "" {
		return
	}
	if a.cli == nil {
		return
	}
	a.searching = true
	a.tab = "search"
	a.scroll = 0
	a.resultsErr = ""
	a.invalidate()
	lower := strings.ToLower(txt)
	if strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://") ||
		strings.Contains(lower, "bilibili.com") || strings.Contains(lower, "b23.tv") ||
		strings.HasPrefix(strings.ToUpper(txt), "BV") {
		a.cli.resolve(txt)
		return
	}
	if items, ok := a.cachedSearch(txt); ok {
		a.searching = false
		a.results = items
		a.invalidate()
		return
	}
	a.cli.search(txt)
}


func (a *App) onEscape() {
	if a.shareOpen {
		a.shareOpen = false
		a.invalidate()
		return
	}
	if a.onboarding {
		if a.onboardCancel {
			a.onboarding = false
			a.onboardErr = ""
			a.editMode = "search"
			a.setEditContent("", "搜歌 / 歌手 / 粘贴 B 站链接")
			a.invalidate()
		}
		return
	}
	if a.settingsOpen {
		a.settingsOpen = false
		a.invalidate()
		return
	}
}
