//go:build windows

package main

import (
	"runtime"
	"strings"
	"syscall"
	"unsafe"
)

const winClassName = "CrabBroNativeWnd"

var (
	wndProcCB  = syscall.NewCallback(wndProc)
	editProcCB = syscall.NewCallback(editSubclassProc)
	taskbarCreatedMsgID uint32
)

func setDarkTitle(hwnd uintptr) {
	var on uint32 = 1
	r, _, _ := pDwmSetWindowAttribute.Call(hwnd, 20, uintptr(unsafe.Pointer(&on)), 4)
	if r != 0 {
		pDwmSetWindowAttribute.Call(hwnd, 19, uintptr(unsafe.Pointer(&on)), 4)
	}
	cap := colorHex(cBg)
	pDwmSetWindowAttribute.Call(hwnd, 35, uintptr(unsafe.Pointer(&cap)), 4)
	border := colorHex(cBg)
	pDwmSetWindowAttribute.Call(hwnd, 34, uintptr(unsafe.Pointer(&border)), 4)
	// Win11 圆角窗口（Win10 忽略）；不额外增加渲染开销
	pref := uint32(2) // DWMWCP_ROUND
	pDwmSetWindowAttribute.Call(hwnd, 33, uintptr(unsafe.Pointer(&pref)), 4)
}

func editSubclassProc(hwnd, msg, wparam, lparam uintptr) (r uintptr) {
	defer func() {
		if rec := recover(); rec != nil {
			old := uintptr(0)
			if gApp != nil {
				old = gApp.oldEditProc
			}
			r, _, _ = pCallWindowProcW.Call(old, hwnd, msg, wparam, lparam)
		}
	}()
	a := gApp
	if a != nil && msg == wmKeyDown {
		switch wparam {
		case vkReturn:
			a.onEditEnter()
			return 0
		case vkEscape:
			a.onEscape()
			return 0
		}
	}
	old := uintptr(0)
	if a != nil {
		old = a.oldEditProc
	}
	r, _, _ = pCallWindowProcW.Call(old, hwnd, msg, wparam, lparam)
	return r
}

func wndProc(hwnd, msg, wparam, lparam uintptr) (r uintptr) {
	// 回调里绝不能让 panic 逃逸到系统；出错时退回默认处理，避免进程被终止
	defer func() {
		if rec := recover(); rec != nil {
			r, _, _ = pDefWindowProcW.Call(hwnd, msg, wparam, lparam)
		}
	}()
	a := gApp
	if a == nil {
		r, _, _ := pDefWindowProcW.Call(hwnd, msg, wparam, lparam)
		return r
	}
	if a.hwnd == 0 {
		a.hwnd = hwnd
	}
	if taskbarCreatedMsgID != 0 && uint32(msg) == taskbarCreatedMsgID {
		a.taskbar = 0 // explorer 重启后重新创建
		a.initTaskbar()
		return 0
	}
	switch msg {
	case wmAppNet:
		a.drain()
		return 0
	case wmAppShow:
		a.showFromTray()
		return 0
	case wmPaint:
		var ps PAINTSTRUCT
		hdc, _, _ := pBeginPaint.Call(hwnd, uintptr(unsafe.Pointer(&ps)))
		if hdc != 0 {
			dirty := ps.RcPaint
			if dirty.Right <= dirty.Left || dirty.Bottom <= dirty.Top {
				pGetClientRect.Call(hwnd, uintptr(unsafe.Pointer(&dirty)))
			}
			a.paintWindow(hdc, dirty)
			pEndPaint.Call(hwnd, uintptr(unsafe.Pointer(&ps)))
		}
		return 0
	case wmEraseBkgnd:
		return 1
	case wmSize:
		a.updateTimer()
		if wparam != 1 { // 非最小化才重绘（SIZE_MINIMIZED=1）
			a.invalidate()
		}
		return 0
	case wmShowWindow:
		if wparam != 0 {
			a.onShownOrRestored()
		} else {
			a.updateTimer()
		}
		return 0
	case wmWindowPosChanging:
		// 主窗口固定尺寸：拒绝任何缩放（包括系统贴边半屏/四分之一屏）
		if lparam != 0 && a.sizeReady && a.mode == "main" && a.mainW > 0 {
			wp := (*WINDOWPOS)(unsafe.Pointer(lparam))
			if wp.Flags&swpNoSize == 0 {
				// 不置 SWP_NOSIZE（否则尺寸保持原样），直接强制固定尺寸
				wp.Cx = a.mainW
				wp.Cy = a.mainH
			}
		}
		return 0
	case wmTimer:
		switch wparam {
		case 1:
			if a.timerOn && a.uiActive() {
				if a.progressRect.Right > a.progressRect.Left {
					r := a.progressRect
					pInvalidateRect.Call(hwnd, uintptr(unsafe.Pointer(&r)), 0)
				} else {
					a.invalidate()
				}
			}
		case 2:
			a.toastText = ""
			pKillTimer.Call(hwnd, 2)
			a.invalidate()
		}
		return 0
	case wmMouseMove:
		x := int32(int16(lparam & 0xFFFF))
		y := int32(int16((lparam >> 16) & 0xFFFF))
		a.onMouseMove(x, y)
		return 0
	case wmLButtonDown:
		x := int32(int16(lparam & 0xFFFF))
		y := int32(int16((lparam >> 16) & 0xFFFF))
		a.onMouseDown(x, y)
		return 0
	case wmLButtonUp:
		x := int32(int16(lparam & 0xFFFF))
		y := int32(int16((lparam >> 16) & 0xFFFF))
		a.onMouseUp(x, y)
		return 0
	case wmMouseWheel:
		delta := int32(int16((wparam >> 16) & 0xFFFF))
		a.onWheel(delta)
		return 0
	case wmCtlColorEdit:
		pSetTextColor.Call(wparam, uintptr(colorHex(cText)))
		pSetBkColor.Call(wparam, uintptr(colorHex(cPanel2)))
		return a.editBrush
	case wmDpiChanged:
		newDpi := int32(wparam & 0xFFFF)
		if newDpi > 0 {
			a.dpi = newDpi
			a.initFonts()
		}
		a.updateMainSize()
		if lparam != 0 && a.mode == "main" && a.mainW > 0 {
			sug := (*RECT)(unsafe.Pointer(lparam))
			pSetWindowPos.Call(hwnd, 0, uintptr(sug.Left), uintptr(sug.Top), uintptr(a.mainW), uintptr(a.mainH), swpNoZOrder|swpNoActivate)
		}
		a.invalidate()
		return 0
	case wmHotKey:
		switch wparam {
		case 1:
			if a.mode == "dock" {
				a.setMode("compact")
			} else if a.mode == "compact" {
				a.setMode("main")
			} else if !a.hasOverlay() {
				a.setMode("compact")
			}
		case 2:
			a.togglePlay()
		case 10: // 媒体键：上一首（当前曲回到开头；无当前则播放）
			if a.cli != nil {
				if a.st.Current != nil {
					a.cli.seek(0, a.st.Revision)
				} else {
					a.togglePlay()
				}
			}
		case 11: // 媒体键：播放/暂停
			a.togglePlay()
		case 12: // 媒体键：下一首
			if a.cli != nil {
				if a.st.Current != nil || len(a.st.Queue) > 0 {
					a.cli.skip(a.st.Revision)
				}
			}
		}
		return 0
	case wmAppTray:
		ev := int(lparam & 0xFFFF)
		if ev == wmLButtonDblClk {
			a.showFromTray()
		} else if ev == wmRButtonUp {
			a.showTrayMenu()
		}
		return 0
	case wmRButtonUp:
		if !a.hasOverlay() && (a.mode == "compact" || a.mode == "dock") {
			a.showBarMenu()
		}
		return 0
	case wmCommand:
		id := int(wparam & 0xFFFF)
		switch id {
		case 1:
			a.showFromTray()
		case 2:
			if !a.hasOverlay() {
				pShowWindow.Call(hwnd, swShow)
				a.setMode("compact")
			}
		case 3:
			a.quitting = true
			pDestroyWindow.Call(hwnd)
		case 11:
			if !a.hasOverlay() {
				a.openSettings()
			}
		case 12:
			pShowWindow.Call(hwnd, swHide)
		case 13:
			a.quitting = true
			pDestroyWindow.Call(hwnd)
		case 14:
			if !a.hasOverlay() {
				a.setMode("main")
				pShowWindow.Call(hwnd, swShow)
				pSetForegroundWindow.Call(hwnd)
			}
		case 15:
			if !a.onboarding && !a.settingsOpen {
				a.openShare()
				pShowWindow.Call(hwnd, swShow)
				pSetForegroundWindow.Call(hwnd)
			}
		case tbBtnPrev:
			if a.cli != nil {
				if a.st.Current != nil {
					a.cli.seek(0, a.st.Revision)
				} else {
					a.togglePlay()
				}
			}
		case tbBtnPlay:
			a.togglePlay()
		case tbBtnNext:
			if a.cli != nil && (a.st.Current != nil || len(a.st.Queue) > 0) {
				a.cli.skip(a.st.Revision)
			}
		}
		return 0
	case wmClose:
		if !a.quitting && a.cfg.closeToTray() && a.cfg.Server != "" {
			pShowWindow.Call(hwnd, swHide)
			if !a.trayBalloon {
				a.trayBalloon = true
				a.balloonTip("蟹Bro 仍在托盘运行", "双击托盘图标，或右键选择「显示主界面」")
			}
			return 0
		}
		pDestroyWindow.Call(hwnd)
		return 0
	case wmDestroy:
		a.removeTray()
		a.closeSMTC()
		a.releaseTaskbar()
		pPostQuitMessage.Call(0)
		return 0
	case wmEnterSizeMove:
		if a.mode == "main" {
			pt := getCursorPos()
			a.mainMoveTrack = true
			a.mainMoveLastX, a.mainMoveLastY = pt.X, pt.Y
		}
		return 0
	case wmMoving:
		// 主窗口拖动中：朝边缘移动且距工作区边缘 16dp 内时磁吸贴边；
		// 反向移动立即脱离（不会黏住拖不走），且不改窗口尺寸。
		if lparam != 0 && a.mode == "main" {
			pt := getCursorPos()
			var dx, dy int32
			if a.mainMoveTrack {
				dx = pt.X - a.mainMoveLastX
				dy = pt.Y - a.mainMoveLastY
			}
			a.mainMoveTrack = true
			a.mainMoveLastX, a.mainMoveLastY = pt.X, pt.Y
			rc := (*RECT)(unsafe.Pointer(lparam))
			a.snapMainRect(rc, dx, dy)
			return 1
		}
		return 0
	case wmExitSizeMove:
		// 拖动结束：迷你条贴边/拖到最边上变超小图标；主窗口贴边并记忆位置
		if a.mode == "compact" {
			a.afterCompactDrag()
		} else if a.mode == "main" {
			a.mainMoveTrack = false
			a.snapMainToEdge()
			a.rememberRectForMode()
			_ = saveConfig(a.cfg)
		}
		return 0
	case wmSetCursor:
		if lparam&0xFFFF == 1 { // HTCLIENT
			pt := getCursorPos()
			screenToClient(hwnd, &pt)
			if a.pointerClickable(pt.X, pt.Y) {
				pSetCursor.Call(a.handCursor)
			} else {
				pSetCursor.Call(a.arrowCursor)
			}
			return 1
		}
		r, _, _ = pDefWindowProcW.Call(hwnd, msg, wparam, lparam)
		return r
	case wmKeyDown:
		// 焦点不在搜索框时的键盘快捷键：空格 播放/暂停，Ctrl+F 搜索，Esc 返回/清除
		fg, _, _ := pGetFocus.Call()
		if fg != a.hEdit && !a.hasOverlay() {
			ks, _, _ := pGetKeyState.Call(0x11) // VK_CONTROL
			ctrl := ks&0x8000 != 0
			switch {
			case wparam == 0x20: // space
				a.togglePlay()
				return 0
			case ctrl && (wparam == 'F' || wparam == 'f'):
				pSetFocus.Call(a.hEdit)
				return 0
			case wparam == vkEscape:
				a.onEscape()
				return 0
			}
		}
	}

	r, _, _ = pDefWindowProcW.Call(hwnd, msg, wparam, lparam)
	return r
}

func main() {
	// 关键：Win32 窗口/消息循环必须固定在创建它的 OS 线程上。
	// 不锁定时 Go 调度器可能把主 goroutine 迁到别的线程，GetMessage 取不到本窗口消息 → 假死（AppHang）。
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()

	// 高 DPI：Per-Monitor V2（旧系统失败则忽略）
	pSetProcessDpiAwareCtx.Call(^uintptr(3))

	// 单实例：已有窗口则唤起并退出
	m, _, lastErr := pCreateMutexW.Call(0, 0, uintptr(unsafe.Pointer(u16("Local\\CrabBroNativeSingleInstance"))))
	if m != 0 {
		if e, ok := lastErr.(syscall.Errno); ok && e == errorAlreadyExists {
			if hwnd, _, _ := pFindWindowW.Call(uintptr(unsafe.Pointer(u16(winClassName))), 0); hwnd != 0 {
				pPostMessageW.Call(hwnd, wmAppShow, 0, 0)
			}
			return
		}
	}

	a := &App{
		mode:         "main",
		wsStatus:     "offline",
		editMode:     "search",
		tab:          "queue",
		dragPreview:  -1,
		dragVol:      -1,
		fonts:        map[string]uintptr{},
		coverCache:   map[string]*coverArt{},
		coverBusy:    map[string]bool{},
		coverBad:     map[string]bool{},
		searchMap:    map[string]searchEntry{},
		needFull:     true,
	}
	a.cfg = loadConfig()
	gApp = a

	hInst, _, _ := pGetModuleHandleW.Call(0)
	a.hInst = hInst
	// 自定义应用图标（代码绘制，无外部资源文件）
	a.iconAppSmall = makeIcon(16, "app")
	a.iconAppBig = makeIcon(48, "app")
	a.hIcon = makeIcon(32, "app")
	if a.hIcon == 0 {
		a.hIcon, _, _ = pLoadIconW.Call(0, idiApplication)
	}
	a.iconPlayIco = makeIcon(16, "play")
	a.iconPauseIco = makeIcon(16, "pause")
	a.iconPrevIco = makeIcon(16, "prev")
	a.iconNextIco = makeIcon(16, "next")
	cursor, _, _ := pLoadCursorW.Call(0, 32512) // IDC_ARROW
	a.arrowCursor = cursor
	a.handCursor, _, _ = pLoadCursorW.Call(0, 32649) // IDC_HAND

	wc := WNDCLASSEXW{
		CbSize:     uint32(unsafe.Sizeof(WNDCLASSEXW{})),
		Style:      3, // CS_HREDRAW | CS_VREDRAW
		WndProc:    wndProcCB,
		HInstance:  hInst,
		HIcon:      a.hIcon,
		HCursor:    cursor,
		ClassName:  u16(winClassName),
	}
	pRegisterClassExW.Call(uintptr(unsafe.Pointer(&wc)))

	hwnd, _, _ := pCreateWindowExW.Call(
		0,
		uintptr(unsafe.Pointer(u16(winClassName))),
		uintptr(unsafe.Pointer(u16("蟹Bro · KOOK Music"))),
		wsMainWindow,
		0x80000000, // CW_USEDEFAULT
		0x80000000,
		440, 800,
		0, 0, hInst, 0,
	)
	a.hwnd = hwnd
	dpi, _, _ := pGetDpiForWindow.Call(hwnd)
	if dpi == 0 {
		dpi = 96
	}
	a.dpi = int32(dpi)
	a.initFonts()
	a.editBrush, _, _ = pCreateSolidBrush.Call(uintptr(colorHex(cPanel2)))

	// 原生 EDIT：搜索/服务器/口令共用，保持中文输入法与粘贴
	hEdit, _, _ := pCreateWindowExW.Call(
		0,
		uintptr(unsafe.Pointer(u16("EDIT"))),
		uintptr(unsafe.Pointer(u16(""))),
		uintptr(wsChild|esAutoHScroll|esLeft),
		0, 0, 10, 10,
		hwnd, 0, hInst, 0,
	)
	a.hEdit = hEdit
	pSendMessageW.Call(hEdit, wmSetFont, a.fonts["text"], 1)
	a.oldEditProc, _, _ = pSetWindowLongPtrW.Call(hEdit, iptr(gwlpWndProc), editProcCB)
	a.setEditContent("", "搜歌 / 歌手 / 粘贴 B 站链接")
	setDarkTitle(hwnd)

	// 固定尺寸主窗口：客户端 420×760(dp)，居中或使用上次保存的位置
	a.updateMainSize()
	ow, oh := a.mainW, a.mainH
	sw, _, _ := pGetSystemMetrics.Call(0)
	sh, _, _ := pGetSystemMetrics.Call(1)
	x := (int32(sw) - ow) / 2
	y := (int32(sh) - oh) / 2
	if x < 0 {
		x = 0
	}
	if y < 0 {
		y = 0
	}
	if rc, ok := a.validSavedRect(a.cfg.MainRect, a.S(300), a.S(400)); ok {
		x, y = rc.Left, rc.Top
	}
	wa := workAreaFor(RECT{x, y, x + ow, y + oh})
	if x < wa.Left {
		x = wa.Left
	}
	if y < wa.Top {
		y = wa.Top
	}
	if x+ow > wa.Right {
		x = wa.Right - ow
	}
	if y+oh > wa.Bottom {
		y = wa.Bottom - oh
	}
	pSetWindowPos.Call(hwnd, 0, uintptr(x), uintptr(y), uintptr(ow), uintptr(oh), swpNoZOrder|swpNoActivate)
	a.sizeReady = true

	a.addTray()
	a.applyHotkeys()

	if a.cfg.Server == "" {
		a.enterOnboarding("server", false)
		clip := strings.TrimSpace(clipboardText())
		if strings.HasPrefix(strings.ToLower(clip), "http") {
			setWindowText(a.hEdit, clip)
		}
	} else {
		a.startClient(a.cfg.Server, a.cfg.Token, nil)
	}

	pShowWindow.Call(hwnd, swShow)
	// WM_SHOWWINDOW 回调时窗口尚未真正可见，InvalidateRect 可能被忽略；显示后再强制无效化并重绘首帧
	a.onShownOrRestored()
	pUpdateWindow.Call(hwnd)
	if a.iconAppSmall != 0 {
		pSendMessageW.Call(hwnd, 0x0080 /*WM_SETICON*/, 0, a.iconAppSmall)
	}
	if a.iconAppBig != 0 {
		pSendMessageW.Call(hwnd, 0x0080, 1, a.iconAppBig)
	}
	if r, _, _ := pRegisterWindowMsgW.Call(uintptr(unsafe.Pointer(u16("TaskbarButtonCreated")))); r != 0 {
		taskbarCreatedMsgID = uint32(r)
		// 若任务栏按钮早已创建，主动尝试初始化一次
		a.initTaskbar()
	}
	a.initSMTC()

	var msg MSG
	for {
		r, _, _ := pGetMessageW.Call(uintptr(unsafe.Pointer(&msg)), 0, 0, 0)
		if int32(r) <= 0 {
			break
		}
		pTranslateMessage.Call(uintptr(unsafe.Pointer(&msg)))
		pDispatchMessageW.Call(uintptr(unsafe.Pointer(&msg)))
	}
}
