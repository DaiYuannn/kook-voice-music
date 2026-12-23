//go:build windows

package main

import (
	"fmt"
	"time"
	"unsafe"
)

// ---------------- 编辑框同步（搜索 / 首启服务器 / 口令 共用同一个原生 EDIT） ----------------

func (a *App) setEditContent(text, cue string) {
	if a.hEdit == 0 {
		return
	}
	setWindowText(a.hEdit, text)
	if cue != a.editCueShown {
		pSendMessageW.Call(a.hEdit, 0x1501, 1, uintptr(unsafe.Pointer(u16(cue)))) // EM_SETCUEBANNER
		a.editCueShown = cue
	}
	a.editCue = cue
}

func (a *App) syncEdit(r RECT, visible bool, cue, mode string) {
	a.editRect = r
	a.editVisible = visible
	a.editMode = mode
	if a.hEdit == 0 {
		return
	}
	if visible {
		if !a.editShown {
			pShowWindow.Call(a.hEdit, swShow)
			a.editShown = true
		}
		if r != a.lastEditRect {
			cw := r.Right - r.Left
			ch := r.Bottom - r.Top
			if cw < 4 {
				cw = 4
			}
			if ch < 4 {
				ch = 4
			}
			pSetWindowPos.Call(a.hEdit, 0, uintptr(r.Left), uintptr(r.Top), uintptr(cw), uintptr(ch), swpNoZOrder|swpNoActivate)
			a.lastEditRect = r
		}
		if cue != a.editCueShown {
			pSendMessageW.Call(a.hEdit, 0x1501, 1, uintptr(unsafe.Pointer(u16(cue))))
			a.editCueShown = cue
		}
		a.editCue = cue
	} else if a.editShown {
		pShowWindow.Call(a.hEdit, swHide)
		a.editShown = false
	}
}

// ---------------- 窗口尺寸与模式 ----------------

const (
	mainWDP    = 420
	mainHDP    = 760
	compactWDP = 300
	compactHDP = 60
	dockDP     = 54
)

func (a *App) windowSizeForClient(cw, ch int32) (int32, int32) {
	var cl, wr RECT
	pGetClientRect.Call(a.hwnd, uintptr(unsafe.Pointer(&cl)))
	pGetWindowRect.Call(a.hwnd, uintptr(unsafe.Pointer(&wr)))
	fx := (wr.Right - wr.Left) - (cl.Right - cl.Left)
	fy := (wr.Bottom - wr.Top) - (cl.Bottom - cl.Top)
	if fx < 0 {
		fx = 0
	}
	if fy < 0 {
		fy = 0
	}
	return cw + fx, ch + fy
}

// updateMainSize：主窗口固定为客户端 420×760(dp)，不可缩放（避免拖到边缘变半屏/四分之一屏）。
func (a *App) updateMainSize() {
	if a.hwnd == 0 {
		return
	}
	if a.mode != "main" {
		if a.mainW > 0 && a.lastDpi > 0 && a.dpi != a.lastDpi {
			a.mainW = int32(float64(a.mainW)*float64(a.dpi)/float64(a.lastDpi) + 0.5)
			a.mainH = int32(float64(a.mainH)*float64(a.dpi)/float64(a.lastDpi) + 0.5)
		}
		a.lastDpi = a.dpi
		return
	}
	var cl, wr RECT
	pGetClientRect.Call(a.hwnd, uintptr(unsafe.Pointer(&cl)))
	pGetWindowRect.Call(a.hwnd, uintptr(unsafe.Pointer(&wr)))
	fx := (wr.Right - wr.Left) - (cl.Right - cl.Left)
	fy := (wr.Bottom - wr.Top) - (cl.Bottom - cl.Top)
	if fx < 0 {
		fx = 0
	}
	if fy < 0 {
		fy = 0
	}
	a.mainW = a.S(mainWDP) + fx
	a.mainH = a.S(mainHDP) + fy
	a.lastDpi = a.dpi
}

func (a *App) roundedRegion(w, h int32) {
	r := a.S(14)
	if r > w/2 {
		r = w / 2
	}
	if r > h/2 {
		r = h / 2
	}
	if r < 4 {
		r = 4
	}
	rgn, _, _ := pCreateRoundRectRgn.Call(0, 0, uintptr(w+1), uintptr(h+1), uintptr(r*2), uintptr(r*2))
	pSetWindowRgn.Call(a.hwnd, rgn, 1)
}

func (a *App) placeWindow(x, y, w, h int32, topmost bool) {
	z := hwndNotTopMost
	if topmost {
		z = hwndTopMost
	}
	pSetWindowPos.Call(a.hwnd, z, uintptr(x), uintptr(y), uintptr(w), uintptr(h), swpNoActivate|swpFrameChanged)
	a.roundedRegion(w, h)
}

func (a *App) defaultCompactPos(w, h int32) (int32, int32) {
	wa := workAreaFor(a.currentWinRect())
	return wa.Right - w - a.S(16), wa.Bottom - h - a.S(16)
}

// setMode 在主窗口(main)、迷你条(compact)、超小停靠图标(dock)之间切换。
func (a *App) setMode(mode string) {
	if a.hwnd == 0 {
		return
	}
	if mode == "dock" {
		a.enterDock()
		return
	}
	if mode != "main" && mode != "compact" {
		mode = "main"
	}
	prev := a.mode
	if mode == prev {
		return
	}
	if prev == "compact" || prev == "main" {
		a.rememberRectForMode()
		_ = saveConfig(a.cfg)
	}
	a.mode = mode
	a.onboarding = false
	a.settingsOpen = false
	if mode == "compact" {
		w, h := a.S(compactWDP), a.S(compactHDP)
		var x, y int32
		placed := false
		if rc, ok := a.validSavedRect(a.cfg.MiniRect, a.S(200), a.S(40)); ok {
			x, y, placed = rc.Left, rc.Top, true
		}
		if !placed {
			cur := a.currentWinRect()
			wa := workAreaFor(cur)
			x, y = cur.Left, cur.Top
			if x < wa.Left {
				x = wa.Left
			}
			if x+w > wa.Right {
				x = wa.Right - w
			}
			if y < wa.Top {
				y = wa.Top
			}
			if y+h > wa.Bottom {
				y = wa.Bottom - h
			}
		}
		pSetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle), uintptr(wsPopup|wsVisible))
		a.placeWindow(x, y, w, h, true)
		a.rememberRectForMode()
		_ = saveConfig(a.cfg)
	} else {
		if a.mainW == 0 {
			a.updateMainSize()
		}
		if a.mainW == 0 {
			a.mainW, a.mainH = a.S(mainWDP), a.S(mainHDP)
		}
		w, h := a.mainW, a.mainH
		var x, y int32
		placed := false
		if rc, ok := a.validSavedRect(a.cfg.MainRect, a.S(300), a.S(400)); ok {
			x, y, placed = rc.Left, rc.Top, true
		}
		if !placed {
			cur := a.currentWinRect()
			wa := workAreaFor(cur)
			x = wa.Left + (wa.Right-wa.Left-w)/2
			y = wa.Top + (wa.Bottom-wa.Top-h)/2
		}
		wa := workAreaFor(RECT{x, y, x + w, y + h})
		if x < wa.Left {
			x = wa.Left
		}
		if y < wa.Top {
			y = wa.Top
		}
		if x+w > wa.Right {
			x = wa.Right - w
		}
		if y+h > wa.Bottom {
			y = wa.Bottom - h
		}
		pSetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle), uintptr(wsMainWindow|wsVisible))
		pSetWindowRgn.Call(a.hwnd, 0, 1)
		pSetWindowPos.Call(a.hwnd, hwndNotTopMost, uintptr(x), uintptr(y), uintptr(w), uintptr(h), swpFrameChanged|swpShowWindow|swpNoActivate)
		setDarkTitle(a.hwnd)
		a.scroll = 0
	}
	a.updateTimer()
	a.invalidate()
}

// openSettings：在刷新主窗口内显示设置页
func (a *App) openSettings() {
	if a.onboarding {
		return
	}
	if a.mode != "main" {
		a.setMode("main")
	}
	a.settingsOpen = true
	a.onboardErr = ""
	a.autoStart = a.autoStartEnabled()
	a.invalidate()
}

func (a *App) showBarMenu() {
	menu, _, _ := pCreatePopupMenu.Call()
	pAppendMenuW.Call(menu, mfString, 14, uintptr(unsafe.Pointer(u16("打开主窗口"))))
	pAppendMenuW.Call(menu, mfString, 11, uintptr(unsafe.Pointer(u16("设置"))))
	pAppendMenuW.Call(menu, mfString, 15, uintptr(unsafe.Pointer(u16("手机扫码"))))
	pAppendMenuW.Call(menu, mfString, 12, uintptr(unsafe.Pointer(u16("隐藏到托盘"))))
	pAppendMenuW.Call(menu, mfString, 13, uintptr(unsafe.Pointer(u16("退出"))))
	pt := getCursorPos()
	pSetForegroundWindow.Call(a.hwnd)
	pTrackPopupMenu.Call(menu, tpmRightButton|tpmBottomAlign|tpmNoNotify, uintptr(pt.X), uintptr(pt.Y), 0, a.hwnd, 0)
	pPostMessageW.Call(a.hwnd, 0, 0, 0)
	pDestroyMenu.Call(menu)
}

// ---------------- 鼠标 / 滚轮 ----------------

func (a *App) seekMsFromX(x int32) int64 {
	cur := a.st.Current
	if cur == nil || cur.DurationMs == nil || *cur.DurationMs <= 0 {
		return 0
	}
	w := a.seekRect.Right - a.seekRect.Left
	if w <= 0 {
		return 0
	}
	ratio := float64(x-a.seekRect.Left) / float64(w)
	if ratio < 0 {
		ratio = 0
	}
	if ratio > 1 {
		ratio = 1
	}
	ms := int64(ratio * float64(*cur.DurationMs))
	if max := *cur.DurationMs - 300; ms > max && max > 0 {
		ms = max
	}
	return ms
}

func (a *App) volFromX(x int32) int {
	w := a.volRect.Right - a.volRect.Left
	if w <= 0 {
		return 0
	}
	ratio := float64(x-a.volRect.Left) / float64(w)
	if ratio < 0 {
		ratio = 0
	}
	if ratio > 1 {
		ratio = 1
	}
	return int(ratio*100 + 0.5)
}

func (a *App) onMouseDown(x, y int32) {
	if a.mode == "dock" && !a.hasOverlay() {
		a.dockDrag = true
		a.dockMoved = false
		pt := getCursorPos()
		rc := a.currentWinRect()
		a.dockOffX = pt.X - rc.Left
		a.dockOffY = pt.Y - rc.Top
		pSetCapture.Call(a.hwnd)
		return
	}
	if !a.hasOverlay() {
		if a.st.Current != nil && a.seekRect.Right > a.seekRect.Left && hitTestRect(a.seekRect, x, y) {
			a.dragKind = "seek"
			a.dragPreview = a.seekMsFromX(x)
			pSetCapture.Call(a.hwnd)
			a.invalidate()
			return
		}
		if a.mode == "main" && a.volRect.Right > a.volRect.Left && hitTestRect(a.volRect, x, y) {
			a.dragKind = "vol"
			a.dragVol = a.volFromX(x)
			pSetCapture.Call(a.hwnd)
			a.invalidate()
			return
		}
	}
	for i := len(a.hits) - 1; i >= 0; i-- {
		h := a.hits[i]
		if hitTestRect(h.Rect, x, y) {
			a.doAction(h)
			return
		}
	}
	// 迷你条空白处按住即可拖动
	if a.mode == "compact" && !a.hasOverlay() {
		a.startWindowDrag()
	}
}

func (a *App) startWindowDrag() {
	pt := getCursorPos()
	rc := a.currentWinRect()
	a.winDrag = true
	a.winDragMoved = false
	a.winDragOffX = pt.X - rc.Left
	a.winDragOffY = pt.Y - rc.Top
	a.winDragStartX = rc.Left
	a.winDragStartY = rc.Top
	pSetCapture.Call(a.hwnd)
}

func (a *App) onMouseMove(x, y int32) {
	if a.winDrag {
		pt := getCursorPos()
		rc := a.currentWinRect()
		nx, ny := pt.X-a.winDragOffX, pt.Y-a.winDragOffY
		if !a.winDragMoved && (abs32(nx-rc.Left) > a.S(3) || abs32(ny-rc.Top) > a.S(3)) {
			a.winDragMoved = true
		}
		if a.winDragMoved {
			// 限制在工作区内，拖到屏幕边缘即贴齐边缘（松手可触发吸附/缩成超小图标）
			wa := workAreaFor(rc)
			w, h := rc.Right-rc.Left, rc.Bottom-rc.Top
			if nx < wa.Left {
				nx = wa.Left
			}
			if ny < wa.Top {
				ny = wa.Top
			}
			if nx+w > wa.Right {
				nx = wa.Right - w
			}
			if ny+h > wa.Bottom {
				ny = wa.Bottom - h
			}
			pSetWindowPos.Call(a.hwnd, hwndTopMost, uintptr(nx), uintptr(ny), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
		}
		return
	}
	if a.mode == "dock" && a.dockDrag {
		pt := getCursorPos()
		rc := a.currentWinRect()
		nx, ny := pt.X-a.dockOffX, pt.Y-a.dockOffY
		if !a.dockMoved && (abs32(nx-rc.Left) > a.S(3) || abs32(ny-rc.Top) > a.S(3)) {
			a.dockMoved = true
		}
		if a.dockMoved {
			wa := workAreaFor(rc)
			w, h := rc.Right-rc.Left, rc.Bottom-rc.Top
			if nx < wa.Left {
				nx = wa.Left
			}
			if ny < wa.Top {
				ny = wa.Top
			}
			if nx+w > wa.Right {
				nx = wa.Right - w
			}
			if ny+h > wa.Bottom {
				ny = wa.Bottom - h
			}
			pSetWindowPos.Call(a.hwnd, hwndTopMost, uintptr(nx), uintptr(ny), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
		}
		return
	}
	if a.dragKind == "seek" {
		a.dragPreview = a.seekMsFromX(x)
		a.invalidate()
		return
	}
	if a.dragKind == "vol" {
		a.dragVol = a.volFromX(x)
		a.invalidate()
		return
	}
	hover := ""
	for i := len(a.hits) - 1; i >= 0; i-- {
		h := a.hits[i]
		if hitTestRect(h.Rect, x, y) {
			hover = fmt.Sprintf("%s:%d", h.Action, h.Arg)
			break
		}
	}
	if hover != a.hover {
		a.hover = hover
		a.invalidate()
	}
}

func (a *App) onMouseUp(x, y int32) {
	if a.winDrag {
		a.winDrag = false
		pReleaseCapture.Call()
		if a.winDragMoved {
			a.winDragMoved = false
			a.afterCompactDrag()
		}
		return
	}
	if a.mode == "dock" && a.dockDrag {
		a.dockDrag = false
		pReleaseCapture.Call()
		if !a.dockMoved {
			a.setMode("compact")
		} else {
			a.snapDockAfterDrag()
		}
		return
	}
	kind := a.dragKind
	if kind == "" {
		return
	}
	prevMs := a.dragPreview
	prevVol := a.dragVol
	a.dragKind = ""
	a.dragPreview = -1
	a.dragVol = -1
	pReleaseCapture.Call()
	if kind == "seek" {
		if a.cli != nil && a.st.Current != nil {
			if prevMs < 0 {
				prevMs = a.positionMs()
			}
			a.cli.seek(prevMs, a.st.Revision)
		}
	} else if kind == "vol" {
		if a.cli != nil && prevVol >= 0 {
			a.cli.setVolume(prevVol, a.st.Revision)
		}
	}
	a.invalidate()
}

func (a *App) onWheel(delta int32) {
	if delta == 0 {
		return
	}
	if a.mode == "compact" && !a.hasOverlay() {
		steps := 0
		if delta > 0 {
			steps = int((delta + 60) / 120)
		} else {
			steps = -int((-delta + 60) / 120)
		}
		if steps == 0 {
			steps = 1
			if delta < 0 {
				steps = -1
			}
		}
		nv := a.st.Volume + steps*3
		if nv < 0 {
			nv = 0
		}
		if nv > 100 {
			nv = 100
		}
		a.volFlash = nv
		a.volFlashUntil = time.Now().Add(1300 * time.Millisecond)
		if a.cli != nil && nv != a.st.Volume {
			a.cli.setVolume(nv, a.st.Revision)
		}
		a.invalidate()
		return
	}
	if a.mode == "main" && !a.hasOverlay() {
		a.scroll -= int(float64(delta) / 120.0 * float64(a.S(94)))
		if a.scroll < 0 {
			a.scroll = 0
		}
		a.invalidate()
	}
}

// ---------------- 托盘 ----------------

func copyUTF16(dst []uint16, s string) {
	u := u16Slice(s)
	n := len(dst) - 1
	if len(u)-1 < n {
		n = len(u) - 1
	}
	if n < 0 {
		n = 0
	}
	for i := 0; i < n; i++ {
		dst[i] = u[i]
	}
	dst[n] = 0
}

func (a *App) trayData(flags uint32) NOTIFYICONDATAW {
	n := NOTIFYICONDATAW{
		CbSize:           uint32(unsafe.Sizeof(NOTIFYICONDATAW{})),
		HWnd:             a.hwnd,
		UID:              1,
		UFlags:           flags,
		UCallbackMessage: wmAppTray,
		HIcon:            a.hIcon,
	}
	tip := a.trayTip
	if tip == "" {
		tip = "蟹Bro · KOOK Music"
	}
	copyUTF16(n.SzTip[:], tip)
	return n
}

// 托盘悬停显示当前歌名（仅在文本变化时发 NIM_MODIFY）
func (a *App) updateTrayTipFor(s *State) {
	tip := "蟹Bro · 空闲"
	if s.Current != nil {
		state := "播放中"
		if s.Paused {
			state = "已暂停"
		}
		tip = "蟹Bro · " + state + " · " + s.Current.Title
		if ar := ptrStr(s.Current.Artist); ar != "" {
			tip += " - " + ar
		}
	}
	if len([]rune(tip)) > 120 {
		tip = string([]rune(tip)[:120])
	}
	winTitle := "蟹Bro · KOOK Music"
	if s.Current != nil {
		winTitle = "蟹Bro · " + s.Current.Title
	}
	if winTitle != a.winTitle {
		a.winTitle = winTitle
		setWindowText(a.hwnd, winTitle)
	}
	if tip == a.trayTip {
		return
	}
	a.trayTip = tip
	if a.trayAdded {
		n := a.trayData(nifTip)
		pShellNotifyIconW.Call(nimModify, uintptr(unsafe.Pointer(&n)))
	}
}

func (a *App) addTray() {
	if a.trayAdded || a.hwnd == 0 {
		return
	}
	n := a.trayData(nifMessage | nifIcon | nifTip)
	ok, _, _ := pShellNotifyIconW.Call(nimAdd, uintptr(unsafe.Pointer(&n)))
	if ok != 0 {
		a.trayAdded = true
	}
}

func (a *App) removeTray() {
	if !a.trayAdded {
		return
	}
	n := a.trayData(0)
	pShellNotifyIconW.Call(nimDelete, uintptr(unsafe.Pointer(&n)))
	a.trayAdded = false
}

func (a *App) balloonTip(title, msg string) {
	if !a.trayAdded {
		return
	}
	n := a.trayData(nifIcon | nifInfo)
	copyUTF16(n.SzInfoTitle[:], title)
	copyUTF16(n.SzInfo[:], msg)
	n.DwInfoFlags = 1 // NIIF_INFO
	pShellNotifyIconW.Call(nimModify, uintptr(unsafe.Pointer(&n)))
}

func (a *App) showTrayMenu() {
	menu, _, _ := pCreatePopupMenu.Call()
	pAppendMenuW.Call(menu, mfString, 1, uintptr(unsafe.Pointer(u16("显示主窗口"))))
	pAppendMenuW.Call(menu, mfString, 2, uintptr(unsafe.Pointer(u16("迷你模式"))))
	pAppendMenuW.Call(menu, mfString, 11, uintptr(unsafe.Pointer(u16("设置"))))
	pAppendMenuW.Call(menu, mfString, 3, uintptr(unsafe.Pointer(u16("退出"))))
	pt := getCursorPos()
	pSetForegroundWindow.Call(a.hwnd)
	pTrackPopupMenu.Call(menu, tpmRightButton|tpmBottomAlign|tpmNoNotify, uintptr(pt.X), uintptr(pt.Y), 0, a.hwnd, 0)
	pPostMessageW.Call(a.hwnd, 0, 0, 0)
	pDestroyMenu.Call(menu)
}

func (a *App) showFromTray() {
	if a.mode != "main" {
		a.setMode("main")
	}
	pShowWindow.Call(a.hwnd, swShow)
	pSetForegroundWindow.Call(a.hwnd)
	a.invalidate()
}


// ---------------- 窗口位置记忆 / 迷你条贴边吸附 / 光标 ----------------

func (a *App) currentWinRect() RECT {
	var rc RECT
	pGetWindowRect.Call(a.hwnd, uintptr(unsafe.Pointer(&rc)))
	return rc
}

// 把当前窗口位置写入配置（不立即落盘；在移动结束/切模式时统一 save）
func (a *App) rememberRectForMode() {
	rc := a.currentWinRect()
	v := []int32{rc.Left, rc.Top, rc.Right - rc.Left, rc.Bottom - rc.Top}
	if a.mode == "compact" {
		a.cfg.MiniRect = v
	} else {
		a.cfg.MainRect = v
	}
}

func (a *App) validSavedRect(v []int32, minW, minH int32) (RECT, bool) {
	if len(v) != 4 {
		return RECT{}, false
	}
	rc := RECT{v[0], v[1], v[0] + v[2], v[1] + v[3]}
	if rc.Right-rc.Left < minW || rc.Bottom-rc.Top < minH {
		return RECT{}, false
	}
	wa := workAreaFor(rc)
	if !intersectsRect(rc, wa) {
		return RECT{}, false
	}
	// 至少 80×40dp 在可见工作区内
	vis := RECT{max32(rc.Left, wa.Left), max32(rc.Top, wa.Top), min32(rc.Right, wa.Right), min32(rc.Bottom, wa.Bottom)}
	if vis.Right-vis.Left < a.S(80) || vis.Bottom-vis.Top < a.S(40) {
		return RECT{}, false
	}
	// 完全收回工作区
	if rc.Left < wa.Left {
		rc.Left = wa.Left
	}
	if rc.Top < wa.Top {
		rc.Top = wa.Top
	}
	if rc.Right > wa.Right {
		rc.Left -= rc.Right - wa.Right
		rc.Right = wa.Right
	}
	if rc.Bottom > wa.Bottom {
		rc.Top -= rc.Bottom - wa.Bottom
		rc.Bottom = wa.Bottom
	}
	return rc, true
}

func max32(a, b int32) int32 {
	if a > b {
		return a
	}
	return b
}
func min32(a, b int32) int32 {
	if a < b {
		return a
	}
	return b
}

// 迷你条拖动结束后：靠近工作区边缘 16dp 内自动贴边（留 4dp 余量），并保证完整可见。
func (a *App) snapCompactToEdge() {
	if a.mode != "compact" {
		return
	}
	rc := a.currentWinRect()
	wa := workAreaFor(rc)
	w, h := rc.Right-rc.Left, rc.Bottom-rc.Top
	th := a.S(16)
	margin := a.S(4)
	if abs32(rc.Left-wa.Left) <= th {
		rc.Left = wa.Left + margin
	} else if abs32(wa.Right-rc.Right) <= th {
		rc.Left = wa.Right - w - margin
	}
	if abs32(rc.Top-wa.Top) <= th {
		rc.Top = wa.Top + margin
	} else if abs32(wa.Bottom-rc.Bottom) <= th {
		rc.Top = wa.Bottom - h - margin
	}
	// 不允许拖出工作区
	if rc.Left < wa.Left {
		rc.Left = wa.Left
	}
	if rc.Top < wa.Top {
		rc.Top = wa.Top
	}
	if rc.Left+w > wa.Right {
		rc.Left = wa.Right - w
	}
	if rc.Top+h > wa.Bottom {
		rc.Top = wa.Bottom - h
	}
	if rc.Left != a.currentWinRect().Left || rc.Top != a.currentWinRect().Top {
		pSetWindowPos.Call(a.hwnd, 0, uintptr(rc.Left), uintptr(rc.Top), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
	}
	a.rememberRectForMode()
	_ = saveConfig(a.cfg)
}

// 指针是否悬停在可点击元素上（用于手型光标）
func (a *App) pointerClickable(x, y int32) bool {
	if a.mode == "dock" {
		return true
	}
	if !a.hasOverlay() {
		if a.st.Current != nil && hitTestRect(a.seekRect, x, y) {
			return true
		}
		if a.mode != "compact" && hitTestRect(a.volRect, x, y) {
			return true
		}
	}
	for i := len(a.hits) - 1; i >= 0; i-- {
		h := a.hits[i]
		if h.Action == "row" {
			continue
		}
		if hitTestRect(h.Rect, x, y) {
			return true
		}
	}
	return false
}


// ---------------- 超小停靠图标（dock）与主窗口贴边 ----------------

func (a *App) enterDock() {
	if a.hwnd == 0 || a.mode == "dock" {
		return
	}
	if a.mode == "compact" {
		a.rememberRectForMode()
	} else {
		a.rememberRectForMode()
	}
	rc := a.currentWinRect()
	wa := workAreaFor(rc)
	a.mode = "dock"
	dw := a.S(dockDP)
	sideLeft := (rc.Left + rc.Right) < (wa.Left + wa.Right)
	var x int32
	if sideLeft {
		x = wa.Left + a.S(2)
	} else {
		x = wa.Right - dw - a.S(2)
	}
	y := rc.Top
	if y < wa.Top+a.S(2) {
		y = wa.Top + a.S(2)
	}
	if y+dw > wa.Bottom-a.S(2) {
		y = wa.Bottom - dw - a.S(2)
	}
	pSetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle), uintptr(wsPopup|wsVisible))
	a.placeWindow(x, y, dw, dw, true)
	a.cfg.DockRect = []int32{x, y, dw, dw}
	_ = saveConfig(a.cfg)
	a.updateTimer()
	a.invalidate()
}

func (a *App) snapDockAfterDrag() {
	rc := a.currentWinRect()
	wa := workAreaFor(rc)
	w, h := rc.Right-rc.Left, rc.Bottom-rc.Top
	sideLeft := (rc.Left + rc.Right) < (wa.Left + wa.Right)
	var x int32
	if sideLeft {
		x = wa.Left + a.S(2)
	} else {
		x = wa.Right - w - a.S(2)
	}
	y := rc.Top
	if y < wa.Top+a.S(2) {
		y = wa.Top + a.S(2)
	}
	if y+h > wa.Bottom-a.S(2) {
		y = wa.Bottom - h - a.S(2)
	}
	pSetWindowPos.Call(a.hwnd, hwndTopMost, uintptr(x), uintptr(y), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
	a.cfg.DockRect = []int32{x, y, w, h}
	_ = saveConfig(a.cfg)
}

// 迷你条拖动结束：一直拖到左右最边上 → 变成超小停靠图标；否则靠近边缘 16dp 内吸附
func (a *App) afterCompactDrag() {
	if a.mode != "compact" {
		return
	}
	rc := a.currentWinRect()
	wa := workAreaFor(rc)
	if abs32(rc.Left-wa.Left) <= a.S(6) || abs32(wa.Right-rc.Right) <= a.S(6) {
		a.enterDock()
		return
	}
	a.snapCompactToEdge()
}

// snapMainRect：主窗口靠近工作区上/下/左/右边缘 16dp 内贴边（只改位置，不改尺寸）。
// dx/dy 为本次拖动光标位移方向：只在朝边缘移动时吸附，反向移动立即脱离，
// 避免窗口被吸住后拖不走（dx=dy=0 用于松手时的兜底吸附）。
func (a *App) snapMainRect(rc *RECT, dx, dy int32) {
	a.snapMainRectTh(rc, dx, dy, a.S(16))
}

func (a *App) snapMainRectTh(rc *RECT, dx, dy, th int32) {
	if rc == nil {
		return
	}
	wa := workAreaFor(*rc)
	w, h := rc.Right-rc.Left, rc.Bottom-rc.Top
	nx, ny := rc.Left, rc.Top
	if abs32(nx-wa.Left) <= th && dx <= 0 {
		nx = wa.Left
	} else if abs32(wa.Right-(nx+w)) <= th && dx >= 0 {
		nx = wa.Right - w
	}
	if abs32(ny-wa.Top) <= th && dy <= 0 {
		ny = wa.Top
	} else if abs32(wa.Bottom-(ny+h)) <= th && dy >= 0 {
		ny = wa.Bottom - h
	}
	rc.Left, rc.Top = nx, ny
	rc.Right, rc.Bottom = nx+w, ny+h
}

// 主窗口拖动结束：靠近左/右/上/下边 16dp 自动对齐屏幕边缘
func (a *App) snapMainToEdge() {
	if a.mode != "main" {
		return
	}
	if z, _, _ := pIsZoomed.Call(a.hwnd); z != 0 {
		return
	}
	rc := a.currentWinRect()
	before := rc
	a.snapMainRectTh(&rc, 0, 0, a.S(4))
	if rc.Left != before.Left || rc.Top != before.Top {
		pSetWindowPos.Call(a.hwnd, 0, uintptr(rc.Left), uintptr(rc.Top), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
	}
}
