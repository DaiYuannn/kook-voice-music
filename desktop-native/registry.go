//go:build windows

package main

import (
	"os"
	"syscall"
	"unsafe"
)

// ---------------- 开机自启（HKCU\Software\Microsoft\Windows\CurrentVersion\Run） ----------------

var (
	advapi32          = syscall.NewLazyDLL("advapi32.dll")
	pRegOpenKeyExW    = advapi32.NewProc("RegOpenKeyExW")
	pRegQueryValueExW = advapi32.NewProc("RegQueryValueExW")
	pRegSetValueExW   = advapi32.NewProc("RegSetValueExW")
	pRegDeleteValueW  = advapi32.NewProc("RegDeleteValueW")
	pRegCloseKey      = advapi32.NewProc("RegCloseKey")
)

const (
	hkeyCurrentUser = 0x80000001
	keyQueryValue   = 0x0001
	keySetValue     = 0x0002
	regSZ           = 1
	runKeyPath      = `Software\Microsoft\Windows\CurrentVersion\Run`
	runValueName    = "CrabBro"
)

func (a *App) exeCommand() string {
	exe, err := os.Executable()
	if err != nil {
		return ""
	}
	return "\"" + exe + "\""
}

func (a *App) autoStartEnabled() bool {
	k, _ := syscall.UTF16PtrFromString(runKeyPath)
	val, _ := syscall.UTF16PtrFromString(runValueName)
	var hkey uintptr
	if r, _, _ := pRegOpenKeyExW.Call(hkeyCurrentUser, uintptr(unsafe.Pointer(k)), 0, keyQueryValue, uintptr(unsafe.Pointer(&hkey))); r != 0 {
		return false
	}
	defer pRegCloseKey.Call(hkey)
	var typ uint32
	var size uint32
	if r, _, _ := pRegQueryValueExW.Call(hkey, uintptr(unsafe.Pointer(val)), 0, uintptr(unsafe.Pointer(&typ)), 0, uintptr(unsafe.Pointer(&size))); r != 0 {
		return false
	}
	return size > 2 && typ == regSZ
}

func (a *App) setAutoStart(on bool) bool {
	k, _ := syscall.UTF16PtrFromString(runKeyPath)
	val, _ := syscall.UTF16PtrFromString(runValueName)
	var hkey uintptr
	if r, _, _ := pRegOpenKeyExW.Call(hkeyCurrentUser, uintptr(unsafe.Pointer(k)), 0, keySetValue|keyQueryValue, uintptr(unsafe.Pointer(&hkey))); r != 0 {
		return false
	}
	defer pRegCloseKey.Call(hkey)
	if !on {
		r, _, _ := pRegDeleteValueW.Call(hkey, uintptr(unsafe.Pointer(val)))
		return r == 0 || r == 2 // ERROR_FILE_NOT_FOUND 也算成功
	}
	cmd := a.exeCommand()
	if cmd == "" {
		return false
	}
	u, err := syscall.UTF16FromString(cmd)
	if err != nil {
		return false
	}
	r, _, _ := pRegSetValueExW.Call(hkey, uintptr(unsafe.Pointer(val)), 0, regSZ,
		uintptr(unsafe.Pointer(&u[0])), uintptr(len(u)*2))
	return r == 0
}
