//go:build windows

package main

import (
	"syscall"
	"unsafe"
)

// ---------------- Win32 基础封装（无 CGO、无第三方库） ----------------

var (
	user32   = syscall.NewLazyDLL("user32.dll")
	gdi32    = syscall.NewLazyDLL("gdi32.dll")
	kernel32 = syscall.NewLazyDLL("kernel32.dll")
	shell32  = syscall.NewLazyDLL("shell32.dll")
	dwmapi   = syscall.NewLazyDLL("dwmapi.dll")
)

var (
	pRegisterClassExW      = user32.NewProc("RegisterClassExW")
	pCreateWindowExW       = user32.NewProc("CreateWindowExW")
	pDefWindowProcW        = user32.NewProc("DefWindowProcW")
	pShowWindow            = user32.NewProc("ShowWindow")
	pUpdateWindow          = user32.NewProc("UpdateWindow")
	pGetMessageW           = user32.NewProc("GetMessageW")
	pTranslateMessage      = user32.NewProc("TranslateMessage")
	pDispatchMessageW      = user32.NewProc("DispatchMessageW")
	pPostQuitMessage       = user32.NewProc("PostQuitMessage")
	pDestroyWindow         = user32.NewProc("DestroyWindow")
	pPostMessageW          = user32.NewProc("PostMessageW")
	pSendMessageW          = user32.NewProc("SendMessageW")
	pSetWindowPos          = user32.NewProc("SetWindowPos")
	pGetClientRect         = user32.NewProc("GetClientRect")
	pGetWindowRect         = user32.NewProc("GetWindowRect")
	pInvalidateRect        = user32.NewProc("InvalidateRect")
	pBeginPaint            = user32.NewProc("BeginPaint")
	pEndPaint              = user32.NewProc("EndPaint")
	pGetDC                 = user32.NewProc("GetDC")
	pReleaseDC             = user32.NewProc("ReleaseDC")
	pLoadCursorW           = user32.NewProc("LoadCursorW")
	pLoadIconW             = user32.NewProc("LoadIconW")
	pSetWindowLongPtrW     = user32.NewProc("SetWindowLongPtrW")
	pGetWindowLongPtrW     = user32.NewProc("GetWindowLongPtrW")
	pCallWindowProcW       = user32.NewProc("CallWindowProcW")
	pSetFocus              = user32.NewProc("SetFocus")
	pSetTimer              = user32.NewProc("SetTimer")
	pKillTimer             = user32.NewProc("KillTimer")
	pGetCursorPos          = user32.NewProc("GetCursorPos")
	pGetFocus              = user32.NewProc("GetFocus")
	pGetKeyState           = user32.NewProc("GetKeyState")
	pMonitorFromRect       = user32.NewProc("MonitorFromRect")
	pGetMonitorInfoW       = user32.NewProc("GetMonitorInfoW")
	pTrackPopupMenu        = user32.NewProc("TrackPopupMenu")
	pCreatePopupMenu       = user32.NewProc("CreatePopupMenu")
	pAppendMenuW           = user32.NewProc("AppendMenuW")
	pDestroyMenu           = user32.NewProc("DestroyMenu")
	pSetForegroundWindow   = user32.NewProc("SetForegroundWindow")
	pRegisterHotKey        = user32.NewProc("RegisterHotKey")
	pUnregisterHotKey      = user32.NewProc("UnregisterHotKey")
	pSetCapture            = user32.NewProc("SetCapture")
	pReleaseCapture        = user32.NewProc("ReleaseCapture")
	pDrawTextW             = user32.NewProc("DrawTextW")
	pFillRect              = user32.NewProc("FillRect")
	pGetDpiForWindow       = user32.NewProc("GetDpiForWindow")
	pSetProcessDpiAwareCtx = user32.NewProc("SetProcessDpiAwarenessContext")
	pIsWindowVisible       = user32.NewProc("IsWindowVisible")
	pIsIconic              = user32.NewProc("IsIconic")
	pSetCursor             = user32.NewProc("SetCursor")
	pLoadCursor            = user32.NewProc("LoadCursorW")
	pFindWindowW           = user32.NewProc("FindWindowW")
	pGetWindowTextW        = user32.NewProc("GetWindowTextW")
	pSetWindowTextW        = user32.NewProc("SetWindowTextW")
	pGetWindowTextLengthW  = user32.NewProc("GetWindowTextLengthW")
	pMessageBoxW           = user32.NewProc("MessageBoxW")
	pGetSystemMetrics      = user32.NewProc("GetSystemMetrics")
	pOpenClipboard         = user32.NewProc("OpenClipboard")
	pCloseClipboard        = user32.NewProc("CloseClipboard")
	pGetClipboardData      = user32.NewProc("GetClipboardData")
	pIsClipboardFormatAvail = user32.NewProc("IsClipboardFormatAvailable")

	pCreateCompatibleDC     = gdi32.NewProc("CreateCompatibleDC")
	pCreateCompatibleBitmap = gdi32.NewProc("CreateCompatibleBitmap")
	pSelectObject           = gdi32.NewProc("SelectObject")
	pDeleteObject           = gdi32.NewProc("DeleteObject")
	pDeleteDC               = gdi32.NewProc("DeleteDC")
	pBitBlt                 = gdi32.NewProc("BitBlt")
	pCreateSolidBrush       = gdi32.NewProc("CreateSolidBrush")
	pCreatePen              = gdi32.NewProc("CreatePen")
	pGetStockObject         = gdi32.NewProc("GetStockObject")
	pRoundRect              = gdi32.NewProc("RoundRect")
	pEllipse                = gdi32.NewProc("Ellipse")
	pSetBkMode              = gdi32.NewProc("SetBkMode")
	pSetTextColor           = gdi32.NewProc("SetTextColor")
	pSetBkColor = gdi32.NewProc("SetBkColor")
	pCreateFontW            = gdi32.NewProc("CreateFontW")
	pStretchDIBits          = gdi32.NewProc("StretchDIBits")
	pCreateRoundRectRgn     = gdi32.NewProc("CreateRoundRectRgn")
	pSelectClipRgn          = gdi32.NewProc("SelectClipRgn")
	pSaveDC                 = gdi32.NewProc("SaveDC")
	pRestoreDC              = gdi32.NewProc("RestoreDC")
	pCreateRectRgn          = gdi32.NewProc("CreateRectRgn")

	pGetModuleHandleW = kernel32.NewProc("GetModuleHandleW")
	pCreateMutexW     = kernel32.NewProc("CreateMutexW")

	pShellNotifyIconW = shell32.NewProc("Shell_NotifyIconW")

	pDwmSetWindowAttribute = dwmapi.NewProc("DwmSetWindowAttribute")
)

// ---------------- 常量 ----------------

const (
	wmDestroy     = 0x0002
	wmSize        = 0x0005
	wmPaint       = 0x000F
	wmClose       = 0x0010
	wmShowWindow  = 0x0018
	wmEraseBkgnd  = 0x0014
	wmSetCursor   = 0x0020
	wmExitSizeMove = 0x0232
	wmWindowPosChanging = 0x0046
	wmMoving = 0x0216
	wmEnterSizeMove = 0x0231
	wmGetMinMax   = 0x0024
	wmCommand     = 0x0111
	wmTimer       = 0x0113
	wmKeyDown     = 0x0100
	wmSetText     = 0x000C
	wmGetText     = 0x000D
	wmSetFont     = 0x0030
	wmMouseMove   = 0x0200
	wmLButtonDown = 0x0201
	wmLButtonUp   = 0x0202
	wmMouseWheel  = 0x020A
	wmCtlColorEdit = 0x0133
	wmHotKey      = 0x0312
	wmDpiChanged  = 0x02E0

	wsOverlappedWindow = 0x00CF0000
	// 主窗口：带标题栏/系统菜单/最小化，但不可缩放、不可最大化（避免拖到屏幕边缘变成半屏/四分之一屏）
	wsMainWindow = 0x00CA0000
	wsPopup            = 0x80000000
	wsChild            = 0x40000000
	wsVisible          = 0x10000000
	esAutoHScroll      = 0x0080
	esLeft             = 0x0000

	gwlpWndProc = -4
	gwlpStyle   = -16

	swHide   = 0
	swShow   = 5
	swRestore = 9

	swpNoSize        = 0x0001
	swpNoMove        = 0x0002
	swpNoZOrder      = 0x0004
	swpNoActivate    = 0x0010
	swpFrameChanged  = 0x0020
	swpShowWindow    = 0x0040

	hwndTopMost   = ^uintptr(0) // (HWND)-1
	hwndNotTopMost = ^uintptr(1) // (HWND)-2

	dtLeft       = 0x0000
	dtCenter     = 0x0001
	dtRight      = 0x0002
	dtVCenter    = 0x0004
	dtSingleLine = 0x0020
	dtNoPrefix   = 0x0800
	dtEndEllipsis = 0x8000
	dtCalcRect   = 0x0400

	nullPen   = 8
	nullBrush = 5

	srcCopy  = 0x00CC0020
	dibRGB   = 0

	cfUnicodeText = 13

	modAlt     = 0x0001
	modControl = 0x0002

	vkReturn = 0x0D
	vkEscape = 0x1B

	wmAppNet = 0x8001 // 网络 goroutine -> UI 线程
	wmAppTray = 0x8002 // 托盘回调
	wmAppShow = 0x8003 // 第二实例唤起

	wmLButtonDblClk = 0x0203
	wmRButtonUp     = 0x0205

	mfString     = 0x0000
	tpmRightButton = 0x0002
	tpmBottomAlign = 0x0020
	tpmNoNotify    = 0x0080

	nimAdd    = 0x00000000
	nimModify = 0x00000001
	nimDelete = 0x00000002
	nifMessage = 0x00000001
	nifIcon    = 0x00000002
	nifTip     = 0x00000004
	nifInfo    = 0x00000010

	imageIcon     = 1
	lrShared      = 0x8000
	idiApplication = 32512

	errorAlreadyExists = 183
)

// ---------------- 结构体 ----------------

type POINT struct{ X, Y int32 }
type RECT struct{ Left, Top, Right, Bottom int32 }
type SIZE struct{ CX, CY int32 }

type MSG struct {
	HWnd    uintptr
	Message uint32
	WParam  uintptr
	LParam  uintptr
	Time    uint32
	Pt      POINT
}

type WNDCLASSEXW struct {
	CbSize        uint32
	Style         uint32
	WndProc       uintptr
	ClsExtra      int32
	WndExtra      int32
	HInstance     uintptr
	HIcon         uintptr
	HCursor       uintptr
	HbrBackground uintptr
	MenuName      *uint16
	ClassName     *uint16
	HIconSm       uintptr
}

type PAINTSTRUCT struct {
	Hdc        uintptr
	FErase     int32
	RcPaint    RECT
	FRestore   int32
	FIncUpdate int32
	RgbReserved [32]byte
}

type WINDOWPOS struct {
	Hwnd    uintptr
	HwndInsertAfter uintptr
	X, Y    int32
	Cx, Cy  int32
	Flags   uint32
}

type MINMAXINFO struct {
	Reserved     POINT
	MaxSize      POINT
	MaxPosition  POINT
	MinTrackSize POINT
	MaxTrackSize POINT
}

type MONITORINFO struct {
	CbSize    uint32
	RcMonitor RECT
	RcWork    RECT
	DwFlags   uint32
}

type GUID struct {
	Data1 uint32
	Data2 uint16
	Data3 uint16
	Data4 [8]byte
}

type NOTIFYICONDATAW struct {
	CbSize           uint32
	HWnd             uintptr
	UID              uint32
	UFlags           uint32
	UCallbackMessage uint32
	HIcon            uintptr
	SzTip            [128]uint16
	DwState          uint32
	DwStateMask      uint32
	SzInfo           [256]uint16
	UVersion         uint32
	SzInfoTitle      [64]uint16
	DwInfoFlags      uint32
	GuidItem         GUID
	HBalloonIcon     uintptr
}

type BITMAPINFOHEADER struct {
	Size          uint32
	Width         int32
	Height        int32
	Planes        uint16
	BitCount      uint16
	Compression   uint32
	SizeImage     uint32
	XPelsPerMeter int32
	YPelsPerMeter int32
	ClrUsed       uint32
	ClrImportant  uint32
}

// ---------------- 辅助 ----------------

func u16(s string) *uint16 {
	p, _ := syscall.UTF16PtrFromString(s)
	return p
}

func u16Slice(s string) []uint16 {
	r, _ := syscall.UTF16FromString(s)
	return r
}

func colorHex(hex uint32) uint32 {
	r := (hex >> 16) & 0xFF
	g := (hex >> 8) & 0xFF
	b := hex & 0xFF
	return r | (g << 8) | (b << 16)
}

func rgb(r, g, b uint32) uint32 { return r | (g << 8) | (b << 16) }

func hiWord(v uintptr) int16 { return int16((v >> 16) & 0xFFFF) }
func loWord(v uintptr) int16 { return int16(v & 0xFFFF) }

// iptr 把负数的 Win32 常量转成 uintptr（如 GWLP_WNDPROC=-4）
func iptr(v int32) uintptr { return uintptr(int64(v)) }

func abs32(v int32) int32 {
	if v < 0 {
		return -v
	}
	return v
}

func intersectsRect(a, b RECT) bool {
	return a.Left < b.Right && a.Right > b.Left && a.Top < b.Bottom && a.Bottom > b.Top
}

// 取窗口所在显示器的工作区（不含任务栏）；多屏/负坐标都正确。
func workAreaFor(rc RECT) RECT {
	mi := MONITORINFO{CbSize: uint32(unsafe.Sizeof(MONITORINFO{}))}
	hmon, _, _ := pMonitorFromRect.Call(uintptr(unsafe.Pointer(&rc)), 2) // MONITOR_DEFAULTTONEAREST
	if hmon != 0 {
		if ok, _, _ := pGetMonitorInfoW.Call(hmon, uintptr(unsafe.Pointer(&mi))); ok != 0 {
			return mi.RcWork
		}
	}
	return RECT{0, 0, 1920, 1080}
}

func hitTestRect(r RECT, x, y int32) bool {
	return x >= r.Left && x < r.Right && y >= r.Top && y < r.Bottom
}

func getCursorPos() POINT {
	var p POINT
	pGetCursorPos.Call(uintptr(unsafe.Pointer(&p)))
	return p
}

func screenToClient(hwnd uintptr, p *POINT) {
	proc := user32.NewProc("ScreenToClient")
	proc.Call(hwnd, uintptr(unsafe.Pointer(p)))
}

// ---------------- GDI 绘制辅助 ----------------

func fillRectColor(hdc uintptr, r RECT, color uint32) {
	br, _, _ := pCreateSolidBrush.Call(uintptr(color))
	pFillRect.Call(hdc, uintptr(unsafe.Pointer(&r)), br)
	pDeleteObject.Call(br)
}

func fillRoundRect(hdc uintptr, r RECT, rad int32, color uint32) {
	br, _, _ := pCreateSolidBrush.Call(uintptr(color))
	oldBr, _, _ := pSelectObject.Call(hdc, br)
	np, _, _ := pGetStockObject.Call(nullPen)
	oldPen, _, _ := pSelectObject.Call(hdc, np)
	pRoundRect.Call(hdc, uintptr(r.Left), uintptr(r.Top), uintptr(r.Right), uintptr(r.Bottom), uintptr(rad*2), uintptr(rad*2))
	pSelectObject.Call(hdc, oldPen)
	pSelectObject.Call(hdc, oldBr)
	pDeleteObject.Call(br)
}

func strokeRoundRect(hdc uintptr, r RECT, rad int32, color uint32, width int32) {
	pen, _, _ := pCreatePen.Call(0, uintptr(width), uintptr(color))
	oldPen, _, _ := pSelectObject.Call(hdc, pen)
	nb, _, _ := pGetStockObject.Call(nullBrush)
	oldBr, _, _ := pSelectObject.Call(hdc, nb)
	pRoundRect.Call(hdc, uintptr(r.Left), uintptr(r.Top), uintptr(r.Right), uintptr(r.Bottom), uintptr(rad*2), uintptr(rad*2))
	pSelectObject.Call(hdc, oldBr)
	pSelectObject.Call(hdc, oldPen)
	pDeleteObject.Call(pen)
}

func fillCircle(hdc uintptr, cx, cy, r int32, color uint32) {
	br, _, _ := pCreateSolidBrush.Call(uintptr(color))
	oldBr, _, _ := pSelectObject.Call(hdc, br)
	np, _, _ := pGetStockObject.Call(nullPen)
	oldPen, _, _ := pSelectObject.Call(hdc, np)
	pEllipse.Call(hdc, uintptr(cx-r), uintptr(cy-r), uintptr(cx+r), uintptr(cy+r))
	pSelectObject.Call(hdc, oldPen)
	pSelectObject.Call(hdc, oldBr)
	pDeleteObject.Call(br)
}

func drawTextW(hdc uintptr, s string, r RECT, font uintptr, color uint32, flags uint32) {
	if s == "" {
		return
	}
	old, _, _ := pSelectObject.Call(hdc, font)
	pSetTextColor.Call(hdc, uintptr(color))
	pSetBkMode.Call(hdc, 1) // TRANSPARENT
	p, _ := syscall.UTF16PtrFromString(s)
	pDrawTextW.Call(hdc, uintptr(unsafe.Pointer(p)), uintptr(^uintptr(0)), uintptr(unsafe.Pointer(&r)), uintptr(flags|dtNoPrefix))
	pSelectObject.Call(hdc, old)
}

func measureTextW(hdc uintptr, s string, font uintptr) SIZE {
	old, _, _ := pSelectObject.Call(hdc, font)
	r := RECT{0, 0, 0, 0}
	p, _ := syscall.UTF16PtrFromString(s)
	pDrawTextW.Call(hdc, uintptr(unsafe.Pointer(p)), uintptr(^uintptr(0)), uintptr(unsafe.Pointer(&r)), uintptr(dtSingleLine|dtCalcRect|dtNoPrefix))
	pSelectObject.Call(hdc, old)
	return SIZE{r.Right - r.Left, r.Bottom - r.Top}
}

func newFont(px int32, weight int32, face string) uintptr {
	h, _, _ := pCreateFontW.Call(
		uintptr(int64(-int(px))), 0, 0, 0, uintptr(weight),
		0, 0, 0, 1, // DEFAULT_CHARSET
		0, 0, 5, 0, // CLEARTYPE_QUALITY
		uintptr(unsafe.Pointer(u16(face))),
	)
	return h
}

func getWindowText(hwnd uintptr) string {
	n, _, _ := pGetWindowTextLengthW.Call(hwnd)
	if n <= 0 {
		return ""
	}
	buf := make([]uint16, n+1)
	pGetWindowTextW.Call(hwnd, uintptr(unsafe.Pointer(&buf[0])), uintptr(len(buf)))
	return syscall.UTF16ToString(buf)
}

func setWindowText(hwnd uintptr, s string) {
	pSetWindowTextW.Call(hwnd, uintptr(unsafe.Pointer(u16(s))))
}

func clipboardText() string {
	if ok, _, _ := pIsClipboardFormatAvail.Call(cfUnicodeText); ok == 0 {
		return ""
	}
	if ok, _, _ := pOpenClipboard.Call(0); ok == 0 {
		return ""
	}
	defer pCloseClipboard.Call()
	h, _, _ := pGetClipboardData.Call(cfUnicodeText)
	if h == 0 {
		return ""
	}
	pGlobalLock := kernel32.NewProc("GlobalLock")
	pGlobalUnlock := kernel32.NewProc("GlobalUnlock")
	ptr, _, _ := pGlobalLock.Call(h)
	if ptr == 0 {
		return ""
	}
	defer pGlobalUnlock.Call(h)
	s := ""
	for i := uintptr(0); i < 4096; i++ {
		ch := *(*uint16)(unsafe.Pointer(ptr + i*2))
		if ch == 0 {
			break
		}
		s += string(rune(ch))
	}
	return s
}
