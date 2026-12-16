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
	a.mode = mode
	style, _, _ := pGetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle))
	var cw, ch int32
	var z uintptr
	if mode == "compact" {
		style &^= uintptr(0x00040000 | 0x00010000 | 0x00020000) // 去掉 THICKFRAME/MAXIMIZEBOX/MINIMIZEBOX
		cw, ch = a.S(380), a.S(98)
		z = hwndTopMost
	} else {
		style |= uintptr(0x00040000 | 0x00010000 | 0x00020000)
		cw, ch = a.S(420), a.S(760)
		z = hwndNotTopMost
	}
	pSetWindowLongPtrW.Call(a.hwnd, iptr(gwlpStyle), style)
	ow, oh := a.windowSizeForClient(cw, ch)
	var wr RECT
	pGetWindowRect.Call(a.hwnd, uintptr(unsafe.Pointer(&wr)))
	// 防止坐标跑到屏幕外
	if wr.Left < 0 {
		wr.Left = 0
	}
	if wr.Top < 0 {
		wr.Top = 0
	}
	pSetWindowPos.Call(a.hwnd, z, uintptr(wr.Left), uintptr(wr.Top), uintptr(ow), uintptr(oh), swpFrameChanged|swpShowWindow|swpNoActivate)
	if mode == "compact" {
		a.scroll = 0
	} else {
		a.scroll = 0
	}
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
	copyUTF16(n.SzTip[:], "蟹Bro · KOOK Music")
	return n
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
