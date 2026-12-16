//go:build windows

package main

import (
	"fmt"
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

func (a *App) setMode(mode string) {
	if mode == a.mode || a.hwnd == 0 {
		return
	}
	if mode == "dock" {
		a.enterDock()
		return
	}
	// 记住切换前形态的位置
	if a.mode != "dock" {
		a.rememberRectForMode()
	}
	_ = saveConfig(a.cfg)
	prevMode := a.mode
	a.mode = mode
	var style uintptr
	if prevMode == "dock" {
		style = wsOverlappedWindow
		pSetWindowRgn.Call(a.hwnd, 0, 1)
		// 从超小图标恢复成迷你条时贴近屏幕边缘：直接使用上次迷你条位置或屏幕右下
		if mode == "compact" {
			if rc, ok := a.validSavedRect(a.cfg.MiniRect, a.S(200), a.S(50)); !ok || rc.Right < 0 {
				_ = rc
			}
		}
	} else {
		style, _, _ = pGetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle))
	}
	var cw, ch int32
	var z uintptr
	if mode == "compact" {
		style &^= uintptr(0x00040000 | 0x00010000 | 0x00020000)
		cw, ch = a.S(380), a.S(98)
		z = hwndTopMost
	} else {
		style |= uintptr(0x00040000 | 0x00010000 | 0x00020000)
		cw, ch = a.S(420), a.S(760)
		z = hwndNotTopMost
	}
	pSetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle), style)

	cur := a.currentWinRect()
	var x, y, ow, oh int32
	if mode == "compact" {
		// 迷你条优先用上次位置；否则贴到当前窗口左上附近（保证可见）
		if rc, ok := a.validSavedRect(a.cfg.MiniRect, a.S(200), a.S(50)); ok {
			x, y, ow, oh = rc.Left, rc.Top, rc.Right-rc.Left, rc.Bottom-rc.Top
		} else {
			defaultW, defaultH := a.windowSizeForClient(cw, ch)
			wa := workAreaFor(cur)
			x = min32(max32(cur.Left, wa.Left), wa.Right-defaultW)
			y = min32(max32(cur.Top, wa.Top), wa.Bottom-defaultH)
			ow, oh = defaultW, defaultH
		}
	} else {
		if rc, ok := a.validSavedRect(a.cfg.MainRect, a.S(360), a.S(500)); ok {
			x, y, ow, oh = rc.Left, rc.Top, rc.Right-rc.Left, rc.Bottom-rc.Top
		} else {
			ow, oh = a.windowSizeForClient(cw, ch)
			wa := workAreaFor(cur)
			x = min32(max32(cur.Left, wa.Left), wa.Right-ow)
			y = min32(max32(cur.Top, wa.Top), wa.Bottom-oh)
		}
	}
	pSetWindowPos.Call(a.hwnd, z, uintptr(x), uintptr(y), uintptr(ow), uintptr(oh), swpFrameChanged|swpShowWindow|swpNoActivate)
	a.scroll = 0
	a.invalidate()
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
	if a.mode == "dock" {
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
		if a.mode != "compact" && a.volRect.Right > a.volRect.Left && hitTestRect(a.volRect, x, y) {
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
}

func (a *App) onMouseMove(x, y int32) {
	if a.mode == "dock" && a.dockDrag {
		pt := getCursorPos()
		rc := a.currentWinRect()
		nx, ny := pt.X-a.dockOffX, pt.Y-a.dockOffY
		if !a.dockMoved && (abs32(nx-rc.Left) > a.S(3) || abs32(ny-rc.Top) > a.S(3)) {
			a.dockMoved = true
		}
		if a.dockMoved {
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
	a.scroll -= int(float64(delta) / 120.0 * float64(a.S(94)))
	if a.scroll < 0 {
		a.scroll = 0
	}
	a.invalidate()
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
	pAppendMenuW.Call(menu, mfString, 1, uintptr(unsafe.Pointer(u16("显示主界面"))))
	pAppendMenuW.Call(menu, mfString, 2, uintptr(unsafe.Pointer(u16("迷你模式"))))
	pAppendMenuW.Call(menu, mfString, 3, uintptr(unsafe.Pointer(u16("退出"))))
	pt := getCursorPos()
	pSetForegroundWindow.Call(a.hwnd)
	pTrackPopupMenu.Call(menu, tpmRightButton|tpmBottomAlign|tpmNoNotify, uintptr(pt.X), uintptr(pt.Y), 0, a.hwnd, 0)
	pPostMessageW.Call(a.hwnd, 0, 0, 0)
	pDestroyMenu.Call(menu)
}

func (a *App) showFromTray() {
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

// 迷你条拖动结束后：靠近工作区边缘 24dp 内自动贴边，并保证完整可见。
func (a *App) snapCompactToEdge() {
	if a.mode != "compact" {
		return
	}
	rc := a.currentWinRect()
	wa := workAreaFor(rc)
	w, h := rc.Right-rc.Left, rc.Bottom-rc.Top
	th := a.S(24)
	margin := a.S(10)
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
	dw := a.S(60)
	sideLeft := (rc.Left + rc.Right) < (wa.Left + wa.Right)
	var x int32
	if sideLeft {
		x = wa.Left + a.S(4)
	} else {
		x = wa.Right - dw - a.S(4)
	}
	y := rc.Top
	if y < wa.Top+a.S(4) {
		y = wa.Top + a.S(4)
	}
	if y+dw > wa.Bottom-a.S(4) {
		y = wa.Bottom - dw - a.S(4)
	}
	pSetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle), uintptr(wsPopup))
	rgn, _, _ := pCreateRoundRectRgn.Call(0, 0, uintptr(dw+1), uintptr(dw+1), uintptr(a.S(16)), uintptr(a.S(16)))
	pSetWindowRgn.Call(a.hwnd, rgn, 1)
	pSetWindowPos.Call(a.hwnd, hwndTopMost, uintptr(x), uintptr(y), uintptr(dw), uintptr(dw), swpFrameChanged|swpShowWindow|swpNoActivate)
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
		x = wa.Left + a.S(4)
	} else {
		x = wa.Right - w - a.S(4)
	}
	y := rc.Top
	if y < wa.Top+a.S(4) {
		y = wa.Top + a.S(4)
	}
	if y+h > wa.Bottom-a.S(4) {
		y = wa.Bottom - h - a.S(4)
	}
	pSetWindowPos.Call(a.hwnd, hwndTopMost, uintptr(x), uintptr(y), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
	a.cfg.DockRect = []int32{x, y, w, h}
	_ = saveConfig(a.cfg)
}

// 迷你条拖动结束：一直拖到左右最边上 → 变成超小停靠图标；否则按 24dp 贴边吸附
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

// 主窗口拖动结束：靠近左/右/上边 12dp 自动对齐屏幕边缘（未最大化时）
func (a *App) snapMainToEdge() {
	if a.mode != "main" {
		return
	}
	if z, _, _ := pIsZoomed.Call(a.hwnd); z != 0 {
		return
	}
	rc := a.currentWinRect()
	wa := workAreaFor(rc)
	th := a.S(12)
	nx, ny := rc.Left, rc.Top
	if abs32(rc.Left-wa.Left) <= th {
		nx = wa.Left
	} else if abs32(wa.Right-rc.Right) <= th {
		nx = wa.Right - (rc.Right - rc.Left)
	}
	if abs32(rc.Top-wa.Top) <= th {
		ny = wa.Top
	} else if abs32(wa.Bottom-rc.Bottom) <= th {
		ny = wa.Bottom - (rc.Bottom - rc.Top)
	}
	if nx != rc.Left || ny != rc.Top {
		pSetWindowPos.Call(a.hwnd, 0, uintptr(nx), uintptr(ny), 0, 0, swpNoSize|swpNoZOrder|swpNoActivate)
	}
}
