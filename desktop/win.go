//go:build windows

package main

import (
	"strings"
	"syscall"
	"unsafe"
)

var (
	user32                  = syscall.NewLazyDLL("user32.dll")
	procEnumWindows         = user32.NewProc("EnumWindows")
	procGetWindowTextW      = user32.NewProc("GetWindowTextW")
	procGetClassNameW       = user32.NewProc("GetClassNameW")
	procIsWindowVisible     = user32.NewProc("IsWindowVisible")
	procShowWindow          = user32.NewProc("ShowWindow")
	procSetForegroundWindow = user32.NewProc("SetForegroundWindow")
)

func windowText(h uintptr) string {
	buf := make([]uint16, 256)
	n, _, _ := procGetWindowTextW.Call(h, uintptr(unsafe.Pointer(&buf[0])), uintptr(len(buf)))
	if n == 0 {
		return ""
	}
	return syscall.UTF16ToString(buf[:n])
}

func windowClass(h uintptr) string {
	buf := make([]uint16, 128)
	n, _, _ := procGetClassNameW.Call(h, uintptr(unsafe.Pointer(&buf[0])), uintptr(len(buf)))
	if n == 0 {
		return ""
	}
	return syscall.UTF16ToString(buf[:n])
}

// 找到本程序打开的 Edge/Chrome 应用窗口（页面标题以「蟹Bro」开头，class 为 Chrome_WidgetWin_1）。
func findRemoteWindow() uintptr {
	var found uintptr
	cb := syscall.NewCallback(func(h, _ uintptr) uintptr {
		if vis, _, _ := procIsWindowVisible.Call(h); vis == 0 {
			return 1
		}
		if windowClass(h) != "Chrome_WidgetWin_1" {
			return 1
		}
		if strings.Contains(windowText(h), "蟹Bro") {
			found = h
			return 0
		}
		return 1
	})
	procEnumWindows.Call(cb, 0)
	return found
}

// minimize：进入画中画/迷你/悬浮模式时隐藏主窗口（避免留下空白黑窗）；
// restore：退出画中画时把主窗口还原并置前。
func setMainWindow(action string) bool {
	h := findRemoteWindow()
	if h == 0 {
		return false
	}
	switch action {
	case "minimize":
		procShowWindow.Call(h, 6) // SW_MINIMIZE
		return true
	case "restore":
		procShowWindow.Call(h, 9) // SW_RESTORE
		procSetForegroundWindow.Call(h)
		return true
	}
	return false
}
