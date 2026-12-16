//go:build windows

package main

import (
	"syscall"
	"unsafe"
)

// 系统媒体浮层（SMTC 展示：Windows 音量/媒体弹窗与锁屏显示 歌名/歌手/播放状态）
// 仅做展示，不注册 SMTC 按钮回调；键盘媒体键由全局热键（RegisterHotKey）处理。

var (
	iidSMTCInterop = "{DDB0472D-C911-4A1F-86D9-DC3D71A95F5A}"
	iidSMTC        = "{99FA3FF4-1742-42A6-902E-087D41F965EC}"

	smtcLastTitle  string
	smtcLastArtist string
	smtcLastStatus int
	smtcStatusInit bool
)

func (a *App) initSMTC() {
	defer func() { _ = recover() }()
	if a.smtcObj != 0 {
		return
	}
	// UI 线程已由应用初始化 COM（STA）；RoInitialize 若已初始化会返回 S_FALSE，忽略
	pRoInitialize.Call(0)
	h, err := syscall.UTF16FromString("Windows.Media.SystemMediaTransportControls")
	if err != nil || len(h) == 0 {
		return
	}
	var hstr uintptr
	hr, _, _ := pWindowsCreateStr.Call(uintptr(unsafe.Pointer(&h[0])), uintptr(len(h)-1), uintptr(unsafe.Pointer(&hstr)))
	if hr != 0 || hstr == 0 {
		return
	}
	iidI, ok1 := makeGUID(iidSMTCInterop)
	iidS, ok2 := makeGUID(iidSMTC)
	if !ok1 || !ok2 {
		pWindowsDeleteStr.Call(hstr)
		return
	}
	var interop uintptr
	hr, _, _ = pRoGetActivationFac.Call(hstr, uintptr(unsafe.Pointer(&iidI)), uintptr(unsafe.Pointer(&interop)))
	pWindowsDeleteStr.Call(hstr)
	if hr != 0 || interop == 0 {
		return
	}
	var obj uintptr
	hr = comCall(interop, 6 /*getForWindow*/, a.hwnd, uintptr(unsafe.Pointer(&iidS)), uintptr(unsafe.Pointer(&obj)))
	comCall(interop, 2) // Release
	if hr != 0 || obj == 0 {
		return
	}
	var updater, music uintptr
	if comCall(obj, 8 /*get_DisplayUpdater*/, uintptr(unsafe.Pointer(&updater))) != 0 || updater == 0 {
		comCall(obj, 2)
		return
	}
	comCall(updater, 7, 1) // put_Type = Music
	if comCall(updater, 12 /*get_MusicProperties*/, uintptr(unsafe.Pointer(&music))) != 0 || music == 0 {
		comCall(updater, 2)
		comCall(obj, 2)
		return
	}
	comCall(obj, 11, 1) // put_IsEnabled(true)
	a.smtcObj, a.smtcUpdater, a.smtcMusic = obj, updater, music
	smtcStatusInit = false
	smtcLastTitle, smtcLastArtist = "\x00", "\x00"
	a.updateSMTC()
}

func smtcSetString(music uintptr, method int, s string) {
	if music == 0 {
		return
	}
	if s == "" {
		comCall(music, method, 0)
		return
	}
	u, err := syscall.UTF16FromString(s)
	if err != nil || len(u) == 0 {
		return
	}
	var h uintptr
	hr, _, _ := pWindowsCreateStr.Call(uintptr(unsafe.Pointer(&u[0])), uintptr(len(u)-1), uintptr(unsafe.Pointer(&h)))
	if hr != 0 || h == 0 {
		return
	}
	comCall(music, method, h)
	pWindowsDeleteStr.Call(h)
}

func (a *App) updateSMTC() {
	defer func() { _ = recover() }()
	if a.smtcObj == 0 || a.smtcMusic == 0 || a.smtcUpdater == 0 {
		return
	}
	cur := a.st.Current
	title, artist := "", ""
	status := 0 // Closed
	if cur != nil {
		title = cur.Title
		artist = ptrStr(cur.Artist)
		if a.st.Paused {
			status = 4 // Paused
		} else {
			status = 3 // Playing
		}
	} else if len(a.st.Queue) > 0 {
		status = 2 // Stopped（保留占位）
	}
	if title != smtcLastTitle || artist != smtcLastArtist {
		smtcSetString(a.smtcMusic, 7, title)  // put_Title
		smtcSetString(a.smtcMusic, 11, artist) // put_Artist
		comCall(a.smtcUpdater, 17)           // Update
		smtcLastTitle, smtcLastArtist = title, artist
	}
	if !smtcStatusInit || status != smtcLastStatus {
		comCall(a.smtcObj, 7, uintptr(status)) // put_PlaybackStatus
		smtcLastStatus = status
		smtcStatusInit = true
	}
}

func (a *App) closeSMTC() {
	defer func() { _ = recover() }()
	if a.smtcObj != 0 {
		comCall(a.smtcObj, 11, 0) // put_IsEnabled(false)
	}
	if a.smtcMusic != 0 {
		comCall(a.smtcMusic, 2)
	}
	if a.smtcUpdater != 0 {
		comCall(a.smtcUpdater, 2)
	}
	if a.smtcObj != 0 {
		comCall(a.smtcObj, 2)
	}
	a.smtcObj, a.smtcUpdater, a.smtcMusic = 0, 0, 0
}
