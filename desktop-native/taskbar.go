//go:build windows

package main

import (
	"syscall"
	"unsafe"
)

// ---------------- COM 基础（ITaskbarList3 / SMTC 共用） ----------------

var (
	ole32   = syscall.NewLazyDLL("ole32.dll")
	combase = syscall.NewLazyDLL("combase.dll")

	pCoCreateInstance   = ole32.NewProc("CoCreateInstance")
	pCLSIDFromString    = ole32.NewProc("CLSIDFromString")
	pRoInitialize       = combase.NewProc("RoInitialize")
	pRoUninitialize     = combase.NewProc("RoUninitialize")
	pRoGetActivationFac = combase.NewProc("RoGetActivationFactory")
	pWindowsCreateStr   = combase.NewProc("WindowsCreateString")
	pWindowsDeleteStr   = combase.NewProc("WindowsDeleteString")
	pRegisterWindowMsgW = user32.NewProc("RegisterWindowMessageW")
	pSetWindowRgn       = user32.NewProc("SetWindowRgn")
	pIsZoomed           = user32.NewProc("IsZoomed")
)

func comCall(this uintptr, index int, args ...uintptr) uintptr {
	if this == 0 {
		return 0
	}
	vtbl := *(*uintptr)(unsafe.Pointer(this))
	fn := *(*uintptr)(unsafe.Pointer(vtbl + uintptr(index)*unsafe.Sizeof(uintptr(0))))
	all := make([]uintptr, 0, 1+len(args))
	all = append(all, this)
	all = append(all, args...)
	r, _, _ := syscall.SyscallN(fn, all...)
	return r
}

func makeGUID(s string) (GUID, bool) {
	var g GUID
	r, _, _ := pCLSIDFromString.Call(uintptr(unsafe.Pointer(u16(s))), uintptr(unsafe.Pointer(&g)))
	return g, r == 0
}

// ---------------- 任务栏缩略图按钮（ITaskbarList3） ----------------

type THUMBBUTTON struct {
	DwMask  uint32
	IId     uint32
	IBitmap uint32
	_       uint32
	HIcon   uintptr
	SzTip   [260]uint16
	DwFlags uint32
}

const (
	thbIcon    = 0x2
	thbTooltip = 0x4
	thbFlags   = 0x8
	thbfEnabled  = 0x0
	thbfDisabled = 0x1
	thbfHidden   = 0x8

	tbBtnPrev = 101
	tbBtnPlay = 102
	tbBtnNext = 103

	tbpfNoProgress = 0x0
	tbpfNormal     = 0x2
	tbpfPaused     = 0x8
)

func (a *App) thumbButtons() [3]THUMBBUTTON {
	hasAny := a.st.Current != nil || len(a.st.Queue) > 0
	enabled := uint32(thbfDisabled)
	if hasAny {
		enabled = thbfEnabled
	}
	playIcon, playTip := a.iconPlayIco, "播放"
	if a.st.Current != nil && !a.st.Paused {
		playIcon, playTip = a.iconPauseIco, "暂停"
	}
	prevEnabled := uint32(thbfDisabled)
	if a.st.Current != nil || len(a.st.Queue) > 0 {
		prevEnabled = thbfEnabled
	}
	var b [3]THUMBBUTTON
	mk := func(i int, id uint32, icon uintptr, tip string, flags uint32) {
		b[i] = THUMBBUTTON{DwMask: thbIcon | thbTooltip | thbFlags, IId: id, HIcon: icon, DwFlags: flags}
		copyUTF16(b[i].SzTip[:], tip)
	}
	mk(0, tbBtnPrev, a.iconPrevIco, "上一首", prevEnabled)
	mk(1, tbBtnPlay, playIcon, playTip, enabled)
	mk(2, tbBtnNext, a.iconNextIco, "下一首", enabled)
	return b
}

// initTaskbar：在收到 TaskbarButtonCreated 后创建 ITaskbarList3 并加按钮
func (a *App) initTaskbar() {
	if a.taskbar != 0 || a.hwnd == 0 {
		return
	}
	clsid, ok := makeGUID("{56FDF344-FD6D-11d0-958A-006097C9A090}")
	iid, ok2 := makeGUID("{EA1AFB91-9E28-4B86-90E9-9E9F8A5EEFAF}")
	if !ok || !ok2 {
		return
	}
	var obj uintptr
	hr, _, _ := pCoCreateInstance.Call(uintptr(unsafe.Pointer(&clsid)), 0, 1 /*CLSCTX_INPROC_SERVER*/, uintptr(unsafe.Pointer(&iid)), uintptr(unsafe.Pointer(&obj)))
	if hr != 0 || obj == 0 {
		return
	}
	comCall(obj, 3) // HrInit
	a.taskbar = obj
	a.addThumbButtons()
	a.updateTaskbarProgress()
}

func (a *App) updateTaskbarButtons() {
	if a.taskbar == 0 || a.hwnd == 0 {
		return
	}
	btns := a.thumbButtons()
	comCall(a.taskbar, 16 /*ThumbBarUpdateButtons*/, a.hwnd, 3, uintptr(unsafe.Pointer(&btns[0])))
}

// addThumbButtons：首次创建时调用（需先 AddButtons，之后用 UpdateButtons）
func (a *App) addThumbButtons() {
	if a.taskbar == 0 || a.hwnd == 0 {
		return
	}
	btns := a.thumbButtons()
	r := comCall(a.taskbar, 15 /*ThumbBarAddButtons*/, a.hwnd, 3, uintptr(unsafe.Pointer(&btns[0])))
	if r != 0 {
		// 某些系统上 Add 失败时退化为 Update
		comCall(a.taskbar, 16, a.hwnd, 3, uintptr(unsafe.Pointer(&btns[0])))
	}
}

func (a *App) updateTaskbarProgress() {
	if a.taskbar == 0 || a.hwnd == 0 {
		return
	}
	cur := a.st.Current
	if cur == nil {
		comCall(a.taskbar, 10 /*SetProgressState*/, a.hwnd, tbpfNoProgress)
		return
	}
	dur := int64(0)
	if cur.DurationMs != nil {
		dur = *cur.DurationMs
	}
	if dur <= 0 {
		comCall(a.taskbar, 10, a.hwnd, tbpfNoProgress)
		return
	}
	pos := a.positionMs()
	if pos > dur {
		pos = dur
	}
	state := uintptr(tbpfNormal)
	if a.st.Paused {
		state = tbpfPaused
	}
	comCall(a.taskbar, 10, a.hwnd, state)
	comCall(a.taskbar, 9 /*SetProgressValue*/, a.hwnd, uintptr(pos), uintptr(dur))
}

func (a *App) releaseTaskbar() {
	if a.taskbar != 0 {
		comCall(a.taskbar, 2) // Release
		a.taskbar = 0
	}
}
